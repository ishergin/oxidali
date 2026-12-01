# Ресурс: Adapters

DALI-адаптеры контроллера: имя и выключатель приёма команд.

**Границы:** счётчики провода и загрузка шины — [`stats.md`](stats.md) и
[`diagnostics.md`](diagnostics.md); воркер адаптера —
[`../../runtime-modules/dali-worker/README.md`](../../runtime-modules/dali-worker/README.md).
BDD — [`adapters`](../../../../tests/dali2rust-bdd/features/adapters/).

`adapter_id` — число `0..N-1`, назначается при загрузке и совпадает с сегментом пути
всех адаптерных ресурсов. `name` — метка для людей, а не идентичность.

## Маршруты

| Метод | Путь | Назначение |
|---|---|---|
| `GET` | `/api/v1/adapters` | Список |
| `GET` | `/api/v1/adapters/{adapter_id}` | Один адаптер |
| `PATCH` | `/api/v1/adapters/{adapter_id}` | `name`, `enabled`, `scene_select_ha_device` |

## Чтение

- `limits` — постоянные пределы адаптера: 64 виртуальные лампы, 16 групп, 16 сцен.
- `bus_status` — **не наблюдение провода**: `idle` при `enabled: true` и `disabled`
  при `false`. Загрузка и отказы провода — в `stats.dali`.
- Своих счётчиков у адаптера нет; счётчики провода — `stats.dali`.
- Нечисловой `adapter_id` — `400 invalid_resource_id`; адаптера с таким номером нет —
  `404 not_found` (так на всех адаптерных маршрутах).

## `PATCH`

Merge-patch; пишутся `name` (1..64 байта), `enabled` и `scene_select_ha_device`. Запись
имени и включения с read-after-write (`AdapterSettingsUpdateCommand` → реестр →
`AdapterSettingsChangedEvent`), ответ — обновлённый адаптер.

`scene_select_ha_device` — `"controller"` (по умолчанию) или `"cluster"`: под каким
устройством Home Assistant показан выбор сцены адаптера; под устройством кластера он
называется `Scenes {controller_id}`, чтобы выборы разных узлов различались. Отдельная
команда реестра под тем же сроком подтверждения; смена устройства — переезд сущности
([`mqtt-home-assistant`](../../runtime-modules/mqtt-home-assistant/README.md#устройство-сущности)). Другое значение — `422 invalid_value`.

- `limits`, `bus_status`, `adapter_id` в теле — `422 unsupported_field`;
  неизвестное поле — `400 unknown_field`; пустое или слишком длинное имя — `422
  invalid_value`.

## Выключенный адаптер

`enabled: false` отказывает **любой** команде, которой нужен провод этого адаптера —
target-state, чтения и записи атрибутов, discovery, commissioning, скан, коммиссионинг,
конфигурация, индикация и identify устройств ввода, программирование групп и сцен,
зонды шины и арбитража, handover, — до `DaliTransport`. Отказ доставляется так, как
отвечает маршрут:

- синхронный маршрут получает `409 conflict`;
- операция с `202` завершается `failed` с `error.code = conflict` и
  `message = adapter_disabled` — причина названа, чтобы её не спутали с
  неотвечающим прибором.

Фоновые производители работы на выключенный адаптер не заводят: поллер его не читает и не
зондирует ([poller](../../runtime-modules/poller/README.md)), зонд арбитража не уходит
([redundancy](../../runtime-modules/redundancy/README.md) §Обнаружение).
