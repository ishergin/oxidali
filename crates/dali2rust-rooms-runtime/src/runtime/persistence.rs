use dali2rust_domain::rooms::{Rooms, RoomsTable, RoomsTrouble};
use dali2rust_platform::slice_store::{SliceKey, SliceStore, StoreError};
use serde::de::DeserializeOwned;
use serde::Serialize;

use stored::{StoredByHcl, StoredCompany, StoredMasters, StoredNight, StoredRoom, StoredSensors, StoredTail};

mod stored;

pub const ROOMS_SLICE_VERSION: u32 = 1;

#[derive(Serialize)]
struct RoomsSlice {
    version: u32,
    rooms: Vec<StoredRoom>,
    night: StoredNight,
}

pub(crate) fn encode(rooms: &Rooms) -> Result<Vec<u8>, StoreError> {
    let slice = RoomsSlice {
        version: ROOMS_SLICE_VERSION,
        rooms: rooms.iter().map(StoredRoom::from).collect(),
        night: StoredNight::of(rooms),
    };
    let bytes = postcard::to_allocvec(&slice).and_then(|slice| Ok([slice, encoded_tail(rooms)?].concat()));
    bytes.map_err(|error| StoreError::Backend(error.to_string()))
}

fn encoded_tail(rooms: &Rooms) -> postcard::Result<Vec<u8>> {
    let (sensors, company) = (StoredSensors::of(rooms), StoredCompany::of(rooms));
    let (masters, by_hcl) = (StoredMasters::of(rooms), StoredByHcl::of(rooms));
    let parts = [
        (sensors.is_empty(), postcard::to_allocvec(&sensors)?),
        (company.is_empty(), postcard::to_allocvec(&company)?),
        (masters.is_empty(), postcard::to_allocvec(&masters)?),
        (by_hcl.is_empty(), postcard::to_allocvec(&by_hcl)?),
    ];
    let told = parts.iter().rposition(|(is_empty, _)| !is_empty).map_or(0, |last| last + 1);
    Ok(parts.into_iter().take(told).flat_map(|(_, bytes)| bytes).collect())
}

fn decode(bytes: &[u8]) -> Result<Rooms, (RoomsTrouble, String)> {
    let damaged = |error: String| (RoomsTrouble::Damaged, error);
    let (version, body) = postcard::take_from_bytes::<u32>(bytes).map_err(|error| damaged(error.to_string()))?;
    if version != ROOMS_SLICE_VERSION {
        let trouble = if version > ROOMS_SLICE_VERSION { RoomsTrouble::NewerVersion } else { RoomsTrouble::Damaged };
        return Err((trouble, format!("version {version}, this build writes {ROOMS_SLICE_VERSION}")));
    }
    table(body).map_err(damaged)
}

fn table(body: &[u8]) -> Result<Rooms, String> {
    let (rooms, tail) = postcard::take_from_bytes::<Vec<StoredRoom>>(body).map_err(|error| error.to_string())?;
    let (night, tail) = next_of_the_tail::<StoredNight>(tail)?;
    let (sensors, tail) = next_of_the_tail::<StoredSensors>(tail)?;
    let (company, tail) = next_of_the_tail::<StoredCompany>(tail)?;
    let (masters, tail) = next_of_the_tail::<StoredMasters>(tail)?;
    let (by_hcl, _) = next_of_the_tail::<StoredByHcl>(tail)?;
    night.with(rooms, StoredTail { sensors, company, masters, by_hcl })
}

fn next_of_the_tail<T: Default + DeserializeOwned>(tail: &[u8]) -> Result<(T, &[u8]), String> {
    if tail.is_empty() {
        return Ok((T::default(), tail));
    }
    postcard::take_from_bytes(tail).map_err(|error| error.to_string())
}

pub fn validate_rooms_slice(bytes: &[u8]) -> Result<(), String> {
    decode(bytes).map(drop).map_err(|(trouble, error)| format!("{}: {error}", trouble.name()))
}

