use super::handler::ApiHandler;
use dali2rust_views::http::types::{HttpMethod, HttpResponse, RouteRegisterError};
use std::collections::HashMap;

pub const MAX_REQUEST_BODY_BYTES: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyRefusal {
    TooLarge,
    Incomplete,
}

impl BodyRefusal {
    pub const fn status(self) -> u16 {
        match self {
            Self::TooLarge => 413,
            Self::Incomplete => 400,
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::TooLarge => "payload_too_large",
            Self::Incomplete => "incomplete_body",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestBody {
    Json,
    Raw,
}

pub struct RouteSpec {
    pub method: HttpMethod,
    pub path: &'static str,
    pub handler: Box<dyn ApiHandler>,
    pub body: RequestBody,
    pub writes: Writes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Writes {
    ThisController,
    ThePair,
    ThePairWhenNaming(&'static str),
}

struct Route {
    handler: Box<dyn ApiHandler>,
    body: RequestBody,
    writes: Writes,
}

impl RouteSpec {
    pub fn new(method: HttpMethod, path: &'static str, handler: Box<dyn ApiHandler>) -> Self {
        Self {
            method,
            path,
            handler,
            body: RequestBody::Json,
            writes: Writes::ThisController,
        }
    }

    pub fn writing_the_pair(mut self) -> Self {
        self.writes = Writes::ThePair;
        self
    }

    pub fn writing_the_pair_when_naming(mut self, field: &'static str) -> Self {
        self.writes = Writes::ThePairWhenNaming(field);
        self
    }

    pub fn raw_body(mut self) -> Self {
        self.body = RequestBody::Raw;
        self
    }

    pub fn get(path: &'static str, handler: Box<dyn ApiHandler>) -> Self {
        Self::new(HttpMethod::Get, path, handler)
    }

    pub fn post(path: &'static str, handler: Box<dyn ApiHandler>) -> Self {
        Self::new(HttpMethod::Post, path, handler)
    }

    pub fn patch(path: &'static str, handler: Box<dyn ApiHandler>) -> Self {
        Self::new(HttpMethod::Patch, path, handler)
    }

    pub fn put(path: &'static str, handler: Box<dyn ApiHandler>) -> Self {
        Self::new(HttpMethod::Put, path, handler)
    }

    pub fn delete(path: &'static str, handler: Box<dyn ApiHandler>) -> Self {
        Self::new(HttpMethod::Delete, path, handler)
    }
}

pub struct Router {
    routers: HashMap<HttpMethod, matchit::Router<Route>>,
    role: Option<std::sync::Arc<dyn dali2rust_views::http::role::ControllerRolePort>>,
    unwired: Vec<(HttpMethod, &'static str)>,
}

impl Router {
    pub fn new() -> Self {
        Self {
            routers: HashMap::new(),
            role: None,
            unwired: Vec::new(),
        }
    }

    pub fn unwired_routes(&self) -> &[(HttpMethod, &'static str)] {
        &self.unwired
    }

    pub(crate) fn note_unwired(&mut self, method: HttpMethod, path: &'static str) {
        self.unwired.push((method, path));
    }

    pub fn with_role_port(
        mut self,
        role: std::sync::Arc<dyn dali2rust_views::http::role::ControllerRolePort>,
    ) -> Self {
        self.role = Some(role);
        self
    }

    pub fn refuse_body(&self, refusal: BodyRefusal) -> HttpResponse {
        self.stamped(crate::http::handlers::common::json_err(refusal.status(), refusal.code()))
    }

    pub fn refuse_cross_origin(&self) -> HttpResponse {
        self.stamped(crate::http::handlers::common::json_err(
            crate::http::origin::CROSS_ORIGIN_STATUS,
            crate::http::origin::CROSS_ORIGIN_REFUSED,
        ))
    }

    fn stamped(&self, mut response: HttpResponse) -> HttpResponse {
        if let Some(role) = self.role.as_ref() {
            response.extra_headers =
                dali2rust_views::http::role::stamped_headers(response.extra_headers, role.as_ref());
        }
        response
    }

    fn would_be_overwritten(&self, writes: Writes, body: &[u8]) -> bool {
        let shared = match writes {
            Writes::ThisController => false,
            Writes::ThePair => true,
            Writes::ThePairWhenNaming(field) => names(body, field),
        };
        shared && self.role.as_ref().is_some_and(|role| role.takes_configuration_from_its_peer())
    }

    fn router_for(&mut self, method: HttpMethod) -> &mut matchit::Router<Route> {
        self.routers.entry(method).or_default()
    }

    pub fn register(&mut self, spec: RouteSpec) -> Result<(), RouteRegisterError> {
        let router = self.router_for(spec.method);
        let route = Route {
            handler: spec.handler,
            body: spec.body,
            writes: spec.writes,
        };
        router
            .insert(spec.path, route)
            .map_err(|e| RouteRegisterError(e.to_string()))?;
        Ok(())
    }

    pub fn dispatch(&self, method: &str, uri: &str, body: &[u8]) -> HttpResponse {
        let (path, query) = match uri.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (uri, None),
        };
        let http_method = HttpMethod::from_str(method);
        match self.routers.get(&http_method) {
            Some(router) => match router.at(path) {
                Ok(m) => {
                    let mut params: HashMap<String, String> =
                        query.map(parse_query).unwrap_or_default();
                    params.extend(
                        m.params
                            .iter()
                            .map(|(k, v)| (k.to_string(), percent_decode_path(v))),
                    );
                    if self.would_be_overwritten(m.value.writes, body) {
                        return self.stamped(crate::http::handlers::common::standby_refusal());
                    }
                    self.stamped(m.value.handle(method, path, body, &params))
                }
                Err(_) => self.stamped(HttpResponse::not_found()),
            },
            None => self.stamped(HttpResponse::not_found()),
        }
    }
}

fn names(body: &[u8], field: &str) -> bool {
    !dali2rust_views::json_depth::json_too_deep(body)
        && crate::http::handlers::common::parse_json_body(body).is_ok_and(|value| value.get(field).is_some())
}

impl Route {
    fn handle(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
        params: &HashMap<String, String>,
    ) -> HttpResponse {
        if self.body == RequestBody::Json && dali2rust_views::json_depth::json_too_deep(body) {
            return crate::http::handlers::common::json_err(400, "invalid_json");
        }
        self.handler.handle_request(method, path, body, params)
    }
}

fn parse_query(query: &str) -> HashMap<String, String> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(pair), String::new()),
        })
        .collect()
}

fn percent_decode(s: &str) -> String {
    decode(s, true)
}

fn percent_decode_path(s: &str) -> String {
    decode(s, false)
}

const PERCENT_ESCAPE_LEN: usize = 3;
const HEX_RADIX: u32 = 16;

fn decode(s: &str, plus_is_space: bool) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' if plus_is_space => {
                out.push(b' ');
                i += 1;
            }
            b'%' => match escaped_byte(bytes, i) {
                Some(byte) => {
                    out.push(byte);
                    i += PERCENT_ESCAPE_LEN;
                }
                None => {
                    out.push(b'%');
                    i += 1;
                }
            },
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn escaped_byte(bytes: &[u8], at: usize) -> Option<u8> {
    let digits = bytes.get(at + 1..at + PERCENT_ESCAPE_LEN)?;
    if !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u8::from_str_radix(std::str::from_utf8(digits).ok()?, HEX_RADIX).ok()
}

impl Default for Router {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::confirmation_bridge::Verdict;
    use dali2rust_contracts::msg::{DaliConfirmationPayload, DeliveryStatus, ErrorCode, ErrorPayload};

