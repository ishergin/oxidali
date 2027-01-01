use dali2rust_contracts::msg::{KeyRoom, RoomVerb};

use super::masters::{Master, MasterOff, MasterOn, MasterRow, MasterTarget};
use super::together::ComesOnWith;
use super::{OffOrder, Room, RoomRow, RoomTarget, Rooms, WHOLE_HOUSE};
use crate::key_actions::{MAX_LEVEL, KeyAction, KeyCommands, KeyEffect, KeyStep, KeyTarget, KeyVerb, MAX_KEY_STEPS, MAX_KEY_TARGETS};

const TAKES: usize = if MAX_KEY_STEPS < MAX_KEY_TARGETS { MAX_KEY_STEPS } else { MAX_KEY_TARGETS };
const SHORTEST_WAIT_MS: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoOrdinaryAction {
    NoSuchRoom,
    NothingToDo,
}

impl Rooms {
    pub fn ordinary_action(&self, led: &KeyRoom) -> Result<KeyAction, NoOrdinaryAction> {
        if led.room_id == WHOLE_HOUSE {
            return Ok(if led.verb == RoomVerb::GoodNight { everything_goes_out() } else { does_nothing() });
        }
        if let Some(master) = self.master(led.room_id) {
            let mut action = self.as_a_room(master, led.verb).ordinary_action(led.verb).unwrap_or_else(does_nothing);
            leave_their_level_to(&self.lights_of_their_own_level(master), &mut action);
            return Ok(action);
        }
        let room = self.room(led.room_id).ok_or(NoOrdinaryAction::NoSuchRoom)?;
        room.ordinary_action(led.verb).ok_or(NoOrdinaryAction::NothingToDo)
    }

    fn as_a_room(&self, master: &Master, verb: RoomVerb) -> Room {
        let rows = master.rows.iter().filter(|row| takes_part(row, verb));
        let every: Vec<RoomRow> = rows.flat_map(|row| self.rows_of_a_place(row, Some(verb))).collect();
        let mut rows: Vec<RoomRow> = first_a_key_takes(&every).into_iter().cloned().collect();
        rows.reverse();
        Room { rows, off_order: OffOrder::Reversed, ..Room::named(&master.name) }
    }

    fn rows_of_a_place(&self, row: &MasterRow, of_a_whole: Option<RoomVerb>) -> Vec<RoomRow> {
        let is_lit = row.on != MasterOn::LeaveAlone;
        let mut rows = match row.target {
            MasterTarget::Room(id) => self.room(id).map(rows_of_a_room).unwrap_or_default(),
            MasterTarget::Light(target) => vec![self.row_of_a_light(target, row.on)],
            MasterTarget::Master(id) => {
                let part = of_a_whole.zip(self.master(id));
                let its = |verb, part: &Master| -> Vec<RoomRow> {
                    part.rows.iter().filter(|row| takes_part(row, verb)).flat_map(|row| self.rows_of_a_place(row, None)).collect()
                };
                part.map(|(verb, part)| its(verb, part)).unwrap_or_default()
            }
        };
        rows.iter_mut().filter(|_| !is_lit).for_each(|row| row.usual = None);
        rows
    }

    fn row_of_a_light(&self, target: RoomTarget, on: MasterOn) -> RoomRow {
        let usual = if let MasterOn::AtLevel(level) = on { Some(level) } else { self.row_of(target).map_or(Some(MAX_LEVEL), |(_, row)| row.usual) };
        RoomRow { target, usual, night: None, pause_ms: None, is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() }
    }

    fn lights_of_their_own_level(&self, master: &Master) -> Vec<KeyTarget> {
        let of_the_parts = master.rows.iter().filter_map(|row| self.master(part_of(row)?)).flat_map(|part| &part.rows);
        let own = |row: &MasterRow| match (row.target, row.on) {
            (_, MasterOn::AtLevel(_)) | (MasterTarget::Room(_) | MasterTarget::Master(_), _) => None,
            (MasterTarget::Light(target), _) => self.row_of(target).is_none().then(|| target.into()),
        };
        master.rows.iter().chain(of_the_parts).filter_map(own).collect()
    }

