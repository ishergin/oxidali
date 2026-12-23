use std::path::PathBuf;

use dali2rust_button_sim::bus::Bus;
use dali2rust_button_sim::image::Image;
use dali2rust_button_sim::phone::Phone;
use dali2rust_button_sim::tag::Tag;
use dali2rust_domain::dali::db4b::record::{Condition, PortMode, SettingsWriter, Step, Target};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::standin::{standin_of, with_standin, Standin};
use dali2rust_domain::key_actions::{KeyAction, KeyEffect, KeyGesture, KeyTarget};
use dali2rust_views::http::button_settings::ButtonStandinDto;
use serde_json::{json, Value};

const REGENERATE: &str = "DALI2RUST_WRITE_BUTTON_FRAMES";
const MILLISECOND: u64 = 1_000;
const SECOND: u64 = 1_000 * MILLISECOND;
const PAGES: usize = 3;
const GENERATION: u16 = 7;
const CONTROLLERS: u8 = 31;
const LAMP: Target = Target::Short(20);
const GROUP: Target = Target::Group(3);
const ADD_TO_GROUP_3: u8 = 0x63;
const TRANSITIONS: [u8; 4] = [0b01, 0b11, 0b10, 0b00];
const PRESSED: u8 = 1;
const BACKWARD: u8 = 8;
const FORWARD_16: u8 = 16;
const FORWARD_24: u8 = 24;
const ALL_MAX: u32 = 0xFF05;
const ALL_OFF: u32 = 0xFF00;
const LAMPS: [u8; 2] = [20, 21];
const INSTANCE_COMMAND: u32 = 0x01_0000;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/app/tests/fixtures/button-frames.json")
}

fn always(lit: &[Step]) -> Standin {
    Standin { repeats: false, condition: Condition::Always, lit: lit.to_vec(), dark: Vec::new(), back: None }
}

fn asking(condition: Condition, lit: &[Step], dark: &[Step]) -> Standin {
    Standin { condition, dark: dark.to_vec(), ..always(lit) }
}

fn pressed() -> Vec<Standin> {
    let warm = Step::Temperature(GROUP, 370);
    let red = Step::Colour(GROUP, [254, 10, 0]);
    let plain = [
        Step::Max(GROUP), Step::Min(LAMP), Step::StepUp(GROUP), Step::StepDown(GROUP), Step::OnAndStepUp(GROUP),
        Step::StepDownAndOff(GROUP), Step::StopFading(GROUP), Step::Up(LAMP),
    ];
    vec![
        always(&[Step::Off(GROUP), Step::Off(Target::Broadcast)]),
        always(&plain),
        always(&[Step::Scene(GROUP, 5), Step::Pause(500), Step::Level(LAMP, 100), Step::Down(LAMP)]),
        always(&[warm]),
        always(&[warm, Step::Level(GROUP, 200)]),
        always(&[Step::Level(GROUP, 200), warm]),
        always(&[Step::LastActive(GROUP), red]),
        always(&[red, Step::Level(LAMP, 200)]),
        always(&[Step::Raw16 { frame: 0xFF05, twice: false }, Step::Raw24 { frame: [0xFF, 0xFE, 0x1E], twice: true }]),
        asking(Condition::Lamp(GROUP), &[Step::Off(GROUP)], &[Step::LastActive(GROUP)]),
        asking(Condition::Lamp(LAMP), &[Step::Off(LAMP)], &[warm, Step::Level(GROUP, 200)]),
        asking(Condition::Lamp(LAMP), &[red], &[Step::Off(LAMP)]),
        asking(Condition::Remembered, &[Step::Off(GROUP)], &[Step::Level(GROUP, 200)]),
        asking(Condition::Lamp(GROUP), &[Step::DimAlternate(GROUP)], &[Step::DimAlternate(GROUP)]),
    ]
}

fn turned() -> Vec<Standin> {
    let to = |from_kelvin, to_kelvin| KeyEffect::TurnTemperature { from_kelvin, to_kelvin };
    let hall = KeyTarget::Group { adapter_id: 0, id: 3 };
    let effects = [KeyEffect::TurnBrightness, to(2_700, 6_500), to(6_500, 2_700), KeyEffect::TurnColour];
    let deed = |effect| standin_of(&KeyAction { targets: vec![hall], effect }, &|_| Some(GROUP)).expect("a turn");
    effects.map(deed).to_vec()
}