    struct OkHandler;
    impl ApiHandler for OkHandler {
        fn handle_request(
            &self,
            _method: &str,
            _path: &str,
            _body: &[u8],
            _params: &HashMap<String, String>,
        ) -> HttpResponse {
            HttpResponse::json(200, br#"{"ok":true}"#.to_vec())
        }
    }


    fn body_text(body: dali2rust_views::http::types::HttpBody) -> String {
        String::from_utf8(body.into_bytes()).expect("utf-8")
    }

    struct Standby;
    impl dali2rust_views::http::role::ControllerRolePort for Standby {
        fn is_active(&self) -> bool {
            false
        }
    }

    struct TakesFromItsPeer(bool);
    impl dali2rust_views::http::role::ControllerRolePort for TakesFromItsPeer {
        fn is_active(&self) -> bool {
            !self.0
        }

        fn takes_configuration_from_its_peer(&self) -> bool {
            self.0
        }
    }

    fn status_of(role: Option<TakesFromItsPeer>, spec: RouteSpec) -> u16 {
        let router = Router::new();
        let mut router = match role {
            Some(role) => router.with_role_port(std::sync::Arc::new(role)),
            None => router,
        };
        router.register(spec).expect("registers");
        router.dispatch("PATCH", "/thing", br#"{"own":1}"#).status
    }

    #[test]
    fn a_route_that_writes_both_kinds_is_refused_only_for_the_shared_field() {
        let naming = |field| {
            RouteSpec::new(HttpMethod::Patch, "/thing", Box::new(OkHandler)).writing_the_pair_when_naming(field)
        };
        assert_eq!(status_of(Some(TakesFromItsPeer(true)), naming("own")), 409);
        assert_eq!(status_of(Some(TakesFromItsPeer(true)), naming("shared")), 200);
        assert_eq!(status_of(Some(TakesFromItsPeer(false)), naming("own")), 200);
    }

    #[test]
    fn only_a_write_of_the_pairs_configuration_is_refused_and_only_where_the_peer_overwrites_it() {
        let spec = || RouteSpec::new(HttpMethod::Patch, "/thing", Box::new(OkHandler));
        assert_eq!(status_of(Some(TakesFromItsPeer(true)), spec().writing_the_pair()), 409);
        assert_eq!(status_of(Some(TakesFromItsPeer(true)), spec()), 200);
        assert_eq!(status_of(Some(TakesFromItsPeer(false)), spec().writing_the_pair()), 200);
        assert_eq!(status_of(None, spec().writing_the_pair()), 200);
    }

    struct QuiescentForAMinute;
    impl dali2rust_views::http::role::ControllerRolePort for QuiescentForAMinute {
        fn is_active(&self) -> bool {
            true
        }

        fn quiescent_remaining_ms(&self) -> Option<u32> {
            Some(61_000)
        }
    }

    struct QuiescentRefusal;
    impl ApiHandler for QuiescentRefusal {
        fn handle_request(
            &self,
            _method: &str,
            _path: &str,
            _body: &[u8],
            _params: &HashMap<String, String>,
        ) -> HttpResponse {
            let error = ErrorPayload::new(ErrorCode::Conflict, "controller_quiescent");
            let confirmation = DaliConfirmationPayload {
                backward_frame: 0,
                backward_violation: false,
                error: Some(error),
            };
            let verdict = Verdict::new(DeliveryStatus::ExecutionFailed, confirmation);
            crate::http::handlers::common::refusal_before_the_wire(&verdict).expect("a refusal before the wire")
        }
    }

    #[test]
    fn a_quiescent_refusal_says_when_to_retry_from_the_time_left_at_answer_time() {
        let mut router = Router::new().with_role_port(std::sync::Arc::new(QuiescentForAMinute));
        router
            .register(RouteSpec::post("/api/v1/dali/level", Box::new(QuiescentRefusal)))
            .expect("registers");
        let response = router.dispatch("POST", "/api/v1/dali/level", &[]);
        assert_eq!(response.status, 409);
        assert_eq!(
            response.extra_headers,
            &[("Retry-After", "120"), (dali2rust_views::http::role::ROLE_HEADER, "active")]
        );
        assert_eq!(body_text(response.body), r#"{"error":"controller_quiescent"}"#);
    }

    #[test]
    fn a_body_the_server_could_not_take_is_answered_in_the_api_shape_with_the_role() {
        let router = Router::new().with_role_port(std::sync::Arc::new(Standby));
        for (refusal, status, code) in [
            (BodyRefusal::TooLarge, 413, "payload_too_large"),
            (BodyRefusal::Incomplete, 400, "incomplete_body"),
        ] {
            let response = router.refuse_body(refusal);
            assert_eq!(response.status, status);
            assert_eq!(response.content_type, "application/json");
            assert!(response
                .extra_headers
                .contains(&(dali2rust_views::http::role::ROLE_HEADER, "standby")));
            assert_eq!(body_text(response.body), format!(r#"{{"error":"{code}"}}"#));
        }
    }

    struct EchoParamsHandler;
    impl ApiHandler for EchoParamsHandler {
        fn handle_request(
            &self,
            _method: &str,
            _path: &str,
            _body: &[u8],
            params: &HashMap<String, String>,
        ) -> HttpResponse {
            let mut sorted: Vec<_> = params.iter().collect();
            sorted.sort_by_key(|(k, _)| k.as_str());
            let body = format!("{:?}", sorted);
            HttpResponse::json(200, body.into_bytes())
        }
    }

    #[test]
    fn register_and_dispatch() {
        let mut router = Router::new();
        router
            .register(RouteSpec::get("/api/v1/health", Box::new(OkHandler)))
            .unwrap();
        let resp = router.dispatch("GET", "/api/v1/health", &[]);
        assert_eq!(resp.status, 200);
    }

    #[test]
    fn method_mismatch_returns_404() {
        let mut router = Router::new();
        router
            .register(RouteSpec::get("/api/v1/health", Box::new(OkHandler)))
            .unwrap();
        let resp = router.dispatch("POST", "/api/v1/health", &[]);
        assert_eq!(resp.status, 404);
    }

    #[test]
    fn unknown_route_returns_404() {
        let router = Router::new();
        let resp = router.dispatch("GET", "/api/v1/nonexistent", &[]);
        assert_eq!(resp.status, 404);
    }

    #[test]
    fn duplicate_route_fails() {
        let mut router = Router::new();
        router
            .register(RouteSpec::get("/api/v1/health", Box::new(OkHandler)))
            .unwrap();
        let result = router.register(RouteSpec::get("/api/v1/health", Box::new(OkHandler)));
        assert!(result.is_err());
    }

    #[test]
    fn strips_query_string() {
        let mut router = Router::new();
        router
            .register(RouteSpec::get("/api/v1/health", Box::new(OkHandler)))
            .unwrap();
        let resp = router.dispatch("GET", "/api/v1/health?foo=bar", &[]);
        assert_eq!(resp.status, 200);
    }

    #[test]
    fn path_params_extracted() {
        let mut router = Router::new();
        router
            .register(RouteSpec::get(
                "/api/v1/devices/{id}",
                Box::new(EchoParamsHandler),
            ))
            .unwrap();
        let resp = router.dispatch("GET", "/api/v1/devices/42", &[]);
        assert_eq!(resp.status, 200);
        let bytes = resp.into_body_bytes();
        let body = std::str::from_utf8(&bytes).unwrap();
        assert!(body.contains("\"id\""));
        assert!(body.contains("\"42\""));
    }

    #[test]
    fn multiple_path_params() {
        let mut router = Router::new();
        router
            .register(RouteSpec::post(
                "/api/v1/devices/{id}/control",
                Box::new(EchoParamsHandler),
            ))
            .unwrap();
        let resp = router.dispatch("POST", "/api/v1/devices/7/control", &[]);
        assert_eq!(resp.status, 200);
        let bytes = resp.into_body_bytes();
        let body = std::str::from_utf8(&bytes).unwrap();
        assert!(body.contains("\"id\""));
        assert!(body.contains("\"7\""));
    }

    #[test]
    fn same_path_different_methods() {
        let mut router = Router::new();
        router
            .register(RouteSpec::get("/api/v1/devices", Box::new(OkHandler)))
            .unwrap();
        router
            .register(RouteSpec::post("/api/v1/devices", Box::new(OkHandler)))
            .unwrap();
        let get_resp = router.dispatch("GET", "/api/v1/devices", &[]);
        let post_resp = router.dispatch("POST", "/api/v1/devices", &[]);
        assert_eq!(get_resp.status, 200);
        assert_eq!(post_resp.status, 200);
        let delete_resp = router.dispatch("DELETE", "/api/v1/devices", &[]);
        assert_eq!(delete_resp.status, 404);
    }

    #[test]
    fn a_path_parameter_is_percent_decoded() {
        let mut router = Router::new();
        router
            .register(RouteSpec::get("/api/v1/rules/{name}", Box::new(EchoParamsHandler)))
            .expect("route");
        let encoded = "/api/v1/rules/%D0%BA%D0%BD%D0%BE%D0%BF%D0%BA%D0%B0%201";
        let resp = router.dispatch("GET", encoded, &[]);
        assert_eq!(resp.status, 200);
        let body = body_text(resp.body);
        assert!(body.contains("кнопка 1"), "path param not decoded: {body}");
    }

    #[test]
    fn a_percent_before_a_multibyte_character_stays_literal() {
        let mut router = Router::new();
        router
            .register(RouteSpec::get("/api/v1/rules/{name}", Box::new(EchoParamsHandler)))
            .expect("route");
        let resp = router.dispatch("GET", "/api/v1/rules/%1Ж?q=%1Ж&r=%+1", &[]);
        assert_eq!(resp.status, 200);
        let body = body_text(resp.body);
        assert!(body.contains(r#"("name", "%1Ж")"#), "path escape mangled: {body}");
        assert!(body.contains(r#"("q", "%1Ж")"#), "query escape mangled: {body}");
        assert!(body.contains(r#"("r", "% 1")"#), "a sign was taken for a hex digit: {body}");
    }

    #[test]
    fn a_plus_is_a_space_in_a_query_and_a_plus_in_a_path() {
        let mut router = Router::new();
        router
            .register(RouteSpec::get("/api/v1/rules/{name}", Box::new(EchoParamsHandler)))
            .expect("route");
        let resp = router.dispatch("GET", "/api/v1/rules/day+night?q=a+b", &[]);
        let body = body_text(resp.body);
        assert!(body.contains("day+night"), "path plus was eaten: {body}");
        assert!(body.contains("a b"), "query plus was not a space: {body}");
    }
}