pub(crate) fn load(slices: &dyn SliceStore) -> Result<RoomsTable, StoreError> {
    let bytes = match slices.load(SliceKey::Rooms) {
        Err(StoreError::Missing) => return Ok(RoomsTable::default()),
        read => read?,
    };
    Ok(match decode(&bytes) {
        Ok(rooms) => RoomsTable { rooms, trouble: None },
        Err((trouble, error)) => {
            log::error!("rooms: the stored table is not taken, {}: {error}", trouble.name());
            RoomsTable { rooms: Rooms::default(), trouble: Some(trouble) }
        }
    })
}

#[cfg(test)]
mod tests {
    use dali2rust_bsp::slice_layout::ROOMS_SLOT_PAYLOAD_BYTES;
    use dali2rust_contracts::msg::KeyAddress;
    use dali2rust_domain::registry::{MAX_ADAPTERS, VIRTUAL_LAMP_COUNT};
    use dali2rust_domain::rooms::{
        AdapterLamps, Room, RoomLamps, RoomRow, RoomTarget, FIRST_ROOM_ID, LAST_ROOM_ID, MAX_ROOMS, MAX_ROOM_NAME_BYTES,
        MAX_ROOM_PAUSE_MS, MAX_ROOM_ROWS,
    };

    use dali2rust_domain::rooms::masters::{
        Master, MasterNight, MasterOn, MasterRow, MasterTarget, FIRST_MASTER_ID, MAX_MASTERS, MAX_ROWS_OF_ALL_MASTERS,
    };
    use dali2rust_domain::rooms::night::{NightBegins, NightClock, NightSettings, OwnNight, RoomSet};
    use dali2rust_domain::rooms::sensors::{
        DaliSensor, MqttSensor, RoomSensor, MAX_MQTT_SENSORS, MAX_ROOM_SENSORS, MAX_SENSOR_KEY_BYTES, MAX_SENSOR_TOPIC_BYTES,
        MAX_SENSOR_WORD_BYTES,
    };
    use dali2rust_domain::rooms::together::{ComesOnWith, LightSource, Link, LinkTime, MAX_LINKS, MAX_OTHERS_OF_A_LIGHT};

    use super::*;

    const LATE: NightClock = NightClock { not_before: 1439, at_latest: 60, until_weekday: 600, until_weekend: 601 };
    const KEY: KeyAddress = KeyAddress { registry_adapter_id: 1, short_address: 63, instance_number: 31, gesture: 2 };
    const OWN: OwnNight = OwnNight { key: Some(KEY), clock: Some(LATE), dark_minutes: Some(30), takes_along: RoomSet::from_mask(0) };

    fn every_lamp() -> RoomLamps {
        let all = AdapterLamps { known: u64::MAX, ..AdapterLamps::default() };
        RoomLamps { adapters: vec![all; usize::from(MAX_ADAPTERS)] }
    }

    fn row(at: usize) -> RoomRow {
        let lamps = usize::from(VIRTUAL_LAMP_COUNT);
        let target = RoomTarget::Lamp { adapter_id: (at / lamps) as u8, id: (at % lamps) as u8 };
        RoomRow { target, usual: Some(254), night: Some(254), pause_ms: Some(MAX_ROOM_PAUSE_MS), is_nightlight: true, is_by_hcl: false, with: ComesOnWith::default() }
    }

    fn sensor(at: usize) -> RoomSensor {
        if at >= MAX_MQTT_SENSORS {
            return RoomSensor::Dali(DaliSensor { adapter_id: MAX_ADAPTERS - 1, short_address: (at % 64) as u8, instance: 31 });
        }
        let word = |letter: char, bytes: usize| format!("{at:0>2}{}", letter.to_string().repeat(bytes - 2));
        RoomSensor::Mqtt(MqttSensor {
            topic: word('t', MAX_SENSOR_TOPIC_BYTES),
            key: Some(word('k', MAX_SENSOR_KEY_BYTES)),
            somebody: word('s', MAX_SENSOR_WORD_BYTES),
            nobody: Some(word('n', MAX_SENSOR_WORD_BYTES)),
        })
    }

    fn sensors_of(id: u8) -> Vec<RoomSensor> {
        let first = usize::from(id - FIRST_ROOM_ID) * MAX_ROOM_SENSORS;
        (first..first + MAX_ROOM_SENSORS).map(sensor).collect()
    }

