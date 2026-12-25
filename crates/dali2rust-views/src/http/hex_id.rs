use core::fmt;

use serde::{Deserialize, Serialize};

const HEX: u32 = 16;
const DIGITS_OF_A_BYTE: usize = 2;
const NOT_AN_ID: &str = "sixteen hexadecimal digits are expected";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct HexId(pub [u8; 8]);

impl fmt::Display for HexId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(out, "{byte:02X}"))
    }
}

impl From<HexId> for String {
    fn from(id: HexId) -> Self {
        id.to_string()
    }
}

impl TryFrom<String> for HexId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let mut id = [0; 8];
        if text.len() != id.len() * DIGITS_OF_A_BYTE || !text.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return Err(NOT_AN_ID);
        }
        for (at, byte) in id.iter_mut().enumerate() {
            let digits = &text[at * DIGITS_OF_A_BYTE..][..DIGITS_OF_A_BYTE];
            *byte = u8::from_str_radix(digits, HEX).map_err(|_| NOT_AN_ID)?;
        }
        Ok(Self(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERIAL: HexId = HexId([0xDB, 0x4B, 0x00, 0x0A, 0x90, 0x13, 0x5C, 0xE8]);

    fn read(text: &str) -> Option<HexId> {
        serde_json::from_value(text.into()).ok()
    }

    #[test]
    fn an_id_is_read_back_from_the_text_it_is_shown_as() {
        assert_eq!(serde_json::to_value(SERIAL).expect("json"), "DB4B000A90135CE8");
        assert_eq!((read("DB4B000A90135CE8"), read("db4b000a90135ce8")), (Some(SERIAL), Some(SERIAL)));
    }

    #[test]
    fn a_text_of_another_length_or_with_another_sign_is_no_id() {
        for text in ["", "DB4B000A90135CE", "DB4B000A90135CE8F", "DB4B000A90135CEG", "+B4B000A90135CE8", "ДДДДДДДД"] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
