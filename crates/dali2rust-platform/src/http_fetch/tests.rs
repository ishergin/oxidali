use std::io::{Read, Write};
use std::time::{Duration, Instant};

use super::wire::response_complete;
use super::*;

const KEPT_OPEN_RETURNS_WITHIN: Duration = Duration::from_secs(2);

#[test]
fn an_origin_without_a_port_gets_the_default() {
    assert_eq!(authority_of("http://10.0.0.5"), Some("10.0.0.5:80".into()));
    assert_eq!(
        authority_of("http://10.0.0.5:8080"),
        Some("10.0.0.5:8080".into())
    );
}

#[test]
fn a_path_on_the_origin_is_dropped_rather_than_joined() {
    assert_eq!(
        authority_of("http://host:8080/api"),
        Some("host:8080".into())
    );
}

#[test]
fn anything_but_plain_http_is_refused() {
    assert_eq!(authority_of("https://host"), None);
    assert_eq!(authority_of("host:80"), None);
    assert_eq!(authority_of("http://"), None);
}

#[test]
fn the_request_names_the_host_because_http_1_1_requires_it() {
    let req = String::from_utf8(request_bytes("GET", "h:80", "/api/v1/x", b"")).expect("utf8");
    assert!(req.starts_with("GET /api/v1/x HTTP/1.1\r\n"));
    assert!(req.contains("Host: h:80\r\n"));
    assert!(req.contains("Connection: close\r\n"));
}

#[test]
fn a_body_is_whatever_follows_the_blank_line() {
    let raw = b"HTTP/1.1 200 OK\r\nContent-Type: x\r\n\r\nbytes\r\nmore";
    let (code, body) = parse_response(raw).expect("parse");
    assert_eq!(code, 200);
    assert_eq!(body, b"bytes\r\nmore");
}

#[test]
fn a_chunked_body_is_reassembled_and_the_sizes_are_not_in_it() {
    let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
                4\r\n[{\"n\r\n5;ext=1\r\n\":1}]\r\n0\r\n\r\n";
    let (code, body) = parse_response(raw).expect("parse");
    assert_eq!(code, 200);
    assert_eq!(body, b"[{\"n\":1}]");
    assert!(response_complete(raw));
}

#[test]
fn a_chunked_body_still_arriving_is_incomplete_not_malformed() {
    let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nab";
    assert!(!response_complete(raw));
    assert_eq!(parse_response(raw), Err(FetchError::Malformed));
}

#[test]
fn a_chunk_whose_data_is_not_followed_by_crlf_is_malformed() {
    let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nabXX0\r\n\r\n";
    assert_eq!(parse_response(raw), Err(FetchError::Malformed));
    assert!(response_complete(raw));
}

#[test]
fn a_chunk_size_past_the_fetch_bound_is_malformed_and_ends_the_read() {
    for size in ["ffffffffffffffff", "fffffffe", "10001"] {
        let raw = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{size}\r\nab");
        assert_eq!(parse_response(raw.as_bytes()), Err(FetchError::Malformed), "{size}");
        assert!(response_complete(raw.as_bytes()), "{size}");
    }
}

#[test]
fn a_chunk_cut_inside_its_closing_crlf_is_still_arriving() {
    let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r";
    assert!(!response_complete(raw));
}

#[test]
fn a_content_length_frames_the_body_and_ends_the_read() {
    let raw = b"HTTP/1.1 200 OK\r\ncontent-length: 3\r\n\r\nabc";
    assert_eq!(parse_response(raw).expect("parse").1, b"abc");
    assert!(response_complete(raw));
    assert!(!response_complete(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nab"));
}

#[test]
fn a_body_with_neither_header_ends_with_the_socket() {
    let raw = b"HTTP/1.1 200 OK\r\nContent-Type: x\r\n\r\nbytes";
    assert!(!response_complete(raw));
    assert_eq!(parse_response(raw).expect("parse").1, b"bytes");
}

#[test]
fn an_empty_body_is_a_body() {
    let (code, body) = parse_response(b"HTTP/1.1 204 No Content\r\n\r\n").expect("parse");
    assert_eq!(code, 204);
    assert!(body.is_empty());
}

#[test]
fn headers_that_never_end_are_malformed_rather_than_a_body() {
    assert_eq!(
        parse_response(b"HTTP/1.1 200 OK\r\nX: y"),
        Err(FetchError::Malformed)
    );
}

#[test]
fn a_status_line_without_a_code_is_malformed() {
    assert_eq!(parse_response(b"garbage\r\n\r\n"), Err(FetchError::Malformed));
}

fn serve_once(
    response: impl AsRef<[u8]> + Send + 'static,
) -> (String, std::thread::JoinHandle<Vec<u8>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let handle = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept");
        let mut request = [0u8; 512];
        let read = socket.read(&mut request).expect("read request");
        let _ = socket.write_all(response.as_ref());
        drop(socket);
        request[..read].to_vec()
    });
    (base, handle)
}

fn answer_with_body(head: &str, body_len: usize) -> Vec<u8> {
    let mut response = head.as_bytes().to_vec();
    response.extend((0..body_len).map(|i| b'a' + u8::try_from(i % 26).expect("letter")));
    response
}

#[test]
fn a_body_longer_than_one_read_arrives_whole_and_in_order() {
    let len = 3 * READ_CHUNK_BYTES + 17;
    let response = answer_with_body(&format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\n\r\n"), len);
    let expected = response[response.len() - len..].to_vec();
    let (base, server) = serve_once(response);
    assert_eq!(TcpHttpFetch.get(&base, "/api/v1/config/slices/a0%2Fgroups"), Ok(expected));
    let _ = server.join();
}

#[test]
fn a_body_past_the_cap_is_too_large_rather_than_truncated() {
    let (base, server) = serve_once(answer_with_body("HTTP/1.1 200 OK\r\n\r\n", MAX_FETCH_BYTES + 1));
    assert_eq!(
        TcpHttpFetch.get(&base, "/api/v1/config/slices/a0%2Fgroups"),
        Err(FetchError::TooLarge)
    );
    let _ = server.join();
}

#[test]
fn a_real_socket_round_trip_sends_the_path_and_returns_the_body() {
    let (base, server) = serve_once(b"HTTP/1.1 200 OK\r\nContent-Type: x\r\n\r\nSLICEBYTES");
    let body = TcpHttpFetch
        .get(&base, "/api/v1/config/slices/groups_a0")
        .expect("fetch");
    assert_eq!(body, b"SLICEBYTES");
    let request = String::from_utf8(server.join().expect("server")).expect("utf8");
    assert!(
        request.starts_with("GET /api/v1/config/slices/groups_a0 HTTP/1.1\r\n"),
        "request was {request:?}"
    );
}

#[test]
fn a_chunked_answer_on_a_socket_the_server_keeps_open_still_returns() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept");
        let mut request = [0u8; 512];
        let _ = socket.read(&mut request).expect("read request");
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n[1,\r\n2\r\n2]\r\n0\r\n\r\n")
            .expect("write");
        let mut sink = [0u8; 16];
        while socket.read(&mut sink).map(|n| n > 0).unwrap_or(false) {}
    });
    let started = std::time::Instant::now();
    let body = TcpHttpFetch.get(&base, "/api/v1/config/slices").expect("fetch");
    assert_eq!(body, b"[1,2]");
    assert!(
        started.elapsed() < KEPT_OPEN_RETURNS_WITHIN,
        "the read waited for a close instead of ending on the terminator"
    );
    let _ = server.join();
}