    #[must_use]
    pub fn renewed_action(&self, led: &KeyRoom) -> Option<KeyAction> {
        match self.ordinary_action(led) {
            Ok(action) => Some(action),
            Err(NoOrdinaryAction::NothingToDo) => Some(does_nothing()),
            Err(NoOrdinaryAction::NoSuchRoom) => None,
        }
    }
}

fn leave_their_level_to(lights: &[KeyTarget], action: &mut KeyAction) {
    let KeyEffect::Commands(KeyCommands { lit, dark, .. }) = &mut action.effect else { return };
    for step in lit.iter_mut().chain(dark) {
        if let KeyStep::Light { target, verb: verb @ KeyVerb::Level(_) } = step {
            *verb = if lights.contains(target) { KeyVerb::LastActive } else { *verb };
        }
    }
}

fn first_a_key_takes(rows: &[RoomRow]) -> Vec<&RoomRow> {
    let its_own: Vec<&RoomRow> = rows.iter().filter(|row| row.with.own).collect();
    let takes_all = its_own.len() <= TAKES || its_own.iter().all(|row| row.usual.is_none());
    its_own.into_iter().filter(|row| takes_all || row.usual.is_some()).take(TAKES).collect()
}

const fn part_of(row: &MasterRow) -> Option<u8> {
    if let MasterTarget::Master(id) = row.target { Some(id) } else { None }
}

fn takes_part(row: &MasterRow, verb: RoomVerb) -> bool {
    verb == RoomVerb::On || row.off != MasterOff::LeaveAlone
}

fn rows_of_a_room(room: &Room) -> Vec<RoomRow> {
    let mut rows: Vec<RoomRow> = room.rows.iter().filter(|row| !row.is_nightlight).cloned().collect();
    if room.off_order == OffOrder::Reversed {
        rows.reverse();
    }
    rows
}

impl Room {
    #[must_use]
    pub fn ordinary_action(&self, verb: RoomVerb) -> Option<KeyAction> {
        match verb {
            RoomVerb::GoodMorning => Some(does_nothing()),
            RoomVerb::GoodNight if self.rows.is_empty() => None,
            RoomVerb::GoodNight => self.that_goes_dark_for_the_night().ordinary_light(RoomVerb::Off).or_else(|| Some(does_nothing())),
            light => self.ordinary_light(light),
        }
    }

    fn that_goes_dark_for_the_night(&self) -> Self {
        let its_own = |row: &RoomRow| RoomRow { with: ComesOnWith::default(), ..row.clone() };
        let rows = self.rows.iter().filter(|row| !row.is_nightlight).map(its_own).collect();
        Self { rows, ..self.clone() }
    }

    fn ordinary_light(&self, verb: RoomVerb) -> Option<KeyAction> {
        let rows = first_a_key_takes(&self.rows);
        let lights: Vec<KeyStep> = rows.iter().filter_map(|row| Some(step(row, KeyVerb::Level(row.usual?)))).collect();
        let first = rows.iter().find(|row| row.usual.is_some()).map(|row| KeyTarget::from(row.target));
        let mut goes_out: Vec<KeyStep> = rows.iter().map(|row| step(row, KeyVerb::Off)).collect();
        if self.off_order == OffOrder::Reversed {
            goes_out.reverse();
        }
        match verb {
            RoomVerb::GoodNight | RoomVerb::GoodMorning => None,
            RoomVerb::Off => (!goes_out.is_empty()).then(|| commands(None, goes_out, Vec::new())),
            RoomVerb::DimAlternate => (!rows.is_empty()).then(|| dims(&rows)),
            RoomVerb::DimDown => (!rows.is_empty()).then(|| while_held(None, every(&rows, KeyVerb::Down), Vec::new())),
            RoomVerb::DimUp => (!rows.is_empty()).then(|| dims_up(&rows)),
            RoomVerb::On | RoomVerb::UsualOn => first.map(|_| commands(None, lights, Vec::new())),
            RoomVerb::Toggle => first.map(|first| commands(Some(first), goes_out, lights)),
        }
    }
}

fn step(row: &RoomRow, verb: KeyVerb) -> KeyStep {
    KeyStep::Light { target: row.target.into(), verb }
}

