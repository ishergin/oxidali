use super::*;

pub(super) fn run_command_loop(inputs: &mut WorkerInputs<impl DaliApplicationController>) {
    let WorkerInputs { cmd_rx, controller: ctrl, runtime_config, read_port, publisher, adapter_id,
        counters, interactive, correlation, sources, settings_stage, identifications } = inputs;
    let env = WorkerEnv {
        runtime_config: *runtime_config,
        read_port: read_port.as_ref(),
        publisher,
        interactive: interactive.as_ref(),
        adapter_id: *adapter_id,
        counters,
        correlation: correlation.as_ref(),
        firmware: sources.firmware.as_ref(),
        table: sources.table.as_ref(),
        settings_stage,
        identifications,
    };
    let adapter_id = env.adapter_id;
    let holds = GateHolds::new(read_port);
    while let Ok(frame) = cmd_rx.recv() {
        let mut batch = taken_in(frame, &env);
        while let Some(Queued { frame, riders, .. }) = take_next_command(&mut batch, cmd_rx, &env) {
            let scope = frame_scope(&frame, interactive, adapter_id);
            let hold = holds.for_frame(&frame);
            let run = |c: &mut _| process_one(frame, c, &env, &riders);
            crate::runtime::required_publish::with_budget(scope.publish_priority, || {
                ctrl.with_wire_hold(hold, |c| {
                    c.with_wire_class(scope.class, |c| {
                        c.with_line_wait(scope.line_wait, |c| match scope.lease {
                            Some(lease) => c.with_wire_lease(lease, run),
                            None => run(c),
                        })
                    })
                });
            });
        }
    }
}

struct FrameScope {
    lease: Option<dali2rust_platform::dali::WireLease>,
    class: Option<dali2rust_domain::dali::ses::TransactionPriority>,
    publish_priority: Option<dali2rust_platform::dali::WirePriority>,
    line_wait: LineWait,
}

fn frame_scope(
    frame: &BusFrame,
    interactive: &Arc<dali2rust_platform::dali::WireActivity>,
    adapter_id: BusId,
) -> FrameScope {
    let BusFrame::Command(ce) = frame else {
        return FrameScope {
            lease: None,
            class: None,
            publish_priority: None,
            line_wait: LineWait::SinceTheLastFrame,
        };
    };
    let publish_priority = crate::runtime::priority::command_wire_priority(&ce.meta, &ce.payload, adapter_id);
    FrameScope {
        lease: frame_lease(ce, interactive, adapter_id),
        class: crate::runtime::priority::command_transaction_priority(
            &ce.meta,
            &ce.payload,
            adapter_id,
        ),
        publish_priority,
        line_wait: line_wait_of(publish_priority),
    }
}

fn line_wait_of(priority: Option<WirePriority>) -> LineWait {
    if priority == Some(WirePriority::Interactive) {
        LineWait::WholeCommand
    } else {
        LineWait::SinceTheLastFrame
    }
}

fn frame_lease(
    ce: &dali2rust_contracts::msg::CommandEnvelope,
    interactive: &Arc<dali2rust_platform::dali::WireActivity>,
    adapter_id: BusId,
) -> Option<dali2rust_platform::dali::WireLease> {
    let priority = crate::runtime::priority::command_wire_priority(&ce.meta, &ce.payload, adapter_id)?;
    if priority == WirePriority::Interactive {
        return None;
    }
    let granularity = crate::runtime::priority::yield_granularity(ce.payload.variant_name())?;
    Some(dali2rust_platform::dali::WireLease::new(
        Arc::clone(interactive),
        priority,
        granularity,
    ))
}

pub(super) struct Queued {
    frame: BusFrame,
    riders: Vec<u64>,
    lost_a_turn: bool,
}

impl Queued {
    fn new(frame: BusFrame) -> Self {
        Self { frame, riders: Vec::new(), lost_a_turn: false }
    }
}

#[inline(never)]
fn taken_in(frame: BusFrame, env: &WorkerEnv<'_>) -> Vec<Queued> {
    let lit = switched_on_without_a_level(&frame, env.adapter_id).map(|told| (told, env.table.light_of(told)));
    match lit {
        Some((told, TableLight::Whole(level))) => {
            retold(&frame, None, at_level(told, level)).into_iter().map(Queued::new).collect()
        }
        Some((told, TableLight::Each(levels))) => {
            let own = |(lamp, level): (RoomLamp, u8)| {
                let (scope, virtual_lamp_id) = (DaliTargetScope::VirtualLamp, lamp.id);
                let command = DaliSetTargetStateCommand { scope, virtual_lamp_id, ..at_level(told, level) };
                retold(&frame, Some(env.correlation.next_id()), command)
            };
            levels.into_iter().filter_map(own).chain([frame.clone()]).map(Queued::new).collect()
        }
        Some((_, TableLight::AsTold)) | None => vec![Queued::new(frame)],
    }
}