    fn fullest_table() -> Rooms {
        let per_room = MAX_ROOM_ROWS / MAX_ROOMS;
        (FIRST_ROOM_ID..=LAST_ROOM_ID).fold(Rooms::default(), |rooms, id| {
            let first = usize::from(id - FIRST_ROOM_ID) * per_room;
            let name = format!("{id:0>MAX_ROOM_NAME_BYTES$}");
            let rows = (first..first + per_room).map(row).collect();
            let room = Room { name, pause_ms: MAX_ROOM_PAUSE_MS, rows, night: NightBegins::ByItself(OWN), ..Room::default() };
            rooms.with(id, room.sensed_by(sensors_of(id), None), &every_lamp()).expect("a room within the limits")
        })
    }

    fn led_by_lamps(first: usize) -> ComesOnWith {
        let link = |at: usize| Link { source: LightSource::Light(row(at).target), when: LinkTime::AtNight };
        ComesOnWith { own: false, others: (first..first + MAX_OTHERS_OF_A_LIGHT).map(link).collect() }
    }

    fn with_every_link(rooms: Rooms) -> Rooms {
        let per_room = MAX_ROOM_ROWS / MAX_ROOMS;
        (0..MAX_LINKS / MAX_OTHERS_OF_A_LIGHT).fold(rooms, |rooms, at| {
            let id = FIRST_ROOM_ID + (at / per_room) as u8;
            let mut room = rooms.room(id).expect("a room").clone();
            room.rows[at % per_room].with = led_by_lamps(MAX_ROOM_ROWS - MAX_LINKS + at * MAX_OTHERS_OF_A_LIGHT);
            rooms.with(id, room, &every_lamp()).expect("links within the limits")
        })
    }

    fn with_every_master(rooms: Rooms) -> Rooms {
        let per_master = MAX_ROWS_OF_ALL_MASTERS / MAX_MASTERS;
        (0..MAX_MASTERS).fold(rooms, |rooms, at| {
            let last_lamp = usize::from(MAX_ADAPTERS) * usize::from(VIRTUAL_LAMP_COUNT) - 1;
            let row_of = |place: usize| MasterRow {
                pause_ms: Some(MAX_ROOM_PAUSE_MS),
                on: MasterOn::AtLevel(254),
                ..MasterRow::of(MasterTarget::Light(row(last_lamp - at * per_master - place).target))
            };
            let name = format!("{at:0>MAX_ROOM_NAME_BYTES$}");
            let master = Master { pause_ms: MAX_ROOM_PAUSE_MS, night: MasterNight::WholeHouse, rows: (0..per_master).map(row_of).collect(), ..Master::named(&name) };
            rooms.with_master(FIRST_MASTER_ID + at as u8, master, &every_lamp()).expect("a master within the limits")
        })
    }

    fn all_by_hcl(rooms: Rooms) -> Rooms {
        (FIRST_ROOM_ID..=LAST_ROOM_ID).fold(rooms, |rooms, id| {
            let mut room = rooms.room(id).expect("a room").clone();
            room.rows.iter_mut().for_each(|row| row.is_by_hcl = true);
            rooms.with(id, room, &every_lamp()).expect("rows by HCL")
        })
    }

    #[test]
    fn the_fullest_table_fits_its_slot_and_reads_back() {
        let rooms = with_every_master(all_by_hcl(with_every_link(fullest_table())));
        assert_eq!(rooms.masters().iter().map(|held| held.master.rows.len()).sum::<usize>(), MAX_ROWS_OF_ALL_MASTERS);
        assert_eq!(rooms.iter().map(|held| held.room.rows.len()).sum::<usize>(), MAX_ROOM_ROWS);
        assert_eq!(rooms.iter().flat_map(|held| &held.room.rows).map(|row| row.with.others.len()).sum::<usize>(), MAX_LINKS);
        let night = NightSettings { clock: LATE, dark_minutes: 30, quiet_minutes: 240, asks_lamps: true };
        let rooms = rooms.with_night(night);
        let bytes = encode(&rooms).expect("encoded");
        assert!(bytes.len() * 2 <= ROOMS_SLOT_PAYLOAD_BYTES as usize, "{} B leave no room to grow", bytes.len());
        assert_eq!(decode(&bytes).expect("decoded"), rooms);
        validate_rooms_slice(&bytes).expect("an import of the same bytes");
    }