const fn commands(depends_on: Option<KeyTarget>, lit: Vec<KeyStep>, dark: Vec<KeyStep>) -> KeyAction {
    KeyAction { targets: Vec::new(), effect: KeyEffect::Commands(KeyCommands { depends_on, lit, dark, repeats: false }) }
}

const fn everything_goes_out() -> KeyAction {
    KeyAction { targets: Vec::new(), effect: KeyEffect::AllOff }
}

#[must_use]
pub fn does_nothing() -> KeyAction {
    commands(None, vec![KeyStep::Wait(SHORTEST_WAIT_MS)], Vec::new())
}

fn every(rows: &[&RoomRow], verb: KeyVerb) -> Vec<KeyStep> {
    rows.iter().map(|row| step(row, verb)).collect()
}

const fn while_held(depends_on: Option<KeyTarget>, lit: Vec<KeyStep>, dark: Vec<KeyStep>) -> KeyAction {
    KeyAction { targets: Vec::new(), effect: KeyEffect::Commands(KeyCommands { depends_on, lit, dark, repeats: true }) }
}

fn dims_up(rows: &[&RoomRow]) -> KeyAction {
    let lights: Vec<&RoomRow> = rows.iter().copied().filter(|row| row.usual.is_some()).collect();
    let asked = lights.first().map(|row| row.target.into());
    while_held(asked, every(rows, KeyVerb::Up), every(&lights, KeyVerb::OnAndStepUp))
}

fn dims(rows: &[&RoomRow]) -> KeyAction {
    KeyAction { targets: rows.iter().map(|row| row.target.into()).collect(), effect: KeyEffect::Dim }
}

#[cfg(test)]
mod tests {
    use crate::rooms::together::ComesOnWith;
    use super::*;
    use crate::dali::dev103::ButtonEvent;
    use crate::key_actions::standin::standin_of;
    use crate::rooms::masters::FIRST_MASTER_ID;
    use crate::rooms::{AdapterLamps, RoomLamps, RoomTarget};

    const VERBS: [RoomVerb; 7] = [
        RoomVerb::Toggle, RoomVerb::On, RoomVerb::Off, RoomVerb::UsualOn, RoomVerb::DimAlternate, RoomVerb::DimUp, RoomVerb::DimDown,
    ];

    fn room(rows: &[(u8, Option<u8>)]) -> Room {
        let row = |(id, usual): &(u8, Option<u8>)| RoomRow {
            target: RoomTarget::Lamp { adapter_id: 0, id: *id },
            usual: *usual,
            night: None,
            pause_ms: None,
            is_nightlight: false,
            is_by_hcl: false,
            with: ComesOnWith::default(),
        };
        Room { rows: rows.iter().map(row).collect(), ..Room::named("Hall") }
    }

    const fn lamp(id: u8) -> KeyTarget {
        KeyTarget::Lamp { adapter_id: 0, id }
    }

    const fn told(id: u8, verb: KeyVerb) -> KeyStep {
        KeyStep::Light { target: lamp(id), verb }
    }

    #[test]
    fn a_toggle_lights_the_usual_column_and_puts_every_row_out() {
        let hall = room(&[(1, None), (2, Some(200)), (3, Some(40))]);
        let lights = vec![told(2, KeyVerb::Level(200)), told(3, KeyVerb::Level(40))];
        let goes_out = vec![told(3, KeyVerb::Off), told(2, KeyVerb::Off), told(1, KeyVerb::Off)];
        assert_eq!(hall.ordinary_action(RoomVerb::Toggle), Some(commands(Some(lamp(2)), goes_out.clone(), lights.clone())));
        assert_eq!(hall.ordinary_action(RoomVerb::On), Some(commands(None, lights, Vec::new())));
        assert_eq!(hall.ordinary_action(RoomVerb::UsualOn), hall.ordinary_action(RoomVerb::On));
        assert_eq!(hall.ordinary_action(RoomVerb::Off), Some(commands(None, goes_out.clone(), Vec::new())));
        let same = Room { off_order: OffOrder::Same, ..hall };
        assert_eq!(same.ordinary_action(RoomVerb::Off), Some(commands(None, goes_out.into_iter().rev().collect(), Vec::new())));
    }

