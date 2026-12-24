mod authority;
pub use authority::{Authority, HttpUrl};
mod wire;

#[cfg(test)]
mod tests;

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub use wire::{authority_of, parse_response, request_bytes};

pub const MAX_FETCH_BYTES: usize = 64 * 1024;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);

pub const PULL_DEADLINE: Duration = Duration::from_secs(15);

pub const PULL_BOUNDS: FetchBounds = FetchBounds { connect: CONNECT_TIMEOUT, deadline: PULL_DEADLINE };

const READ_CHUNK_BYTES: usize = 2048;

const ENFILE: i32 = 23;

const EMFILE: i32 = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    BadUrl,
    NoSocket,
    Connect(String),
    Transport(String),
    Deadline,
    Status(u16),
    TooLarge,
    Malformed,
}

impl FetchError {
    #[must_use]
    pub const fn reached_peer(&self) -> bool {
        !matches!(self, Self::BadUrl | Self::NoSocket | Self::Connect(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchBounds {
    pub connect: Duration,
    pub deadline: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchRequest<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub body: &'a [u8],
    pub bounds: FetchBounds,
}

impl<'a> FetchRequest<'a> {
    #[must_use]
    pub const fn empty(method: &'a str, path: &'a str, bounds: FetchBounds) -> Self {
        Self { method, path, body: &[], bounds }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

pub trait HttpFetch: Send + Sync {
    fn exchange(&self, base: &str, request: &FetchRequest<'_>) -> Result<FetchResponse, FetchError>;

    fn get(&self, base: &str, path: &str) -> Result<Vec<u8>, FetchError> {
        let answer = self.exchange(base, &FetchRequest::empty("GET", path, PULL_BOUNDS))?;
        if answer.status != 200 {
            return Err(FetchError::Status(answer.status));
        }
        Ok(answer.body)
    }

    fn post(&self, base: &str, path: &str) -> Result<(), FetchError> {
        let answer = self.exchange(base, &FetchRequest::empty("POST", path, PULL_BOUNDS))?;
        if !(200..300).contains(&answer.status) {
            return Err(FetchError::Status(answer.status));
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct TcpHttpFetch;

impl HttpFetch for TcpHttpFetch {
    fn exchange(&self, base: &str, request: &FetchRequest<'_>) -> Result<FetchResponse, FetchError> {
        let clock = Deadline::after(request.bounds.deadline);
        let authority = authority_of(base).ok_or(FetchError::BadUrl)?;
        let mut stream = connect(&authority, request.bounds.connect, &clock)?;
        send(&mut stream, &request_bytes(request.method, &authority, request.path, request.body), &clock)?;
        let (status, body) = parse_response(&read_capped(&mut stream, &clock)?)?;
        Ok(FetchResponse { status, body })
    }
}

struct Deadline(Instant);

impl Deadline {
    fn after(bound: Duration) -> Self {
        Self(Instant::now() + bound)
    }

    fn left(&self) -> Option<Duration> {
        self.0.checked_duration_since(Instant::now()).filter(|left| !left.is_zero())
    }
}

fn connect(authority: &str, bound: Duration, clock: &Deadline) -> Result<TcpStream, FetchError> {
    let addr = resolve(authority)?;
    let wait = clock.left().ok_or_else(|| FetchError::Connect("no time left to connect".into()))?;
    TcpStream::connect_timeout(&addr, wait.min(bound)).map_err(|e| connect_error(&e))
}

fn resolve(authority: &str) -> Result<SocketAddr, FetchError> {
    if let Ok(addr) = authority.parse::<SocketAddr>() {
        return Ok(addr);
    }
    let mut addrs = authority.to_socket_addrs().map_err(|e| FetchError::Connect(e.to_string()))?;
    addrs.next().ok_or_else(|| FetchError::Connect("the name has no address".into()))
}

#[must_use]
pub fn connect_error(error: &io::Error) -> FetchError {
    match error.raw_os_error() {
        Some(ENFILE | EMFILE) => FetchError::NoSocket,
        _ => FetchError::Connect(error.to_string()),
    }
}

fn after_connect(error: &io::Error) -> FetchError {
    if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) {
        FetchError::Deadline
    } else {
        FetchError::Transport(error.to_string())
    }
}

fn send(stream: &mut TcpStream, bytes: &[u8], clock: &Deadline) -> Result<(), FetchError> {
    let mut rest = bytes;
    while !rest.is_empty() {
        let left = clock.left().ok_or(FetchError::Deadline)?;
        stream.set_write_timeout(Some(left)).map_err(|e| after_connect(&e))?;
        let written = stream.write(rest).map_err(|e| after_connect(&e))?;
        if written == 0 {
            return Err(FetchError::Transport("the peer closed before the request was sent".into()));
        }
        rest = rest.get(written..).unwrap_or_default();
    }
    Ok(())
}

fn read_capped(stream: &mut TcpStream, clock: &Deadline) -> Result<Vec<u8>, FetchError> {
    let mut out = Vec::with_capacity(READ_CHUNK_BYTES);
    loop {
        let left = clock.left().ok_or(FetchError::Deadline)?;
        stream.set_read_timeout(Some(left)).map_err(|e| after_connect(&e))?;
        let held = out.len();
        out.resize(held + READ_CHUNK_BYTES, 0);
        let read = stream.read(&mut out[held..]).map_err(|e| after_connect(&e))?;
        out.truncate(held + read);
        if read == 0 {
            return Ok(out);
        }
        if out.len() > MAX_FETCH_BYTES {
            return Err(FetchError::TooLarge);
        }
        if wire::response_complete(&out) {
            return Ok(out);
        }
    }
}

#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::default();
    crc.update(bytes);
    crc.value()
}

const CRC32_START: u32 = 0xFFFF_FFFF;
const CRC32_POLYNOMIAL: u32 = 0xEDB8_8320;

#[derive(Debug, Clone, Copy)]
pub struct Crc32(u32);

impl Default for Crc32 {
    fn default() -> Self {
        Self(CRC32_START)
    }
}

impl Crc32 {
    pub fn update(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u32::from(*byte);
            for _ in 0..8 {
                let mask = (self.0 & 1).wrapping_neg();
                self.0 = (self.0 >> 1) ^ (CRC32_POLYNOMIAL & mask);
            }
        }
    }

    #[must_use]
    pub fn value(self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod crc_tests {
    use super::crc32;

    #[test]
    fn the_known_vector_holds() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn an_empty_input_is_zero() {
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn a_same_length_edit_changes_it() {
        assert_ne!(crc32(b"level=10"), crc32(b"level=20"));
    }
}
