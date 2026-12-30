use dali2rust_domain::rooms::{HeldRoom, Rooms, RoomsTable, RoomsTrouble};
use dali2rust_platform::slice_store::{SliceKey, SliceStore, StoreError};
use serde::{Deserialize, Serialize};

pub const ROOMS_SLICE_VERSION: u32 = 1;

#[derive(Serialize)]
struct RoomsSlice<'a> {
    version: u32,
    rooms: &'a [HeldRoom],
}

#[derive(Deserialize)]
struct StoredRooms {
    rooms: Vec<HeldRoom>,
}

pub(crate) fn encode(rooms: &Rooms) -> Result<Vec<u8>, StoreError> {
    let slice = RoomsSlice { version: ROOMS_SLICE_VERSION, rooms: rooms.held() };
    postcard::to_allocvec(&slice).map_err(|error| StoreError::Backend(error.to_string()))
}

fn decode(bytes: &[u8]) -> Result<Rooms, (RoomsTrouble, String)> {
    let damaged = |error: String| (RoomsTrouble::Damaged, error);
    let (version, body) = postcard::take_from_bytes::<u32>(bytes).map_err(|error| damaged(error.to_string()))?;
    if version != ROOMS_SLICE_VERSION {
        let trouble = if version > ROOMS_SLICE_VERSION { RoomsTrouble::NewerVersion } else { RoomsTrouble::Damaged };
        return Err((trouble, format!("version {version}, this build writes {ROOMS_SLICE_VERSION}")));
    }
    let stored: StoredRooms = postcard::from_bytes(body).map_err(|error| damaged(error.to_string()))?;
    Rooms::from_held(stored.rooms).map_err(damaged)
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
    use dali2rust_domain::registry::{MAX_ADAPTERS, VIRTUAL_LAMP_COUNT};
    use dali2rust_domain::rooms::{
        AdapterLamps, Room, RoomLamps, RoomRow, RoomTarget, FIRST_ROOM_ID, LAST_ROOM_ID, MAX_ROOMS, MAX_ROOM_NAME_BYTES,
        MAX_ROOM_PAUSE_MS, MAX_ROOM_ROWS,
    };

    use super::*;

    fn every_lamp() -> RoomLamps {
        let all = AdapterLamps { known: u64::MAX, ..AdapterLamps::default() };
        RoomLamps { adapters: vec![all; usize::from(MAX_ADAPTERS)] }
    }

    fn row(at: usize) -> RoomRow {
        let lamps = usize::from(VIRTUAL_LAMP_COUNT);
        let target = RoomTarget::Lamp { adapter_id: (at / lamps) as u8, id: (at % lamps) as u8 };
        RoomRow { target, usual: Some(254), night: Some(254), pause_ms: Some(MAX_ROOM_PAUSE_MS) }
    }

    fn fullest_table() -> Rooms {
        let per_room = MAX_ROOM_ROWS / MAX_ROOMS;
        (FIRST_ROOM_ID..=LAST_ROOM_ID).fold(Rooms::default(), |rooms, id| {
            let first = usize::from(id - FIRST_ROOM_ID) * per_room;
            let name = format!("{id:0>MAX_ROOM_NAME_BYTES$}");
            let room = Room { name, pause_ms: MAX_ROOM_PAUSE_MS, rows: (first..first + per_room).map(row).collect(), ..Room::default() };
            rooms.with(id, room, &every_lamp()).expect("a room within the limits")
        })
    }

    #[test]
    fn the_fullest_table_fits_its_slot_and_reads_back() {
        let rooms = fullest_table();
        assert_eq!(rooms.iter().map(|held| held.room.rows.len()).sum::<usize>(), MAX_ROOM_ROWS);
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
        let once = encode(&Rooms::default().with(1, Room::named("Hall"), &every_lamp()).expect("a room")).expect("encoded");
        let (version, count, room) = (once[0], once[1], &once[2..]);
        let twice: Vec<u8> = [version, count * 2].iter().chain(room).chain(room).copied().collect();
        assert_eq!(decode(&twice).expect_err("one room twice").0, RoomsTrouble::Damaged);
    }
}
