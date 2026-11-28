use super::{FetchError, MAX_FETCH_BYTES};

const CRLF: &[u8] = b"\r\n";

const NO_CONTENT: u16 = 204;

const REQUEST_HEAD_RESERVE_BYTES: usize = 256;

pub(super) const PSRAM_FIRST_BYTES: usize = 256;

#[must_use]
pub fn authority_of(base: &str) -> Option<String> {
    let rest = base.strip_prefix("http://")?;
    let authority = rest.split('/').next()?;
    if authority.is_empty() {
        return None;
    }
    Some(if authority.contains(':') {
        authority.to_string()
    } else {
        format!("{authority}:80")
    })
}

#[must_use]
pub fn request_bytes(method: &str, authority: &str, path: &str, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(REQUEST_HEAD_RESERVE_BYTES.max(body.len() + REQUEST_HEAD_RESERVE_BYTES));
    out.extend_from_slice(
        format!("{method} {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\nAccept: */*\r\n").as_bytes(),
    );
    if !body.is_empty() {
        out.extend_from_slice(b"Content-Type: application/json\r\n");
    }
    out.extend_from_slice(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
    out.extend_from_slice(body);
    out
}

pub fn parse_response(raw: &[u8]) -> Result<(u16, Vec<u8>), FetchError> {
    let (code, head, body) = split_response(raw)?;
    let body = match framing_of(head) {
        Framing::Chunked => dechunk(body)?.ok_or(FetchError::Malformed)?,
        Framing::Length(n) => placed(body.get(..n).ok_or(FetchError::Malformed)?),
        Framing::ToEof => placed(body),
    };
    Ok((code, body))
}

fn placed(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len().max(PSRAM_FIRST_BYTES));
    out.extend_from_slice(bytes);
    out
}

fn split_response(raw: &[u8]) -> Result<(u16, &str, &[u8]), FetchError> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(FetchError::Malformed)?;
    let head = core::str::from_utf8(&raw[..split]).map_err(|_| FetchError::Malformed)?;
    let status_line = head.lines().next().ok_or(FetchError::Malformed)?;
    let code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or(FetchError::Malformed)?;
    Ok((code, head, &raw[split + 4..]))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Framing {
    Chunked,
    Length(usize),
    ToEof,
}

fn framing_of(head: &str) -> Framing {
    for line in head.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        if name.eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked")
        {
            return Framing::Chunked;
        }
        if name.eq_ignore_ascii_case("content-length") {
            if let Ok(n) = value.parse() {
                return Framing::Length(n);
            }
        }
    }
    Framing::ToEof
}

fn dechunk(mut body: &[u8]) -> Result<Option<Vec<u8>>, FetchError> {
    let mut out = Vec::with_capacity(body.len().max(PSRAM_FIRST_BYTES));
    loop {
        let Some(line_end) = body.windows(2).position(|w| w == CRLF) else {
            return Ok(None);
        };
        let size_line = body.get(..line_end).and_then(|line| core::str::from_utf8(line).ok());
        let size = size_line.and_then(chunk_size).ok_or(FetchError::Malformed)?;
        body = body.get(line_end + CRLF.len()..).unwrap_or_default();
        if size == 0 {
            return Ok(Some(out));
        }
        let Some((data, rest)) = body.split_at_checked(size) else {
            return Ok(None);
        };
        let Some(after) = rest.strip_prefix(CRLF) else {
            return if rest.len() < CRLF.len() { Ok(None) } else { Err(FetchError::Malformed) };
        };
        out.extend_from_slice(data);
        body = after;
    }
}

fn chunk_size(line: &str) -> Option<usize> {
    let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).ok()?;
    (size <= MAX_FETCH_BYTES).then_some(size)
}

pub(super) fn response_complete(raw: &[u8]) -> bool {
    let Ok((code, head, body)) = split_response(raw) else {
        return false;
    };
    if code == NO_CONTENT {
        return true;
    }
    match framing_of(head) {
        Framing::Chunked => !matches!(dechunk(body), Ok(None)),
        Framing::Length(n) => body.len() >= n,
        Framing::ToEof => false,
    }
}
