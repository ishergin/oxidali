use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use dali2rust_platform::http_fetch::{request_bytes, HttpUrl};
use dali2rust_platform::firmware::{
    FirmwareError, FirmwareImageSource, FirmwareSink, FirmwareSlot, FirmwareUpdatePort,
};

const IO_TIMEOUT: Duration = Duration::from_secs(20);

const DEFAULT_HTTP_PORT: u16 = 80;
const MAX_HEAD_BYTES: u64 = 16 * 1024;

#[derive(Debug, PartialEq, Eq)]
struct Target<'a> {
    host: &'a str,
    authority: &'a str,
    port: u16,
    path: String,
}

fn parse_http_url(url: &str) -> Result<Target<'_>, FirmwareError> {
    let url = HttpUrl::parse(url).filter(|url| !url.secure).ok_or(FirmwareError::BadUrl)?;
    let path = if url.resource.starts_with('/') {
        url.resource.to_string()
    } else {
        format!("/{}", url.resource)
    };
    Ok(Target {
        host: url.endpoint.host,
        authority: url.authority,
        port: url.endpoint.port.unwrap_or(DEFAULT_HTTP_PORT),
        path,
    })
}

fn read_response_head(reader: &mut impl BufRead) -> Result<Option<u32>, FirmwareError> {
    let mut head = reader.take(MAX_HEAD_BYTES);
    let mut line = String::new();
    read_line(&mut head, &mut line)?;
    if line.split_whitespace().nth(1) != Some("200") {
        return Err(FirmwareError::Fetch);
    }
    let mut total = None;
    loop {
        read_line(&mut head, &mut line)?;
        if line == "\r\n" {
            return Ok(total);
        }
        let (name, value) = line.split_once(':').ok_or(FirmwareError::Fetch)?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(FirmwareError::Fetch);
        }
        if name.eq_ignore_ascii_case("content-length") {
            if total.is_some() {
                return Err(FirmwareError::Fetch);
            }
            total = Some(super::content_length(value)?);
        }
    }
}

fn read_line(reader: &mut impl BufRead, line: &mut String) -> Result<(), FirmwareError> {
    line.clear();
    reader.read_line(line).map_err(|_| FirmwareError::Fetch)?;
    if !line.ends_with("\r\n") {
        return Err(FirmwareError::Fetch);
    }
    Ok(())
}

#[derive(Debug, Default)]
pub struct HostImageSource;

impl HostImageSource {
    fn connect(target: &Target<'_>) -> Result<TcpStream, FirmwareError> {
        let stream = TcpStream::connect((target.host, target.port))
            .map_err(|_| FirmwareError::Fetch)?;
        stream.set_read_timeout(Some(IO_TIMEOUT)).ok();
        stream.set_write_timeout(Some(IO_TIMEOUT)).ok();
        Ok(stream)
    }

    fn request(stream: &mut TcpStream, target: &Target<'_>) -> Result<(), FirmwareError> {
        let request = request_bytes("GET", target.authority, &target.path, &[]);
        stream.write_all(&request).map_err(|_| FirmwareError::Fetch)
    }
}

impl FirmwareImageSource for HostImageSource {
    fn fetch(&self, url: &str, sink: &mut dyn FirmwareSink) -> Result<(), FirmwareError> {
        let target = parse_http_url(url)?;
        let mut stream = Self::connect(&target)?;
        Self::request(&mut stream, &target)?;
        let mut reader = BufReader::new(stream);
        let total = read_response_head(&mut reader)?;
        super::stream_image(sink, total, |buf| reader.read(buf))
    }
}

#[derive(Debug, Default)]
pub struct SimFirmwarePort {
    written: AtomicU32,
    open: AtomicBool,
    finished: AtomicBool,
    rebooted: AtomicBool,
    marked_valid: AtomicBool,
    reject_image: AtomicBool,
    last_total: Mutex<Option<u32>>,
}

