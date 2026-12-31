# Ресурс: Master switches

Мастер-выключатели: списки комнат и ламп, которые гаснут и загораются по порядку.

**Границы:** что мастер-выключатель делает —
[`../../runtime-modules/rooms/master-switches.md`](../../runtime-modules/rooms/master-switches.md);
комнаты — [`rooms.md`](rooms.md); общие коды ошибок —
[`../contracts/error-dto.md`](../contracts/error-dto.md). BDD —
[`master_switches`](../../../../tests/dali2rust-bdd/features/master_switches/).

Какая клавиша ведёт мастер-выключатель, записывают у клавиши —
[`input-device-keys.md`](input-device-keys.md).

## Маршруты

| Метод | Путь | Назначение | Ответ |
|---|---|---|---|
| `GET` | `/api/v1/master-switches` | Все по возрастанию `id`, пределы и состояние записи | `200` |
| `GET` | `/api/v1/master-switches/{master_id}` | Один | `200` |
| `POST` | `/api/v1/master-switches` | Завести: тело без `revision` | `200` с мастер-выключателем |
| `PUT` | `/api/v1/master-switches/{master_id}` | Записать целиком | `200` с мастер-выключателем |
| `DELETE` | `/api/v1/master-switches/{master_id}` | Удалить: тело `{"revision"}` | `200` с `{"keys"}` |
| `POST` | `/api/v1/master-switches/{master_id}/turn` | Повернуть: тело `{"verb"}` | `204` |

`verb` — `toggle` (сам решает, гасить или зажигать), `on` (только зажигать) или `off` (только гасить). `204` —
контроллер начал; сам ход может занять минуты.

## Модель

Список — `{limits, diagnostic, master_switches}`. `limits` — `master_switches` (8), `rows` (16, в одном) и
`rows_of_all` (64). `diagnostic` тот же, что у [`GET /rooms`](rooms.md#модель): запись у них общая.

- `id` — 1–8; контроллер даёт новому наименьший свободный номер.
- `revision` — число, которое меняется вместе с содержимым. Пишущий возвращает то, что прочитал.
- `name` — от 1 до 64 байт UTF-8, без пробелов по краям; у двух мастер-выключателей разные.
- `pause_ms` — общая пауза между строками, 0–60000, кратна 100.
- `night` — где гашение начинает ночь: `nowhere`, `its_rooms` или `whole_house`.
- `rows` — от одной до 16 строк в порядке гашения. Пустым список бывает, только когда удалили все его
  комнаты; такой сохраняется и пустым:
  - `target` — `{"scope": "room", "id"}`, `{"scope": "master_switch", "id"}` или свет, как у строки
    комнаты: `virtual_lamp`, `group`, `cluster_channel`;
  - `off` — как гаснет: `{"kind": "off"}`, `{"kind": "leave_alone"}`, у комнаты ещё
    `{"kind": "night_light_first", "seconds"}`, 1–600;
  - `on` — как загорается: `{"kind": "by_the_table"}`, `{"kind": "leave_alone"}`, у комнаты и света ещё
    `{"kind": "as_it_was"}`, у света ещё `{"kind": "at_level", "level"}`, 1–254;
  - `pause_ms` — своя пауза до следующей строки или `null`: действует общая;
  - `missing` — только чтение: такой комнаты, лампы или такого мастер-выключателя больше нет.
- `part_of` — только чтение: `id` всех мастер-выключателей, в которых этот стоит строкой, по возрастанию.
- `keys` — только чтение: клавиши, которые его ведут, в том же виде, что у комнаты.

## Запись

- `PUT` заменяет всё: `revision`, `name`, `pause_ms`, `night`, `rows` и в каждой строке `target`, `off`,
  `on`, `pause_ms` обязательны, `null` тоже пишется явно. `missing`, присланный обратно, не читается.
- Ответ приходит после записи во флеш. Что не записалось, не действует.
- `id`, `part_of` и `keys` в теле — отказ `422 unsupported_field`.
- Существование проверяется у строк, которых раньше не было.
- `DELETE` убирает и клавиши: `keys` в ответе — они, как у удалённой комнаты.

## Отказы

- `422 invalid_value`, `field` — путь поля: `pause_ms`, `rows[2].off`; `message` — тот же путь или
  `master_row_unknown`: такой комнаты, лампы или такого мастер-выключателя нет.
- `404 not_found` — такого мастер-выключателя нет; `400 invalid_resource_id` — номер не 1–8.
- `409 conflict`, `message`:

  | `message` | Что ещё названо |
  |---|---|
  | `master_stale_revision` | — |
  | `master_name_taken` | `field`, `master_id` — у кого это имя |
  | `masters_limit_reached`, `master_rows_limit_reached` | `limit` |
  | `master_light_twice` | `field` — строка, `light` — что стоит дважды, или `null`, если дважды стоит комната или группа без ламп; `master_id` — чей развёрнутый список это нарушает, `null` — сам этот |
  | `master_holds_masters` | `field` — строка с мастер-выключателем, в котором уже стоят другие |
  | `master_is_a_part` | `field`, `master_id` — где стоит тот, кому дают строку с мастер-выключателем |
  | `master_is_held` | `master_id` — откуда его сначала убрать |

- `409 controller_standby` — правка или `turn` на пассивном контроллере пары.
- `503 store_failed` — запись комнат не читается или не легла во флеш.
