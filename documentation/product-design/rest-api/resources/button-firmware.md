# Ресурс: Button firmware

Прошивка кнопок DB4B по шине DALI: один пакет на контроллере и одно обновление выбранных
кнопок.

**Границы:** как идёт передача и что решено о ней —
[`firmware-update`](../../runtime-modules/dali-button/firmware-update.md); прошивка
самого контроллера — [`firmware.md`](firmware.md); операции — [`operations.md`](operations.md).
BDD — [`keypad-firmware.feature`](../../../../tests/dali2rust-bdd/features/input_devices/keypad-firmware.feature).

## Маршруты

| Метод | Путь | Ответ |
|---|---|---|
| `GET` | `/api/v1/button-firmware` | `200` — пакет и последнее обновление |
| `GET` | `/api/v1/button-firmware/buttons` | `200` — список узнанных кнопок и подходит ли им пакет |
| `PUT` | `/api/v1/button-firmware/package/parts/{part}` | `204` — часть принята в память |
| `POST` | `/api/v1/button-firmware/package` | `202` `config_write` — собранный пакет проверен и пишется |
| `DELETE` | `/api/v1/button-firmware/package` | `202` `config_write`; `404 not_found`, если пакета нет |
| `POST` | `/api/v1/button-firmware/updates` | `202` `button_firmware_update` |

Отмена — [`POST /operations/{operation_id}/cancel`](operations.md#post-operationsoperation_idcancel).

## `GET /button-firmware`

- `package` — `null` или `version`, `image_bytes`, `gtin`, `hardware_from`, `hardware_to`.
- `update` — `null` или последнее обновление, в том числе законченное: `operation_id`,
  `adapter_id`, `version`, `phase`, `percent`, `seconds_left` (`null` вне передачи) и
  `participants`. Переживает перезагрузку контроллера.
  - `phase`: `sending` → `trying` → `completed`; либо `cancelled`, `interrupted` (контроллер
    отдал шину, или пакет не пережил перезагрузку).
  - `participants` — `short_address`, `from_version` и `state`: `waiting`, `receiving`,
    `left_the_transfer`, `not_answering`, `restarting`, `trying`, а в конце `updated`,
    `went_back`, `no_answer`, `refused` (не принимает этот образ), `incomplete` (после всех
    проходов образ не полон), `cancelled` или `interrupted`.

## `GET /button-firmware/buttons`

Строка на кнопку: `adapter_id`, `short_address`, `firmware_version` и `obstacle` — почему
пакет ей не послать: `another_product`, `another_hardware`, `another_firmware`,
`another_serial`, `identity_unknown`, `up_to_date`; `null`, если подходит или пакета нет.

## Загрузка пакета

Пакет — блоки IEC 62386-105 подряд, без разделителей. Он режется на части по 16 КиБ, все
кроме последней полные; `{part}` считается с нуля. Порядок и повторы не важны, последняя
запись части побеждает. Тело части — байты. `POST package` несёт `size_bytes` и `crc32` всего
пакета (CRC-32 как у zlib). Части живут в памяти до него и перезагрузки не переживают.

| Ошибка | Когда |
|---|---|
| `409 conflict`, `parts_missing` | какой-то части нет или она короче, чем нужно этому размеру |
| `409 conflict`, `update_in_progress` | идёт обновление: пакет занят |
| `422 no_such_part`, `422 part_length` | номер или размер части вне пределов |
| `422 package_checksum` | `crc32` не сошёлся |
| `422 package_length`, `package_information`, `package_block` | это не пакет или в нём испорчен блок |
| `422 package_not_for_db4b` | пакет другого изделия |
| `422 image_header`, `image_checksum`, `image_hardware` | образ внутри пакета не сходится сам с собой или с пакетом |

## `POST /button-firmware/updates`

Тело — `{"adapter_id": 0, "short_addresses": [5, 6]}`. Операция кончается `succeeded`, только
если обновлены все; иначе `failed` с `message = not_every_button_updated` или `interrupted`,
а что с каждой кнопкой — говорит `participants`.

| Ошибка | Когда |
|---|---|
| `422 invalid_value` | список пуст или адрес больше 63 |
| `404 button_not_found` | по адресу нет узнанной кнопки DB4B |
| `422` с кодом из `obstacle` | пакет этой кнопке не подходит; `message` называет кнопку |
| `409 conflict` | `no_package`, `update_in_progress`, `commissioning_active`, `discovery_active` |

Пока обновление не кончилось, скан, discovery, адресация, опознание, замена и сброс кнопки на
этом адаптере отвечают `409 conflict` с `button_update_active`.
