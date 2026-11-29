use std::time::{Duration, Instant};

use cucumber::{then, when};
use dali2rust_cluster_runtime::frame::{decode, DatagramBuffer, Frame, Hello};
use dali2rust_platform::cluster_link::MAX_CLUSTER_DATAGRAM_BYTES;

use crate::steps::cluster_steps::{hardware_address, rig};
use crate::DaliWorld;

const HELLO_DEADLINE: Duration = Duration::from_secs(4);

fn face_flag(word: &str) -> bool {
    word == "on"
}

// CLU-351 CLU-352 CLU-353 MQTT-029 MQTT-030 MQTT-031 MQTT-032 MQTT-033 MQTT-034 MQTT-035 MQTT-036 MQTT-037 MQTT-038 MQTT-039 MQTT-040 MQTT-041
#[when(regex = r#"^the board "([0-9a-f:]{17})" says hello with the Home Assistant face (on|off)$"#)]
async fn board_says_face_hello(world: &mut DaliWorld, mac: String, flag: String) {
    let rig = rig(world);
    let mut buffer: Box<DatagramBuffer> = Box::new([0; MAX_CLUSTER_DATAGRAM_BYTES]);
    rig.speaker(hardware_address(&mac)).say(&mut buffer, &Frame::Hello(Hello { ha_face: face_flag(&flag) }));
}

// CLU-350 CLU-351
#[then(regex = r"^the cluster hub should carry a hello from this controller with the Home Assistant face (on|off)$")]
async fn hub_carries_face_hello(world: &mut DaliWorld, flag: String) {
    let rig = rig(world);
    let (mac, wanted) = (rig.mac(), face_flag(&flag));
    let deadline = Instant::now() + HELLO_DEADLINE;
    let found = std::iter::from_fn(|| rig.sent_by_us(deadline.saturating_duration_since(Instant::now()))).any(|sent| {
        decode(&sent.bytes).is_ok_and(|decoded| {
            decoded.header.sender_mac == mac && matches!(decoded.frame, Frame::Hello(hello) if hello.ha_face == wanted)
        })
    });
    assert!(found, "no hello with the face {flag} within {HELLO_DEADLINE:?}");
}
