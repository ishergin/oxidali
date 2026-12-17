use dali2rust_dali_codec::{
    codec::encode_to_half_bits,
    rx_decode::{RxDecode, SniffedFrame},
};
use dali2rust_dali_phy::{DaliBitbangPhy, RegisterGpio, PHY_TICK_US};
use dali2rust_domain::dali::dev103::{
    event::{decode_event, ButtonEvent, InputEvent},
    frame::ForwardFrame24,
};

fn observe(frame: SniffedFrame, key: u8) {
    let SniffedFrame::Forward24(bytes) = frame else {
        panic!("{frame:?}")
    };
    let Some(InputEvent::Instance { source, info }) =
        decode_event(ForwardFrame24::from_bytes(bytes))
    else {
        panic!()
    };
    assert_eq!(source.instance_number, Some(key));
    assert_eq!(source.short_address, Some(0));
    assert_eq!(ButtonEvent::from_info(info), Some(ButtonEvent::ShortPress));
    println!(
        "PB{} -> PA1 -> Oxidali RX  {:02X?}  instance {key}, short_press",
        12 + key,
        bytes
    );
}

fn receive(samples: &str, key: u8) {
    let (mut set, mut clear, mut input) = (0, 0, 1);
    let gpio = unsafe { RegisterGpio::new(&raw mut set, &raw mut clear, &raw const input, 2, 1) };
    let mut phy = DaliBitbangPhy::new(gpio);
    let mut count = 0;
    for state in samples.trim().bytes() {
        assert!(state == b'0' || state == b'1');
        unsafe {
            std::ptr::write_volatile(&raw mut input, u32::from(state == b'1'));
        }
        phy.tick();
        if let Some(event) = phy.take_completed_rx_event() {
            observe(event.decode_sniffed(), key);
            count += 1;
        }
    }
    assert_eq!(count, 1);
}

fn transmit() {
    let (mut set, mut clear, mut input) = (0, 0, 1);
    let gpio = unsafe { RegisterGpio::new(&raw mut set, &raw mut clear, &raw const input, 2, 1) };
    let mut phy = DaliBitbangPhy::new(gpio);
    for _ in 0..120 {
        phy.tick();
    }
    assert!(phy.start_tx(&encode_to_half_bits(0x01a0, 16)));
    for _ in 0..190 {
        set = 0;
        clear = 0;
        phy.tick();
        if set & 2 != 0 {
            input = 0;
        }
        if clear & 2 != 0 {
            input = 1;
        }
        print!("{input}");
    }
    println!();
}

fn main() {
    assert_eq!(PHY_TICK_US, 104);
    let args: Vec<_> = std::env::args().collect();
    if args.len() == 1 {
        transmit()
    } else {
        receive(
            &std::fs::read_to_string(&args[1]).unwrap(),
            args[2].parse().unwrap(),
        );
    }
}
