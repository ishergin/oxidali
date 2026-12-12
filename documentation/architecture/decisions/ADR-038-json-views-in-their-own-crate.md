# ADR-038: JSON views live in their own crate; `dali2rust-api` serves HTTP

Status: Accepted
Date: 2026-12-12

## Context

JSON exists only at the REST, WebSocket and MQTT boundaries. Every JSON view, every
payload parser and the HTTP serving layer (router, dispatcher, handlers, the confirmation
bridge) shared one crate, `dali2rust-api`. The WebSocket hub, the Home Assistant bridge,
the cluster relay and the redundancy pull build or read JSON, so each of them depended on
the whole HTTP layer, and `dali2rust-cluster-runtime` and `dali2rust-redundancy-runtime`
reached into `http::handlers` for three parsers.

Forces:

- A view must have one home, shared by the REST resource and the WebSocket or MQTT payload
  that mirrors it.
- A runtime that only needs a view should not compile, link or be able to call the
  dispatcher, the confirmation bridge or a handler.
- The serving layer itself builds JSON for its own answers (errors, operation acceptances,
  streamed lists), so it cannot be JSON-free.

## Decision

- **`dali2rust-views`** holds what builds or parses JSON without serving a request: the
  resource views (`*_state`), the WebSocket protocol and projections, the Home Assistant
  payloads and topics, the bus codec, the burst coalescer, JSON depth limits, the response
  types, and the pure parsers other crates read (the cluster relay's error answer, the
  health version, the configuration manifest, the diagnostic command bodies).
- **`dali2rust-api`** serves HTTP over it: the router, the dispatcher, the handlers, the
  confirmation bridge and the request origin. It depends on `dali2rust-views`; nothing in
  `dali2rust-views` depends on it.
- The WebSocket hub, the Home Assistant bridge, the cluster and the redundancy runtimes
  depend on `dali2rust-views` only. The adapters, which compose the server, depend on
  both; the firmware names only the router.
- Among the host crates and the firmware, only these two depend on `serde_json` outside
  dev-dependencies; the guardrail names both.

## Consequences

- A new view or payload goes to `dali2rust-views`; a new route and its handler go to
  `dali2rust-api`. A view that needs a handler's helper takes the helper with it.
- `dali2rust-views` exports no re-export of `dali2rust-api` and `dali2rust-api` exports no
  re-export of `dali2rust-views`: each item is imported from its one home.
- The split moves code without changing a byte on the wire; REST, WebSocket and MQTT
  payloads and their tests are unchanged.

## Alternatives considered

- **A JSON-free runtime layer that publishes typed facts for `dali2rust-api` to render** —
  every WebSocket frame and MQTT message would cross the bus twice, and the bus carries
  only fixed-size frames.
- **Feature flags on `dali2rust-api`** — one crate, two shapes; a runtime could still
  enable the serving half, and the gate could not tell.