    #[test]
    fn a_hold_of_one_way_asks_the_first_light_and_lights_the_usual_column_from_its_minimum() {
        let hall = room(&[(1, None), (2, Some(200)), (3, Some(40))]);
        let all = |verb| [1, 2, 3].map(|id| told(id, verb)).to_vec();
        let lights = vec![told(2, KeyVerb::OnAndStepUp), told(3, KeyVerb::OnAndStepUp)];
        assert_eq!(hall.ordinary_action(RoomVerb::DimUp), Some(while_held(Some(lamp(2)), all(KeyVerb::Up), lights)));
        assert_eq!(hall.ordinary_action(RoomVerb::DimDown), Some(while_held(None, all(KeyVerb::Down), Vec::new())));
        for verb in [RoomVerb::DimUp, RoomVerb::DimDown] {
            let held = hall.ordinary_action(verb).expect("an action");
            assert!(matches!(held.effect, KeyEffect::Commands(KeyCommands { repeats: true, .. })), "{held:?}");
        }
        let dark = room(&[(1, None)]);
        assert_eq!(dark.ordinary_action(RoomVerb::DimUp), Some(while_held(None, vec![told(1, KeyVerb::Up)], Vec::new())));
    }

    #[test]
    fn a_key_of_a_room_that_lights_nothing_any_more_is_renewed_to_do_nothing() {
        let led = |room_id, verb| KeyRoom { room_id, verb };
        let lamps = RoomLamps { adapters: vec![AdapterLamps { known: u64::MAX, ..AdapterLamps::default() }] };
        let rooms = |hall: Room| Rooms::default().with(1, hall, &lamps).expect("a table");
        let (lights, dark) = (rooms(room(&[(1, Some(200))])), rooms(room(&[(1, None)])));
        assert_eq!(lights.renewed_action(&led(1, RoomVerb::On)), lights.ordinary_action(&led(1, RoomVerb::On)).ok());
        assert_eq!(dark.renewed_action(&led(1, RoomVerb::On)), Some(does_nothing()));
        assert_eq!(dark.renewed_action(&led(1, RoomVerb::Off)), dark.ordinary_action(&led(1, RoomVerb::Off)).ok());
        assert_eq!(dark.renewed_action(&led(2, RoomVerb::On)), None);
        assert_eq!(dark.renewed_action(&led(WHOLE_HOUSE, RoomVerb::GoodNight)), Some(everything_goes_out()));
    }

    #[test]
    fn a_key_of_a_master_switch_gives_its_whole_list_in_its_order() {
        const FLOOR: u8 = FIRST_MASTER_ID;
        const HOUSE: u8 = FIRST_MASTER_ID + 1;
        let lamps = RoomLamps { adapters: vec![AdapterLamps { known: u64::MAX, ..AdapterLamps::default() }] };
        let light = |id| MasterRow::of(MasterTarget::Light(RoomTarget::Lamp { adapter_id: 0, id }));
        let stays_dark = MasterRow { on: MasterOn::LeaveAlone, ..MasterRow::of(MasterTarget::Room(2)) };
        let only_lit = MasterRow { off: MasterOff::LeaveAlone, ..light(4) };
        let floor = vec![MasterRow::of(MasterTarget::Room(1)), stays_dark, MasterRow { on: MasterOn::AtLevel(90), ..light(3) }];
        let house = vec![MasterRow::of(MasterTarget::Master(FLOOR)), only_lit];
        let with = |rooms: Rooms, id: u8, rows: Vec<MasterRow>| rooms.with_master(id, Master { rows, ..Master::named(&format!("M{id}")) }, &lamps).expect("a master");
        let rooms = Rooms::default().with(1, room(&[(1, Some(200))]), &lamps).expect("a hall");
        let rooms = rooms.with(2, Room { name: "Bath".to_owned(), ..room(&[(2, Some(80))]) }, &lamps).expect("a bath");
        let rooms = with(with(with(rooms, FLOOR, floor), HOUSE, house), HOUSE + 1, vec![only_lit]);
        let action = |room_id, verb| rooms.ordinary_action(&KeyRoom { room_id, verb }).expect("an action");
        let goes_out = vec![told(1, KeyVerb::Off), told(2, KeyVerb::Off), told(3, KeyVerb::Off)];
        let lights = vec![told(3, KeyVerb::Level(90)), told(1, KeyVerb::Level(200))];
        for whole in [FLOOR, HOUSE] {
            assert_eq!(action(whole, RoomVerb::Toggle), commands(Some(lamp(3)), goes_out.clone(), lights.clone()));
            assert_eq!(action(whole, RoomVerb::Off), commands(None, goes_out.clone(), Vec::new()));
        }
        assert_eq!(action(FLOOR, RoomVerb::On), commands(None, lights.clone(), Vec::new()));
        let with_the_lit_one: Vec<KeyStep> = [told(4, KeyVerb::LastActive)].into_iter().chain(lights).collect();
        assert_eq!(action(HOUSE, RoomVerb::On), commands(None, with_the_lit_one, Vec::new()));
        assert_eq!([RoomVerb::Toggle, RoomVerb::Off].map(|verb| action(HOUSE + 1, verb)), [does_nothing(), does_nothing()]);
    }

