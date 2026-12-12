#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ErrorAnswer {
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub message: String,
}

#[must_use]
pub fn parse_error_answer(body: &[u8]) -> ErrorAnswer {
    serde_json::from_slice(body).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{parse_error_answer, ErrorAnswer};

    #[test]
    fn an_error_answer_keeps_its_error_and_message_and_anything_else_reads_as_empty() {
        let answer = parse_error_answer(br#"{"error":"conflict","message":"cluster_nonce_taken","extra":1}"#);
        assert_eq!((answer.error.as_str(), answer.message.as_str()), ("conflict", "cluster_nonce_taken"));
        assert_eq!(parse_error_answer(br#"{"error":"not_found"}"#).message, "");
        assert_eq!(parse_error_answer(b"<html>busy</html>"), ErrorAnswer::default());
    }
}
