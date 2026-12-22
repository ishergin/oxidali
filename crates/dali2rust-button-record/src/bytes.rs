#[derive(Debug, Clone, Copy)]
pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub const fn new(rest: &'a [u8]) -> Self {
        Self { rest }
    }

    pub fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (taken, rest) = self.rest.split_first_chunk::<N>()?;
        self.rest = rest;
        Some(*taken)
    }

    pub fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    pub const fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }
}

#[derive(Debug)]
pub struct Writer<'a> {
    room: &'a mut [u8],
    pub used: usize,
}

impl<'a> Writer<'a> {
    pub const fn new(room: &'a mut [u8]) -> Self {
        Self { room, used: 0 }
    }

    pub fn put(&mut self, bytes: &[u8]) -> Option<()> {
        let end = self.used.checked_add(bytes.len())?;
        self.room.get_mut(self.used..end)?.copy_from_slice(bytes);
        self.used = end;
        Some(())
    }

    pub fn set(&mut self, at: usize, byte: u8) {
        if let Some(slot) = self.room.get_mut(at) {
            *slot = byte;
        }
    }
}