    #[test]
    fn a_key_of_a_long_master_switch_takes_its_first_rows() {
        let lamps = RoomLamps { adapters: vec![AdapterLamps { known: u64::MAX, ..AdapterLamps::default() }] };
        let light = |id| MasterRow::of(MasterTarget::Light(RoomTarget::Lamp { adapter_id: 0, id }));
        let rows: Vec<MasterRow> = (0..12).map(light).collect();
        let rooms = Rooms::default().with_master(FIRST_MASTER_ID, Master { rows, ..Master::named("Floor") }, &lamps).expect("a master");
        let action = |verb| rooms.ordinary_action(&KeyRoom { room_id: FIRST_MASTER_ID, verb }).expect("an action");
        let goes_out: Vec<KeyStep> = (0..8).map(|id| told(id, KeyVerb::Off)).collect();
        assert_eq!(action(RoomVerb::Off), commands(None, goes_out, Vec::new()));
        let lights: Vec<KeyStep> = (0..8).rev().map(|id| told(id, KeyVerb::LastActive)).collect();
        assert_eq!(action(RoomVerb::On), commands(None, lights, Vec::new()));
    }

    #[test]
    fn a_light_of_no_room_keeps_its_level_in_a_master_switch_inside_another() {
        let lamps = RoomLamps { adapters: vec![AdapterLamps { known: u64::MAX, ..AdapterLamps::default() }] };
        let desk = vec![MasterRow::of(MasterTarget::Light(RoomTarget::Lamp { adapter_id: 0, id: 5 }))];
        let floor = vec![MasterRow::of(MasterTarget::Master(FIRST_MASTER_ID))];
        let rooms = Rooms::default().with_master(FIRST_MASTER_ID, Master { rows: desk, ..Master::named("Desk") }, &lamps).expect("a desk");
        let rooms = rooms.with_master(FIRST_MASTER_ID + 1, Master { rows: floor, ..Master::named("Floor") }, &lamps).expect("a floor");
        for master in [FIRST_MASTER_ID, FIRST_MASTER_ID + 1] {
            let lights = rooms.ordinary_action(&KeyRoom { room_id: master, verb: RoomVerb::On });
            assert_eq!(lights, Ok(commands(None, vec![told(5, KeyVerb::LastActive)], Vec::new())));
        }
    }

    #[test]
    fn a_key_of_a_master_switch_takes_of_a_room_what_its_own_key_takes_and_the_level_of_the_table() {
        let lamps = RoomLamps { adapters: vec![AdapterLamps { known: u64::MAX, ..AdapterLamps::default() }] };
        let mut hall = room(&[(1, Some(200)), (2, Some(30)), (3, Some(40)), (4, Some(50))]);
        hall.rows[1].is_nightlight = true;
        hall.rows[2].with.own = false;
        let rows = vec![MasterRow::of(MasterTarget::Room(1))];
        let of_a_lamp = vec![MasterRow::of(MasterTarget::Light(RoomTarget::Lamp { adapter_id: 0, id: 4 }))];
        let rooms = Rooms::default().with(1, hall, &lamps).expect("a hall");
        let rooms = rooms.with_master(FIRST_MASTER_ID, Master { rows, ..Master::named("Floor") }, &lamps).expect("a floor");
        let rooms = rooms.with_master(FIRST_MASTER_ID + 1, Master { rows: of_a_lamp, ..Master::named("Desk") }, &lamps).expect("a desk");
        let action = |room_id, verb| rooms.ordinary_action(&KeyRoom { room_id, verb }).expect("an action");
        assert_eq!(action(FIRST_MASTER_ID, RoomVerb::Off), commands(None, vec![told(4, KeyVerb::Off), told(1, KeyVerb::Off)], Vec::new()));
        assert_eq!(action(FIRST_MASTER_ID + 1, RoomVerb::On), commands(None, vec![told(4, KeyVerb::Level(50))], Vec::new()));
    }