#[test]
fn a_post_names_its_method_and_an_empty_body() {
    let (base, server) = serve_once(b"HTTP/1.1 204 No Content\r\n\r\n");
    TcpHttpFetch
        .post(&base, "/api/v1/redundancy/config-changed")
        .expect("post");
    let request = String::from_utf8(server.join().expect("server")).expect("utf8");
    assert!(
        request.starts_with("POST /api/v1/redundancy/config-changed HTTP/1.1\r\n"),
        "request was {request:?}"
    );
    assert!(request.contains("Content-Length: 0\r\n"), "request was {request:?}");
}

#[test]
fn a_no_content_answer_ends_the_read_on_a_socket_the_server_keeps_open() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept");
        let mut request = [0u8; 512];
        let _ = socket.read(&mut request).expect("read request");
        socket.write_all(b"HTTP/1.1 204 No Content\r\n\r\n").expect("write");
        let mut sink = [0u8; 16];
        while socket.read(&mut sink).map(|n| n > 0).unwrap_or(false) {}
    });
    let started = std::time::Instant::now();
    TcpHttpFetch.post(&base, "/api/v1/redundancy/config-changed").expect("post");
    assert!(
        started.elapsed() < KEPT_OPEN_RETURNS_WITHIN,
        "the read waited for a close instead of ending on the empty answer"
    );
    let _ = server.join();
}

#[test]
fn a_post_the_peer_refuses_is_a_status_error() {
    let (base, server) = serve_once(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
    assert_eq!(
        TcpHttpFetch.post(&base, "/api/v1/redundancy/config-changed"),
        Err(FetchError::Status(404))
    );
    let _ = server.join();
}

#[test]
fn a_peer_that_answers_anything_but_200_is_a_status_error() {
    let (base, server) = serve_once(b"HTTP/1.1 404 Not Found\r\n\r\nnot_found");
    assert_eq!(
        TcpHttpFetch.get(&base, "/api/v1/config/slices/nope"),
        Err(FetchError::Status(404))
    );
    let _ = server.join();
}

#[test]
fn a_peer_that_is_not_listening_is_a_connect_error_and_nothing_was_sent() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.local_addr().expect("addr").port()
    };
    let base = format!("http://127.0.0.1:{port}");
    assert!(matches!(
        TcpHttpFetch.get(&base, "/api/v1/config/slices"),
        Err(error @ FetchError::Connect(_)) if !error.reached_peer()
    ));
}

