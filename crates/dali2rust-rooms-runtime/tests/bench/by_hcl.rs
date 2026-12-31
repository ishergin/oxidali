use dali2rust_bus::BusFrame;
use dali2rust_contracts::msg::{
    BusCommandPayload, DaliSetTargetStateCommand, IdSet, LightSetpoint, Origin, PowerState, RuntimeObservation, RuntimeSource,
    RuntimeStateChangedEvent, SetpointDimensions,
};
use dali2rust_domain::rooms::{Room, RoomRow, RoomTarget, ScheduleSays};

use super::{lamps, room_of, row, told, Bench, DEADLINE};

pub const MINUTE: u64 = 60_000;
pub const EVENING: &str = "evening";
const MIDDAY: u32 = 12 * 60;

pub fn by_hcl(target: RoomTarget) -> RoomRow {
    RoomRow { is_by_hcl: true, night: Some(3), ..row(target) }
}

pub fn led_by_hcl(name: &str, targets: &[RoomTarget]) -> Room {
    Room { rows: targets.iter().copied().map(by_hcl).collect(), ..room_of(name, 0, &[]) }
}

pub fn says(schedule_id: &str, of: &[u8], level: Option<u8>) -> ScheduleSays {
    ScheduleSays { schedule_id: schedule_id.to_owned(), is_enabled: true, lamps: lamps(of), held: lamps(&[]), level }
}

impl Bench {
    pub fn at_midday(self) -> Self {
        self.wall.set_manual_ms(u64::from(MIDDAY) * MINUTE).expect("the clock is set");
        self
    }

    pub fn schedules_said(&self, by_minute: &[&[ScheduleSays]]) {
        *self.said.0.lock().expect("said lock") = by_minute.iter().map(|minute| minute.to_vec()).collect();
    }

    pub fn in_a_minute(&self, minute: u64, now: &[ScheduleSays]) {
        self.has_heard_everything();
        self.said.0.lock().expect("said lock").insert(0, now.to_vec());
        self.at(minute * MINUTE);
        self.has_heard_everything();
    }

    pub fn commits(&self, of: &[u8], level: u8, commit_source: RuntimeSource) {
        let power = if level == 0 { PowerState::Off } else { PowerState::On };
        self.event(RuntimeStateChangedEvent {
            adapter_id: 0,
            virtual_lamps: of.iter().copied().collect::<IdSet>(),
            short_addresses: IdSet::default(),
            state_setpoint: LightSetpoint { power, level: Some(level), ..LightSetpoint::default() },
            state_observation: RuntimeObservation::default(),
            commit_source,
            commit_dimensions: SetpointDimensions { level: true, color: false },
            commit_holds_hcl: !commit_source.is_hcl(),
        });
    }

    pub fn burns(&self, of: &[u8], level: u8, by: RuntimeSource) {
        self.sees(of, &[]);
        self.burn_at(&of.iter().map(|id| (*id, level)).collect::<Vec<_>>());
        self.commits(of, level, by);
    }

    pub fn moved_by_hcl(&self) -> String {
        self.moved_by_hcl_over().0
    }

    pub fn moved_by_hcl_over(&self) -> (String, Option<u8>) {
        let Ok(BusFrame::Command(command)) = self.commands.recv_timeout(DEADLINE) else { return ("nothing".to_owned(), None) };
        assert_eq!(command.meta.origin, Origin::Hcl);
        let BusCommandPayload::DaliSetTargetStateCommand(set) = &command.payload else { panic!("{command:?}") };
        assert!(!set.hold_hcl, "a schedule does not hold itself");
        assert!(set.over_level.is_some(), "only a lamp left where it stood moves");
        (told(&DaliSetTargetStateCommand { hold_hcl: true, over_level: None, ..set.clone() }.into()), set.over_level)
    }
}
