# WebSocket: типы кадров и полезная нагрузка

Какой тип кадра приходит на какой канал и что он несёт: полное состояние или только
триггер на перечитывание.

**Границы:** протокол, каналы, потери и то, что форма кадра — форма REST, —
[`websocket.md`](websocket.md); формы состояния —
[`../contracts/state-contracts.md`](../contracts/state-contracts.md). Форму полей задаёт
проекция в `dali2rust-views` (`ws/`), а не дамп шинных типов.

## Конверт

`{"type", "channel", "ts_ms", "payload"}`: `type` — имя события шины или серверного
кадра, `ts_ms` — момент, когда воркер WebSocket спроецировал кадр (кадры одного бёрста делят
его; для снимков — момент выборки), `payload` — см. ниже.

## Проекция: полное состояние или триггер

Воркер WebSocket читает из реестра только состояния света: собрать полный GET DTO значило
бы строить тяжёлые представления на стеке воркера. Поэтому:

- **Полная проекция** — там, где шинное событие уже несёт всё или где перечитывать
  нечего: события устройств ввода, активации правил; состояние света воркер берёт узким
  портом в момент отправки. Статус операции
  приходит так же, но без итогов (ниже).
- **Ресурс из своего порта** — статус кластера: это не реестр, а таблица присутствия
  воркера кластера в PSRAM, и кадр несёт её тело целиком, как снимки `stats` и
  `diagnostics` — тела своих ресурсов.
- **Тонкий триггер** — для изменений записей: полезная нагрузка — только
  идентификаторы (`adapter_id` и, где применимо, `virtual_lamp_id`, `short_address`,
  `group_id`, `scene_id`; отсутствующие опущены, а не `null`). Клиент дебаунсит и
  перечитывает затронутый ресурс по REST. Такие события редки, и триггеры одной записи,
  не успевшие уйти, сливаются.

## Темп состояний

Состояние света можно слить, событие нельзя
([`ADR-041`](../../../architecture/decisions/ADR-041-one-message-for-many-lamps.md)).
Первое изменение после тишины уходит сразу. Затем воркер ждёт вчетверо дольше, чем заняла
прошлая отправка, но не меньше 10 мс и не больше 1 с, и отправляет состояние, которое
лампа имеет в этот момент. Промежуточные значения сливаются, последнее приходит всегда.
Лампы и устройства в одном состоянии — один кадр. Много разных состояний уходят порциями,
а события — между ними; лампа, которая тем временем изменилась снова, ждёт следующей
отправки, поэтому конец линии не отстаёт от её начала. Пока страница не дочитала прошлую
порцию, следующая ждёт, но не дольше 1 с: страница, которая за это время ничего не прочла,
остальных больше не держит, теряет кадры и узнаёт об этом из `DropNotice`. Пауза и самое долгое ожидание —
`websocket.state_pause_ms` и `websocket.state_oldest_peak_ms` в
[`diagnostics`](diagnostics.md).

## Типы кадров

