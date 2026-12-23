const GEAR_INITIALISE: u8 = 0xA5;
const GEAR_RANDOMISE: u8 = 0xA7;
const GEAR_PROGRAM_SHORT_ADDRESS: u8 = 0xB7;
const GEAR_SET_SHORT_ADDRESS: u8 = 0x80;
const FIRST_SPECIAL: u8 = 0xA0;
const LAST_SPECIAL: u8 = 0xFB;

const DEVICE_SPECIAL: u8 = 0xC1;
const DEVICE_INITIALISE: u8 = 0x01;
const DEVICE_RANDOMISE: u8 = 0x02;
const DEVICE_PROGRAM_SHORT_ADDRESS: u8 = 0x08;
const DEVICE_LEVEL: u8 = 0xFE;
const DEVICE_SET_SHORT_ADDRESS: u8 = 0x14;
const DEVICE_START_QUIESCENT: u8 = 0x1D;

// IEC 62386-102 Table 15, Table 16
#[must_use]
pub const fn endangers_the_gear(frame: u16) -> bool {
    let [address, opcode] = frame.to_be_bytes();
    match address {
        GEAR_INITIALISE | GEAR_RANDOMISE | GEAR_PROGRAM_SHORT_ADDRESS => true,
        FIRST_SPECIAL..=LAST_SPECIAL => false,
        _ => address & 1 == 1 && opcode == GEAR_SET_SHORT_ADDRESS,
    }
}

// IEC 62386-103 Table 21, Table 22
#[must_use]
pub const fn endangers_the_devices(frame: [u8; 3]) -> bool {
    match frame {
        [DEVICE_SPECIAL, DEVICE_INITIALISE | DEVICE_RANDOMISE | DEVICE_PROGRAM_SHORT_ADDRESS, _] => true,
        [DEVICE_SPECIAL, ..] => false,
        [address, DEVICE_LEVEL, DEVICE_SET_SHORT_ADDRESS | DEVICE_START_QUIESCENT] => address & 1 == 1,
        _ => false,
    }
}