const QUICK: FetchBounds = FetchBounds { connect: Duration::from_millis(300), deadline: Duration::from_millis(400) };

fn put(path: &'static str, body: &'static [u8]) -> FetchRequest<'static> {
    FetchRequest { method: "PUT", path, body, bounds: QUICK }
}

#[test]
fn a_request_with_a_body_states_its_length_and_type_and_carries_it() {
    let (base, peer) = serve_once("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
    let answer = TcpHttpFetch
        .exchange(&base, &put("/api/v1/cluster/parts", b"{\"record\":4}"))
        .expect("exchange");
    assert_eq!(answer, FetchResponse { status: 200, body: b"{}".to_vec() });
    let request = String::from_utf8(peer.join().expect("peer")).expect("utf8");
    assert!(request.starts_with("PUT /api/v1/cluster/parts HTTP/1.1\r\n"), "{request}");
    assert!(request.contains("Content-Type: application/json\r\n"), "{request}");
    assert!(request.contains("Content-Length: 12\r\n"), "{request}");
    assert!(request.ends_with("\r\n\r\n{\"record\":4}"), "{request}");
}

#[test]
fn a_refusal_keeps_its_status_and_its_body() {
    let (base, _peer) = serve_once(
        "HTTP/1.1 409 Conflict\r\nContent-Length: 30\r\n\r\n{\"error\":\"cluster_part_taken\"}",
    );
    let answer = TcpHttpFetch.exchange(&base, &put("/x", b"{}")).expect("exchange");
    assert_eq!(answer.status, 409);
    assert_eq!(answer.body, b"{\"error\":\"cluster_part_taken\"}");
}

#[test]
fn a_peer_that_accepts_and_never_answers_ends_at_the_deadline_not_later() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let held = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept");
        let mut sink = [0u8; 512];
        let _ = socket.read(&mut sink);
        // sleep-ok: the fake peer holds the socket past the client's deadline
        std::thread::sleep(Duration::from_millis(1500));
        drop(socket);
    });
    let started = Instant::now();
    let outcome = TcpHttpFetch.exchange(&base, &put("/x", b"{}"));
    let took = started.elapsed();
    assert!(matches!(&outcome, Err(error @ FetchError::Deadline) if error.reached_peer()), "{outcome:?}");
    assert!(took < Duration::from_millis(1000), "took {took:?}");
    held.join().expect("peer");
}

#[test]
fn a_peer_that_trickles_bytes_still_ends_at_the_total_deadline() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let held = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept");
        let mut sink = [0u8; 512];
        let _ = socket.read(&mut sink);
        let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 64\r\n\r\n");
        for _ in 0..12 {
            // sleep-ok: the fake peer trickles one byte per tick
            std::thread::sleep(Duration::from_millis(100));
            if socket.write_all(b"a").is_err() {
                break;
            }
        }
    });
    let started = Instant::now();
    let outcome = TcpHttpFetch.exchange(&base, &put("/x", b"{}"));
    let took = started.elapsed();
    assert_eq!(outcome, Err(FetchError::Deadline));
    assert!(took < Duration::from_millis(900), "took {took:?}");
    held.join().expect("peer");
}

#[test]
fn running_out_of_sockets_is_its_own_outcome() {
    for code in [23, 24] {
        let error = std::io::Error::from_raw_os_error(code);
        assert_eq!(connect_error(&error), FetchError::NoSocket);
        assert!(!FetchError::NoSocket.reached_peer());
    }
    assert!(matches!(
        connect_error(&std::io::Error::from(std::io::ErrorKind::ConnectionRefused)),
        FetchError::Connect(_)
    ));
}

const NEVER_ROUTED: &str = "http://192.0.2.1:80";

#[test]
fn a_connect_that_never_completes_ends_at_the_connect_bound() {
    let bounds = FetchBounds { connect: Duration::from_millis(300), deadline: Duration::from_secs(3) };
    let started = Instant::now();
    let outcome = TcpHttpFetch.exchange(NEVER_ROUTED, &FetchRequest::empty("GET", "/", bounds));
    let took = started.elapsed();
    assert!(matches!(&outcome, Err(error @ FetchError::Connect(_)) if !error.reached_peer()), "{outcome:?}");
    assert!(took < Duration::from_millis(1000), "took {took:?}");
}