fn switched_on_without_a_level(frame: &BusFrame, adapter_id: BusId) -> Option<&DaliSetTargetStateCommand> {
    let BusFrame::Command(ce) = frame else { return None };
    let BusCommandPayload::DaliSetTargetStateCommand(told) = &ce.payload else { return None };
    let is_ours = BusId(ce.meta.target_adapter_id) == adapter_id;
    (is_ours && told.setpoint.power == PowerState::On && told.setpoint.level.is_none()).then_some(told)
}

fn at_level(told: &DaliSetTargetStateCommand, level: u8) -> DaliSetTargetStateCommand {
    DaliSetTargetStateCommand { setpoint: LightSetpoint { level: Some(level), ..told.setpoint.clone() }, ..told.clone() }
}

fn retold(frame: &BusFrame, correlation_id: Option<u64>, command: DaliSetTargetStateCommand) -> Option<BusFrame> {
    let BusFrame::Command(ce) = frame else { return None };
    let mut envelope = (**ce).clone();
    envelope.payload = command.into();
    envelope.meta.correlation_id = correlation_id.unwrap_or(envelope.meta.correlation_id);
    Some(BusFrame::command(envelope))
}

fn take_next_command(
    batch: &mut Vec<Queued>,
    cmd_rx: &BusSubscriberRx,
    env: &WorkerEnv<'_>,
) -> Option<Queued> {
    while let Ok(extra) = cmd_rx.try_recv() {
        batch.extend(taken_in(extra, env));
    }
    supersede_stale_target_state(batch, env.publisher, env.adapter_id, env.counters);
    env.interactive.note_queue_depth(queue_places_held(batch, env.adapter_id));
    if batch.is_empty() {
        return None;
    }
    let index = highest_priority_index(batch, env.adapter_id);
    Some(batch.remove(index))
}

fn queue_places_held(batch: &[Queued], adapter_id: BusId) -> usize {
    batch
        .iter()
        .filter(|queued| match &queued.frame {
            BusFrame::Command(ce) => {
                crate::runtime::priority::holds_a_queue_place(&ce.meta, &ce.payload, adapter_id)
            }
            _ => false,
        })
        .count()
}

fn highest_priority_index(batch: &[Queued], adapter_id: BusId) -> usize {
    let winner = batch
        .iter()
        .enumerate()
        .min_by_key(|(_, queued)| frame_priority_key(&queued.frame, adapter_id))
        .map_or(0, |(index, _)| index);
    if !writes_lamp_state(&batch[winner].frame, adapter_id) {
        return winner;
    }
    batch
        .iter()
        .position(|queued| writes_lamp_state(&queued.frame, adapter_id))
        .unwrap_or(winner)
}

fn writes_lamp_state(frame: &BusFrame, adapter_id: BusId) -> bool {
    let BusFrame::Command(ce) = frame else {
        return false;
    };
    if BusId(ce.meta.target_adapter_id) != adapter_id {
        return false;
    }
    crate::runtime::priority::drives_lamp_state(ce.payload.variant_name()).unwrap_or(false)
}