impl SimFirmwarePort {
    pub fn written_bytes(&self) -> u32 {
        self.written.load(Ordering::Relaxed)
    }

    pub fn rebooted(&self) -> bool {
        self.rebooted.load(Ordering::Relaxed)
    }

    pub fn finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }

    pub fn marked_valid(&self) -> bool {
        self.marked_valid.load(Ordering::Relaxed)
    }

    pub fn announced_total(&self) -> Option<u32> {
        *self.last_total.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn reject_next_image(&self) {
        self.reject_image.store(true, Ordering::Relaxed);
    }
}

impl FirmwareUpdatePort for SimFirmwarePort {
    fn slot(&self) -> FirmwareSlot {
        FirmwareSlot::new("host", false, true)
    }

    fn begin(&self, total_bytes: Option<u32>) -> Result<(), FirmwareError> {
        *self.last_total.lock().unwrap_or_else(|e| e.into_inner()) = total_bytes;
        self.written.store(0, Ordering::Relaxed);
        self.finished.store(false, Ordering::Relaxed);
        self.open.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn write(&self, chunk: &[u8]) -> Result<(), FirmwareError> {
        if !self.open.load(Ordering::Relaxed) {
            return Err(FirmwareError::Write);
        }
        self.written.fetch_add(chunk.len() as u32, Ordering::Relaxed);
        Ok(())
    }

    fn finish(&self) -> Result<(), FirmwareError> {
        if !self.open.swap(false, Ordering::Relaxed) {
            return Err(FirmwareError::Write);
        }
        if self.reject_image.swap(false, Ordering::Relaxed) {
            return Err(FirmwareError::InvalidImage);
        }
        self.finished.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn abort(&self) {
        self.open.store(false, Ordering::Relaxed);
    }

    fn mark_valid(&self) -> Result<(), FirmwareError> {
        self.marked_valid.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn reboot(&self) {
        self.rebooted.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_is_split_into_host_port_and_path() {
        let t = parse_http_url("http://192.168.11.9:8080/fw/dali2rust.bin").unwrap();
        assert_eq!((t.host, t.port, t.path.as_str()),
                   ("192.168.11.9", 8080, "/fw/dali2rust.bin"));
        let default_port = parse_http_url("http://host/x.bin").unwrap();
        assert_eq!((default_port.port, default_port.path.as_str()), (80, "/x.bin"));
        assert_eq!(parse_http_url("http://host").unwrap().path, "/");
    }

    #[test]
    fn a_query_without_a_path_still_has_a_request_target() {
        let target = parse_http_url("http://host:1234?fw=1").unwrap();
        assert_eq!(target.path, "/?fw=1");
        assert_eq!(target.authority, "host:1234");
    }

    #[test]
    fn partial_responses_and_malformed_lengths_cannot_start_a_write() {
        for header in [
            "206 Partial Content\r\n", "204 No Content\r\n", "2 bad\r\n",
            "200 OK\r\nContent-Length: -1\r\n",
            "200 OK\r\nContent-Length: 5\r\nContent-Length: 1\r\n",
            "200 OK\r\nTransfer-Encoding: chunked\r\n",
        ] {
            let raw = format!("HTTP/1.1 {header}\r\n");
            assert_eq!(read_response_head(&mut raw.as_bytes()), Err(FirmwareError::Fetch));
        }
    }

    #[test]
    fn https_is_not_pretended_on_the_host() {
        assert_eq!(parse_http_url("https://host/x.bin"), Err(FirmwareError::BadUrl));
    }

    #[test]
    fn a_closed_slot_refuses_writes_and_finishes() {
        let port = SimFirmwarePort::default();
        assert_eq!(port.write(b"x"), Err(FirmwareError::Write));
        assert_eq!(port.finish(), Err(FirmwareError::Write));
        port.begin(Some(4)).unwrap();
        port.write(b"abcd").unwrap();
        port.finish().unwrap();
        assert_eq!(port.written_bytes(), 4);
        assert!(port.finished());
    }
}
