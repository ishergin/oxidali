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

pub fn request_refused(method: &str, origin: Option<&str>, host: Option<&str>) -> bool {
    !reads_only(method) && !origin_allowed(origin, host)
}

fn reads_only(method: &str) -> bool {
    method.eq_ignore_ascii_case("GET") || method.eq_ignore_ascii_case("HEAD")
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

    #[test]
    fn a_foreign_page_may_read_but_not_change() {
        let foreign = Some("http://evil.example");
        let host = Some("192.168.13.116");
        assert!(!request_refused("GET", foreign, host));
        assert!(!request_refused("head", foreign, host));
        for method in ["POST", "PUT", "PATCH", "DELETE", "post"] {
            assert!(request_refused(method, foreign, host), "{method}");
        }
    }

    #[test]
    fn clients_that_state_no_origin_and_the_own_page_pass() {
        let host = Some("192.168.13.116");
        assert!(!request_refused("POST", None, host));
        assert!(!request_refused("POST", None, None));
        assert!(!request_refused("PATCH", Some("http://192.168.13.116"), host));
        assert!(request_refused("POST", Some("null"), host));
    }
}
