# Реестр ID-префиксов BDD

Единственная точка выделения префиксов `@id` для сценариев
`tests/dali2rust-bdd/features/**`.

Границы: здесь только префиксы. Формат тегов и правила сценариев —
[`05-testing-and-bdd.md`](../../architecture/05-testing-and-bdd.md); сами сценарии и их
номера — в дереве `features/`.

## Правила

- Префикс оканчивается дефисом; внутри могут быть ещё дефисы (`SET-HA-`).
- `scripts/verify_bdd_ids.sh` берёт префиксы из первой колонки таблицы ниже, поэтому
  префикс существует, только пока он в ней.
- Новый домен регистрирует префикс здесь до первого сценария. Новый сценарий берёт
  свободный номер под префиксом своего домена; номер удалённого сценария не
  переиспользуется.
- Список занятых номеров даёт само дерево:
  `grep -rhoE '@id:[A-Za-z0-9-]+' tests/dali2rust-bdd/features | sort -u`.

## Префиксы

| Префикс | Каталог `features/` | Домен |
|---|---|---|
| `ADP-` | `adapters/` | DALI-адаптеры и сводка контроллера |
| `BTN-` | `button/` | Кнопка DALI с питанием от шины: кадры на проводе и поведение связки кнопок, ламп и контроллера |
| `BUS-` | `contracts/` | Доставка HTTP → шина → провод |
| `CFG-` | `config_transfer/` | Слайсы конфигурации: манифест, экспорт, импорт |
| `CLU-` | `cluster/` | Кластер: каналы, сцены и лампы между узлами |
| `COMM-` | `commissioning/` | Коммиссионинг control gear |
| `CONT-` | `contracts/` | Соответствие HTTP-команды сообщению шины и кадру DALI |
| `DALI-` | — | *(removed)* не переиспользуется: сценарии перешли в `DIAG-` и `SYS-` |
| `DIAG-` | `diagnostic/` | Диагностика: сырой путь `/api/v1/dali/*` и `/api/v1/diagnostics` |
| `GRP-` | `groups/` | Группы |
| `HCL-` | `hcl/` | Расписания HCL и планировщик |
| `INP-` | `input_devices/` | Устройства ввода IEC 62386-103 |
| `KEYPAD-` | `input_devices/` | Кнопка DB4B со стороны контроллера: узнавание, присутствие и группа контроллеров, настройки, действия клавиш, обновление |
| `MQTT-` | `mqtt_home_assistant/` | Мост MQTT / Home Assistant |
| `OP-` | `operations/` | Операции |
| `PD-` | `physical_devices/` | Физические устройства |
| `PERS-` | `persistence/` | Персистентность слайсов |
| `POL-` | `poller/` | Поллер |
| `POLICY-` | `policies/` | Политики `systemFailureLevel` / `powerOnLevel` |
| `PWR-` | `poller/` | Обнаружение цикла питания gear: `QUERY POWER FAILURE` в пробе шины и обход |
| `RED-` | `redundancy/` | Резервирование контроллера |
| `REG-` | `groups/`, `scenes/` | Реестр: desired против applied у групп и сцен |
| `RULE-` | `rules/` | Движок правил |
| `SCN-` | `scenes/` | Сцены |
| `SET-DALI-` | `settings_dali/` | Настройки DALI |
| `SET-DISP-` | `settings_display/` | Настройки дисплея |
| `SET-HA-` | `settings_home_assistant/` | Настройки Home Assistant |
| `SET-POL-` | `settings_poller/` | Настройки поллера |
| `STATS-` | `stats/` | Статистика `/api/v1/stats` и её причины `/api/v1/stats/causes` |
| `SYS-` | `system/` | Сквозное поведение стека: загрузка, здоровье, композиция, интеграция, таймаут подтверждения и параллельные команды |
| `VL-` | `virtual_lamps/` | Виртуальные лампы |
| `WEB-` | `web_ui/` | Раздача встроенного веб-интерфейса |
| `WS-` | `websocket/` | WebSocket |