    #[test]
    fn a_large_room_gives_the_rows_it_lights_and_a_key_can_hold_them() {
        let rows: Vec<(u8, Option<u8>)> = (0..20).map(|id| (id, (id >= 10).then_some(100))).collect();
        let hall = room(&rows);
        for verb in VERBS {
            let action = hall.ordinary_action(verb).expect("an action");
            assert!(action.every_target().all(|target| matches!(target, KeyTarget::Lamp { id: 10..=17, .. })), "{action:?}");
            let gesture = if verb.dims() { ButtonEvent::LongPressStart } else { ButtonEvent::ShortPress };
            assert_eq!(action.check(gesture.into()), Ok(()));
        }
    }

    #[test]
    fn a_room_with_nothing_to_light_gives_a_key_nothing_to_light() {
        assert_eq!(VERBS.map(|verb| room(&[]).ordinary_action(verb)), [const { None }; VERBS.len()]);
        let dark = room(&[(1, None)]);
        assert_eq!(dark.ordinary_action(RoomVerb::Toggle), None);
        assert_eq!(dark.ordinary_action(RoomVerb::On), None);
        assert!(dark.ordinary_action(RoomVerb::Off).is_some());
        let many = room(&(0..20).map(|id| (id, None)).collect::<Vec<_>>());
        let goes_out = many.ordinary_action(RoomVerb::Off).expect("the first of them go out");
        assert_eq!(goes_out.every_target().count(), TAKES);
        assert!(many.ordinary_action(RoomVerb::DimAlternate).is_some());
    }

    #[test]
    fn a_good_night_puts_out_all_but_the_nightlights_and_a_good_morning_sends_nothing() {
        let mut hall = room(&[(1, Some(9)), (2, None), (3, Some(40))]);
        hall.rows[1].is_nightlight = true;
        let goes_out = commands(None, vec![told(3, KeyVerb::Off), told(1, KeyVerb::Off)], Vec::new());
        assert_eq!(hall.ordinary_action(RoomVerb::GoodNight), Some(goes_out.clone()));
        let morning = hall.ordinary_action(RoomVerb::GoodMorning).expect("an action");
        assert_eq!((morning.check(ButtonEvent::ShortPress.into()), morning.every_target().count()), (Ok(()), 0));
        hall.rows[2].with.own = false;
        assert_eq!(hall.ordinary_action(RoomVerb::GoodNight), Some(goes_out), "the night takes what no key of the room does");
        assert_eq!(hall.ordinary_action(RoomVerb::Off), Some(commands(None, vec![told(2, KeyVerb::Off), told(1, KeyVerb::Off)], Vec::new())));
        assert_eq!(room(&[]).ordinary_action(RoomVerb::GoodNight), None);
        hall.rows.retain(|row| row.is_nightlight);
        assert_eq!(hall.ordinary_action(RoomVerb::GoodNight), Some(does_nothing()));
        assert_eq!(standin_of(&morning, &|_| None), None, "a button has nothing to do by itself");
    }

    #[test]
    fn the_whole_house_has_an_ordinary_action_only_for_the_night() {
        let rooms = Rooms::default();
        let of = |verb| rooms.ordinary_action(&KeyRoom { room_id: WHOLE_HOUSE, verb });
        assert_eq!(of(RoomVerb::GoodNight), Ok(everything_goes_out()));
        assert_eq!(of(RoomVerb::GoodMorning), Ok(does_nothing()));
        assert_eq!(rooms.ordinary_action(&KeyRoom { room_id: 1, verb: RoomVerb::Off }), Err(NoOrdinaryAction::NoSuchRoom));
    }
}
