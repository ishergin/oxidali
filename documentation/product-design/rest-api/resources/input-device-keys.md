# Ресурс: действия клавиш и ручек

Что делает клавиша кнопки DB4B или любой кнопки Part 301 по каждому жесту, а ручка Part 302 — при
повороте: действие, которое
исполняет контроллер, и то, что кнопка DB4B делает без него. Ещё — что показывает светодиод клавиши.

**Границы:** что делает клавиша и почему так —
[`key-actions.md`](../../runtime-modules/dali-button/key-actions.md); само устройство ввода, его
инстансы и настройки — [`input-devices.md`](input-devices.md). BDD —
[`input_devices`](../../../../tests/dali2rust-bdd/features/input_devices/), `keypad-keys*.feature`,
`keypad-indicators.feature`.

## Маршруты

| Метод | Путь (`/api/v1/adapters/{adapter_id}/input-devices/…`) | Назначение | Ответ |
|---|---|---|---|
| `GET` | `{short_address}/keys` | Действия клавиш устройства | `200` |
| `GET` | `{short_address}/keys/{instance_number}/{gesture}` | Одно действие и его текст для правила | `200` |
| `PUT` | `{short_address}/keys/{instance_number}/{gesture}` | Задать действие и то, что кнопка делает сама | `200`; `202` `config_write` |
| `DELETE` | `{short_address}/keys/{instance_number}/{gesture}` | Убрать и действие, и часть кнопки | `200`; `202` `config_write` |
| `PUT` | `{short_address}/keys/{instance_number}/indicator` | Что показывает светодиод клавиши | `200`; `202` `config_write` |

Клавиша — инстанс типа 1, жест — имя события (`short_press`, `double_press`,
`long_press_start`…). Ручка — инстанс типа 2, её жесты — `turn` и `push_and_turn`; второй есть только
у DB4B с режимом порта `encoder_with_push_and_key`.

## Чтение

`GET …/keys` отдаёт `{"keys": […], "indicators": […]}`. В `keys` — только те клавиши и жесты, у
которых есть действие, своя часть кнопки или правило:

- `instance`, `gesture`; `action` — действие контроллера или `null`;
- `events_ready` — реестр прочитал у инстанса схему событий 2 и открытый жест, а у двойного
  нажатия время ненулевое: прочитано или, если после перезапуска его ещё не читали, доказано
  сохранением действия. `false` — нажатие до контроллера с адресом кнопки не дойдёт. Режима
  `autonomous`, в котором событий нет, поле не учитывает;
