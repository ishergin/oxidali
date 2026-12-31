use super::super::night::OwnNight;
use super::super::{Room, RoomLamps, RoomRefusal, Rooms, FIRST_ROOM_ID};
use super::*;

const PIR: DaliSensor = DaliSensor { adapter_id: 0, short_address: 5, instance: 1 };

fn on_topic(topic: &str) -> MqttSensor {
    MqttSensor { topic: topic.to_owned(), key: None, somebody: "ON".to_owned(), nobody: Some("OFF".to_owned()) }
}

fn hall(sensors: Vec<RoomSensor>) -> Room {
    Room::named("hall").sensed_by(sensors, None)
}

fn refused(sensor: RoomSensor) -> String {
    hall(vec![sensor]).check().expect_err("refused")
}

fn of_mqtt(change: impl FnOnce(&mut MqttSensor)) -> String {
    let mut sensor = on_topic("hall/motion");
    change(&mut sensor);
    refused(RoomSensor::Mqtt(sensor))
}

fn of_dali(change: impl FnOnce(&mut DaliSensor)) -> String {
    let mut sensor = PIR;
    change(&mut sensor);
    refused(RoomSensor::Dali(sensor))
}

#[test]
fn a_sensor_is_refused_by_the_field_that_is_wrong() {
    let longest = MqttSensor {
        topic: "t".repeat(MAX_SENSOR_TOPIC_BYTES),
        key: Some("k".repeat(MAX_SENSOR_KEY_BYTES)),
        somebody: "s".repeat(MAX_SENSOR_WORD_BYTES),
        nobody: Some("n".repeat(MAX_SENSOR_WORD_BYTES)),
    };
    let last = DaliSensor { adapter_id: MAX_ADAPTERS - 1, short_address: 63, instance: MAX_INSTANCE_INDEX };
    let never_says_nobody = MqttSensor { nobody: None, ..on_topic("porch/motion") };
    let taken = [RoomSensor::Mqtt(longest), RoomSensor::Dali(last), RoomSensor::Mqtt(never_says_nobody), RoomSensor::Dali(PIR)];
    assert_eq!(hall(taken.to_vec()).check(), Ok(()));
    for topic in ["", "a/+", "#", "a\u{0}b", &"t".repeat(MAX_SENSOR_TOPIC_BYTES + 1)] {
        assert_eq!(of_mqtt(|sensor| sensor.topic = topic.to_owned()), "sensors[0].topic", "{topic:?}");
    }
    for key in ["", "a\nb", &"k".repeat(MAX_SENSOR_KEY_BYTES + 1)] {
        assert_eq!(of_mqtt(|sensor| sensor.key = Some(key.to_owned())), "sensors[0].key", "{key:?}");
    }
    let long = "w".repeat(MAX_SENSOR_WORD_BYTES + 1);
    for word in ["", "a\tb", &long] {
        assert_eq!(of_mqtt(|sensor| sensor.somebody = word.to_owned()), "sensors[0].somebody", "{word:?}");
    }
    for word in ["", "a\tb", &long, "ON"] {
        assert_eq!(of_mqtt(|sensor| sensor.nobody = Some(word.to_owned())), "sensors[0].nobody", "{word:?}");
    }
    assert_eq!(of_dali(|sensor| sensor.adapter_id = MAX_ADAPTERS), "sensors[0].adapter_id");
    assert_eq!(of_dali(|sensor| sensor.short_address = 64), "sensors[0].short_address");
    assert_eq!(of_dali(|sensor| sensor.instance = MAX_INSTANCE_INDEX + 1), "sensors[0].instance");
}

#[test]
fn a_room_takes_four_sensors_and_each_of_them_once() {
    let many = |count: u8| (0..count).map(|instance| RoomSensor::Dali(DaliSensor { instance, ..PIR })).collect::<Vec<_>>();
    assert_eq!(hall(many(4)).check(), Ok(()));
    assert_eq!(hall(many(5)).check(), Err("sensors".to_owned()));
    let twice = vec![RoomSensor::Mqtt(on_topic("a")), RoomSensor::Dali(PIR), RoomSensor::Mqtt(on_topic("a"))];
    assert_eq!(hall(twice).check(), Err("sensors[2]".to_owned()));
    let mut none = hall(many(1));
    none.sensing.as_mut().expect("sensors").sensors.clear();
    assert_eq!(none.check(), Err("sensors".to_owned()));
}

#[test]
fn what_a_sensor_does_is_refused_by_the_field_that_is_wrong() {
    let at_first = BySensor::at_first(&NightBegins::default());
    let check = |does: BySensor| hall(Vec::new()).sensed_by(vec![RoomSensor::Dali(PIR)], Some(does)).check();
    for (least, most) in [(*SENSOR_HOLD_S.start(), 0), (*SENSOR_HOLD_S.end(), MAX_HALF_LIGHT_S)] {
        assert_eq!(check(BySensor { usual_hold_s: least, night_hold_s: least, half_light_s: most, ..at_first }), Ok(()));
    }
    for hold in [SENSOR_HOLD_S.start() - 1, SENSOR_HOLD_S.end() + 1] {
        assert_eq!(check(BySensor { usual_hold_s: hold, ..at_first }), Err("by_sensor.usual_hold_s".to_owned()));
        assert_eq!(check(BySensor { night_hold_s: hold, ..at_first }), Err("by_sensor.night_hold_s".to_owned()));
    }
    assert_eq!(check(BySensor { half_light_s: MAX_HALF_LIGHT_S + 1, ..at_first }), Err("by_sensor.half_light_s".to_owned()));
}

#[test]
fn the_first_sensor_of_a_room_whose_night_comes_by_itself_lights_nothing() {
    let mut bedroom = Room { night: NightBegins::ByItself(OwnNight::default()), ..Room::named("bedroom") };
    assert_eq!((bedroom.by_sensor().usual, bedroom.by_sensor().night), (UsualBySensor::LeaveToKey, NightBySensor::LeaveToKey));
    bedroom = bedroom.sensed_by(vec![RoomSensor::Dali(PIR)], None);
    bedroom.night = NightBegins::WithTheHouse;
    assert_eq!(bedroom.by_sensor().usual, UsualBySensor::LeaveToKey, "what was saved stays");
    bedroom = bedroom.sensed_by(Vec::new(), None);
    assert_eq!((bedroom.by_sensor().usual, bedroom.by_sensor().night), (UsualBySensor::AfterSunset, NightBySensor::Always));
}

#[test]
fn the_house_follows_so_many_mqtt_sensors_and_as_many_of_the_line_as_its_rooms_take() {
    let lamps = RoomLamps::default();
    let full = |id: u8| (0..4).map(|at| RoomSensor::Mqtt(on_topic(&format!("{id}/{at}")))).collect::<Vec<_>>();
    let named = |id: u8, sensors| Room::named(&format!("room {id}")).sensed_by(sensors, None);
    let house = (FIRST_ROOM_ID..).take(MAX_MQTT_SENSORS / 4).fold(Rooms::default(), |rooms, id| {
        rooms.with(id, named(id, full(id)), &lamps).expect("within the limit")
    });
    let next = |sensors| house.with(9, named(9, sensors), &lamps).map(drop);
    assert_eq!(next(vec![RoomSensor::Dali(PIR)]), Ok(()));
    assert_eq!(next(vec![RoomSensor::Dali(PIR), RoomSensor::Mqtt(on_topic("9/0"))]), Err(RoomRefusal::TooManySensors));
    assert_eq!(house.with(FIRST_ROOM_ID, named(FIRST_ROOM_ID, full(8)), &lamps).map(drop), Ok(()), "its own are not counted twice");
}
