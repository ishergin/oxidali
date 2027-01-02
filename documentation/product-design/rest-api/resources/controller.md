# Ресурс: Controller

Сводка контроллера, проверка живости и часы.

**Границы:** настройки подсистем — ресурсы `settings-*`; роль в паре
отказоустойчивости — [`redundancy.md`](redundancy.md); счётчики —
[`stats.md`](stats.md) и [`diagnostics.md`](diagnostics.md).

## Маршруты

| Метод | Путь | Назначение |
|---|---|---|
| `GET` | `/api/v1/controller` | Сводка контроллера |
| `GET` | `/api/v1/health` | Живость, версия, роль, quiescent mode |
| `GET` | `/api/v1/time` | Состояние часов |
| `PUT` | `/api/v1/time` | Задать время и/или часовой пояс |

Все чтения ничего не публикуют на шину. BDD:
[`adapters`](../../../../tests/dali2rust-bdd/features/adapters/) (сводка),
[`system`](../../../../tests/dali2rust-bdd/features/system/) (health),
[`hcl`](../../../../tests/dali2rust-bdd/features/hcl/) (часы).

## `GET /controller`

- `firmware_version` — версия образа, та же, что `version` у `/health`; формат и где
  ещё она видна — [`10`](../../../architecture/10-build-release-and-tooling.md)
  §Firmware version.
- `target_mcu` — `esp32p4` для прошивки и `host` для хост-сборки (выводится из
  архитектуры, а не записан литералом).
- `uptime_ms` — от старта HTTP-поверхности, по тем же часам, что `/health`.
- `home_assistant` — `enabled` и `broker_url` из настроек, `connected` — из самого моста:
  истинно, пока брокер подтвердил и не отклонил каждую подписку сессии, топики правил
  `when mqtt` включительно; включённый мост, которому брокер отказывает, виден как
  неподключённый ([`../../runtime-modules/mqtt-home-assistant/README.md`](../../runtime-modules/mqtt-home-assistant/README.md)
  §Сессия). `own_topics_refused` — топики `when mqtt`, на которые мост в текущей сессии
  не подписался, потому что публикует их сам (не больше восьми, без сессии список пуст;
  [`../../runtime-modules/rules-engine/mqtt-trigger.md`](../../runtime-modules/rules-engine/mqtt-trigger.md)).
  `cluster_face` — то же `{state, node}`, что `own.home_assistant_face` статуса кластера
  ([`cluster.md`](cluster.md) §Статус).
- `adapter_count` — число DALI-адаптеров, фиксируется при загрузке.
- `controller_id` — установка: `controller_id` из
  [`settings-home-assistant.md`](settings-home-assistant.md), общий у пары
  отказоустойчивости; задаётся тем ресурсом или импортом его слайса — так его получает
  standby.
- `node_id` — сам узел: `dali-` и три последних байта его MAC. У двух плат пары он разный,
  нигде не хранится и не реплицируется. На плате MAC известен всегда; `null` — только в
  сборке без сетевого линка, то есть в хостовом стеке.
- `network` — `hostname`, который несёт интерфейс (он равен `node_id`, его несёт запрос
  DHCP), `mac` линка и `ip` его аренды; поле, за которым ничего нет (адрес до аренды, любое
  поле без линка), — `null`.
- `cluster` — `enabled` из настроек узла кластера ([`cluster.md`](cluster.md)).

Почему установка и узел разделены —
[ADR-032](../../../architecture/decisions/ADR-032-installation-and-node-identity.md).

## `GET /health`

`status` (всегда `ok`), `uptime_seconds`, `version`, `role` (`active` / `standby` — по
`application_active` из [`settings-dali.md`](settings-dali.md)) и `quiescent` — держит ли
другой контроллер шину в quiescent mode, пока ни один прямой кадр не уходит
([`../contracts/error-dto.md`](../contracts/error-dto.md) §`controller_quiescent`). Роль
продублирована в теле, хотя есть заголовок `X-Dali2rust-Role`: системы мониторинга
сохраняют разобранный JSON и отбрасывают заголовки. Тот же снимок каждые 2 с приходит на
канал WebSocket `health`.

## `GET` / `PUT /time`

Расписания HCL и правила по времени суток работают только по привязанным часам: пока
`synced: false`, планировщик ничего не публикует. Якорь — SNTP; `PUT` — ручной якорь
на случай, когда SNTP недоступен, и способ задать зону на месте; импорт слайса
`settings` переносит зону с другого контроллера ([`config-transfer.md`](config-transfer.md)).

- `GET`: `synced`, `unix_ms` (`null`, пока часы не привязаны — чтобы клиент не принял
  миллисекунды от загрузки за реальное время), `source`, `timezone` (строка POSIX TZ),
  `local_minutes` (минуты локального времени от полуночи — шкала точек HCL),
  `utc_offset_minutes`.
- `PUT {"unix_ms"?, "timezone"?}` — оба поля необязательны и независимы. Время маршрут
  ставит сам; зону пишет во флеш и вводит в силу воркер реестра по
  `TimezoneUpdateCommand`, и маршрут ждёт его подтверждения. Из двух полей первой вводится
  зона: часы с верным временем и чужой зоной запустили бы расписания не в свой час. К
  `unix_ms` прибавляется время, прошедшее с прихода запроса. Ответ — то же, что `GET`.
  Завершённая синхронизация SNTP затем побеждает ручной якорь.
- Ошибки: неправдоподобное время или зона не строкой, пустая, длиннее 64 байт или с
  NUL — `422 invalid_value`; синтаксис POSIX TZ не проверяется. Флеш занят — `503
  flash_busy`, запись не удалась — `503 store_failed`; в обоих случаях зона остаётся
  прежней. Та же зона, что уже стоит, флеш не трогает. Ошибки доставки и ожидания — общие
  для команд шины ([`../contracts/error-dto.md`](../contracts/error-dto.md)). Ошибка зоны
  оставляет часы прежними; после `504` зона ещё может вступить в силу, и повтор того же тела
  задаёт и зону, и время.
- На пассивном контроллере пары тело с `timezone` — `409 controller_standby`: зону он берёт у
  ведущего, и следующая копия вернула бы прежнюю. Тело с одним `unix_ms` работает и там.
