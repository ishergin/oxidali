# REST API

Внешний HTTP/WebSocket-контракт контроллера: общие правила, индекс ресурсов и
контрактов. Каждый ресурс описан своим файлом в [`resources/`](resources/).

**Границы:** здесь — маршруты, семантика и дисциплина ответа. Форма полей — это
Rust DTO в `crates/dali2rust-views` (они канон); шинная сторона —
[`../bus-contracts/`](../bus-contracts/); поведение воркеров —
[`../runtime-modules/`](../runtime-modules/); экраны —
[`../web-ui/README.md`](../web-ui/README.md).

## Общие правила HTTP

- Префикс `/api/v1`, тела — JSON.
- `GET` читает read-модель и ничего не публикует; мутирующий маршрут публикует
  typed-команду на шину ([API gateway](../runtime-modules/api-gateway/README.md)).
  Исключения: время в `PUT /time` маршрут ставит сам, без шины
  ([`resources/controller.md`](resources/controller.md) §`/time`), а
  `POST /redundancy/config-changed` публикует событие пробуждения и не ждёт прохода
  ([`resources/redundancy.md`](resources/redundancy.md)).
- `PATCH` — `application/merge-patch+json` (RFC 7396), `PUT` — полная замена ресурса
  или матрицы (у `…/target-state` и `/time` поля необязательны), `POST` — действие или
  запуск операции, `DELETE` — удаление записи или связи. Правила merge-patch и матриц —
  [`stability-and-versioning.md`](stability-and-versioning.md); форма и словарь ошибок —
  [`contracts/error-dto.md`](contracts/error-dto.md).
- Каждый мутирующий маршрут, кроме этих двух, отвечает по одной из трёх дисциплин —
  [`stability-and-versioning.md`](stability-and-versioning.md) §Дисциплины ответа.
- Роль контроллера в каждом ответе и отказ записи на стэндбае —
  [`resources/redundancy.md`](resources/redundancy.md).
- Безопасность: `/api/v1` и `/api/v1/ws` — trusted-local, аутентификации нет;
  секреты (пароль брокера MQTT) ресурсы настроек не отдают и журнал доступа не пишет
  (тело — только длиной), но экспорт слайса `home_assistant_settings` несёт их
  ([`resources/config-transfer.md`](resources/config-transfer.md)).
- Каждый запрос, включая чтение и WebSocket, должен указать в `Host` текущий IPv4
  контроллера или имя Ethernet-интерфейса. У имени допустим суффикс `.local`.
  Само разрешение имени обеспечивает локальная сеть. Прокси должен передавать
  принимаемый контроллером адрес. Произвольный DNS-псевдоним не подходит.
- При изменениях и открытии WebSocket указанный `Origin` должен иметь схему HTTP или
  HTTPS и совпадать с `Host` по имени и порту. Для клиента без `Origin` остаётся
  проверка `Host`. Отказ до маршрутизации даёт `403 cross_origin_refused`, а после
  рукопожатия WebSocket — [CLOSE 1008](resources/websocket.md).
- Если чтение тела завершилось до заявленного `Content-Length`, обработчик запроса
  возвращает `400 incomplete_body` до разбора JSON.
- `GET /` и любой другой не-API `GET` отдают встроенный web UI из флеша.

## Ресурсы

Основной документ каждого ресурса ссылается на свой каталог исполняемых BDD-фич в
`tests/dali2rust-bdd/features/`.

