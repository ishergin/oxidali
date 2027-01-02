use dali2rust_contracts::msg::{RoomCommitCommand, RoomStageCommand};
use dali2rust_domain::rooms::masters::{is_a_master_id, master_from, Master};
use dali2rust_domain::rooms::{room_from, Room};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Staged {
    Room(Room),
    Master(Master),
}

#[derive(Debug, Default)]
pub(crate) struct Staging {
    correlation_id: u64,
    bytes: Vec<u8>,
}

impl Staging {
    pub(crate) fn add(&mut self, correlation_id: u64, chunk: &RoomStageCommand) {
        if chunk.chunk_index == 0 {
            *self = Self { correlation_id, bytes: Vec::new() };
        }
        if self.correlation_id == correlation_id {
            self.bytes.extend_from_slice(chunk.bytes.as_slice());
        }
    }

    pub(crate) fn take(&mut self, correlation_id: u64, commit: &RoomCommitCommand) -> Option<Staged> {
        let staged = std::mem::take(self);
        let whole = staged.correlation_id == correlation_id && staged.bytes.len() == usize::from(commit.total_len);
        let bytes = Some(staged.bytes).filter(|_| whole)?;
        if is_a_master_id(commit.room_id) {
            return master_from(&bytes).filter(|master| master.revision() == commit.revision).map(Staged::Master);
        }
        room_from(&bytes).filter(|room| room.revision() == commit.revision).map(Staged::Room)
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::KeyAddress;
    use dali2rust_domain::dali::dev103::ButtonEvent;
    use dali2rust_domain::key_actions::KeyGesture;
    use dali2rust_domain::rooms::masters::{master_bytes, FIRST_MASTER_ID};
    use dali2rust_domain::rooms::night::{NightBegins, NightClock, OwnNight, RoomSet, DARK_MINUTES};
    use dali2rust_domain::rooms::sensors::{
        BySensor, MqttSensor, RoomSensor, MAX_HALF_LIGHT_S, MAX_ROOM_SENSORS, MAX_SENSOR_KEY_BYTES, MAX_SENSOR_TOPIC_BYTES, MAX_SENSOR_WORD_BYTES, SENSOR_HOLD_S,
    };
    use dali2rust_domain::rooms::together::{ComesOnWith, LightSource, Link, LinkTime, MAX_LINKS, MAX_OTHERS_OF_A_LIGHT};
    use dali2rust_domain::rooms::{room_bytes, room_chunks, RoomRow, RoomTarget, FIRST_ROOM_ID, MAX_ROOM_NAME_BYTES, MAX_ROOM_PAUSE_MS, MAX_ROOM_ROWS};

    use super::*;

    const SAVE: u64 = 7;
    const LONGEST_ROOM_BYTES: usize = 3_010;

    fn light(at: usize) -> RoomTarget {
        RoomTarget::Lamp { adapter_id: (at / 64) as u8, id: (at % 64) as u8 }
    }

    fn with_as_many_as_a_light_may(at: usize) -> ComesOnWith {
        let others = (1..=MAX_OTHERS_OF_A_LIGHT).map(|next| Link { source: LightSource::Light(light(at + next)), when: LinkTime::AtNight });
        ComesOnWith { own: true, others: others.filter(|_| at < MAX_LINKS / MAX_OTHERS_OF_A_LIGHT).collect() }
    }

    fn longest_night() -> NightBegins {
        let gesture = KeyGesture::Button(ButtonEvent::LongPressStop).code();
        let key = KeyAddress { registry_adapter_id: 1, short_address: 63, instance_number: 31, gesture };
        let clock = NightClock { not_before: 23 * 60, at_latest: 23 * 60 + 30, until_weekday: 9 * 60, until_weekend: 11 * 60 };
        NightBegins::ByItself(OwnNight { key: Some(key), clock: Some(clock), dark_minutes: Some(*DARK_MINUTES.end()), takes_along: RoomSet::from_mask(u32::MAX) })
    }

    fn longest_sensor(at: usize) -> RoomSensor {
        let of = |sign: char, bytes: usize| format!("{at}{}", sign.to_string().repeat(bytes - 1));
        RoomSensor::Mqtt(MqttSensor {
            topic: of('t', MAX_SENSOR_TOPIC_BYTES),
            key: Some(of('k', MAX_SENSOR_KEY_BYTES)),
            somebody: of('s', MAX_SENSOR_WORD_BYTES),
            nobody: Some(of('n', MAX_SENSOR_WORD_BYTES)),
        })
    }

    fn longest_room() -> Room {
        let row = |at: usize| RoomRow {
            target: light(at),
            usual: Some(254),
            night: Some(254),
            pause_ms: Some(MAX_ROOM_PAUSE_MS),
            is_nightlight: true,
            is_by_hcl: true,
            with: with_as_many_as_a_light_may(at),
        };
        let does = BySensor { usual_hold_s: *SENSOR_HOLD_S.end(), night_hold_s: *SENSOR_HOLD_S.end(), half_light_s: MAX_HALF_LIGHT_S, ..BySensor::default() };
        let rows = (0..MAX_ROOM_ROWS).map(row).collect();
        let room = Room { pause_ms: MAX_ROOM_PAUSE_MS, rows, night: longest_night(), ..Room::named(&"n".repeat(MAX_ROOM_NAME_BYTES)) };
        room.sensed_by((0..MAX_ROOM_SENSORS).map(longest_sensor).collect(), Some(does))
    }

    #[test]
    fn the_longest_room_is_one_the_table_takes_and_as_long_as_adr_040_says() {
        let room = longest_room();
        assert_eq!((room.check(), room.links()), (Ok(()), MAX_LINKS));
        assert_eq!(room_bytes(&room).len(), LONGEST_ROOM_BYTES);
    }

    fn staged(chunks: impl Iterator<Item = RoomStageCommand>) -> Staging {
        let mut staging = Staging::default();
        chunks.for_each(|chunk| staging.add(SAVE, &chunk));
        staging
    }

    fn chunks_of(room: &Room) -> Vec<RoomStageCommand> {
        room_chunks(&room_bytes(room)).map(|(chunk_index, bytes)| RoomStageCommand { chunk_index, bytes }).collect()
    }

    fn commit_of(room: &Room) -> RoomCommitCommand {
        let total_len = u16::try_from(room_bytes(room).len()).expect("a room within its limit");
        RoomCommitCommand { room_id: FIRST_ROOM_ID, total_len, revision: room.revision(), seen_revision: None }
    }

    #[test]
    fn the_longest_room_arrives_whole() {
        let room = longest_room();
        let mut staging = staged(chunks_of(&room).into_iter());
        assert_eq!(staging.take(SAVE, &commit_of(&room)), Some(Staged::Room(room.clone())));
        assert_eq!(staging.take(SAVE, &commit_of(&room)), None, "one save is taken once");
    }

    #[test]
    fn a_room_that_lost_a_piece_or_belongs_to_another_save_is_not_taken() {
        let room = longest_room();
        let (whole, commit) = (chunks_of(&room), commit_of(&room));
        let without = |lost: usize| whole.iter().enumerate().filter(move |(at, _)| *at != lost).map(|(_, chunk)| chunk.clone());
        for lost in 0..whole.len() {
            assert_eq!(staged(without(lost)).take(SAVE, &commit), None, "piece {lost}");
        }
        let mut swapped = whole.clone();
        swapped.swap(1, 2);
        assert_eq!(staged(swapped.into_iter()).take(SAVE, &commit), None);
        let every = || staged(whole.iter().cloned());
        assert_eq!(every().take(SAVE + 1, &commit), None);
        assert_eq!(every().take(SAVE, &RoomCommitCommand { total_len: commit.total_len - 1, ..commit.clone() }), None);
        assert_eq!(every().take(SAVE, &RoomCommitCommand { revision: commit.revision ^ 1, ..commit.clone() }), None);
    }

    #[test]
    fn a_piece_of_another_save_does_not_join_the_one_being_staged() {
        let room = longest_room();
        let mut staging = Staging::default();
        for chunk in chunks_of(&room) {
            staging.add(SAVE, &chunk);
            staging.add(SAVE + 1, &RoomStageCommand { chunk_index: chunk.chunk_index + 1, ..chunk });
        }
        assert_eq!(staging.take(SAVE, &commit_of(&room)), Some(Staged::Room(room)));
    }

    #[test]
    fn the_number_says_whether_a_room_or_a_master_was_staged() {
        let master = Master { pause_ms: 1_500, ..Master::named("Floor") };
        let bytes = master_bytes(&master);
        let commit = |room_id| RoomCommitCommand { room_id, total_len: bytes.len() as u16, revision: master.revision(), seen_revision: None };
        let sent = || staged(room_chunks(&bytes).map(|(chunk_index, bytes)| RoomStageCommand { chunk_index, bytes }));
        assert_eq!(sent().take(SAVE, &commit(FIRST_MASTER_ID)), Some(Staged::Master(master.clone())));
        assert_eq!(sent().take(SAVE, &commit(FIRST_ROOM_ID)), None);
        let another = RoomCommitCommand { revision: master.revision() ^ 1, ..commit(FIRST_MASTER_ID) };
        assert_eq!(sent().take(SAVE, &another), None);
    }
}
