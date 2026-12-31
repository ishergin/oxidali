use dali2rust_contracts::msg::{
    DaliInputEventObservedEvent, IdSet, InputEventKind, LightSetpoint, PowerState, RuntimeObservation, RuntimeSource,
    RuntimeStateChangedEvent, SetpointDimensions,
};
use dali2rust_domain::dali::dev103::{instance_type, OccupancyEvent};
use dali2rust_domain::rooms::presence::Attendance;
use dali2rust_domain::rooms::sensors::{BySensor, DaliSensor, NightBySensor, RoomSensor, UsualBySensor};
use dali2rust_domain::rooms::Room;
use dali2rust_test_support::try_wait_until;

use super::{lamp, room_of, Bench, DEADLINE, HALL, IDLE_LAMP, PAUSE};

pub const HALL_SENSOR: u8 = 6;
pub const BATH_SENSOR: u8 = 7;
pub const SECOND: u64 = 1_000;
pub const MINUTE: u64 = 60 * SECOND;
pub const HOLD_S: u16 = 600;
pub const EMPTY_FOR: u64 = 10 * MINUTE;
pub const DARK: &[u8] = &[];
pub const DOES: BySensor =
    BySensor { usual: UsualBySensor::Always, night: NightBySensor::Always, usual_hold_s: HOLD_S, night_hold_s: 120, half_light_s: 0 };

pub fn sensor(short_address: u8) -> RoomSensor {
    RoomSensor::Dali(DaliSensor { adapter_id: 0, short_address, instance: 0 })
}

pub fn sensed(name: &str, lamps: &[u8], sensors: &[u8]) -> Room {
    let targets: Vec<_> = lamps.iter().map(|id| lamp(*id)).collect();
    room_of(name, PAUSE, &targets).sensed_by(sensors.iter().map(|short| sensor(*short)).collect(), Some(DOES))
}

pub fn hall() -> Bench {
    Bench::with(&[(HALL, sensed("Hall", &[1, 2], &[HALL_SENSOR]))])
}

pub fn tells(bench: &Bench, short_address: u8, (occupied, still): (bool, bool)) {
    let info = OccupancyEvent { movement: false, occupied, still, movement_based: true }.to_info();
    bench.event(DaliInputEventObservedEvent {
        registry_adapter_id: 0,
        scheme: 1,
        short_address: Some(short_address),
        device_group: None,
        instance_group: None,
        instance_number: Some(0),
        instance_type: Some(instance_type::OCCUPANCY),
        event_info: info,
        typed: InputEventKind::Occupancy,
        typed_value: info,
        observed_at_ms: 0,
        observed_at_mono_ms: 0,
        heard_passive: false,
    });
}

pub fn told_last(bench: &Bench, room: u8, expected: Attendance) {
    let is_told = || bench.store.told_last(room).iter().any(|told| told.attendance == expected);
    assert!(try_wait_until(is_told, DEADLINE), "{:?}", bench.store.told_last(room));
}

pub fn sees(bench: &Bench, room: u8, short_address: u8, is_somebody: bool) {
    tells(bench, short_address, (is_somebody, false));
    told_last(bench, room, if is_somebody { Attendance::Somebody } else { Attendance::Nobody });
}

pub fn later(bench: &Bench, after_ms: u64) {
    bench.has_heard_everything();
    bench.at(after_ms);
}

pub fn moves(bench: &Bench, lamp: u8, power: PowerState, commit_source: RuntimeSource) {
    bench.event(RuntimeStateChangedEvent {
        adapter_id: 0,
        virtual_lamps: IdSet::one(lamp),
        short_addresses: IdSet::one(lamp),
        state_setpoint: LightSetpoint { power, ..LightSetpoint::default() },
        state_observation: RuntimeObservation::default(),
        commit_source,
        commit_dimensions: SetpointDimensions { level: true, color: false },
        commit_holds_hcl: false,
    });
}

pub fn shows(bench: &Bench, (lit, unknown): (&[u8], &[u8]), after_ms: u64) {
    bench.has_heard_everything();
    bench.sees(lit, unknown);
    moves(bench, IDLE_LAMP, PowerState::Unknown, RuntimeSource::Poller);
    bench.looks_at(after_ms);
}

pub fn lit_by_the_sensor() -> Bench {
    let bench = hall();
    sees(&bench, HALL, HALL_SENSOR, true);
    bench.sent(&["1 on 200", "2 on 200"]);
    shows(&bench, (&[1, 2], DARK), SECOND);
    bench
}

pub fn lit_and_left(after_ms: u64) -> Bench {
    let bench = lit_by_the_sensor();
    later(&bench, after_ms);
    sees(&bench, HALL, HALL_SENSOR, false);
    bench
}
