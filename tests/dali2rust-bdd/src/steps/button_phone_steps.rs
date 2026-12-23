use cucumber::{given, then, when};
use dali2rust_button_record::{Settings, Target};
use dali2rust_button_sim::phone::{Outcome, Phone};
use dali2rust_button_sim::tag::{Tag, Verdict};

use super::button_plan::{Mapping, Plan};
use super::button_steps::{rig, ButtonRig, SECOND};
use crate::DaliWorld;

const GENERATION: u16 = 0x0107;
const RESTART_US: u64 = 5 * SECOND;

fn phone(rig: &mut ButtonRig, address: u8) -> Phone<'_> {
    let button = rig.at(address);
    Phone::at(&mut rig.bus, button, None)
}

fn fit_tag(rig: &mut ButtonRig, address: u8, protected: bool) {
    let button = rig.at(address);
    rig.bus.buttons[button].chip_mut().tag = Some(Tag::new(protected));
}

// BTN-060 BTN-061 BTN-062 BTN-063 BTN-064 BTN-065 BTN-066 KEYPAD-090
#[given(regex = r"^button (\d+) carries a protected NFC tag$")]
async fn protected_tag(world: &mut DaliWorld, address: u8) {
    fit_tag(rig(world), address, true);
}

// BTN-061
#[given(regex = r"^button (\d+) carries an unprotected NFC tag$")]
async fn open_tag(world: &mut DaliWorld, address: u8) {
    fit_tag(rig(world), address, false);
}

// BTN-060 BTN-061 BTN-063
#[when(regex = r"^a phone writes to the tag of button (\d+) that key (\d) toggles group (\d+)$")]
async fn phone_maps(world: &mut DaliWorld, address: u8, key: u8, group: u8) {
    leave_a_toggle(rig(world), address, key, group);
}

pub(super) fn leave_a_toggle(rig: &mut ButtonRig, address: u8, key: u8, group: u8) {
    let mut plan = Plan::default();
    plan.map(Mapping::toggle(key - 1, Target::Group(group)));
    let mut settings = *Settings::DEFAULT.bytes();
    let record = plan.record();
    settings[..record.len()].copy_from_slice(&record);
    phone(rig, address).tag().leave_settings(GENERATION, &settings);
}

pub(super) fn verdict_on_the_settings(rig: &mut ButtonRig, address: u8) -> Verdict {
    phone(rig, address).settings_verdict(GENERATION)
}

// BTN-062
#[when(regex = r"^a phone writes settings with the unknown port mode (\d+) to the tag of button (\d+)$")]
async fn phone_writes_nonsense(world: &mut DaliWorld, mode: u8, address: u8) {
    let mut settings = *Settings::DEFAULT.bytes();
    settings[0] = mode;
    phone(rig(world), address).tag().leave_settings(GENERATION, &settings);
}

// BTN-060 BTN-061 BTN-062
#[then(regex = r#"^the phone reads "(\w+)" for the settings of button (\d+)$"#)]
async fn phone_reads(world: &mut DaliWorld, expected: String, address: u8) {
    let expected = match expected.as_str() {
        "accepted" => Verdict::Accepted,
        "refused" => Verdict::Refused,
        "unprotected" => Verdict::Unprotected,
        other => panic!("no verdict is called {other}"),
    };
    assert_eq!(verdict_on_the_settings(rig(world), address), expected);
}

// BTN-064 BTN-065
#[when(regex = r"^a phone sends the firmware to button (\d+) and installs it$")]
async fn phone_installs(world: &mut DaliWorld, address: u8) {
    let rig = rig(world);
    let blocks = rig.firmware.package();
    let mut phone = phone(rig, address);
    phone.open_mailbox(GENERATION);
    phone.send_blocks(&blocks);
    rig.told = Some(phone.install());
    rig.run(RESTART_US);
}

// BTN-064 BTN-065
#[then(regex = r#"^the phone is told "(\w+)"$"#)]
async fn phone_told(world: &mut DaliWorld, expected: String) {
    let expected = if expected == "complete" { Outcome::Complete } else { Outcome::Refused };
    assert_eq!(rig(world).told, Some(expected));
}

// BTN-066
#[when(regex = r"^a phone sends the firmware to button (\d+) while the controller queries it$")]
async fn phone_sends_under_queries(world: &mut DaliWorld, address: u8) {
    let rig = rig(world);
    let blocks = rig.firmware.package();
    let button = rig.at(address);
    let mut phone = Phone::at(&mut rig.bus, button, Some(address));
    phone.open_mailbox(GENERATION);
    phone.send_blocks(&blocks);
    rig.unanswered = Some(phone.unanswered);
}

// BTN-066
#[then("every query is answered")]
async fn queries_answered(world: &mut DaliWorld) {
    assert_eq!(rig(world).unanswered, Some(0));
}
