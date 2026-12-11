pub const CROSS_ORIGIN_REFUSED: &str = "cross_origin_refused";

pub const CROSS_ORIGIN_STATUS: u16 = 403;

pub fn origin_allowed(origin: Option<&str>, host: Option<&str>) -> bool {
    let Some(origin) = origin else {
        return true;
    };
    let Some(host) = host else {
        return false;
    };
    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    !scheme.is_empty()
        && !authority.is_empty()
        && !authority.contains('/')
        && authority.eq_ignore_ascii_case(host)
}

pub fn request_refused<'h>(method: &str, header: impl Fn(&'static str) -> Option<&'h str>) -> bool {
    !method.eq_ignore_ascii_case("GET") && !origin_allowed(header("Origin"), header("Host"))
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

    fn headers<'h>(origin: Option<&'h str>, host: Option<&'h str>) -> impl Fn(&'static str) -> Option<&'h str> {
        move |name| if name == "Origin" { origin } else { host }
    }

    #[test]
    fn a_foreign_page_may_read_but_not_change() {
        let foreign = headers(Some("http://evil.example"), Some("192.168.13.116"));
        assert!(!request_refused("GET", &foreign));
        for method in ["POST", "PUT", "PATCH", "DELETE", "post", "OTHER"] {
            assert!(request_refused(method, &foreign), "{method}");
        }
    }

    #[test]
    fn a_read_never_looks_at_its_headers() {
        let untouched = |name: &'static str| -> Option<&'static str> { panic!("{name} read for a GET") };
        assert!(!request_refused("GET", untouched));
    }

    #[test]
    fn clients_that_state_no_origin_and_the_own_page_pass() {
        let host = Some("192.168.13.116");
        assert!(!request_refused("POST", headers(None, host)));
        assert!(!request_refused("POST", headers(None, None)));
        assert!(!request_refused("PATCH", headers(Some("http://192.168.13.116"), host)));
        assert!(request_refused("POST", headers(Some("null"), host)));
    }
}