| Ресурс | Маршруты (`/api/v1/…`) |
|---|---|
| [Controller](resources/controller.md) | `/controller`, `/health`, `/time` |
| [Adapters](resources/adapters.md) | `/adapters[/{adapter_id}]` |
| [Physical devices](resources/physical-devices.md) | `/adapters/{id}/physical-devices/…`, `/adapters/{id}/discovery-runs` |
| [Commissioning](resources/commissioning.md) | `/adapters/{id}/commissioning/…` |
| [Virtual lamps](resources/virtual-lamps.md) | `/adapters/{id}/virtual-lamps/…` |
| [Groups](resources/groups.md) | `/adapters/{id}/groups/…`, `/adapters/{id}/group-membership-matrix` |
| [Scenes](resources/scenes.md) | `/adapters/{id}/scenes/…` |
| [HCL schedules](resources/hcl.md) | `/hcl-schedules/…` |
| [Rooms](resources/rooms.md) | `/rooms[/{id}]` |
| [Master switches](resources/master-switches.md) | `/master-switches[/{id}[/turn]]` |
| [Night](resources/night.md) | `/night[/begin\|/end]` |
| [Input devices](resources/input-devices.md) | `/adapters/{id}/input-devices/…` |
| [Key actions](resources/input-device-keys.md) | `/adapters/{id}/input-devices/{short}/keys/…` |
| [Rules](resources/rules.md) | `/rules`, `/rules/parse`, `/rules/{name}[/run]` |
| [Operations](resources/operations.md) | `/operations[/{id}[/cancel]]` |
| [Settings — Poller](resources/settings-poller.md) | `/settings/poller` |
| [Settings — DALI](resources/settings-dali.md) | `/settings/dali` |
| [Settings — Display](resources/settings-display.md) | `/settings/display` |
| [Settings — Home Assistant](resources/settings-home-assistant.md) | `/settings/home-assistant[/discovery-publish]` |
| [Settings — Redundancy](resources/settings-redundancy.md) | `/settings/redundancy` |
| [Redundancy](resources/redundancy.md) | `/redundancy[/switchover\|/config-changed\|/hcl-holds\|/night]` |
| [Cluster](resources/cluster.md) | `/cluster[/channels\|/scenes][/{number}]`, `/cluster/channel-parts\|scene-parts[/{adapter_id}/{local}]`, `/cluster/status`, `/cluster/nodes/{node}` |
| [Cluster — lamps](resources/cluster-lamps.md) | `/cluster/lamps`, `/cluster/nodes/{node}/lamps[/{lamp}[/target-state]]` |
| [Cluster — channel lamps](resources/cluster-channel-lamps.md) | `/cluster/channel-lamps`, `/cluster/nodes/{node}/channel-lamps`, `/cluster/nodes/{node}/group-map` |
| [Cluster — switches](resources/cluster-switches.md) | `/cluster/channels[/{number}[/target-state]]` канала без ламп |
| [Cluster — relay](resources/cluster-relay.md) | `/cluster/nodes/{node}/channel-parts/…`, `/cluster/nodes/{node}/scene-parts/…`; записи с номером из блока соседа |
| [Policies](resources/policies.md) | `/policies[/apply]` |
| [Config transfer](resources/config-transfer.md) | `/config/slices[/{slice}]` |
| [Firmware](resources/firmware.md) | `/firmware`, `/firmware/updates` |
| [Button firmware](resources/button-firmware.md) | `/button-firmware[/buttons\|/updates]`, `/button-firmware/package[/parts/{part}]` |
| [Stats](resources/stats.md) | `/stats` |
| [Stats — causes](resources/stats-causes.md) | `/stats/causes` |
| [Diagnostics](resources/diagnostics.md) | `/diagnostics` |
| [Diagnostic DALI](resources/diagnostic-dali.md) | `/dali/command`, `/dali/level`, `/dali/raw` |
| [WebSocket](resources/websocket.md) ([payloads](resources/websocket-payloads.md)) | `/ws` |

## Контракты

- [`contracts/state-contracts.md`](contracts/state-contracts.md) — общие формы
  состояния света: `LightSetpoint`, `RuntimeObservation`, `RuntimeStateContract`,
  тело target-state, строка сцены.
- [`contracts/enums.md`](contracts/enums.md) — enum'ы, чьё JSON-написание — контракт.
- [`contracts/error-dto.md`](contracts/error-dto.md) — формы ошибок и словарь кодов.
- [`stability-and-versioning.md`](stability-and-versioning.md) — стабильность,
  merge-patch, дисциплины ответа.
- [`workflows.md`](workflows.md) — сквозные цепочки REST → шина → воркер → реестр.