fn button(standin: &Standin, group: Option<u8>) -> Bus {
    let is_a_turn = standin.back.is_some();
    let (mode, gesture) = if is_a_turn {
        (PortMode::EncoderAndTwoKeys, KeyGesture::Turn)
    } else {
        (PortMode::FourKeys, KeyGesture::Button(ButtonEvent::ShortPress))
    };
    let mut bus = Bus::default();
    bus.add_lamps(&LAMPS);
    for lamp in LAMPS {
        bus.send_twice((u32::from(lamp) << 1 | 1) << 8 | u32::from(ADD_TO_GROUP_3), FORWARD_16);
    }
    bus.add_button(&Image::new([1, 0], PAGES, true));
    bus.buttons[0].chip_mut().tag = Some(Tag::new(true));
    bus.run_for(SECOND);
    let empty = SettingsWriter::new(mode).controllers_group(group).finish().expect("valid");
    let settings = with_standin(&empty, group, (0, gesture), Some(standin)).expect("room");
    Phone::at(&mut bus, 0, None).tag().leave_settings(GENERATION, settings.bytes());
    bus.run_for(2 * SECOND);
    bus
}

fn act(bus: &mut Bus, half: Half) {
    let contacts: Vec<u8> = match half {
        Half::Press => vec![PRESSED, 0],
        Half::Clockwise => TRANSITIONS.to_vec(),
        Half::Back => TRANSITIONS.iter().rev().skip(1).chain([&0]).copied().collect(),
    };
    bus.heard.clear();
    for contact in contacts {
        let now = bus.now;
        bus.buttons[0].set_keys(contact, now);
        bus.run_for(if half == Half::Press { 50 * MILLISECOND } else { 5 * MILLISECOND });
    }
    bus.run_for(3 * SECOND);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Half {
    Press,
    Clockwise,
    Back,
}

fn sent(bus: &Bus) -> Value {
    let is_an_event = |(data, bits): (u32, u8)| bits == FORWARD_24 && data & INSTANCE_COMMAND == 0;
    let of_the_button = bus.heard.iter().filter(|heard| heard.frame.is_some_and(|frame| frame.1 != BACKWARD && !is_an_event(frame)));
    let heard: Vec<_> = of_the_button.collect();
    let text = |(data, bits): (u32, u8)| {
        let bytes = &data.to_be_bytes()[4 - usize::from(bits / BACKWARD)..];
        bytes.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(" ")
    };
    let frames: Vec<String> = heard.iter().filter_map(|heard| heard.frame).map(text).collect();
    let time = heard.last().map_or(0, |last| last.end - heard[0].start);
    json!({ "frames": frames, "ms": time.div_ceil(MILLISECOND) })
}

fn of_branch(standin: &Standin, group: Option<u8>, half: Half, lit: bool) -> Value {
    let mut bus = button(standin, group);
    if lit && standin.condition == Condition::Remembered {
        act(&mut bus, half);
    }
    bus.send(if lit { ALL_MAX } else { ALL_OFF }, FORWARD_16);
    bus.run_for(SECOND);
    act(&mut bus, half);
    sent(&bus)
}

fn of_half(standin: &Standin, group: Option<u8>, half: Half) -> Value {
    let part = if half == Half::Back { standin.back.as_deref().expect("the other way") } else { standin };
    let dark = (part.condition != Condition::Always).then(|| of_branch(standin, group, half, false));
    json!({ "lit": of_branch(standin, group, half, true), "dark": dark })
}

fn row(standin: &Standin, group: Option<u8>) -> Value {
    let first = if standin.back.is_some() { Half::Clockwise } else { Half::Press };
    let back = standin.back.as_ref().map(|_| of_half(standin, group, Half::Back));
    json!({ "deed": ButtonStandinDto::from(standin), "group": group, "sent": of_half(standin, group, first), "back": back })
}

#[test]
fn the_web_shows_the_frames_a_real_button_sends() {
    let deeds: Vec<Standin> = pressed().into_iter().chain(turned()).collect();
    let rows = deeds.iter().flat_map(|deed| [None, Some(CONTROLLERS)].map(|group| row(deed, group)));
    let rows: Vec<String> = rows.map(|row| row.to_string()).collect();
    let text = format!("[\n{}\n]\n", rows.join(",\n"));
    if std::env::var_os(REGENERATE).is_some() {
        std::fs::write(fixture(), &text).expect("the fixture is written");
    }
    let held = std::fs::read_to_string(fixture()).unwrap_or_default();
    assert!(held == text, "{} is not what the button sends: run this test with {REGENERATE}=1", fixture().display());
}
