use dali2rust_button_record::bank::crc16;
use dali2rust_button_record::settings::SETTINGS_BYTES;

pub(super) const SETTINGS_AREA: u16 = 0x0200;
pub(super) const REQUEST_AREA: u16 = 0x0300;
pub(super) const STATUS_AREA: u16 = 0x0310;
pub(super) const DYNAMIC_AREA: u16 = 0x2000;
pub(super) const FIELD_REGISTER: u16 = 0x2002;
pub(super) const RF_REGISTER: u16 = 0x2003;
pub(super) const SESSION_REGISTER: u16 = 0x2004;
pub(super) const MAILBOX_REGISTER: u16 = 0x2006;
pub(super) const MAILBOX: u16 = 0x2008;
pub const SYSTEM_AREA: u16 = 0x8000;
pub(super) const PASSWORD_AREA: u16 = SYSTEM_AREA | 0x0900;

pub(super) const HEAD_BYTES: usize = 8;
pub(super) const GENERATION: usize = 6;
pub(super) const GENERATION_BYTES: usize = 2;
pub(super) const CRC_BYTES: usize = 2;
pub(super) const KEY_BYTES: usize = GENERATION_BYTES + CRC_BYTES;
pub(super) const SETTINGS_RECORD: usize = HEAD_BYTES + SETTINGS_BYTES + CRC_BYTES;
pub(super) const STATUS_BYTES: usize = 16;
pub(super) const STATUS_BODY: usize = STATUS_BYTES - HEAD_BYTES - CRC_BYTES;
pub(super) const ROWS_BYTES: usize = STORED_STATUS + STATUS_BYTES;
pub(super) const STORED_STATUS: usize = (STATUS_AREA - REQUEST_AREA) as usize;
pub(super) const SETTINGS_KIND: u8 = b'S';
pub(super) const REQUEST_KIND: u8 = b'U';
pub(super) const STATUS_KIND: u8 = b'R';

const FORMAT_VERSION: u8 = 1;

pub(super) const fn head(kind: u8, length: usize) -> [u8; GENERATION] {
    [b'D', b'B', b'4', kind, FORMAT_VERSION, length as u8]
}

pub(super) fn is_valid(record: &[u8], kind: u8, length: usize) -> bool {
    let parts = record.split_at_checked(HEAD_BYTES + length);
    parts.is_some_and(|(sealed, rest)| {
        sealed.starts_with(&head(kind, length)) && rest.starts_with(&crc16(sealed).to_be_bytes())
    })
}

pub(super) fn copy(to: &mut [u8], from: &[u8]) {
    for (to, from) in to.iter_mut().zip(from) {
        *to = *from;
    }
}
