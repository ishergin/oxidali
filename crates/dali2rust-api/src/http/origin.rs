use std::net::IpAddr;

use dali2rust_platform::http_fetch::Authority;

pub const CROSS_ORIGIN_REFUSED: &str = "cross_origin_refused";

pub const CROSS_ORIGIN_STATUS: u16 = 403;

#[derive(Clone, Copy)]
pub struct ControllerHost<'a> {
    address: Option<IpAddr>,
    name: Option<&'a str>,
}

impl<'a> ControllerHost<'a> {
    pub fn ethernet(address: Option<[u8; 4]>, name: Option<&'a str>) -> Self {
        Self { address: address.map(IpAddr::from), name }
    }

    pub fn listener(address: IpAddr) -> Self {
        let address = address.to_canonical();
        let name = address.is_loopback().then_some("localhost");
        Self { address: (!address.is_unspecified()).then_some(address), name }
    }

    fn owns(self, authority: &str) -> bool {
        let Some(endpoint) = Authority::parse(authority) else {
            return false;
        };
        let host = endpoint.host.strip_suffix('.').unwrap_or(endpoint.host);
        if let Ok(ip) = host.parse::<IpAddr>() {
            return self.address == Some(ip.to_canonical());
        }
        self.name.is_some_and(|name| {
            host.eq_ignore_ascii_case(name)
                || host.rsplit_once('.').is_some_and(|(base, suffix)| {
                    base.eq_ignore_ascii_case(name) && suffix.eq_ignore_ascii_case("local")
                })
        })
    }

    pub fn request_refused<'h>(self, method: &str, header: impl Fn(&'static str) -> Option<&'h str>) -> bool {
        let host = header("Host");
        !host.is_some_and(|value| self.owns(value))
            || (!method.eq_ignore_ascii_case("GET") && !origin_allowed(header("Origin"), host))
    }

    pub fn upgrade_allowed(self, origin: Option<&str>, host: Option<&str>) -> bool {
        host.is_some_and(|value| self.owns(value)) && origin_allowed(origin, host)
    }
}

fn origin_allowed(origin: Option<&str>, host: Option<&str>) -> bool {
    let Some(origin) = origin else {
        return true;
    };
    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    matches!(scheme, "http" | "https")
        && !authority.is_empty()
        && !authority.contains('/')
        && host.is_some_and(|value| authority.eq_ignore_ascii_case(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_is_checked_only_when_the_client_states_one() {
        assert!(origin_allowed(None, Some("192.168.11.41")));
        assert!(origin_allowed(None, None));
        assert!(origin_allowed(Some("http://192.168.11.41"), Some("192.168.11.41")));
        assert!(origin_allowed(Some("https://dali.local:8443"), Some("dali.local:8443")));
        assert!(origin_allowed(Some("http://DALI.local"), Some("dali.local")));
        assert!(!origin_allowed(Some("http://evil.example"), Some("dali.local")));
        assert!(!origin_allowed(Some("null"), Some("dali.local")));
        assert!(!origin_allowed(Some("http://dali.local"), None));
        assert!(!origin_allowed(Some("http://evil//dali.local"), Some("dali.local")));
        assert!(!origin_allowed(Some("http://evil.example/dali.local"), Some("dali.local")));
        assert!(!origin_allowed(Some("dali.local"), Some("dali.local")));
    }

    fn controller() -> ControllerHost<'static> {
        ControllerHost::ethernet(Some([192, 168, 13, 116]), Some("dali-010203"))
    }

    fn headers<'h>(origin: Option<&'h str>, host: Option<&'h str>) -> impl Fn(&'static str) -> Option<&'h str> {
        move |name| if name == "Origin" { origin } else { host }
    }

    #[test]
    fn a_foreign_page_may_read_but_not_change() {
        let foreign = headers(Some("http://evil.example"), Some("192.168.13.116"));
        assert!(!controller().request_refused("GET", &foreign));
        for method in ["POST", "PUT", "PATCH", "DELETE", "post", "OTHER"] {
            assert!(controller().request_refused(method, &foreign), "{method}");
        }
    }

    #[test]
    fn reads_check_the_host_even_without_an_origin() {
        for host in [None, Some("other.invalid"), Some("192.168.13.115"), Some("dali-010203:0")] {
            assert!(controller().request_refused("GET", headers(None, host)));
            assert!(!controller().upgrade_allowed(None, host));
        }
    }

    #[test]
    fn controller_addresses_work_for_both_protocols() {
        for host in ["192.168.13.116", "DALI-010203", "dali-010203.LOCAL:80", "dali-010203.local."] {
            let origin = format!("http://{host}");
            assert!(!controller().request_refused("POST", headers(Some(&origin), Some(host))));
            assert!(controller().upgrade_allowed(Some(&origin), Some(host)));
        }
        for origin in ["http://dali-010203:81", "file://dali-010203", "null"] {
            assert!(!controller().upgrade_allowed(Some(origin), Some("dali-010203")));
        }
    }

    #[test]
    fn an_unassigned_interface_never_trusts_an_ip_literal() {
        let pending = ControllerHost::ethernet(None, Some("dali-010203"));
        assert!(!pending.upgrade_allowed(None, Some("192.168.13.116")));
        assert!(!pending.upgrade_allowed(None, Some("localhost")));
        assert!(pending.upgrade_allowed(None, Some("dali-010203")));
    }

    #[test]
    fn a_dual_stack_listener_recognizes_ipv4_loopback() {
        let local = ControllerHost::listener("::ffff:127.0.0.1".parse().unwrap());
        assert!(local.upgrade_allowed(None, Some("127.0.0.1")));
        assert!(local.upgrade_allowed(None, Some("localhost")));
        assert!(!local.upgrade_allowed(None, Some("192.0.2.1")));
    }

    #[test]
    fn clients_that_state_no_origin_and_the_own_page_pass() {
        let host = Some("192.168.13.116");
        assert!(!controller().request_refused("POST", headers(None, host)));
        assert!(controller().request_refused("POST", headers(None, None)));
        assert!(!controller().request_refused("PATCH", headers(Some("http://192.168.13.116"), host)));
        assert!(controller().request_refused("POST", headers(Some("null"), host)));
    }
}
