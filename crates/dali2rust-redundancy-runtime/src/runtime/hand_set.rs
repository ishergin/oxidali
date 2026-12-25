use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_bus::{BusChannel, BusFrame, PublishResult};
use dali2rust_contracts::msg::{
    fixed_text_32, BusCommandPayload, HclOverrideClearCommand, HclOverrideHoldCommand, HclOverrideTarget, Origin,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::registry::{HclHoldsPort, HclHoldsRow, HclScheduleReadPort};
use dali2rust_platform::http_fetch::{FetchBounds, FetchError, FetchRequest, PULL_BOUNDS};
use dali2rust_platform::wall_clock::WallClock;
use dali2rust_views::http::hcl_state::parse_hcl_holds;

use super::replication::{stance, PassOutcome, ReplicationDeps, Stance};

pub const HCL_HOLDS_PATH: &str = "/api/v1/redundancy/hcl-holds";
pub const ASK_AGAIN: Duration = Duration::from_secs(1);
pub const PEER_WITHIN_MS: u32 = 10_000;
pub const LAND_WITHIN_MS: u32 = 1_000;
pub const COMMANDS_PER_TURN: usize = 8;
const NEXT_COMMANDS: Duration = Duration::from_millis(50);

pub struct HandSetPorts {
    pub clock: Arc<dyn WallClock>,
    pub schedules: Arc<dyn HclScheduleReadPort>,
    pub holds: Arc<dyn HclHoldsPort>,
}

type Rows = Vec<HclHoldsRow>;

#[derive(Default)]
pub struct HandSetLevels {
    queue: VecDeque<BusCommandPayload>,
    planned: Option<(Stance, Rows, Rows)>,
    asked_since: Option<u32>,
    landing: Option<(u32, Rows)>,
}

impl HandSetLevels {
    pub fn follow(&mut self, deps: &ReplicationDeps, outcome: &PassOutcome) {
        let reached = matches!(outcome, PassOutcome::UpToDate | PassOutcome::Pulled(_) | PassOutcome::NotLanded | PassOutcome::Idle);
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
        self.queue.drain(..COMMANDS_PER_TURN.min(self.queue.len())).for_each(|command| publish(deps, command));
        if !self.queue.is_empty() {
            return Some(NEXT_COMMANDS);
        }
        deps.hand_set.holds.waits_for_the_peer().then(|| self.ask_before_leading(deps, now_ms)).flatten()
    }

    fn ask_before_leading(&mut self, deps: &ReplicationDeps, now_ms: u32) -> Option<Duration> {
        let taken_in = stance(deps);
        let Stance::Leading(peer_url) = &taken_in else {
            return self.leave_off(deps);
        };
        if let Some((until_ms, theirs)) = &self.landing {
            let is_late = now_ms.wrapping_sub(*until_ms) as i32 >= 0;
            return if is_late || covers(&held_here(deps), theirs) { self.leave_off(deps) } else { Some(NEXT_COMMANDS) };
        }
        if deps.hand_set.clock.local().is_none() {
            return Some(ASK_AGAIN);
        }
        let asked_for_ms = now_ms.wrapping_sub(*self.asked_since.get_or_insert(now_ms));
        if asked_for_ms >= PEER_WITHIN_MS {
            return self.leave_off(deps);
        }
        let left = Duration::from_millis(u64::from(PEER_WITHIN_MS - asked_for_ms));
        let asked_at = Instant::now();
        match of_today(deps, peer_url, bounds_within(left)) {
            Ok(Some(theirs)) if !theirs.is_empty() => Some(self.adopt(deps, now_ms, taken_in, theirs)),
            told if may_tell_yet(&told) => Some(ASK_AGAIN.min(left.saturating_sub(asked_at.elapsed()))),
            _ => self.leave_off(deps),
        }
    }

    fn adopt(&mut self, deps: &ReplicationDeps, now_ms: u32, taken_in: Stance, theirs: Rows) -> Duration {
        self.queue = added(deps, &theirs, &held_here(deps)).into();
        self.planned = Some((taken_in, theirs.clone(), Vec::new()));
        self.landing = Some((now_ms.wrapping_add(LAND_WITHIN_MS), theirs));
        Duration::ZERO
    }

    fn leave_off(&mut self, deps: &ReplicationDeps) -> Option<Duration> {
        *self = Self::default();
        deps.hand_set.holds.peer_was_asked();
        None
    }
}

fn may_tell_yet(told: &Result<Option<Rows>, FetchError>) -> bool {
    match told {
        Ok(rows) => rows.is_none(),
        Err(error) => matches!(error, FetchError::Connect(_) | FetchError::NoSocket | FetchError::Transport(_) | FetchError::Deadline),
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

fn bounds_within(left: Duration) -> FetchBounds {
    FetchBounds { connect: PULL_BOUNDS.connect.min(left), deadline: PULL_BOUNDS.deadline.min(left) }
}

fn of_today(deps: &ReplicationDeps, peer_url: &str, bounds: FetchBounds) -> Result<Option<Rows>, FetchError> {
    let told = deps.fetch.exchange(peer_url, &FetchRequest::empty("GET", HCL_HOLDS_PATH, bounds))?;
    if told.status != 200 {
        return Err(FetchError::Status(told.status));
    }
    let theirs = parse_hcl_holds(&told.body).ok_or(FetchError::Malformed)?;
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

fn publish(deps: &ReplicationDeps, payload: BusCommandPayload) {
    let command = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        CORRELATION_NONE,
        deps.bus_id.0,
        Some(Origin::Poller),
        payload,
    );
    if deps.publisher.try_publish(BusChannel::Commands, BusFrame::command(command)) != PublishResult::Queued {
        log::warn!("replication: a level set by hand was not handed to the scheduler");
    }
}
