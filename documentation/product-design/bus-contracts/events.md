# События шины

Семейства событий: кто публикует, кто потребляет, с какой гарантией доставки и что
потребитель вправе предполагать. События описывают факты, которые уже произошли.

Границы: форма payload'ов — объявления `declare_bus_payloads!`
(`dali2rust-contracts/src/msg/events.rs`); команды — [`commands.md`](commands.md);
семантика DALI-результатов со стороны исполнителя —
[`semantic-dali-commands.md`](semantic-dali-commands.md); механика маршрутизации —
[`../../architecture/03-bus-and-backpressure.md`](../../architecture/03-bus-and-backpressure.md).

## Доставка

События маршрутизируются по объявленному виду, а событие — единственный носитель факта —
публикуется через `publish_required`; механика обоих правил —
[`../../architecture/03-bus-and-backpressure.md`](../../architecture/03-bus-and-backpressure.md).
Класс каждого вида — столбец «Доставка» ниже: `required` — факт, который перечитать
неоткуда; best-effort — уведомление, после потери которого потребитель перечитывает
состояние.

**Имена**: `Dali<Object><Verb>Event` для результатов DALI, `<Resource>ChangedEvent` для
реестра; суффикс `Event` обязателен.

## Семейства

| Семейство | События | Издатель | Потребители | Доставка |
|---|---|---|---|---|
| Изменения реестра | `AdapterSettingsChangedEvent`, `VirtualLampChangedEvent`, `PhysicalDeviceChangedEvent`, `GroupChangedEvent`, `GroupMatrixChangedEvent`, `SceneChangedEvent`, `SceneMatrixChangedEvent`, `InputDeviceChangedEvent`, `KeyActionsChangedEvent` | registry worker | WS; MQTT (лампы, устройства, группы, матрица групп, сцены, устройства ввода, действия клавиш); правила (лампы, устройства, группы, сцены, устройства ввода — перекомпиляция имён; действия клавиш — перечитать их и светодиоды) | best-effort |
| Расписания HCL | `HclScheduleChangedEvent` | registry worker | HCL, дисплей | best-effort |
| Runtime | `RuntimeStateChangedEvent` | registry worker | WS, MQTT, HCL, правила | best-effort |
| Настройки | `PollerSettingsChangedEvent`, `DaliSettingsChangedEvent`, `HomeAssistantSettingsChangedEvent`, `RedundancySettingsChangedEvent`, `PoliciesChangedEvent`, `DisplaySettingsChangedEvent`, `ClusterSettingsChangedEvent` | registry worker | поллер; арбитраж, правила и кластер; — ; воркер репликации; — ; дисплей; кластер | best-effort |
| Операции | `OperationStatusChangedEvent` | operation tracker | WS, дисплей | best-effort |
| Сигналы исполнителей | `OperationWorkerSignalEvent` | `DaliWorker`, реестр, оркестратор, MQTT, правила, OTA, HTTP | operation tracker | **required** |
| Результаты DALI | [ниже](#результаты-dali) | `DaliWorker`; recall сцены — и sniffer translator; синтетический исход ячейки применения с ошибкой — оркестратор | по виду | по виду |
| Наблюдения | `DaliObservedFrameEvent` | sniffer translator | проектор, реестр, дисплей, кластер | **required** |
| Вход Part 103 | `DaliInputEventObservedEvent`, `DaliInputDeviceLifecycleEvent`, `DaliInputManualConfigEvent`, `BusUnitNvmObservedEvent`, `BusUnitQuiescenceObservedEvent`, `BusUnitIdentificationObservedEvent` | sniffer translator | реестр; правила, MQTT, WS, дисплей, кластер (по виду) | **required** |
| Результаты Part 103 | `Dali103ScanStartedEvent`, `Dali103ScanProgressEvent`, `Dali103InstanceConfiguredEvent`, `Dali103DeviceConfiguredEvent`, `Dali103ManualConfigReadEvent`, `Dali103ButtonReadEvent`, `Dali103ButtonSettingsChunkEvent`, `Dali103ButtonSettingsReadEvent`, `Dali103ButtonStatisticsReadEvent`, `Dali103KeySavedEvent`, `Dali103ButtonReplacedEvent`, `Dali103ButtonReplaceAbandonedEvent`, `Dali103ButtonResetEvent` | `DaliWorker` | реестр; закрывающий — и поллер | **required** |
| Режим порта кнопок DB4B | `ButtonPortModeChangedEvent` | реестр | правила | **required** |
| Присутствие кнопок DB4B | [ниже](#присутствие-кнопок-db4b) | `DaliWorker`, поллер, реестр | реестр, поллер, WS | по виду |
| Отказоустойчивость | [ниже](#отказоустойчивость) | `DaliWorker`, арбитраж, реестр, хранилище слайсов, HTTP | по виду | по виду |
| Правила | `RulesChangedEvent`, `RulesActivationEvent` | rules worker | WS | best-effort |
| Светодиод клавиши | `KeyIndicatorChangedEvent` | rules worker | WS, MQTT | **required** |
| Home Assistant | `HomeAssistantDiscoveryPublishedEvent` | MQTT bridge | operation tracker | **required** |
| Сообщения брокера | `MqttRuleMessageEvent` | MQTT bridge | правила (`when mqtt`) | **required** |
| Датчики комнат | `RoomSensorHeardEvent`, `RoomSensorsLostEvent` | MQTT bridge | воркер комнат | **required** |
| Кластер | `ClusterStateChangedEvent` | воркер кластера | WS, мост Home Assistant (лицо, только пробуждение) | best-effort |
| Входы кластера | `ClusterInputEventObservedEvent` | приёмник кластера | WS, правила | **required** |
| Передача кластера | `ClusterRelayOutcomeEvent` | поток `cluster_relay` | operation tracker | **required** |
| Лампы канала | `ClusterLampsCommittedEvent` | registry worker | apply orchestrator | **required** |
| Ход ламп канала, плавность комнаты | `ClusterLampsProgressEvent`, `RoomFadeOutcomeEvent` | apply orchestrator | operation tracker | **required** |
| Опрос группы | `DaliGroupPresenceProbedEvent` | `DaliWorker` | apply orchestrator | best-effort: потеря кончается сроком пакета как «неизвестно» |
| Горят ли лампы | `DaliLampPowerReadEvent` (`lit`: горит хоть одна, не горит ни одна, неизвестно) | `DaliWorker` | правила, rooms worker | best-effort: потеря кончается сроком вопроса |
| Ночь комнат | `NightChangedEvent` | rooms worker | WS, репликация, правила, MQTT | **required** |
| Загрузка и сервис | `IpAddressAssignedEvent`, `PersistenceLoadResultEvent`, `StatsReportedEvent`, `DaliEventPayload` | композиция; `DaliWorker` | дисплей и кластер; остальные observed-only | best-effort |

## Изменения реестра

- **Уведомление, а не снимок.** Payload изменённого ресурса — идентичность
  (`adapter_id` + id); `AdapterSettingsChangedEvent` несёт ещё имя и `enabled`, но их
  никто не читает: потребитель перечитывает состояние через read-port. Поэтому
  потерянное событие стоит устаревшего экрана до следующего изменения, а не
  испорченного состояния.
- Одно событие на эффективный коммит; чанковая серия — одно на коммит серии.
- `GroupMatrixChangedEvent` не называет группы, которые сдвинул: потребитель,
  которому это важно (мост Home Assistant), проходит по всем группам адаптера.

## `RuntimeStateChangedEvent`

Единственное событие о volatile-состоянии лампы; публикуется реестром **только после**
коммита `RegistryRuntimeUpdateCommand` или `RegistryLevelTransitionCommand`
([`commands.md`](commands.md) §Runtime-команды реестра). MQTT, WebSocket, HCL и
правила строят видимое состояние из него, а не из результатов DALI и не из наблюдений
сниффера.

- Событие одно на каждое **различное итоговое состояние**: `virtual_lamps` и
  `short_addresses` — наборы ламп и устройств, которые коммит привёл к нему. Лампа с другим
  итогом — в другом событии; лампа, о которой факт не сказал ничего нового, — ни в каком
  ([`ADR-041`](../../architecture/decisions/ADR-041-one-message-for-many-lamps.md)).
- `state_setpoint` / `state_observation` — **снимок записи после коммита**: `None`
  здесь значит «никому не известно». Правила и HCL берут состояние отсюда; мост
  Home Assistant и воркер WebSocket — из реестра в момент отправки.
- `commit_source`, `commit_dimensions` и `commit_holds_hcl` описывают **сам коммит**:
  кто его совершил, какие размерности (яркость, цвет) он сдвинул и объявляет ли он себя
  ручным вмешательством; цвет, который коммит сделал неизвестным (чужая активация, чьё
  значение не прочесть), сдвигает цвет так же, как названный
  ([`../runtime-modules/hcl-scheduler/README.md`](../runtime-modules/hcl-scheduler/README.md)
  §Override). Судить по снимку о том, что сделал коммит, нельзя: гир, несущий цвет от HCL, ответил
  бы «коммит заявил цвет» на любой чужой `DAPC`. На этих полях стоит override-логика
  HCL.
- Лампа названа и для коммита по short address: реестр делает обратный поиск привязки,
  потому что потребитель разрешить её сам не может. Устройство без привязки есть только в
  `short_addresses`.

## Операции

- `OperationStatusChangedEvent` — каждый переход статуса операции с ключом и
  компактной ошибкой ([`../runtime-modules/operation-tracker/README.md`](../runtime-modules/operation-tracker/README.md)).
- `OperationWorkerSignalEvent` (`WorkerStarted` / `WorkerSucceeded` / `WorkerFailed`
  по workflow correlation id) — единственный носитель исхода работы. Другие концы
  операции (отказ доставки, вытеснение, сброс, TTL) —
  [`operation-tracker`](../runtime-modules/operation-tracker/README.md).

## Результаты DALI

| Событие | Потребители | Доставка | Что значит |
|---|---|---|---|
| `DaliTargetStateAppliedEvent` | проектор, реестр, дисплей | required | Уставка стала истинной на проводе; несёт scope, идентичности, setpoint, признак DAPC, источник и `hold_hcl` команды и монотонную метку момента применения; `level_source` — чей уровень: команды, таблицы комнат, свой у каждой лампы (в её событии) или только ламп вне комнат |
| `DaliLevelTransitionAppliedEvent` | проектор, реестр, поллер, кластер | required | Наш recall границы, `UP`, `DOWN` или шаг ушёл на провод; несёт scope, идентичности (у лампы и короткий адрес, куда ушёл кадр), глагол, источник и `hold_hcl` команды и монотонную метку, а уровня не несёт. Recall на группу или broadcast взводит плитку группы Home Assistant, как включение; `UP` и `DOWN` её не трогают, а поллер ставит по ним чтение каждого участника |
| `DaliStopFadeAppliedEvent` | кластер | required | Наш `DAPC(MASK)` ушёл на провод; несёт scope, идентичности, источник и монотонную метку. Единственный носитель исполненной остановки фейда, по нему воркер кластера пересылает её каналу |
| `DaliTargetStateFailedEvent` | дисплей, комнаты | best-effort | Отказ исполнения; ждущий узнаёт о нём по подтверждению |
| `DaliSceneRecalledEvent` | проектор, реестр, правила, дисплей | required | Recall сцены на адрес, куда ушёл кадр, источник и `hold_hcl` коммита; recall лампы несёт и её `virtual_lamp_id`, по которому дисплей называет лампу и тогда, когда адреса нет. Наш публикует `DaliWorker` — с `error`, если кадр не ушёл на шину, и тогда его показывает только дисплей; чужой — sniffer translator. Без `error` реестр ведёт по нему активную сцену адаптера: broadcast-recall её ставит, recall на группу, адрес или лампу — снимает |
| `DaliGroupMembershipProgrammedEvent` | реестр, трекер, оркестратор | required | Ячейка членства запрограммирована; несёт маску readback'а |
| `DaliSceneProgrammedEvent` | реестр, трекер, оркестратор | required | Строка сцены запрограммирована; несёт readback уровня и эхо записанного |
| `DaliAttributesReadEvent` | реестр, проектор | required | Один чанк на группу атрибутов; секцию `RuntimeStatus` применяет только проектор |
| `DaliAttributeReadOutcomesEvent` | трекер, проектор, поллер | required | Исход каждой группы одного чтения; публикуется и на успехе, и на отказе, до терминального сигнала |
| `DaliAttributesWrittenEvent` | реестр, оркестратор | required | Принятое гиром (readback), а не запрошенное; на каждую исполненную запись, с ошибкой исполнения, если она была |
| `DaliMemoryBankReadEvent` / `...AbortedEvent` | реестр | required | Чанки одного логического чтения банка / отмена staging'а |
| `DaliDiscoveryProgressEvent` | реестр, дисплей | required | Одно устройство скана, по мере обхода |
| `DaliDiscoveryScanReconciledEvent` | реестр | required | Итог чистого скана известных адресов: маска подтверждённых |
| `DaliDiscoveryCompletedEvent` / `...FailedEvent` | — | best-effort | Observed-only: исход операции несут сигналы |
| `DaliDeviceIdentifiedEvent`, `DaliAddressingCompletedEvent`, `DaliDeviceReplacedEvent` | трекер; реестр (адресация, замена) | required | Результаты коммиссионинга, провал — тем же событием |
| `DaliBusHealthProbedEvent` | поллер, дисплей | best-effort | Итог широковещательного health-probe: контроль ответил, вердикт `Clear` / `One` / `Several` и ответ на `QUERY POWER FAILURE`, если о нём спрашивали |

Правила, которые потребитель вправе предполагать:

- **Runtime — только через проектор** и `RegistryRuntimeUpdateCommand` /
  `RegistryLevelTransitionCommand`
  ([`../runtime-modules/state-fanout/README.md`](../runtime-modules/state-fanout/README.md));
  доказательства (чанки чтения, запись, итог скана, чтение банка) реестр коммитит сам
  и публикует `PhysicalDeviceChangedEvent`.
- **Чанки банка памяти**: одно логическое чтение порождает несколько событий, каждое
  несёт начальное смещение всего чтения; реестр копит их по correlation id и коммитит
  только на чанке с `last_chunk`. Провал или таймаут отменяет staging, состояние
  операции несёт `OperationStatusChangedEvent`.
- **Набор типов устройства** едет в прогрессе скана как `Option<DeviceTypeSet>`; что
  значат `None` и пустой набор и как реестр их сливает —
  [`../../architecture/09-dali-protocol-rules.md`](../../architecture/09-dali-protocol-rules.md)
  §Device types and memory banks.
- **Сцена**: как из readback'ов программирования выводится applied-строка —
  [`../rest-api/contracts/state-contracts.md`](../rest-api/contracts/state-contracts.md)
  §`SceneRow`. Recall не меняет applied-матрицу.
- **Метки времени** applied-факта, recall, наблюдения и секции `RuntimeStatus`
  упорядочивают наблюдения в реестре
  ([`../../architecture/06-registry-and-persistence.md`](../../architecture/06-registry-and-persistence.md)
  §Merge rules).

## Наблюдения сниффера

`DaliObservedFrameEvent` публикует только sniffer translator; какие кадры он понимает —
[`../runtime-modules/sniffer-translator/README.md`](../runtime-modules/sniffer-translator/README.md).

- Публикуются только понятые кадры: `TargetStateObserved`, `LevelTransitionObserved`,
  `DimmingObserved` (чужие `UP` и `DOWN`), `FadeStopObserved` (`DAPC` MASK),
  `SceneWriteObserved`, `SceneRemovalObserved`, `GroupAddObserved` и
  `GroupRemovalObserved` (номер группы — `written_group`). Варианты `UnknownObserved` и
  `SceneRecallObserved` в контракте остаются без производителя; на первый у проектора
  есть счётчик на случай нового производителя.
- `raw_frame` и `decode_status` — диагностическое свидетельство, не продуктовые
  данные.
- Наблюдение — единственный носитель чужой команды для кластера, поэтому оно
  обязательное. `DimmingObserved` читает ещё проектор, запись состава группы и
  сцены — реестр, а `FadeStopObserved` — только кластер.
- `GO TO SCENE` транслятор публикует не наблюдением, а фактом `DaliSceneRecalledEvent`
  с источником `Sniffer`: проектор, реестр, правила и дисплей видят recall — наш или
  чужой — одним событием.
- Раскрывает наблюдение проектор
  ([`../runtime-modules/state-fanout/README.md`](../runtime-modules/state-fanout/README.md));
  реестр по групповым кадрам взводит «группой командовали» для плиток Home Assistant.
  Запись сцены свет не меняет: её проектор пропускает, а реестр сбрасывает уровень
  сцены прибора ([`../runtime-modules/registry/README.md`](../runtime-modules/registry/README.md)).
  MQTT и WebSocket не обновляют видимое состояние из наблюдения напрямую.

## Вход Part 103

Нажатие, переход датчика или отчёт о питании панели перечитать неоткуда, поэтому
все три события транслятор публикует через `publish_required`.

- `DaliInputEventObservedEvent` — декодированное событие инстанса: схема, адресная
  информация источника, тип, сырые 10 бит и типизированное значение. Тип инстанса для
  схемы 2 подставляет транслятор — ниже по течению его уже не восстановить
  ([`../runtime-modules/sniffer-translator/README.md`](../runtime-modules/sniffer-translator/README.md));
  схема 0 идентичности устройства не несёт
  ([`../../architecture/09-dali-protocol-rules.md`](../../architecture/09-dali-protocol-rules.md)).
  `heard_passive` — событие услышано, когда контроллер не вёл шину: нажатие с этим признаком не
  исполняет ни правило, ни действие клавиши и не уходит в кластер
  ([ADR-018](../../architecture/decisions/ADR-018-controller-redundancy.md)).
- `DaliInputDeviceLifecycleEvent` — power cycle устройства ввода.
- `BusUnitNvmObservedEvent` — изменение NVM-переменных контроллера как блока Part 103,
  сделанное с шины: копия, с которой шла модель, её ревизия, наблюдённые значения и номер
  изменения. Реестр переносит только поля, отличающиеся от копии, и подтверждает номер
  ([ADR-030](../../architecture/decisions/ADR-030-controller-as-a-part-103-bus-unit.md)).
- `BusUnitQuiescenceObservedEvent` — другой контроллер начал или продлил quiescent mode
  (остаток срока в мс) или закончил его (`null`), под номером отчёта. Реестр держит срок
  в RAM, не персистит и подтверждает номер; повтор того же номера переносит срок на
  оставшееся, более старый номер отвергается.
- `BusUnitIdentificationObservedEvent` — другой контроллер запустил процедуру
  идентификации этого (остаток срока в мс) или прервал её (`null`), под своим номером
  отчёта. Срок и подтверждение живут так же, как у quiescent mode.

Результаты команд Part 103 (`Dali103Scan*`, `Dali103InstanceConfiguredEvent`,
`Dali103DeviceConfiguredEvent`, `Dali103ManualConfigReadEvent`, `Dali103ButtonReadEvent`)
реестр проецирует в записи устройств ввода. `Dali103ManualConfigReadEvent` несёт байты
ручной настройки Part 333 устройства (`instance_number` — `None`) или инстанса; `written`
называет части, чья пара ушла на провод, у скана он 0. Как реестр кладёт байты и что они
значат — в [ресурсе](../rest-api/resources/input-devices.md).
`Dali103DeviceConfiguredEvent` несёт байт `QUERY DEVICE STATUS`; реестр кладёт его в запись.
Окно NVM он отсчитывает только при `written` — после записи переменной уровня устройства, а не
после чтения настроек кнопки.
`Dali103ButtonReadEvent` — вердикт скана о банках памяти одного адреса: `button` — что
сообщила о себе кнопка DB4B, `null` — по адресу доказанно не она, и запись о кнопке
снимается. Найденную кнопку поллер спрашивает сразу. Скан, который банки не дочитал, события не публикует, и реестр остаётся при
том, что знал.

`DaliInputManualConfigEvent` — устройство сообщило, что его настроили вручную (Part 333
§9.3): короткий адрес (`null` — MASK) и источник из Table 2 — переменная Part 103 или
3xx инстанса данного типа, переменная устройства, сменённый адрес с прежним значением
или переменная фичи. Номера инстанса в событии нет. Реестр отмечает время на записях
названных адресов и публикует `InputDeviceChangedEvent`; правила будят
`manual config changed` для каждого названного адреса.

## Настройки кнопок DB4B

`Dali103ButtonSettingsChunkEvent` несёт часть записи, `Dali103ButtonSettingsReadEvent` закрывает
чтение: поколение, контрольная сумма, число частей и `written_here` — эту запись сделал сам
контроллер, а не нашёл. Оба — **required** с одним бюджетом. Реестр
собирает части одного `correlation_id` и принимает запись целиком, когда сошлись число частей и
сумма; ноль частей значит «та же запись, что у вас». Удавшаяся запись настроек кончается теми же
событиями.

`ButtonPortModeChangedEvent` (**required**) — у кнопки сменился режим порта, номера клавиш
сдвинулись, и реестр перечислил инстансы заново. Источник не важен: своя запись, телефон, скан.
Воркер правил выключает включённые правила с триггером от инстанса этого устройства. Пока
документ не компилируется, он помнит устройство и выключает их при первой удачной компиляции;
память живёт не дольше воркера, перезагрузка её теряет.

`Dali103KeySavedEvent` (**required**) — кнопка приняла свою часть действия клавиши: по его
корреляции реестр вводит в силу действие, которое держал, и публикует `KeyActionsChangedEvent` с
адресом устройства. Операцию закрывает он же: `key_save_dropped`, если держать уже нечего, иначе
ошибкой из поля `error` — действие сохранено, а событие на кнопке не готово, — и успехом без неё.
Отказ операции с той же корреляцией отпускает действие. То же событие
выходит, когда действия принесла, унесла на другой адрес или потеряла сама кнопка. Потерянный
`KeyActionsChangedEvent` стоит одной клавиши до следующего изменения, поэтому движок правил
перечитывает действия и по своему таймеру. То же событие и та же ревизия говорят о смене строки
светодиода клавиши.

`KeyIndicatorChangedEvent` (**required**) — что контроллер велит светодиоду клавиши: `lit` — горит, не
горит или `None`, пока неизвестно. Это единственный носитель своего состояния клавиши для Home
Assistant; кадр на провод о нём не говорит: светодиод погашен и у неизвестного.

`Dali103ButtonReplacedEvent` (**required**) — новая кнопка с серийным номером `serial` ответила на
старом адресе: реестр отдаёт ей имя, заметки, действия и инстансы прежней и забывает адрес, с которого она ушла.
`Dali103ButtonReplaceAbandonedEvent` (**required**) — операция сорвалась до смены адреса, и реестр
забывает намерение; потерянное, оно остаётся до следующей замены или другой кнопки на том адресе.
`Dali103ButtonResetEvent` (**required**) — кнопка сброшена: действия и прочитанные значения
инстансов забыты, имя осталось. Повтор любого из двух ничего не меняет.

## Присутствие кнопок DB4B

Модуль — [`../runtime-modules/dali-button/README.md`](../runtime-modules/dali-button/README.md)
§На месте ли кнопка.

- `Dali103ButtonStatusReadEvent` (**required**, `DaliWorker` → реестр и поллер) — чем кончился
  один `QUERY DEVICE STATUS`: `answer` — тишина, искажённый ответ или байт статуса;
  `controllers_group` — свободная группа устройств, если команда просила её найти и кнопка
  ответила. Без вердикта (уступка оператору, занятая линия, отказ гейта) события нет, есть только
  подтверждение с ошибкой: принять его за тишину нельзя.
- `Dali105FirmwareStepEvent` (**required**, `DaliWorker` → воркер обновления по корреляции) — чем
  кончился один шаг Part 105: `step` и `answer` — тишина, байт или искажённый ответ.
- `Dali105FirmwareBlockEvent` (**required**, `DaliWorker` → воркер обновления по корреляции) —
  чем кончился блок: `Accepted`, `Faulty`, `NobodyReceives` или `Paused` с кадром, с которого
  продолжать, и причиной. Отказ без вердикта и факт, не вошедший в шину (`firmware_event_lost`),
  отправитель обоих узнаёт из подтверждения с ошибкой.
- `ButtonFirmwareChangedEvent` (**required**, воркер обновления → WS) — сменился пакет или ход
  обновления: фаза, целый процент или состояние кнопки. Самих данных не несёт: кадр строится
  чтением порта.
- `ButtonWatchChangedEvent` (**required**, поллер → реестр) — запросы кнопкам адаптера стоят,
  и почему, или снова идут (`paused_by` — `null`).
- `ButtonPresenceChangedEvent` (best-effort, реестр → WS) — состояние одной кнопки целиком, в
  форме `presence` из [ресурса](../rest-api/resources/input-devices.md#get-button).

## Отказоустойчивость

- `Dali103ArbitrationProbedEvent` (best-effort, воркер арбитража) — вердикт зонда и отметка,
  что ответ пришёл после молчания неподтверждённой группы
  ([`../runtime-modules/redundancy/README.md`](../runtime-modules/redundancy/README.md)
  §Обнаружение).
- `Dali103ControllersGroupAnsweredEvent` (**required**, `DaliWorker` → реестр) — ещё не
  подтверждённая группа контроллеров ответила на зонд чистым «да»; номер — тот, который
  спросили, и реестр сверяет его со своим. Следующие «да» той же группы события не дают.
- `Dali103HandoverSentEvent` (best-effort, воркер арбитража) — пир включён и ответил
  чистым кадром на `QUERY APPLICATION CONTROLLER ENABLED`, можно уходить в пассив.
- `RedundancyTransitionEvent` (best-effort, подписчиков нет) — решение сменить роль с причиной
  и метками; журнал переходов хранит сам воркер арбитража и отдаёт REST. Уходит вместе с
  командой реестру, раньше её фиксации, поэтому роль по нему не читают.
- `ConfigSlicePersistedEvent` (best-effort, обёртка хранилища слайсов → воркер
  репликации) — во флеш лёг переносимый слайс. Публикуется на первую запись серии, а
  сам факт держит отметка, которую воркер читает на каждом обороте: событие только
  будит, и его потеря задерживает пробуждение пира до следующего оборота.
- `PeerConfigChangedEvent` (best-effort, HTTP `POST /api/v1/redundancy/config-changed`
  → воркер репликации) — пир записал переносимый слайс. Событие только будит проход;
  потерянное стоит периода, после которого проход идёт сам.
- `RegistrySliceReloadedEvent` (required, правила, комнаты и поллер) — импорт или репликация
  изменили слайс-стор на узле, и реестр перечитал себя или, если перечитать не удалось,
  удерживает записанное от сброса; или реестр прочитал слайс, удержанный после ошибки
  чтения. Это событие, а не команда, потому что команда доходит ровно до одного
  владельца, а перечитать своё обязан каждый держатель персистентного состояния. Имя
  слайса в payload'е — повод, а не фильтр: перечитывать нужно по самому факту события.

На шине смену роли объявляет `DaliSettingsChangedEvent`, когда её уже держит реестр;
клиентам (WebSocket, MQTT) она событием не передаётся — её несут заголовок
`X-Dali2rust-Role` и `/api/v1/health`.

## Сообщения брокера

`MqttRuleMessageEvent` — одно сообщение на топике, за которым мост следит для триггеров
`when mqtt`: топик, до 48 байт payload и признак `truncated`, если payload был длиннее.
Какие сообщения доходят до события и с каким темпом, решает мост
([`../runtime-modules/mqtt-home-assistant/README.md`](../runtime-modules/mqtt-home-assistant/README.md),
[`ADR-033`](../../architecture/decisions/ADR-033-mqtt-rule-trigger.md)).

## Настройки

- `PollerSettingsChangedEvent` и `DaliSettingsChangedEvent` — **снимки** применённых
  значений. Поллер перенастраивается по своему событию без рестарта; `DaliWorker` читает
  настройки DALI из read-port в момент применения, а событие будит арбитраж и
  правила.
- `HomeAssistantSettingsChangedEvent` — уведомление без секрета, только `enabled`. Мост
  на него сознательно не подписан (`ADR-015`).
- `RedundancySettingsChangedEvent` будит простаивающий воркер репликации — свежий
  `peer_url` пробуется сразу. Арбитраж и применение политик читают свои настройки
  из read-port и событием не управляются.
- `DisplaySettingsChangedEvent` будит выключенный дисплей, который по секундному
  таймеру не обновляется; настройки воркер берёт из снимка реестра.
- `ClusterSettingsChangedEvent` несёт только `enabled` и только будит воркер кластера:
  настройки узла он читает из read-port.
- `ClusterStateChangedEvent` несёт только предмет (`Status`, `Info`, `Inputs`) и только
  будит: воркер WebSocket строит кадр предмета (`ClusterStatus`, `ClusterInfo`,
  `ClusterInputs`) из портов кластера. Воркер кластера публикует его, когда меняется
  отпечаток предмета, не чаще раза за такт, и повторяет на следующем такте, если вход
  шины кадр не принял.
- `ClusterInputEventObservedEvent` — событие входного устройства соседа, которое приёмник
  кластера взял: номер узла, адаптер, короткий адрес, экземпляр, тип, три группы
  экземпляра, схема, сырые 10 бит, вид и значение, монотонное время приёма. Перечитать его
  неоткуда, поэтому оно идёт через `publish_required`. Его читают WebSocket и правила.
- `ClusterRelayOutcomeEvent` — шаг записи, переданной другому узлу: корреляция операции,
  узел, исход (`sent`, `applied`, `refused`, `unreachable`, `unknown`, `not_applied`),
  HTTP-статус соседа и его `error` и `message` до 32 байт или причина. Единственный носитель
  исхода, поэтому идёт через `publish_required`; на одну передачу — не больше двух
  ([`cluster-relay.md`](../rest-api/resources/cluster-relay.md)).

## Загрузка и сервис

- `IpAddressAssignedEvent` — адрес получен; потребители — дисплей и воркер кластера,
  которого адрес только будит: аренду он читает из порта сети.
- `PersistenceLoadResultEvent` — по одному на слайс при гидрации на старте
  (`Loaded` / `Defaults` / `Failed`, при `Failed` применены умолчания). Сводка
  гидрации на шину не публикуется.
- `StatsReportedEvent` — объявлен, издателя нет
  ([`../runtime-modules/stats/README.md`](../runtime-modules/stats/README.md)).
- `DaliEventPayload` — сырое эхо диагностического пути.

Подключения WebSocket и MQTT событий не порождают — это счётчики `/api/v1/diagnostics`.