| `type` | Канал | Полезная нагрузка |
|---|---|---|
| `RuntimeStateChangedEvent` | `virtual_lamps`, `physical_devices` | Полная: `adapter_id`, списки `virtual_lamp_ids` и `short_addresses` всех, кто в этом состоянии, и `state` = `RuntimeStateContract`. Темп — [выше](#темп-состояний). |
| `OperationStatusChangedEvent` | `operations` | Поля `OperationView`, но не все: строковый `operation_id`, `type`, `status` и `error {code, message}`, когда он есть. `result` и `attribute_read_outcomes` кадр не несёт — за ними `GET /operations/{id}`. |
| `ButtonFirmware` | `operations` | Тело `GET /api/v1/button-firmware`; строится по `ButtonFirmwareChangedEvent`, один кадр на бёрст событий. |
| `AdapterSettingsChangedEvent` | `adapters` | Триггер. |
| `PhysicalDeviceChangedEvent` | `physical_devices` | Триггер. |
| `VirtualLampChangedEvent` | `virtual_lamps` | Триггер. |
| `GroupChangedEvent`, `GroupMatrixChangedEvent` | `groups` | Триггер. |
| `SceneChangedEvent`, `SceneMatrixChangedEvent` | `scenes` | Триггер. |
| `InputDeviceChangedEvent`, `KeyActionsChangedEvent`, `DaliInputDeviceLifecycleEvent` | `input` | Триггер (адресное пространство устройств ввода, не control gear). |
| `DaliInputEventObservedEvent` | `input` | Полная — см. ниже. |
| `KeyIndicatorChangedEvent` | `input` | Полная: `adapter_id`, `short_address`, `instance_number` и `lit` — что контроллер велит светодиоду клавиши, `null` — неизвестно. Что именно он показывает, говорит [`GET …/keys`](input-device-keys.md#светодиод-клавиши). |
| `ButtonPresenceChangedEvent` | `input` | Полная: `adapter_id`, `short_address` и поля `presence` из [`GET …/button`](input-devices.md#get-button). Уходит, когда хоть одно из них изменилось; кадры одной кнопки, не успевшие уйти, сливаются в последний. |
| `ClusterInputEventObservedEvent` | `input` | Полная: событие входного устройства другого узла кластера в форме `DaliInputEventObservedEvent` и `node` — номер узла; `instance_groups` — три группы экземпляра, `instance_group` — первая из них, `device_group` — `null`. Не сливается никогда. |
| `NightChangedEvent` | `rooms` | Полная: `rooms` — номера комнат, в которых ночь, `everywhere` — во всех ли. Причина и часы — в [`GET /night`](night.md). |
| `RulesChangedEvent` | `rules` | `revision`, `rule_count`, `lang_id`: документ сменился, перестал или снова начал компилироваться (`rule_count` 0 — правил в работе нет), перечитать `/rules`. |
| `RulesActivationEvent` | `rules` | `rule_name`, `dry`, `effects`, `partial`, `cause` (the name `partial` stands for, `null` when whole), `trigger_to_publish_ms`. |
| `StatsSnapshot` | `stats` | Тело `GET /api/v1/stats`; серверный снимок, а не событие шины. |
| `DiagnosticsSnapshot` | `diagnostics` | Тело `GET /api/v1/diagnostics`. |
| `HealthSnapshot` | `health` | Тело `GET /api/v1/health`; `role` и `quiescent` опущены там, где роли нет. |
| `ClusterStatus` | `cluster` | Тело `GET /api/v1/cluster/status`; строится из порта присутствия кластера по `ClusterStateChangedEvent`, один кадр на бёрст событий. |
| `ClusterInfo` | `cluster` | Тело `GET /api/v1/cluster/info`; строится по `ClusterStateChangedEvent` с темой `Info`, один кадр на бёрст событий. Записи и части в кадр не входят: их читают по REST. |
| `ClusterLamps` | `cluster` | Тело `GET /api/v1/cluster/lamps`: сводка по узлу, а не лампы — состояние 64 ламп узла в JSON не помещается в кадр, и клиент по нему перечитывает `GET /api/v1/cluster/nodes/{node}/lamps`. Строится, когда меняется сводка или свежесть узла; переход в устаревшие по возрасту виден не позже чем через период пульса. Тот же кадр с прежними строками узлов приходит, когда переключили канал вида `switch`: его состояние — в `GET /api/v1/cluster/channels`. |
| `ClusterInputs` | `cluster` | `{"nodes": [...]}` — строка каждого узла, о входах которого что-то известно: `node`, `source`, `set`, `age_ms`, `device_count`, в форме `GET /api/v1/cluster/inputs`; строится по `ClusterStateChangedEvent` с темой `Inputs`, один кадр на бёрст. Устройства, их экземпляры и значения читают по REST: `GET /api/v1/cluster/nodes/{node}/inputs`. |
| `SnifferBatch` | `sniffer` | Записи кадров (время, направление, ширина, hex, цель, имя команды, запрос ли) и `dropped_since`. |
| `LogBatch` | `logs` | Строки лога (`seq`, время, уровень, модуль, текст) и `dropped_since`. |
| `DropNotice` | любой или `*` | Признание потери — [`websocket.md`](websocket.md). |

`dropped_since` батчей — сколько записей источник потерял до этого кадра (переполнение
кольца или байтовый бюджет батча): отставание клиента выражается одним счётчиком, а не
двумя способами.

## `DaliInputEventObservedEvent`

Нажатие — **происшествие**, а не состояние: «триггер + перечитать» для него не работает,
перечитывать нечего. Поэтому проекция полная, и два нажатия никогда не сливаются в
одно: у происшествия нет ключа слияния
([ADR-023](../../../architecture/decisions/ADR-023-named-subscribers-and-shared-coalescing.md)).
Кадр можно потерять (это видно в `dropped_since` / `DropNotice`), но нельзя молча
склеить с другим.

- `scheme` — схема событий устройства, и это **диагноз**: при схеме 0 событие не несёт
  идентичности устройства (`short_address: null`), и ни одно правило по конкретной
  панели под ней не сработает.
- `event` — продуктовое имя события: у кнопки — то же написание, что `event_type` в
  Home Assistant и событие в языке правил (`short_press`); у присутствия —
  `becomes occupied` / `becomes vacant`, как в языке правил, и `still occupied` /
  `still vacant`, которых нет больше нигде (Home Assistant видит только `ON` / `OFF`);
  у датчика света и абсолютного входа — `illuminance` / `position`. `null` — для
  немоделированного типа; тогда клиент показывает сырые десять бит
  `event_info`. `value` — типизированная величина (код кнопки, битовое поле
  присутствия, сырое значение датчика), `0` при `event: null`.
