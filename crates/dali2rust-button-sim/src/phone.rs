use crate::bus::Bus;
use crate::controller::Answer;
use crate::tag::{Tag, Verdict};

const LOOK_US: u64 = 5_000;
const PATIENCE_US: u64 = 5_000_000;
const SEND_BLOCK: u8 = 1;
pub const INSTALL: u8 = 2;
pub const QUERY: u8 = 3;
const REPLY_FLAG: u8 = 0x80;
const QUERY_DEVICE_STATUS: u8 = 0x30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Refused,
    Busy,
    Complete,
}

impl Outcome {
    fn from_byte(byte: u8) -> Self {
        match byte {
            1 => Self::Accepted,
            2 => Self::Refused,
            3 => Self::Busy,
            4 => Self::Complete,
            other => panic!("the button never answers {other}"),
        }
    }
}

#[derive(Debug)]
pub struct Phone<'bus> {
    pub bus: &'bus mut Bus,
    button: usize,
    queried: Option<u8>,
    pub unanswered: usize,
}

impl<'bus> Phone<'bus> {
    pub fn at(bus: &'bus mut Bus, button: usize, queried: Option<u8>) -> Self {
        Self { bus, button, queried, unanswered: 0 }
    }

    pub fn tag(&mut self) -> &mut Tag {
        self.bus.buttons[self.button].chip_mut().tag.as_mut().expect("the button carries a tag")
    }

    fn wait<R>(&mut self, mut look: impl FnMut(&mut Tag) -> Option<R>) -> Option<R> {
        let end = self.bus.now + PATIENCE_US;
        while self.bus.now < end {
            if let Some(found) = look(self.tag()) {
                return Some(found);
            }
            self.pass_time();
        }
        None
    }

    fn pass_time(&mut self) {
        let Some(address) = self.queried else {
            self.bus.run_for(LOOK_US);
            return;
        };
        let answer = self.bus.device_query(address, QUERY_DEVICE_STATUS);
        self.unanswered += usize::from(answer == Answer::None);
    }

    pub fn settings_verdict(&mut self, generation: u16) -> Verdict {
        let decided = self.wait(|tag| Some(tag.settings_verdict(generation)).filter(|verdict| *verdict != Verdict::None));
        decided.unwrap_or(Verdict::None)
    }

    pub fn open_mailbox(&mut self, generation: u16) {
        self.tag().request_update(generation);
        let verdict = self.wait(|tag| Some(tag.update_verdict(generation)).filter(|verdict| *verdict != Verdict::None));
        assert_eq!(verdict, Some(Verdict::Accepted), "the button opens its mailbox");
    }

    pub fn exchange(&mut self, message: &[u8]) -> Outcome {
        self.wait(|tag| tag.put_message(message).then_some(())).expect("the mailbox opens");
        let reply = self.wait(Tag::take_reply).expect("the button answers");
        assert_eq!(reply[0], message[0] | REPLY_FLAG);
        Outcome::from_byte(reply[1])
    }

    pub fn insist(&mut self, message: &[u8]) -> Outcome {
        loop {
            let outcome = self.exchange(message);
            if outcome != Outcome::Busy {
                return outcome;
            }
        }
    }

    #[must_use]
    pub fn block_message(number: usize, block: &[u8]) -> Vec<u8> {
        let mut message = vec![SEND_BLOCK];
        message.extend(&(number as u32).to_be_bytes()[1..]);
        message.extend(block);
        message
    }

    pub fn send_blocks(&mut self, blocks: &[Vec<u8>]) {
        for (number, block) in blocks.iter().enumerate() {
            assert_eq!(self.insist(&Self::block_message(number, block)), Outcome::Accepted, "block {number}");
        }
    }

    pub fn install(&mut self) -> Outcome {
        assert_eq!(self.insist(&[INSTALL]), Outcome::Accepted, "the button has every block");
        self.insist(&[QUERY])
    }
}
