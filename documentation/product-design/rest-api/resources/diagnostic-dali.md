# Ресурс: Diagnostic DALI

Низкоуровневый интерфейс отправки 16-битных кадров DALI — для инструментов
разработки и сервиса. Продуктовый путь им не пользуется.

**Границы:** продуктовые команды — типизированные ресурсы (target-state,
commissioning, атрибуты); правило «продукт не собирает опкоды» и приоритет кадров
этого пути —
[`09-dali-protocol-rules.md`](../../../architecture/09-dali-protocol-rules.md). BDD —
[`diagnostic`](../../../../tests/dali2rust-bdd/features/diagnostic/).

## Маршруты

| Метод | Путь | Назначение |
|---|---|---|
| `POST` | `/api/v1/dali/command` | Валидированная команда: `wire_address` + `command` декодируются доменом |
| `POST` | `/api/v1/dali/level` | Уровень arc power на `wire_address` |
| `POST` | `/api/v1/dali/raw` | Сырой 16-битный кадр без доменного декодирования |

- Поле адреса — `wire_address`, **байт адреса на проводе**, а не short address.
  `repeat_count` — повтор для команд send-twice.
- Каждая ручка публикует диагностический `DaliCommandPayload` (для `raw` — в сыром
  режиме) и ждёт подтверждения — синхронная дисциплина. Семантических команд не
  публикует, runtime-состояние реестра не меняет, операций не создаёт.

## Ответ

Не ресурсный DTO, а тело подтверждения — одинаковое у трёх ручек. Оно приходит `200`,
только когда кадр дошёл до провода, и говорит, что ответил провод:

- `success`, `backward_frame` (`0`, если обратного кадра не было);
- `error` — **статус исполнения** плоской строкой (`execution_failed` / `timeout`,
  `null` при успехе), при наличии — `error_code` (продуктовый код) и `message`;
- `backward_violation: true` — только когда в окне ответа был нарушающий кадр; без
  него поля нет.

**`backward_frame: 0` при `success: false` — не ответ `0x00`, а отсутствие ответа.**
Читать байт, не проверив `success`, значит сфабриковать ответ из тишины. Нарушающий
кадр в окне ответа здесь — тоже отказ `execution_failed`: читаемого содержимого у него
нет ([`ADR-020`](../../../architecture/decisions/ADR-020-violating-backward-frame-is-an-answer.md)),
но от тишины его отличает `backward_violation: true`; ответом его читают только
expert-шаги [commissioning](commissioning.md).

Отказы до провода — обычные `{"error": …}`, как у любого синхронного маршрута:
`503 commands_ingress_overload` / `confirmation_slots_exhausted` / `delivery_rejected`,
`504 confirmation_timeout`; выключенный адаптер — `409 conflict` с `message =
adapter_disabled`, пассивный контроллер — `409 controller_standby` с `Retry-After: 1`,
quiescent mode другого контроллера — `409 controller_quiescent` с `Retry-After`;
тело не JSON — `400 invalid_json`; пара «адрес + команда», которую домен не декодирует (для `command` и
`level`), — `400 invalid_dali_command`.