- `without_controller` — `null` у чужой кнопки и пока настройки DB4B не читали. Иначе `same`
  (следует за действием), `simpler` (следует упрощённо или без части ламп), `outdated` (следует, но в
  кнопке прежняя версия: лампу привязали к другому адресу; `PUT` перепишет), `unknown_lamp`
  (называет короткий адрес, за которым нет лампы реестра) и `action` — действие
  из записи кнопки той же формы, что в [`GET …/button/settings`](input-devices.md#get-buttonsettings), без
  `instance` и `gesture`;
- `rules` — имена включённых правил документа, которые начинаются с этого же события.

`GET` одной клавиши отвечает и там, где ничего не задано, и добавляет `rule_text` — действие
текстом правила; `null`, если действия нет или в языке правил его точно не записать.

В `indicators` — строка на каждую клавишу, чей светодиод ведёт контроллер; клавиши без неё в списке
нет. Поля строки — из [§Светодиод клавиши](#светодиод-клавиши), и ещё `lit` — что контроллер велит
светодиоду: `true`, `false` или `null`, пока состояние неизвестно, а светодиод погашен; `null` и сразу
после записи новой строки, пока контроллер её не разобрал. Смену `lit`
несёт кадр `KeyIndicatorChangedEvent` канала `input` ([`websocket-payloads.md`](websocket-payloads.md)).

## Запись

Тело `PUT` — `action` (обязательно; `null` убирает действие) и, по желанию, `without_controller`:

- поля нет или `null` — часть кнопки остаётся в прежнем отношении к действию: следовала — повторит
  новое, была своей — останется;
- `{"same": true}` — следовать за действием; `{"same": false, "action": {…} | null}` — своё или ничего.

Прочитанное `without_controller` можно вернуть как есть: `simpler`, `outdated` и `unknown_lamp` в записи
не значат ничего.

Форма `action` — `kind` и его поля:

| `kind` | Поля |
|---|---|
| `toggle`, `on` | `targets`, `level` (у `toggle` `null` — последний уровень) |
| `off`, `dim` | `targets`; `dim` — только удержание, направление чередуется |
| `scene` | `targets`, `scene` |
| `temperature` | `targets`, `kelvin`, `level` или `null` |
| `colour` | `targets`, `rgb`, `level` или `null` |
| `on_then_off` | `targets`, `level` или `null`, `seconds` |
| `night` | `targets`, `level` или `null`, `night_level`, `from`, `to` — `"HH:MM"` |
| `next_scene` | `targets`, `scenes` |
| `turn_brightness`, `turn_colour` | `targets`; только жесты ручки |
| `turn_temperature` | `targets`, `from_kelvin`, `to_kelvin` — разные; поворот вправо ведёт к `to_kelvin`; только жесты ручки |
| `all_off` | — |
| `commands` | `depends_on` — цель или `null`; `lit`, `dark` — до восьми шагов; `repeats` |

Цель — `{"scope": "virtual_lamp" | "group", "adapter_id", "id"}`, `{"scope": "broadcast",
"adapter_id"}` или `{"scope": "cluster_channel", "id"}`; у действия их не больше восьми. Шаг —
`command`, `target` и операнд `level`, `scene`, `kelvin` или `rgb`; пауза — `{"command": "pause",
"pause_ms"}`.

У действия ручки часть кнопки в записи — две половины: `without_controller.action` — поворот вправо,
его поле `back` — влево; обе или ни одной.

Чужая кнопка с готовыми событиями — ответ `200` с новой строкой. Иначе `202`: одна операция сверяет
DB4B с копией, даже если писать в неё нечего, пишет запись и доказывает её чтением, готовит событие,
и последним действие вступает в силу; успех операции говорит реестр, когда оно в силе. Отказ кнопки
оставляет прежнее действие; `settings_changed` — запись или режим на кнопке другие, копия
перечитана, не сохранено ничего; `key_save_dropped` — пока операция шла, устройство удалили, сбросили или
сменили ему режим порта, и сохранять стало некуда. Остальные
ошибки операции — как у [`PUT …/button/settings`](input-devices.md#put-buttonsettings). При
`button_events_not_set_up` действие сохранено, а событие не готово: `events_ready` остаётся
`false`, и повтор того же запроса доделает.

## Светодиод клавиши

Тело `PUT …/keys/{instance_number}/indicator` заменяет всю строку:

| Поле | Значения |
|---|---|
| `mode` | обязательно: `none` — светодиод никто не ведёт, `light` — свет ламп, `own` — своё состояние «включено или выключено» |
| `gesture` | `short_press` (если поля нет), `double_press` или `long_press_start`: чей свет показывать, а у `own` — какой жест его переключает |
| `channel` | только у `own`: номер канала кластера вида `switch`, чьё состояние светодиод показывает и переключает. Без него состояние принадлежит одной клавише |

Что из этого следует — [`key-actions.md`](../../runtime-modules/dali-button/key-actions.md) §Светодиод
клавиши. Ответ `200` — новая строка, у `none` тоже. `202` — кнопка ещё не шлёт события жеста, который
считает `own`: операция открывает его так же, как для действия, и строка вступает в силу с её успехом.
У `light` событий не нужно. Существует ли канал, запись не проверяет: он мог остаться у соседа,
который сейчас молчит; `lit` такой строки — `null`.

Яркость светодиода — у инстанса: `PATCH …/instances/{n}/feedback`
([`input-devices.md`](input-devices.md)).

## Отказы

- `404 instance_not_found` — инстанса нет; `404 not_a_key`, `404 not_a_knob` — жест клавиши не у
  кнопки, жест ручки не у ручки; `400 invalid_resource_id` — такого жеста нет;
- `422 invalid_value`, `message` — путь поля: `action.lit[0].command`,
  `without_controller.action.dark[1].level`;
- `422 button_record_full`, `message` — `without_controller`: своя часть не поместилась в запись;
- `409 conflict`: `settings_not_read` — настройки этой DB4B ещё не читали; `key_actions_full` —
  в контроллере уже 128 действий; `key_saves_busy` — одновременно идут четыре других сохранения;
  `key_save_in_progress` — сохранение этой же клавиши и жеста ещё не кончилось;
  `button_acts_itself` — кнопка в режиме `autonomous` (или режим не прочитан, а запись такая),
  и действие новое: прежнее можно вернуть как есть или убрать;
  `no_own_action` — такая кнопка осталась бы без единой своей команды;
  `no_controllers_group` — запасной кнопке с действием в записи нужна группа контроллеров, а её
  ещё нет; убрать действие можно и так;
  `knob_has_no_push` — у этой ручки нет нажатия, о котором знал бы контроллер;
  `redundancy_peer` — адрес парного контроллера;
- светодиод: `422 feedback_not_supported` — проба Part 332 его у клавиши не нашла;
  `422 no_lamps_to_follow` — `light` при жесте без действия или с действием, которое ламп не называет;
  `404 not_a_key` — инстанс не типа 1; `422 invalid_value`, `message` — имя поля; `409 conflict`:
  `key_indicators_full` — в контроллере уже 128 строк, `button_acts_itself` — кнопка всегда действует
  сама и событий не шлёт, `settings_not_read`, `key_saves_busy`, `key_save_in_progress` и
  `redundancy_peer` — как у действия.
