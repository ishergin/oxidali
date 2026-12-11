pub(crate) fn access_line(method: &str, uri: &str, status: u16, body: &[u8]) -> String {
    if body.is_empty() {
        return format!("HTTP access: {method} {uri} -> {status}");
    }
    format!("HTTP access: {method} {uri} -> {status}; body {} B", body.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_is_logged_by_its_length_never_by_its_bytes() {
        let body = br#"{"broker_password":"hunter2"}"#;
        let line = access_line("PATCH", "/api/v1/settings/home-assistant", 200, body);
        assert_eq!(
            line,
            format!("HTTP access: PATCH /api/v1/settings/home-assistant -> 200; body {} B", body.len())
        );
        assert!(!line.contains("hunter2"), "{line}");
    }

    #[test]
    fn a_request_without_a_body_names_only_the_exchange() {
        assert_eq!(access_line("GET", "/api/v1/health", 200, b""), "HTTP access: GET /api/v1/health -> 200");
    }
}
