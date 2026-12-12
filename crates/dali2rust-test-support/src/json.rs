pub fn nested_json(depth: usize) -> Vec<u8> {
    let mut s = String::from("{\"a\":");
    s.push_str(&"[".repeat(depth - 1));
    s.push('1');
    s.push_str(&"]".repeat(depth - 1));
    s.push('}');
    s.into_bytes()
}
