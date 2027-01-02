use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusFrame, PublishResult};
use dali2rust_contracts::msg::{
    fixed_text_32, BusCommandPayload, HclOverrideClearCommand, HclOverrideHoldCommand, HclOverrideTarget, Origin,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::registry::{HclHoldsPort, HclHoldsRow, HclScheduleReadPort};
use dali2rust_domain::rooms::night::NightReadPort;
use dali2rust_platform::http_fetch::{FetchBounds, FetchError, FetchRequest, PULL_BOUNDS};
use dali2rust_platform::wall_clock::WallClock;
use dali2rust_views::http::hcl_state::parse_hcl_holds;

use super::before_leading::{BeforeLeading, LeftByThePeer, Next, NEXT_COMMANDS};
use super::replication::{stance, PassOutcome, ReplicationDeps, Stance};

pub const HCL_HOLDS_PATH: &str = "/api/v1/redundancy/hcl-holds";
pub const COMMANDS_PER_TURN: usize = 8;

pub struct HandSetPorts {
    pub clock: Arc<dyn WallClock>,
    pub schedules: Arc<dyn HclScheduleReadPort>,
    pub holds: Arc<dyn HclHoldsPort>,
    pub night: Arc<dyn NightReadPort>,
}

type Rows = Vec<HclHoldsRow>;

#[derive(Default)]
pub struct HandSetLevels {
    queue: VecDeque<BusCommandPayload>,
    planned: Option<(Stance, Rows, Rows)>,
    pub(super) before_leading: BeforeLeading<HeldByHand>,
}

pub(super) struct HeldByHand;

impl HandSetLevels {
    pub fn follow(&mut self, deps: &ReplicationDeps, outcome: &PassOutcome) {
        let reached = outcome.has_reached_the_peer();
        let taken_in = stance(deps);
        let (Stance::Following(peer_url) | Stance::Returning(peer_url)) = &taken_in else {
            return;
        };
        let Some(theirs) = reached.then(|| of_today(deps, peer_url, PULL_BOUNDS)).and_then(Result::ok).flatten() else {
            return;
        };
        let ours = held_here(deps);
        let (is_there, plan) = (covers(&ours, &theirs), Some((taken_in, theirs, ours)));
        if self.planned != plan || !is_there {
            self.planned = plan;
            self.queue = self.planned.iter().flat_map(|(_, theirs, ours)| mirrored(deps, theirs, ours)).collect();
        }
    }

    pub fn step(&mut self, deps: &ReplicationDeps, now_ms: u32) -> Option<Duration> {
        if self.planned.as_ref().is_some_and(|(taken_in, ..)| *taken_in != stance(deps)) {
            *self = Self::default();
        }
        for command in self.queue.drain(..COMMANDS_PER_TURN.min(self.queue.len())) {
            publish(deps, command);
        }
        if !self.queue.is_empty() {
            return Some(NEXT_COMMANDS);
        }
        HeldByHand::waits(deps).then(|| self.ask_before_leading(deps, now_ms)).flatten()
    }

    pub(super) fn is_over(&self, deps: &ReplicationDeps, now_ms: u32) -> bool {
        self.queue.is_empty() && self.before_leading.is_over(deps, now_ms)
    }

    fn ask_before_leading(&mut self, deps: &ReplicationDeps, now_ms: u32) -> Option<Duration> {
        match self.before_leading.step(deps, now_ms) {
            Next::Lead => self.leave_off(deps),
            Next::Wait(time) => Some(time),
            Next::Take(theirs) => Some(self.adopt(deps, now_ms, theirs)),
        }
    }

    fn adopt(&mut self, deps: &ReplicationDeps, now_ms: u32, theirs: Rows) -> Duration {
        self.queue = added(deps, &theirs, &held_here(deps)).into();
        self.planned = Some((stance(deps), theirs.clone(), Vec::new()));
        self.before_leading.lands(now_ms, theirs);
        Duration::ZERO
    }

    fn leave_off(&mut self, deps: &ReplicationDeps) -> Option<Duration> {
        *self = Self::default();
        deps.hand_set.holds.peer_was_asked();
        None
    }
}

impl LeftByThePeer for HeldByHand {
    type Told = Rows;

    fn waits(deps: &ReplicationDeps) -> bool {
        deps.hand_set.holds.waits_for_the_peer()
    }

    fn may_ask(deps: &ReplicationDeps) -> bool {
        deps.hand_set.clock.local().is_some()
    }

    fn ask(deps: &ReplicationDeps, peer_url: &str, bounds: FetchBounds) -> Result<Option<Self::Told>, FetchError> {
        of_today(deps, peer_url, bounds)
    }

    fn is_nothing(_deps: &ReplicationDeps, told: &Self::Told) -> bool {
        told.is_empty()
    }

    fn has_landed(deps: &ReplicationDeps, told: &Self::Told) -> bool {
        covers(&held_here(deps), told)
    }
}

fn covers(ours: &[HclHoldsRow], theirs: &[HclHoldsRow]) -> bool {
    let within = |theirs: &[u8], ours: &[u8]| theirs.iter().all(|id| ours.contains(id));
    let holds = |ours: &HclHoldsRow, theirs: &HclHoldsRow| {
        (&ours.schedule_id, ours.adapter_id) == (&theirs.schedule_id, theirs.adapter_id)
            && (ours.broadcast || !theirs.broadcast)
            && within(&theirs.group_ids, &ours.group_ids)
            && within(&theirs.virtual_lamp_ids, &ours.virtual_lamp_ids)
    };
    theirs.iter().all(|row| ours.iter().any(|held| holds(held, row)))
}

pub(super) fn told_by(deps: &ReplicationDeps, peer_url: &str, path: &str, bounds: FetchBounds) -> Result<Vec<u8>, FetchError> {
    let told = deps.fetch.exchange(peer_url, &FetchRequest::empty("GET", path, bounds))?;
    if told.status == 200 { Ok(told.body) } else { Err(FetchError::Status(told.status)) }
}

fn of_today(deps: &ReplicationDeps, peer_url: &str, bounds: FetchBounds) -> Result<Option<Rows>, FetchError> {
    let theirs = parse_hcl_holds(&told_by(deps, peer_url, HCL_HOLDS_PATH, bounds)?).ok_or(FetchError::Malformed)?;
    let today = deps.hand_set.clock.local().map(|local| local.year_day);
    Ok(theirs.year_day.filter(|day| Some(*day) == today).map(|_| theirs.rows))
}

fn held_here(deps: &ReplicationDeps) -> Rows {
    let ours = deps.hand_set.holds.hcl_holds();
    let today = deps.hand_set.clock.local().map(|local| local.year_day);
    ours.year_day.filter(|day| Some(*day) == today).map(|_| ours.rows).unwrap_or_default()
}

fn mirrored(deps: &ReplicationDeps, theirs: &[HclHoldsRow], ours: &[HclHoldsRow]) -> Vec<BusCommandPayload> {
    if theirs == ours {
        return Vec::new();
    }
    let mut commands: Vec<BusCommandPayload> = schedules_of(ours).into_iter().map(clear).collect();
    commands.extend(added(deps, theirs, &[]));
    commands
}

fn added(deps: &ReplicationDeps, theirs: &[HclHoldsRow], ours: &[HclHoldsRow]) -> Vec<BusCommandPayload> {
    let mut commands: Vec<BusCommandPayload> = Vec::new();
    for hold in theirs.iter().flat_map(holds_of) {
        let hold = BusCommandPayload::from(hold);
        if !commands.contains(&hold) {
            commands.push(hold);
        }
    }
    if !commands.is_empty() {
        let kept = [schedules_of(theirs), schedules_of(ours)].concat();
        let running = deps.hand_set.schedules.list_hcl_schedule_views();
        let not_held = running.iter().map(|view| view.schedule_id.as_str()).filter(|id| !kept.contains(id));
        commands.extend(not_held.map(clear));
    }
    commands
}

fn schedules_of(rows: &[HclHoldsRow]) -> Vec<&str> {
    let mut ids: Vec<&str> = rows.iter().map(|row| row.schedule_id.as_str()).collect();
    ids.dedup();
    ids
}

fn clear(schedule_id: &str) -> BusCommandPayload {
    HclOverrideClearCommand { schedule_id: fixed_text_32(schedule_id) }.into()
}

fn holds_of(row: &HclHoldsRow) -> impl Iterator<Item = HclOverrideHoldCommand> + '_ {
    let broadcast = row.broadcast.then_some(HclOverrideTarget::Broadcast);
    let groups = row.group_ids.iter().map(|id| HclOverrideTarget::Group { group_id: *id });
    let lamps = row.virtual_lamp_ids.iter().map(|id| HclOverrideTarget::VirtualLamp { virtual_lamp_id: *id });
    let targets = broadcast.into_iter().chain(groups).chain(lamps);
    targets.map(|target| HclOverrideHoldCommand { registry_adapter_id: row.adapter_id, target })
}

pub(super) fn publish(deps: &ReplicationDeps, payload: BusCommandPayload) -> bool {
    let command = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        CORRELATION_NONE,
        deps.bus_id.0,
        Some(Origin::Poller),
        payload,
    );
    let is_queued = deps.publisher.try_publish(BusChannel::Commands, BusFrame::command(command)) == PublishResult::Queued;
    if !is_queued {
        log::warn!("replication: what the peer holds by hand was not handed over");
    }
    is_queued
}
