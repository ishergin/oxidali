use std::net::Ipv6Addr;

const MAX_LABEL: usize = 63;
const MAX_NAME: usize = 253;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Authority<'a> {
    pub host: &'a str,
    pub port: Option<u16>,
}

impl<'a> Authority<'a> {
    pub fn parse(raw: &'a str) -> Option<Self> {
        let (host, suffix) = if let Some(rest) = raw.strip_prefix('[') {
            let (address, suffix) = rest.split_once(']')?;
            address.parse::<Ipv6Addr>().ok()?;
            (address, suffix)
        } else {
            let (name, suffix) = raw.split_at(raw.find(':').unwrap_or(raw.len()));
            if !valid_name(name) {
                return None;
            }
            (name, suffix)
        };
        let port = if suffix.is_empty() { None } else { Some(parse_port(suffix)?) };
        Some(Self { host, port })
    }
}

fn parse_port(suffix: &str) -> Option<u16> {
    let digits = suffix.strip_prefix(':')?;
    if !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u16>().ok().filter(|port| *port != 0)
}

fn valid_name(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    name.len() <= MAX_NAME && name.split('.').all(|label| {
        (1..=MAX_LABEL).contains(&label.len())
            && !label.starts_with('-') && !label.ends_with('-')
            && label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpUrl<'a> {
    pub authority: &'a str,
    pub endpoint: Authority<'a>,
    pub resource: &'a str,
    pub secure: bool,
}

impl<'a> HttpUrl<'a> {
    pub fn parse(url: &'a str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let secure = match scheme {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        if rest.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '#' | '\\')) {
            return None;
        }
        let (authority, resource) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        Some(Self { authority, endpoint: Authority::parse(authority)?, resource, secure })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bracketed_ipv6_and_a_query_survive_parsing() {
        let url = HttpUrl::parse("https://[::1]:8043?image=1").unwrap();
        assert!(url.secure);
        assert_eq!(url.endpoint, Authority { host: "::1", port: Some(8043) });
        assert_eq!(url.resource, "?image=1");
        assert_eq!(url.authority, "[::1]:8043");
    }

    #[test]
    fn a_request_needs_one_host_and_an_optional_nonzero_port() {
        for raw in ["", ":80", "h:0", "h:", "h:+8", "h:65536", "h:80:80", "[bad]", "::1",
                    "a..b", ".a", "-h", "h-", "u@h", "h/x", "h#y", "h?x", "h\n", "h,other"] {
            assert_eq!(Authority::parse(raw), None, "{raw:?}");
        }
    }
}
