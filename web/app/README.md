# dali2rust web UI

Preact + TypeScript single-page app for the controller, embedded in the firmware and served
from flash: it uses the REST API (`/api/v1/*`) and the WebSocket push channel
(`/api/v1/ws`), which the device and the host dev server serve alike.

Scope: the app's code layout, dev workflow and code conventions. The screens and the
rules every screen follows are in
[`documentation/product-design/web-ui/`](../../documentation/product-design/web-ui/README.md);
the API contracts in
[`documentation/product-design/rest-api/`](../../documentation/product-design/rest-api/README.md);
how UI work is built, carded and shipped in
[`10-build-release-and-tooling.md`](../../documentation/architecture/10-build-release-and-tooling.md).

## Layout

Screens in `src/screens/`; routes in `src/router.ts`, sidebar groups (`NAV_GROUPS`) and
the route switch in `src/app.tsx`; the typed client and DTO mirror in `src/api/`; shared
components in `src/components/`. Pure logic sits in `*.ts` modules beside the code that
uses it, under `src/` and each of these directories, with unit tests in `tests/`. A screen
appears only once its endpoint exists on the device.

## Dev workflow

```bash
# 1. the composed product stack on a simulated DALI bus, 127.0.0.1:8080
cargo run --target <host-triple> -p dali2rust-adapters --example host_dev_server
# 2. Vite with hot reload on :5173, proxying /api (WebSocket included) to it
cd web/app && npm ci && npm run dev
# the unit tests; `just verify` fails when they do
npm test
# or against a real controller
DALI2RUST_API_TARGET=http://<controller> npm run dev
```

Open the Vite URL for live changes. The proxy forwards the controller address as
`Host`. For a direct connection to the simulator, use its bound IP address or
`localhost` on loopback. Set `DALI2RUST_API_TARGET` to a controller address it
accepts under the [HTTP rules](../../documentation/product-design/rest-api/README.md).

The dev server takes `DALI2RUST_DEV_SERVER_ADDR` (or `PORT`) to move, and
`DALI2RUST_DEV_SERVER_FLEET=bench` for a full 64-address bus; its stdin console
plays a foreign master and a wall panel (`press`, `release`, `foreign`,
`occupancy`). It reads the bundle once at startup: restart it after
`bash scripts/build_web_ui.sh`. Shipping a UI change to the device is the chain in
`10-build-release-and-tooling.md`; what a UI pull request carries is in
[`CONTRIBUTING.md`](../../CONTRIBUTING.md).

## Conventions

- **Data** loads through `usePoll` (paused while the tab is hidden) or `useLive`,
  which adds WebSocket channels as refetch triggers; how the two share one data shape
  is [`web-ui/websocket.md`](../../documentation/product-design/web-ui/websocket.md).
- **What a read shows**: `Loaded` (`src/components/loaded.tsx`) takes the `data` and the
  `error` of the hook and says loading, failed or stale; a message is a `Notice` with its
  tone, and what is wrong with one field is a `FieldError` under it.
- **A typed number** goes through `Num` or `NumberText` (`src/components/number-text.tsx`),
  which say in words what they do not take; another field with a rule of its own takes the
  same line from `useRefusal`.
- **A stream of rows**, the log and the sniffer, lives in `useStream`
  (`src/screens/use-stream.ts`): the buffer, the window, the held position, the marks.
- **A draft of a page** lives in `useDraft` (`src/screens/use-draft.tsx`): it writes, reads
  again, drops only what was sent, and asks before the page is left; a page with a save of its
  own takes the question alone from `useLeaveGuard`.
- **Operations**: a `202 { operation_id }` is polled to a terminal state by
  `trackOp` / `runOp`, and anything that acts on the result asks `opCommitted`.
- **Inputs over polled data** use `EditableText` / `EditableName`; the colour control
  never sends `power`; free-running counters show a delta beside the absolute value —
  the rules behind all three are in
  [`web-ui/README.md`](../../documentation/product-design/web-ui/README.md).
- **No modals, no `prompt()`**: inline editors, and a `SureButton` with `useConfirmTap` for
  what cannot be taken back; a row leaves a list with `RemoveRow`.
- **The parts of a page**: a `Card` with its title and the buttons of its head; `Tabs` for
  views of one thing, `Crumbs` above the title of a page that has a list over it; a setting
  is a `FieldRow` (name, hint, control), a value that was read with its source is an
  `ObservedRow`; every table sits in a `.table-wrap`; what runs shows a `Progress`; a state
  is a `Chip`, a fact such as an address or a type is a `Badge`.
- **A choice** of two to five short words is `Chips`, several at once `ChipSet`, a longer
  list a `Select`; what is chosen or on is blue, amber is the light itself.
- **Text boxes**: `.txt` for words, `.txt.code` for an address or an identifier, `.search`
  for a filter.
- **Every interactive control uses a class from `app.css`** (`btn`, `sel`, `field`,
  `act`, …); a checkbox only picks rows of a
  list, what is on or off is a `Switch`. `ADAPTER = 0`: one adapter per
  controller.

## Adding a screen

1. Route: an entry in `ROUTES` and the `Route['name']` union (`src/router.ts`).
2. API: mirror the DTOs in `src/api/types.ts`, add typed calls to `src/api/client.ts`.
3. Screen: `src/screens/<name>.tsx`, data through `usePoll` / `useLive`, actions
   through `runOp` / `notify`, layout from the shared components in
   `src/components/ui.tsx`; pure logic in a `*.ts` module with its test in `tests/`.
4. Wire it: the case in `Screen()` and a line in `NAV_GROUPS` (`src/app.tsx`).
5. Its design card, then `npm run build` and the flow against the dev server.