fn frame_priority_key(frame: &BusFrame, adapter_id: BusId) -> u8 {
    const NOT_OURS: u8 = u8::MAX;
    let BusFrame::Command(ce) = frame else {
        return NOT_OURS;
    };
    crate::runtime::priority::command_wire_priority(&ce.meta, &ce.payload, adapter_id)
        .map_or(NOT_OURS, |priority| priority as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SupersedeKind {
    TargetState,
    RecallScene { scene_id: u8 },
    OperatorRead { groups: u16, banks: dali2rust_contracts::msg::MemoryBankReadPreset },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SupersedeKey {
    kind: SupersedeKind,
    adapter: u8,
    scope: u8,
    identity: u8,
    hold_hcl: bool,
    repeat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Kept,
    Superseded,
    CarriedBy(usize),
}

#[derive(Clone, Debug)]
struct Heir {
    index: usize,
    apart: bool,
    drives_lamps: bool,
    from_here_on: Option<LightSetpoint>,
}

fn settle_fates(batch: &mut [Queued], adapter_id: BusId) -> Vec<Fate> {
    let mut fates = vec![Fate::Kept; batch.len()];
    let holds_its_place = places_held(batch, adapter_id);
    let mut heirs = std::collections::HashMap::<SupersedeKey, Heir>::new();
    for index in (0..batch.len()).rev() {
        let key = supersede_coalesce_key(&batch[index].frame, adapter_id);
        let from_here_on = target_state_setpoint(&batch[index].frame).cloned();
        let heir = key.and_then(|key| heirs.get_mut(&key)).filter(|heir| !(heir.apart && holds_its_place[index]));
        let (fate, from_here_on) = match heir {
            Some(heir) => (yield_to(batch, index, heir), heir.from_here_on.clone()),
            None => (Fate::Kept, from_here_on),
        };
        fates[index] = fate;
        if fate == Fate::Kept {
            let drives_lamps = writes_lamp_state(&batch[index].frame, adapter_id);
            stand_in_line(&mut heirs, key, Heir { index, apart: false, drives_lamps, from_here_on });
        }
    }
    fates
}

fn stand_in_line(heirs: &mut std::collections::HashMap<SupersedeKey, Heir>, key: Option<SupersedeKey>, next: Heir) {
    if next.drives_lamps {
        match key {
            Some(_) => heirs.values_mut().for_each(|heir| heir.apart = true),
            None => heirs.clear(),
        }
    }
    if let Some(key) = key {
        heirs.insert(key, next);
    }
}

fn places_held(batch: &[Queued], adapter_id: BusId) -> Vec<bool> {
    let mut met = std::collections::HashSet::new();
    let mut is_first = |queued: &Queued| supersede_coalesce_key(&queued.frame, adapter_id).is_some_and(|key| met.insert(key));
    let mut held: Vec<bool> = batch.iter().map(|queued| is_first(queued) && queued.lost_a_turn).collect();
    let mut most_urgent_behind = None;
    for (queued, holds) in batch.iter().zip(&mut held).rev().filter(|(queued, _)| writes_lamp_state(&queued.frame, adapter_id)) {
        let class = lamp_class(&queued.frame, adapter_id);
        *holds &= most_urgent_behind.is_none_or(|behind| class <= behind);
        most_urgent_behind = Some(most_urgent_behind.map_or(class, |behind| class.min(behind)));
    }
    held
}

fn lamp_class(frame: &BusFrame, adapter_id: BusId) -> TransactionPriority {
    let class = match frame {
        BusFrame::Command(ce) => crate::runtime::priority::command_transaction_priority(&ce.meta, &ce.payload, adapter_id),
        _ => None,
    };
    class.unwrap_or(TransactionPriority::PeriodicQuery)
}

fn yield_to(batch: &mut [Queued], index: usize, heir: &mut Heir) -> Fate {
    let was_waiting = batch[index].lost_a_turn;
    let fate = fate_before(batch, index, heir);
    batch[heir.index].lost_a_turn |= fate != Fate::Kept && (was_waiting || (heir.apart && heir.drives_lamps));
    fate
}

fn fate_before(batch: &mut [Queued], index: usize, heir: &mut Heir) -> Fate {
    let setpoints = (target_state_setpoint(&batch[index].frame), target_state_setpoint(&batch[heir.index].frame));
    let ((Some(earlier), Some(next)), Some(later)) = (setpoints, &heir.from_here_on) else {
        return Fate::Superseded;
    };
    let from_here_on = merged(earlier, later);
    if from_here_on == *later {
        return Fate::Superseded;
    }
    heir.from_here_on = Some(from_here_on);
    if heir.apart || !same_origin(&batch[index].frame, &batch[heir.index].frame) {
        return Fate::Kept;
    }
    let folded = frame_with_setpoint(&batch[heir.index].frame, merged(earlier, next));
    carried_by(&mut batch[heir.index], folded).map_or(Fate::Kept, |()| Fate::CarriedBy(heir.index))
}

fn carried_by(heir: &mut Queued, folded: Option<BusFrame>) -> Option<()> {
    heir.frame = folded?;
    Some(())
}

fn merged(earlier: &LightSetpoint, later: &LightSetpoint) -> LightSetpoint {
    let mut both = earlier.clone();
    both.merge_from(later);
    both
}

fn supersede_coalesce_key(frame: &BusFrame, adapter_id: BusId) -> Option<SupersedeKey> {
    let BusFrame::Command(ce) = frame else {
        return None;
    };
    if BusId(ce.meta.target_adapter_id) != adapter_id {
        return None;
    }
    match &ce.payload {
        BusCommandPayload::DaliSetTargetStateCommand(ts) => target_state_key(ts, is_cluster_repeat(ce.meta.correlation_id)),
        BusCommandPayload::DaliRecallSceneCommand(rc) => Some(recall_key(rc, is_cluster_repeat(ce.meta.correlation_id))),
        BusCommandPayload::DaliReadAttributesCommand(ar) if ce.meta.origin == Origin::Api => {
            Some(operator_read_key(ar))
        }
        _ => None,
    }
}

fn recall_key(rc: &dali2rust_contracts::msg::DaliRecallSceneCommand, repeat: bool) -> SupersedeKey {
    SupersedeKey {
        kind: SupersedeKind::RecallScene { scene_id: rc.scene_id },
        adapter: rc.registry_adapter_id,
        scope: rc.scope as u8,
        identity: recall_identity(rc),
        hold_hcl: rc.hold_hcl,
        repeat,
    }
}

fn operator_read_key(ar: &dali2rust_contracts::msg::DaliReadAttributesCommand) -> SupersedeKey {
    SupersedeKey {
        kind: SupersedeKind::OperatorRead {
            groups: ar.attribute_groups_mask,
            banks: ar.memory_banks,
        },
        adapter: ar.registry_adapter_id,
        scope: DaliTargetScope::Short as u8,
        identity: ar.short_address,
        hold_hcl: false,
        repeat: false,
    }
}

fn target_state_key(
    ts: &dali2rust_contracts::msg::DaliSetTargetStateCommand,
    repeat: bool,
) -> Option<SupersedeKey> {
    let identity = match ts.scope {
        DaliTargetScope::Short => ts.short_address,
        DaliTargetScope::VirtualLamp => ts.virtual_lamp_id,
        DaliTargetScope::Group => ts.group_id,
        _ => return None,
    };
    Some(SupersedeKey {
        kind: SupersedeKind::TargetState,
        adapter: ts.registry_adapter_id,
        scope: ts.scope as u8,
        identity,
        hold_hcl: ts.hold_hcl,
        repeat,
    })
}

fn recall_identity(rc: &dali2rust_contracts::msg::DaliRecallSceneCommand) -> u8 {
    match rc.scope {
        DaliTargetScope::Group => rc.group_id,
        DaliTargetScope::Short => rc.short_address,
        DaliTargetScope::VirtualLamp => rc.virtual_lamp_id,
        DaliTargetScope::Broadcast | DaliTargetScope::AddressRange => 0,
    }
}

fn target_state_setpoint(frame: &BusFrame) -> Option<&LightSetpoint> {
    match frame {
        BusFrame::Command(ce) => match &ce.payload {
            BusCommandPayload::DaliSetTargetStateCommand(ts) => Some(&ts.setpoint),
            _ => None,
        },
        _ => None,
    }
}

fn frame_with_setpoint(frame: &BusFrame, setpoint: LightSetpoint) -> Option<BusFrame> {
    let BusFrame::Command(ce) = frame else {
        return None;
    };
    let BusCommandPayload::DaliSetTargetStateCommand(_) = &ce.payload else {
        return None;
    };
    let mut envelope = (**ce).clone();
    let BusCommandPayload::DaliSetTargetStateCommand(ts) = &mut envelope.payload else {
        return None;
    };
    ts.setpoint = setpoint;
    Some(BusFrame::command(envelope))
}

fn same_origin(a: &BusFrame, b: &BusFrame) -> bool {
    match (a, b) {
        (BusFrame::Command(a), BusFrame::Command(b)) => a.meta.origin == b.meta.origin,
        _ => false,
    }
}

fn supersede_stale_target_state(
    batch: &mut Vec<Queued>,
    publisher: &BusPublisher,
    adapter_id: BusId,
    counters: &DaliWorkerCounters,
) {
    if batch.len() < 2 {
        return;
    }
    let fates = settle_fates(batch, adapter_id);
    let superseded_frames = fates.iter().filter(|fate| **fate != Fate::Kept).count();
    counters
        .target_state_superseded
        .fetch_add(u32::try_from(superseded_frames).unwrap_or(u32::MAX), Ordering::Relaxed);
    let (kept, superseded) = settle_batch(std::mem::take(batch), &fates);
    answer_each_refused(publisher, &superseded, counters, (ErrorCode::Superseded, "superseded"));
    *batch = kept;
}

fn command_correlation(frame: &BusFrame) -> Option<u64> {
    match frame {
        BusFrame::Command(ce) => Some(ce.meta.correlation_id),
        _ => None,
    }
}

fn settle_batch(batch: Vec<Queued>, fates: &[Fate]) -> (Vec<Queued>, Vec<u64>) {
    let mut moved = vec![Vec::new(); batch.len()];
    let mut superseded = Vec::new();
    let mut survivors = Vec::with_capacity(batch.len());
    for (index, mut queued) in batch.into_iter().enumerate() {
        if fates[index] == Fate::Kept {
            survivors.push((index, queued));
            continue;
        }
        let Some(correlation_id) = command_correlation(&queued.frame) else {
            continue;
        };
        queued.riders.push(correlation_id);
        match fates[index] {
            Fate::CarriedBy(heir) => moved[heir].append(&mut queued.riders),
            Fate::Superseded | Fate::Kept => superseded.append(&mut queued.riders),
        }
    }
    let kept = survivors
        .into_iter()
        .map(|(index, mut queued)| {
            queued.riders.append(&mut moved[index]);
            queued
        })
        .collect();
    (kept, superseded)
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::{ColorMode, ColorValue, DaliAttributeGroup, MemoryBankReadPreset, PowerState};

    use super::*;

    const RIDER: u64 = 70;
    const FIRST: u64 = 71;
    const SECOND: u64 = 72;

    fn queued(correlation_id: u64, riders: &[u64]) -> Queued {
        let setpoint = LightSetpoint { power: PowerState::On, level: Some(1), color: None };
        Queued {
            frame: BusFrame::command(dali2rust_contracts::bus::command_envelope(
                SOURCE_ID_UNSPECIFIED,
                correlation_id,
                BusId::default().0,
                None,
                dali2rust_contracts::msg::DaliSetTargetStateCommand::for_short(0, 1, &setpoint),
            )),
            riders: riders.to_vec(),
            lost_a_turn: false,
        }
    }

    fn shape(kept: &[Queued]) -> Vec<(Option<u64>, Vec<u64>)> {
        kept.iter()
            .map(|queued| (command_correlation(&queued.frame), queued.riders.clone()))
            .collect()
    }

    #[test]
    fn a_carried_request_rides_with_its_carrier_and_brings_its_own_riders() {
        let batch = vec![queued(FIRST, &[RIDER]), queued(SECOND, &[])];
        let (kept, superseded) = settle_batch(batch, &[Fate::CarriedBy(1), Fate::Kept]);
        assert_eq!(shape(&kept), vec![(Some(SECOND), vec![RIDER, FIRST])]);
        assert!(superseded.is_empty(), "nothing is answered before the carrier runs");
    }

    #[test]
    fn a_request_superseded_outright_is_answered_with_its_riders() {
        let batch = vec![queued(FIRST, &[RIDER]), queued(SECOND, &[])];
        let (kept, superseded) = settle_batch(batch, &[Fate::Superseded, Fate::Kept]);
        assert_eq!(shape(&kept), vec![(Some(SECOND), vec![])]);
        assert_eq!(superseded, vec![RIDER, FIRST]);
    }

    const RUNTIME_STATUS: u16 = DaliAttributeGroup::RuntimeStatus.mask_bit();
    const GROUPS: u16 = DaliAttributeGroup::Groups.mask_bit();
    const NO_BANKS: MemoryBankReadPreset = MemoryBankReadPreset::None;

    fn read(origin: Origin, short: u8, groups: u16, banks: MemoryBankReadPreset) -> BusFrame {
        BusFrame::command(dali2rust_contracts::bus::command_envelope(
            SOURCE_ID_UNSPECIFIED,
            FIRST,
            BusId::default().0,
            Some(origin),
            dali2rust_contracts::msg::DaliReadAttributesCommand {
                registry_adapter_id: 0,
                short_address: short,
                attribute_groups_mask: groups,
                memory_banks: banks,
            },
        ))
    }

    fn read_key_of(groups: u16, banks: MemoryBankReadPreset) -> Option<SupersedeKey> {
        supersede_coalesce_key(&read(Origin::Api, 5, groups, banks), BusId::default())
    }

    fn read_key(origin: Origin, short: u8) -> Option<SupersedeKey> {
        supersede_coalesce_key(&read(origin, short, RUNTIME_STATUS, NO_BANKS), BusId::default())
    }

    #[test]
    fn an_operator_read_shares_its_key_with_the_next_read_of_the_same_short_only() {
        let key = read_key(Origin::Api, 5);
        assert!(key.is_some(), "an operator read was given no key, so nothing displaces it");
        assert_eq!(key, read_key(Origin::Api, 5));
        assert_ne!(key, read_key(Origin::Api, 6), "a read of another short displaced this one");
    }

    #[test]
    fn a_read_that_asks_for_more_is_never_displaced_by_one_that_asks_for_less() {
        let key = read_key_of(RUNTIME_STATUS | GROUPS, NO_BANKS);
        assert_ne!(key, read_key_of(RUNTIME_STATUS, NO_BANKS), "its groups were dropped");
        assert_ne!(key, read_key_of(RUNTIME_STATUS | GROUPS, MemoryBankReadPreset::All),
            "a read of other memory banks displaced it");
    }

    #[test]
    fn a_read_nobody_cancelled_keeps_its_place() {
        assert_eq!(read_key(Origin::Poller, 5), None, "a poller read awaits its own outcome");
    }

    fn group_frame(correlation_id: u64, payload: impl Into<BusCommandPayload>) -> Queued {
        Queued::new(BusFrame::command(dali2rust_contracts::bus::command_envelope(
            SOURCE_ID_UNSPECIFIED,
            correlation_id,
            BusId::default().0,
            Some(Origin::Api),
            payload,
        )))
    }

    fn group_setpoint(correlation_id: u64, group: u8, level: u8) -> Queued {
        let setpoint = LightSetpoint { power: PowerState::On, level: Some(level), color: None };
        group_frame(correlation_id, dali2rust_contracts::msg::DaliSetTargetStateCommand::for_group(0, group, &setpoint))
    }

    fn group_step(correlation_id: u64, group: u8) -> Queued {
        let step = dali2rust_contracts::msg::StepKind::Up;
        group_frame(correlation_id, dali2rust_contracts::msg::DaliStepCommand::for_group(0, group, step))
    }

    fn displaced<const N: usize>(mut batch: [Queued; N]) -> Vec<bool> {
        settle_fates(&mut batch, BusId::default()).iter().map(|fate| *fate != Fate::Kept).collect()
    }

    #[test]
    fn a_setpoint_before_a_step_is_not_displaced_by_the_setpoint_after_it() {
        let batch = [group_setpoint(FIRST, 3, 100), group_step(SECOND, 3), group_setpoint(RIDER, 3, 50)];
        assert_eq!(displaced(batch), [false, false, false], "the step would run from the wrong level");
    }

    #[test]
    fn a_step_on_another_group_still_keeps_the_setpoint_before_it() {
        let batch = [group_setpoint(FIRST, 3, 100), group_step(SECOND, 4), group_setpoint(RIDER, 3, 50)];
        assert_eq!(displaced(batch), [false, false, false]);
    }

    #[test]
    fn steps_are_never_displaced_and_setpoints_with_nothing_between_still_are() {
        let batch = [group_step(FIRST, 3), group_step(SECOND, 3), group_setpoint(RIDER, 3, 50), group_setpoint(73, 3, 60)];
        assert_eq!(displaced(batch), [false, false, true, false], "two steps are two steps");
    }

    #[test]
    fn a_frame_that_survives_keeps_the_riders_it_already_carries() {
        let batch = vec![queued(FIRST, &[RIDER]), queued(SECOND, &[])];
        let (kept, superseded) = settle_batch(batch, &[Fate::Kept, Fate::Kept]);
        assert_eq!(shape(&kept), vec![(Some(FIRST), vec![RIDER]), (Some(SECOND), vec![])]);
        assert!(superseded.is_empty());
    }

    fn colour(kelvin: u16) -> ColorValue {
        ColorValue { mode: ColorMode::Cct, color_temperature_kelvin: kelvin, ..ColorValue::default() }
    }

    fn group_colour(correlation_id: u64, group: u8) -> Queued {
        let setpoint = LightSetpoint { color: Some(colour(3_000)), ..LightSetpoint::default() };
        group_frame(correlation_id, dali2rust_contracts::msg::DaliSetTargetStateCommand::for_group(0, group, &setpoint))
    }

    fn left_of(mut batch: Vec<Queued>) -> Vec<(u64, u8, Option<u8>, bool)> {
        let fates = settle_fates(&mut batch, BusId::default());
        let (kept, _) = settle_batch(batch, &fates);
        kept.iter()
            .map(|queued| {
                let BusFrame::Command(ce) = &queued.frame else {
                    panic!("a command went in");
                };
                let BusCommandPayload::DaliSetTargetStateCommand(ts) = &ce.payload else {
                    panic!("a setpoint went in");
                };
                (ce.meta.correlation_id, ts.group_id, ts.setpoint.level, ts.setpoint.color.is_some())
            })
            .collect()
    }

    #[test]
    fn a_groups_level_outlives_a_later_colour_with_another_group_between_them() {
        let batch = vec![group_setpoint(FIRST, 1, 100), group_setpoint(SECOND, 2, 50), group_colour(RIDER, 1)];
        assert_eq!(
            left_of(batch),
            [(FIRST, 1, Some(100), false), (SECOND, 2, Some(50), false), (RIDER, 1, None, true)],
            "a lamp of group 1 alone would never have been told its level"
        );
    }

    #[test]
    fn a_groups_level_joins_a_later_colour_with_nothing_between_them() {
        let batch = vec![group_setpoint(FIRST, 1, 100), group_colour(SECOND, 1)];
        assert_eq!(left_of(batch), [(SECOND, 1, Some(100), true)]);
    }

    #[test]
    fn a_restated_setpoint_goes_whatever_lies_between() {
        let batch = vec![group_setpoint(FIRST, 1, 100), group_setpoint(SECOND, 2, 50), group_setpoint(RIDER, 1, 30)];
        assert_eq!(left_of(batch), [(SECOND, 2, Some(50), false), (RIDER, 1, Some(30), false)]);
    }

    const HANDS: u8 = 4;
    const PASSES: usize = 60;

    struct Waiting {
        batch: Vec<Queued>,
        next: u64,
    }

    impl Waiting {
        fn hear(&mut self, group: u8, level: u8) {
            self.batch.push(group_setpoint(self.next, group, level));
            self.next += 1;
        }

        fn take(&mut self) -> Option<(u8, u8)> {
            let fates = settle_fates(&mut self.batch, BusId::default());
            let (kept, _) = settle_batch(std::mem::take(&mut self.batch), &fates);
            self.batch = kept;
            if self.batch.is_empty() {
                return None;
            }
            let BusFrame::Command(ce) = self.batch.remove(0).frame else {
                panic!("a command went in");
            };
            let BusCommandPayload::DaliSetTargetStateCommand(ts) = &ce.payload else {
                panic!("a setpoint went in");
            };
            Some((ts.group_id, ts.setpoint.level.expect("a level went in")))
        }
    }

    const EVERY_ORDER: [fn(usize) -> Vec<u8>; 3] = [in_one_order, one_hand_twice, there_and_back];

    fn in_one_order(_pass: usize) -> Vec<u8> {
        (1..=HANDS).collect()
    }

    fn one_hand_twice(_pass: usize) -> Vec<u8> {
        vec![1, 2, 3, 1]
    }

    fn there_and_back(pass: usize) -> Vec<u8> {
        if pass % 2 == 0 { (1..=HANDS).collect() } else { (1..=HANDS).rev().collect() }
    }

    fn driven_by_hands(order: fn(usize) -> Vec<u8>) -> Vec<(u8, u8)> {
        let mut waiting = Waiting { batch: Vec::new(), next: 0 };
        let mut taken = Vec::new();
        for pass in 0..PASSES {
            order(pass).into_iter().for_each(|group| waiting.hear(group, 1 + pass as u8));
            taken.extend(waiting.take());
        }
        taken.extend(std::iter::from_fn(|| waiting.take()));
        taken
    }

    #[test]
    fn a_target_restated_before_every_turn_still_gets_its_turns() {
        for order in EVERY_ORDER {
            let taken = driven_by_hands(order);
            let turns = &taken[..PASSES];
            for group in order(0) {
                let longest = turns.split(|(driven, _)| *driven == group).map(<[_]>::len).max();
                assert!(longest <= Some(2 * usize::from(HANDS)), "group {group} waited {longest:?} turns: {turns:?}");
            }
        }
    }

    #[test]
    fn a_target_that_kept_its_turn_ends_at_the_last_level_it_was_given() {
        for order in EVERY_ORDER {
            let taken = driven_by_hands(order);
            for group in order(0) {
                let levels: Vec<u8> = taken.iter().filter(|(driven, _)| *driven == group).map(|(_, level)| *level).collect();
                assert!(levels.is_sorted(), "group {group} went back to an older level: {levels:?}");
                assert_eq!(levels.last(), Some(&(PASSES as u8)), "group {group}");
            }
        }
    }

    #[test]
    fn a_kept_turn_leaves_no_backlog_when_the_hands_stop() {
        for order in EVERY_ORDER {
            let taken = driven_by_hands(order);
            assert!(taken.len() <= PASSES + 2 * usize::from(HANDS), "{} commands after the hands stopped", taken.len() - PASSES);
        }
    }

    #[test]
    fn an_operator_waits_behind_no_place_the_background_kept() {
        const OPERATOR: u8 = 9;
        const PLAYED_BEFORE: u8 = 10;
        let mut waiting = Waiting { batch: Vec::new(), next: 0 };
        for pass in 0..PLAYED_BEFORE {
            (1..=2 * HANDS).for_each(|group| waiting.batch.push(from_the_schedule(group_setpoint(0, group, 1 + pass))));
            waiting.take();
        }
        waiting.hear(OPERATOR, 1);
        let mut turns = 0;
        while waiting.take().is_some_and(|(group, _)| group != OPERATOR) {
            turns += 1;
            (1..=2 * HANDS).for_each(|group| waiting.batch.push(from_the_schedule(group_setpoint(0, group, 100))));
        }
        assert!(turns <= 2, "a press waited {turns} turns behind the background");
    }

    fn given_by(origin: Origin, mut queued: Queued) -> Queued {
        let BusFrame::Command(ce) = &queued.frame else {
            panic!("a command");
        };
        let mut envelope = (**ce).clone();
        envelope.meta.origin = origin;
        queued.frame = BusFrame::command(envelope);
        queued
    }

    fn from_the_schedule(queued: Queued) -> Queued {
        given_by(Origin::Hcl, queued)
    }

    #[test]
    fn a_hand_in_home_assistant_keeps_its_place_before_one_on_the_screen() {
        const AT_HOME_ASSISTANT: u8 = 1;
        const ON_THE_SCREEN: u8 = 2;
        let mut waiting = Waiting { batch: Vec::new(), next: 0 };
        let mut taken = Vec::new();
        for pass in 0..PASSES {
            waiting.batch.push(given_by(Origin::Mqtt, group_setpoint(0, AT_HOME_ASSISTANT, 1 + pass as u8)));
            waiting.hear(ON_THE_SCREEN, 1 + pass as u8);
            taken.extend(waiting.take());
        }
        let longest = taken.split(|(group, _)| *group == AT_HOME_ASSISTANT).map(<[_]>::len).max();
        assert!(longest <= Some(2), "it waited {longest:?} turns: {taken:?}");
    }

    #[test]
    fn a_repeat_of_the_cluster_never_displaces_a_command_that_waits() {
        let given = |repeat| dali2rust_contracts::cluster_correlation(FIRST as u32, repeat);
        let recall = |id| group_frame(id, dali2rust_contracts::msg::DaliRecallSceneCommand::for_group(0, 3, 7));
        assert_eq!(displaced([group_setpoint(FIRST, 3, 100), group_setpoint(given(true), 3, 50)]), [false, false]);
        assert_eq!(displaced([group_setpoint(FIRST, 3, 100), group_setpoint(given(false), 3, 50)]), [true, false]);
        assert_eq!(displaced([group_setpoint(given(true), 3, 100), group_setpoint(given(true), 3, 50)]), [true, false]);
        assert_eq!(displaced([recall(FIRST), recall(given(true))]), [false, false]);
        assert_eq!(displaced([recall(FIRST), recall(given(false))]), [true, false]);
    }

    const ROUNDS: u64 = 50;

    #[test]
    fn levels_and_colours_of_two_groups_by_turns_leave_the_last_of_each() {
        let rounds = (0..ROUNDS).flat_map(|round| {
            let (first, level) = (round * 4, 1 + round as u8);
            [group_setpoint(first, 1, level), group_setpoint(first + 1, 2, level), group_colour(first + 2, 1), group_colour(first + 3, 2)]
        });
        let last = (ROUNDS - 1) * 4;
        let level = Some(ROUNDS as u8);
        assert_eq!(
            left_of(rounds.collect()),
            [(last, 1, level, false), (last + 1, 2, level, false), (last + 2, 1, None, true), (last + 3, 2, None, true)],
            "the lamps would replay a backlog after the hand has stopped"
        );
    }

    #[test]
    fn two_origins_by_turns_on_one_group_leave_the_last_of_each() {
        let rounds = (0..ROUNDS).flat_map(|round| {
            [group_setpoint(round * 2, 1, 1 + round as u8), from_the_schedule(group_colour(round * 2 + 1, 1))]
        });
        let last = (ROUNDS - 1) * 2;
        assert_eq!(left_of(rounds.collect()), [(last, 1, Some(ROUNDS as u8), false), (last + 1, 1, None, true)]);
    }

    #[test]
    fn every_command_of_a_backlog_is_either_kept_carried_or_answered() {
        let mut batch: Vec<Queued> = (0..ROUNDS)
            .flat_map(|round| {
                let first = round * 5;
                let another = group_setpoint(first + 1, 2, 7);
                [group_setpoint(first, 1, 9), another, group_colour(first + 2, 1), group_colour(first + 3, 1), group_setpoint(first + 4, 1, 5)]
            })
            .collect();
        let fates = settle_fates(&mut batch, BusId::default());
        let (kept, superseded) = settle_batch(batch, &fates);
        let waiting = kept.iter().flat_map(|queued| command_correlation(&queued.frame).into_iter().chain(queued.riders.iter().copied()));
        let mut heard: Vec<u64> = waiting.chain(superseded).collect();
        heard.sort_unstable();
        assert_eq!(heard, (0..ROUNDS * 5).collect::<Vec<_>>());
    }

    #[test]
    fn a_setpoint_of_another_origin_is_kept_until_it_is_restated() {
        let foreign_colour = from_the_schedule(group_colour(SECOND, 1));
        let batch = vec![group_setpoint(FIRST, 1, 100), foreign_colour];
        assert_eq!(left_of(batch), [(FIRST, 1, Some(100), false), (SECOND, 1, None, true)]);
    }
}