    #[test]
    fn a_slice_of_another_version_or_a_torn_one_is_told_apart() {
        let mut newer = encode(&fullest_table()).expect("encoded");
        newer[0] = 2;
        assert_eq!(decode(&newer).expect_err("newer").0, RoomsTrouble::NewerVersion);
        assert!(validate_rooms_slice(&newer).expect_err("newer").starts_with("newer_version"));
        for torn in [&[][..], &[0], &[1], &[1, 3, 1]] {
            assert_eq!(decode(torn).expect_err("torn").0, RoomsTrouble::Damaged, "{torn:?}");
        }
    }

    #[test]
    fn a_slice_that_breaks_the_rules_of_the_table_is_damaged() {
        let once = encode(&one_room(NightBegins::default())).expect("encoded");
        let (version, count, room) = (once[0], once[1], &once[2..once.len() - night_bytes()]);
        let twice: Vec<u8> = [version, count * 2].iter().chain(room).chain(room).copied().collect();
        assert_eq!(decode(&twice).expect_err("one room twice").0, RoomsTrouble::Damaged);
    }

    fn one_room(night: NightBegins) -> Rooms {
        Rooms::default().with(1, Room { night, ..Room::named("Hall") }, &every_lamp()).expect("a room")
    }

    fn night_bytes() -> usize {
        postcard::to_allocvec(&StoredNight::default()).expect("encoded").len()
    }

    #[test]
    fn a_table_written_before_the_night_reads_with_the_usual_hours() {
        let rooms = one_room(NightBegins::default());
        let bytes = encode(&rooms).expect("encoded");
        let before = &bytes[..bytes.len() - night_bytes()];
        assert_eq!(decode(before).expect("the older table"), rooms);
        assert_eq!(decode(&bytes[..bytes.len() - 1]).expect_err("a torn night").0, RoomsTrouble::Damaged);
    }

    #[test]
    fn a_table_without_sensors_is_the_one_written_before_them_and_a_torn_tail_is_damaged() {
        let hall = one_room(NightBegins::default());
        let before = encode(&hall).expect("encoded");
        let room = hall.room(1).expect("the hall").clone().sensed_by(sensors_of(FIRST_ROOM_ID), None);
        let sensed = hall.with(1, room, &every_lamp()).expect("a room with sensors");
        let bytes = encode(&sensed).expect("encoded");
        assert_eq!(bytes[..before.len()], before);
        assert_eq!(decode(&bytes).expect("decoded"), sensed);
        assert_eq!(decode(&bytes[..before.len()]).expect("the older table"), hall);
        assert_eq!(decode(&bytes[..bytes.len() - 1]).expect_err("a torn tail").0, RoomsTrouble::Damaged);
        let mut of_another = bytes;
        of_another[before.len() + 1] = 2;
        assert_eq!(decode(&of_another).expect_err("sensors without their room").0, RoomsTrouble::Damaged);
    }

    #[test]
    fn a_table_without_links_is_the_one_written_before_them_and_a_torn_link_is_damaged() {
        let light = |with: ComesOnWith| Room { rows: vec![RoomRow { with, ..row(0) }], ..Room::named("Hall") };
        let hall = Rooms::default().with(1, light(ComesOnWith::default()), &every_lamp()).expect("a room");
        let led = hall.with(1, light(led_by_lamps(1)), &every_lamp()).expect("a light with sources");
        let bytes = encode(&led).expect("encoded");
        assert_eq!(decode(&bytes).expect("decoded"), led);
        let no_sensors = 1;
        let before = encode(&hall).expect("encoded");
        assert_eq!(bytes[..before.len()], before);
        assert_eq!(decode(&before).expect("the older table"), hall);
        assert_eq!(decode(&bytes[..bytes.len() - 1]).expect_err("a torn link").0, RoomsTrouble::Damaged);
        for (at, what) in [(1, "the room"), (2, "the row")] {
            let mut of_another = bytes.clone();
            of_another[before.len() + no_sensors + at] += 1;
            assert_eq!(decode(&of_another).expect_err("links without their light").0, RoomsTrouble::Damaged, "{what}");
        }
    }

    #[test]
    fn masters_stand_after_everything_else_and_an_older_table_is_read_without_them() {
        let hall = Rooms::default().with(1, Room { rows: vec![row(0)], ..Room::named("Hall") }, &every_lamp()).expect("a room");
        let rows = vec![MasterRow::of(MasterTarget::Room(1)), MasterRow::of(MasterTarget::Light(RoomTarget::Channel(5)))];
        let floor = hall.with_master(FIRST_MASTER_ID, Master { rows, ..Master::named("Floor") }, &every_lamp()).expect("a master");
        let (before, bytes) = (encode(&hall).expect("encoded"), encode(&floor).expect("encoded"));
        assert_eq!(bytes[..before.len()], before);
        assert_eq!(decode(&bytes).expect("decoded"), floor);
        assert_eq!(decode(&before).expect("the older table"), hall);
        assert_eq!(decode(&bytes[..bytes.len() - 1]).expect_err("a torn master").0, RoomsTrouble::Damaged);
        let mut of_a_room = bytes;
        let (no_sensors, no_links, one_master) = (1, 1, 1);
        of_a_room[before.len() + no_sensors + no_links + one_master] = 1;
        assert_eq!(decode(&of_a_room).expect_err("the number of a room").0, RoomsTrouble::Damaged);
    }

    #[test]
    fn rows_by_hcl_stand_after_the_masters_and_an_older_table_is_read_without_them() {
        let light = |is_by_hcl| Room { rows: vec![row(0), RoomRow { is_by_hcl, ..row(1) }], ..Room::named("Hall") };
        let hall = |is_by_hcl| Rooms::default().with(1, light(is_by_hcl), &every_lamp()).expect("a room");
        let (before, bytes) = (encode(&hall(false)).expect("encoded"), encode(&hall(true)).expect("encoded"));
        let (no_sensors_links_or_masters, one_row) = (3, 1);
        assert_eq!(bytes[..before.len()], before);
        assert_eq!(bytes.len(), before.len() + no_sensors_links_or_masters + one_row + 2, "a room and a row");
        assert_eq!(decode(&bytes).expect("decoded"), hall(true));
        assert_eq!(decode(&before).expect("the older table"), hall(false));
        assert_eq!(decode(&bytes[..bytes.len() - 1]).expect_err("a torn row").0, RoomsTrouble::Damaged);
        for at in [1, 2] {
            let mut of_another = bytes.clone();
            of_another[bytes.len() - at] += 1;
            assert_eq!(decode(&of_another).expect_err("by HCL without its light").0, RoomsTrouble::Damaged);
        }
    }

    #[test]
    fn a_night_that_breaks_the_rules_of_the_table_is_damaged() {
        let itself = NightBegins::ByItself(OwnNight { takes_along: RoomSet::one(1), ..OwnNight::default() });
        let held = one_room(NightBegins::default()).held().to_vec();
        let of = |night: NightBegins| StoredNight::of(&one_room(night));
        let taken = |night: StoredNight| night.with(held.iter().map(StoredRoom::from).collect(), StoredTail::default());
        assert_eq!(taken(of(NightBegins::ByItself(OWN))).expect("its own night"), one_room(NightBegins::ByItself(OWN)));
        let mut leads_itself = of(NightBegins::ByItself(OwnNight::default()));
        leads_itself.rooms[0].own = itself.own().copied();
        taken(leads_itself).expect_err("a room that takes itself along");
        let mut without_a_row = of(NightBegins::ByItself(OwnNight::default()));
        without_a_row.rooms[0].nightlights = vec![0];
        taken(without_a_row).expect_err("a nightlight without its row");
        let mut without_a_room = of(NightBegins::ByItself(OwnNight::default()));
        without_a_room.rooms[0].id = 2;
        taken(without_a_room).expect_err("a night without its room");
        let mut wrong_hours = of(NightBegins::default());
        wrong_hours.settings.dark_minutes = 0;
        taken(wrong_hours).expect_err("no dark minutes");
    }
}
