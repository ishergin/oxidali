# Семантические DALI-команды

Продуктовые модули публикуют намерение — «эта лампа на этот уровень», «эта ячейка
членства» — а `DaliWorker` превращает его в последовательность кадров IEC 62386.
Здесь — семейства команд и их смысл.

Границы: поля — объявления `declare_bus_payloads!` в `dali2rust-contracts/src/msg/`;
правила протокола на проводе (продуктовый и диагностический путь, приоритет, транзакции,
чтение ответов, адресация) —
[`../../architecture/09-dali-protocol-rules.md`](../../architecture/09-dali-protocol-rules.md);
очередь и гейты исполнителя —
[`../runtime-modules/dali-worker/README.md`](../runtime-modules/dali-worker/README.md);
кто какую команду публикует — [`semantic-dali-coverage-matrix.md`](semantic-dali-coverage-matrix.md).

## Правило продуктового пути

Продуктовый модуль публикует семантическую команду `Dali<Verb><Object>Command` /
`Dali103<Verb>Command` либо команду реестра, настроек или операции и никогда не
собирает опкод или кадр; сырой `DaliCommandPayload` — только диагностический путь
([09 §Product path](../../architecture/09-dali-protocol-rules.md#product-path-and-diagnostic-path)).
Новый продуктовый сценарий, отправляющий DALI, обновляет этот каталог, матрицу
покрытия, BDD-сценарий и контрактный тест.

Команды несут только бизнес-намерение; корреляция, происхождение и адаптер шины — в
конверте ([`commands.md`](commands.md) §Конверт). Цель внутри payload'а —
`DaliTargetScope` (`VirtualLamp`, `Short`, `Group`, `Broadcast`; `AddressRange`
зарезервирован) или `DaliProgramTarget` (`VirtualLamp` / `Short`) — это DALI-адресат,
а не маршрут шины. Уровень и цвет — в единицах продукта
([`shared-state-contracts.md`](shared-state-contracts.md)).

## Управление светом

**`DaliSetTargetStateCommand`** — единственная команда «поставить свет». Один
`LightSetpoint` (питание, уровень, цвет; смысл полей —
[`../rest-api/contracts/state-contracts.md`](../rest-api/contracts/state-contracts.md))
на лампу, короткий адрес, группу или broadcast.

- `VirtualLamp` разрешается в короткий адрес **воркером в момент исполнения**:
  перепривязка во время полёта уходит на новое устройство, а лампа, отвязанная к этому
  моменту, даёт `DaliTargetStateFailedEvent` с `vl_unbound`.
- Покомандного фейда нет: длительность любого перехода живёт в гире (`fadeTime`) и
  пишется через `DaliWriteAttributesCommand`.
- `hold_hcl` — объявляет ли команда ручное вмешательство для HCL
  ([`../runtime-modules/hcl-scheduler/README.md`](../runtime-modules/hcl-scheduler/README.md)
  §Override). Признак едет через applied-факт, проектор и реестр в `commit_holds_hcl`
  коммита; `DaliRecallSceneCommand` несёт его так же.
- `over_level` — уровень, на котором лампа должна стоять, чтобы команда исполнилась; его ставит
  исполнитель комнат, когда ведёт лампу [по расписанию](../runtime-modules/rooms/brightness-by-hcl.md).
  Лампа темна, стоит на другом или ей только что сказали другое — команда подтверждается без единого кадра.
- Подтверждение: для лампы и короткого адреса — после коммита реестра (цепочка
  applied-факт → проектор → RRUC → подтверждение реестра); для группы и broadcast —
  воркером сразу после исполнения, а проекция на членов идёт асинхронно.

**`DaliRecallLastActiveLevelCommand`** — `GO TO LAST ACTIVE LEVEL` на группу или
broadcast (продюсер — HCL для `level_mode = last_active`). Applied-факт несёт
«включено, уровень не указан»; уровень членов реестр предсказывает сам
([`../../architecture/06-registry-and-persistence.md`](../../architecture/06-registry-and-persistence.md)).
Несогласованные scope и группа отвергаются (`409`) до провода.

**`DaliStopFadeCommand`** — один кадр `DAPC(MASK)` на любой класс адреса
(102 §9.5.9): таймер фейда стоит, `targetLevel` становится `actualLevel`. MASK — не
уровень, поэтому это отдельный вид, а не форма target-state; проецировать нечего,
реестр сохраняет прежнее значение до следующего чтения. После кадра воркер публикует
required-факт `DaliStopFadeAppliedEvent` (scope, идентичности, источник, метка) и
подтверждает команду, только когда факт встал в очередь; слушает его только воркер
кластера.

**`DaliRecallLevelPresetCommand`** — один кадр `RECALL MAX LEVEL` или
`RECALL MIN LEVEL` (102 §11.3.7, §11.3.8) на любой класс адреса; лампу воркер разрешает
в короткий адрес, как у target-state. Уровень прибор берёт из своей границы, поэтому это
отдельный вид, а не форма target-state: applied-факт несёт глагол, а не уровень, и
уровень членов считает реестр. `hold_hcl` и ответ — как у target-state: прибор и лампу
подтверждает реестр после коммита (перепривязка между кадром и коммитом —
`runtime_binding_mismatch`), группу и broadcast — воркер; непривязанная лампа даёт
`vl_unbound`.

**`DaliDimCommand`** — один кадр `UP` или `DOWN` (102 §11.3.3, §11.3.4) на любой класс
адреса: прибор 200 мс идёт к своей границе со скоростью `fadeRate`, а повторы
складываются в итерацию
([conformance gaps §1.6](../../reference/iec62386-conformance-gaps.md)). Достигнутый
уровень не вычислим, поэтому applied-факт несёт глагол: реестр оставляет горящий прибор
включённым с уровнем `null`, а прибор на нуле или на своей границе не трогает; уровень
читает обратно поллер ([`../runtime-modules/poller/README.md`](../runtime-modules/poller/README.md)
§Чтение после UP и DOWN). `hold_hcl`, ответ и отказ непривязанной лампы — как у
`DaliRecallLevelPresetCommand`. Публикуют исполнитель правил, HTTP группы и воркер
кластера.

**`DaliStepCommand`** — один кадр `STEP UP`, `STEP DOWN`, `ON AND STEP UP` или
`STEP DOWN AND OFF` (102 §11.3.5, §11.3.6, §11.3.9, §11.3.10) на любой класс адреса.
Шаг меняет уровень на одну ступень без фейда; applied-факт — тот же
`DaliLevelTransitionAppliedEvent` с глаголом шага, уровень членов считает реестр.
`hold_hcl`, ответ и отказ непривязанной лампы — как у `DaliDimCommand`. Публикуют HTTP
группы, комнаты и воркер кластера.

Отказ этих трёх команд — тот же `DaliTargetStateFailedEvent`, что у target-state: комнаты
по нему перестают считать лампу зажжённой, дисплей показывает ошибку.

`UP`, `DOWN`, шаг и остановка фейда не коалесцируются: два шага — два кадра, а уставка
до такого кадра не вытесняется уставкой после него
([`../runtime-modules/dali-worker/README.md`](../runtime-modules/dali-worker/README.md)
§Коалесинг).

**`DaliRecallSceneCommand`** — единственная продуктовая активация сцены: нативный
`GO TO SCENE`, яркость и цвет одним кадром. Scope — `Broadcast`, `Group`, `Short` или
`VirtualLamp`; лампу воркер разрешает в короткий адрес в момент исполнения, как у
target-state, а непривязанная даёт `vl_unbound`. Recall-факт называет адрес, на который
ушёл кадр, так что проектор раскрывает его ровно на тех, кто кадр получил. Recall
никогда не заменяется синтетическим поламповым target-state или программированием
сцены. Что recall делает с активной сценой адаптера — [`events.md`](events.md)
§Результаты DALI.

## Программирование конфигурации

**`DaliProgramGroupMembershipCommand`** — одна ячейка «устройство × группа»
(`Add` / `Remove`). Публикует только apply orchestrator, разворачивая diff матрицы
(`ADR-007`). После записи воркер читает `QUERY GROUPS` и публикует маску; реестр
выводит из неё `applied`. Непривязанная лампа не программируется: ячейка
пропускается и остаётся dirty.

**`DaliProgramSceneCommand`** — одна строка сцены (`Write`, `Update`, `Clear`).
Целевое состояние несёт `ColorValue` целиком, со всеми шестью каналами RGBWAF, и без
провенанса — это запрограммированное, а не наблюдённое состояние. После записи
воркер читает уровень сцены и её цвет через регистры REPORT (гир без DT8 на запрос цвета
молчит).
`error = None` ⟺ строка запрограммирована; запрограммированная строка без
подтверждённого readback'а оставляет derived `applied` прежним.

**`DaliWriteAttributesCommand`** — скалярные записываемые атрибуты устройства (перечень,
диапазоны и что попадает в реестр —
[`physical-devices.md`](../rest-api/resources/physical-devices.md) §write-attributes),
каждый — отдельной записью с readback'ом; `DaliAttributesWrittenEvent` несёт
подтверждённые значения и ошибку исполнения и публикуется на каждую исполненную запись,
даже когда ничего не подтвердилось. `refusal_fails` (его ставят ячейки политики и плавности)
делает ошибкой `verify_failed` отказ поля, которое подтверждается точным совпадением
read-back'а: уровни power-on и system-failure, fade time, fade rate и extended fade, а
min/max — только когда ответы так и не устоялись. Устойчивый кламп min/max — это
подтверждение принятого значения, а кривая и Tc-лимиты отказа не называют; без флага
отказ оставляет поле неподтверждённым, и маршрут `write-attributes` прибору клампить
разрешает. Членство в группах и сцены сюда не входят — у них свои
семейства.

**`DaliWriteMemoryLuminaireCommand`** — поля DiiA Part 251 в банке 1 (перечень, отказы и
семантика записи — [`physical-devices.md`](../rest-api/resources/physical-devices.md)
§`PATCH …/memory-luminaire`). Своего события записи у неё нет: исход — read-back всего
банка серией `DaliMemoryBankReadEvent`, тем же путём, что у чтения банка, и сигнал
операции.

## Чтение и обнаружение

- **`DaliDiscoverDevicesCommand`** — режимы `ScanKnownShortAddresses`,
  `CommissionUnaddressed`, `RefreshKnown` на один адаптер.
- **`DaliReadAttributesCommand`** — один короткий адрес: маска групп атрибутов плюс
  пресет банков памяти. Результат — чанки групп (сколько у какой —
  [`dali-attribute-taxonomy.md`](dali-attribute-taxonomy.md)) и итог исходов по группам.
- **`DaliReadMemoryBankCommand`** — чтение участка одного банка; продуктовые источники
  его не публикуют, банки читаются пресетом чтения атрибутов.
- **`DaliBusHealthProbeCommand`** — широковещательный опрос сегмента об отказах ламп
  с положительным контролем (правило чтения —
  [09 §Reading answers](../../architecture/09-dali-protocol-rules.md#reading-answers)).
  Публикует поллер; `query_power_failure` добавляет `QUERY POWER FAILURE`, его ставит
  сторож цикла питания. Уступает оператору на границе кадра; probe без вердикта
  кончается подтверждением `ExecutionFailed` с кодом причины.

## Коммиссионинг control gear

Маршруты, тела, взаимное исключение на адаптере и результаты —
[`../rest-api/resources/commissioning.md`](../rest-api/resources/commissioning.md).

- **`DaliIdentifyDeviceCommand`** — процедура опознания самого гира
  ([09 §Faults and identification](../../architecture/09-dali-protocol-rules.md#faults-and-identification));
  механизм фиксируется в результате операции.
- **`DaliAddressingCommand`** — смена короткого адреса без `INITIALISE`
  ([09 §Addressing control gear](../../architecture/09-dali-protocol-rules.md#addressing-control-gear)).
- **`DaliReplaceDeviceCommand`** — перенос адреса отказавшего прибора на заменитель;
  на прибор пишется только адрес. Флаг `restore_metadata_and_overrides` проходит в
  `DaliDeviceReplacedEvent` и говорит реестру, переносить ли имя, заметки и override'ы.
- **`DaliCommissioningStepCommand`** — экспертный примитив IEC; ответ request-scoped,
  операции нет.

## Part 103 — устройства ввода

Кадры, адресация и кодировки —
[09 §Part 103](../../architecture/09-dali-protocol-rules.md#part-103-control-devices);
исполнители — в `DaliWorker` (`dev103`, `ADR-016`); модуль —
[`../runtime-modules/input-devices/README.md`](../runtime-modules/input-devices/README.md).

| Команда | Что делает | Прерываемость |
|---|---|---|
| `Dali103ScanCommand` | Перечисляет адресованные устройства и их инстансы | по кадру |
| `Dali103CommissionCommand` | Адресует устройства в сессии `INITIALISE`; не хватило адреса — `no_free_short_address` | никогда |
| `Dali103InstanceConfigureCommand` | Схема событий, фильтр, группы, приоритет, таймеры, `instanceActive` — каждое поле отдельной записью с readback'ом; первый отказ проваливает операцию, доказанные поля публикуются | по шагу |
| `Dali103IdentifyCommand` | Процедура опознания самого устройства | по кадру |
| `Dali103ApplicationControllerSetCommand` | `ENABLE` / `DISABLE APPLICATION CONTROLLER` блоку со встроенным контроллером приложения: чтение `QUERY DEVICE CAPABILITIES`, пара, readback бита `applicationActive` в `QUERY DEVICE STATUS`; блок без контроллера отвергается `no_application_controller` до пары | по шагу |
| `Dali103ManualConfigSetCommand` | Байты ручной настройки Part 333 устройства или инстанса, каждый отдельной записью с readback'ом; последовательность и отказы — [ресурс](../rest-api/resources/input-devices.md) §`PATCH …/manual-config` | по шагу |
| `Dali103FeedbackConfigureCommand` | NVM-переменные видимой индикации Part 332; каждое поле с readback'ом | по шагу |
| `Dali103FeedbackDriveCommand` | `ACTIVATE` / `STOP` / `SELECT FEEDBACK` одним кадром; REST-двери нет | по кадру |
| `Dali103InstanceActionCommand` | Part 303 `CANCEL HOLD TIMER` / `CATCH MOVEMENT` одним кадром на адрес инстанса; инстанс, который реестр не знает как датчик присутствия, отвергается `input_instance_not_occupancy`; REST-двери нет | по кадру |
| `Dali103ArbitrationProbeCommand` | `QUERY APPLICATION CONTROLLER ENABLED` (DiiA 351 §7) на приоритете 5; `audience` называет, кого спросить: сегмент, группу контроллеров или группу, а при её тишине сегмент; проходит гейт пассивного контроллера | по шагу, между двумя вопросами |
| `Dali103ButtonStatusReadCommand` | `QUERY DEVICE STATUS` кнопке DB4B на приоритете 5; с `find_controllers_group` сначала ищет группу устройств без единого устройства, от 31 вниз, по две тишины на группу; отказ без вердикта — только подтверждение | по кадру |
| `Dali103ButtonSettingsReadCommand` | Настройки кнопки DB4B из банка 2: заголовок, запись, снова заголовок; заголовки и CRC обязаны сойтись, иначе чтение повторяется. Новая запись берётся только у кнопки с известным серийным номером. Известная реестру запись не перечитывается | по кадру |
| `Dali103ButtonStatisticsReadCommand` | Счётчики кнопки DB4B из банка 3 ([модуль](../runtime-modules/dali-button/statistics.md)): серийный номер, последний банк, формат, семнадцать чисел; прерванное внутри число читается с первого байта; кнопка без банка — успех без чисел | по кадру |
| `Dali103ButtonSettingsStageCommand` | Часть новой записи настроек; `DaliWorker` держит части одного `correlation_id`, на провод ничего не уходит | — |
| `Dali103ButtonSettingsWriteCommand` | Пишет собранную запись в банк 2: сверка поколения с `base_generation`, замок, изменившиеся байты, фиксация, доказательство по заголовку, замок, контроллер приложения кнопки, если его называет `application_controller`; при смене режима порта или без схемы событий 2 у какой-нибудь клавиши — перечисление инстансов и схема 2 | по шагу, между единицами записи; от фиксации до замка — никогда |
| `Dali103KeySaveCommand` | Кончает сохранение действия клавиши: сверка `application_controller` и `base_generation` с кнопкой; при `writes_the_record` — собранная из частей запись настроек, как `Dali103ButtonSettingsWriteCommand`, — и событие жеста: схема 2, бит фильтра, для двойного нажатия время; всё доказано readback'ом | по шагу |
| `Dali103ButtonReplaceCommand` | Новая кнопка DB4B на место сгоревшей: тишина на старом адресе, запись настроек, инстансы, контроллер приложения — всё на прежнем адресе новой, последним её адрес; серийный номер доказывает, что переехала та самая кнопка | по шагу |
| `Dali103ButtonResetCommand` | Заводская запись в банк 2, затем `RESET` парой и `QUERY RESET STATE`; короткий адрес остаётся | по шагу |
| `Dali103EventSetupCommand` | Перечисляет инстансы одного устройства и ставит схему событий 2 тем, у кого другая, а клавишам с действиями открывает их жесты; всё доказано readback'ом | по шагу |
| `Dali103KnobRecentreCommand` | Ставит положение ручки DB4B на середину шкалы записью в банк 2, сверив серийный номер; событий кнопка об этом не шлёт | по шагу |
| `Dali105FirmwareStepCommand` | Один шаг передачи прошивки (IEC 62386-105 Табл. 6): начать, закончить, отменить, разрешить перезапуск, перезапустить, вопросы о состоянии — на приоритете 5; пары — одной транзакцией | никогда |
| `Dali105FirmwareBlockCommand` | Один блок пакета: `BEGIN BLOCK` парой, данные по три байта на кадр, `QUERY BLOCK FAULT` и `QUERY FW UPDATE RUNNING`. Команда несёт номер блока и кадр, с которого продолжать; байты воркер читает через `FirmwareBlockReadPort`. Блок, которого нет, отвергается `no_firmware_block` до провода | по кадру |
| `Dali103HandoverCommand` | Пара `ENABLE APPLICATION CONTROLLER` пиру и `QUERY APPLICATION CONTROLLER ENABLED` по его адресу одной транзакцией, затем собственный уход в пассив, только после чистого ответа; коллизия на вопросе повторяет только вопрос; направление одно (103 §9.9.1) | никогда |
| `Dali103TestFrameCommand` | `SEND TESTFRAME` чужого контроллера (103 §11.10.21): кадр из DTR0–DTR2 на приоритете `PPP`, повторы `RR`, при `T` — в транзакции; проходит гейт пассивного контроллера, не проходит quiescent; REST-двери нет | никогда |
| `Dali103PowerNotificationCommand` | `POWER NOTIFICATION` после загрузки ([ADR-030](../../architecture/decisions/ADR-030-controller-as-a-part-103-bus-unit.md)): несёт адрес и группы блока, кадр по Табл. 7 строит `DaliWorker`; проходит гейт пассивного контроллера, не проходит quiescent; REST-двери нет | никогда |

Какие исходы 24-битного кадра повторяются —
[`ADR-027`](../../architecture/decisions/ADR-027-dtr-operand-proof-and-readback-outcomes.md).

## Приоритет и прерываемость

Приоритет провода, гранулярность прерывания и класс IEC 62386-103 §9.13.1 берутся из
**вида** команды (таблица `WIRE_CLASSES`), а происхождение уточняет несколько видов —
[09 §Priority and yielding](../../architecture/09-dali-protocol-rules.md#priority-and-yielding).

## Команда → результат

| Команда | Результат | Дальше |
|---|---|---|
| `DaliSetTargetStateCommand` | `DaliTargetStateAppliedEvent` / `DaliTargetStateFailedEvent` | проектор → RRUC → `RuntimeStateChangedEvent` |
| `DaliRecallLastActiveLevelCommand` | applied-факт без уровня | проектор → RRUC; уровень из тени реестра |
| `DaliStopFadeCommand` | `DaliStopFadeAppliedEvent` | ничего не проецируется; кластер пересылает |
| `DaliRecallLevelPresetCommand` | `DaliLevelTransitionAppliedEvent` / `DaliTargetStateFailedEvent` | проектор → одна `RegistryLevelTransitionCommand` на всех участников; уровень считает реестр |
| `DaliDimCommand` | `DaliLevelTransitionAppliedEvent` / `DaliTargetStateFailedEvent` | проектор → одна `RegistryLevelTransitionCommand` на всех участников; поллер читает `runtime_status` каждого |
| `DaliStepCommand` | `DaliLevelTransitionAppliedEvent` / `DaliTargetStateFailedEvent` | проектор → одна `RegistryLevelTransitionCommand` на всех участников; уровень считает реестр |
| `DaliRecallSceneCommand` | `DaliSceneRecalledEvent` | проектор раскрывает по applied-строкам сцены |
| `DaliProgramGroupMembershipCommand` | `DaliGroupMembershipProgrammedEvent` | реестр: applied-членство, `GroupMatrixChangedEvent` |
| `DaliProgramSceneCommand` | `DaliSceneProgrammedEvent` (+ чанки цвета сцены) | реестр: applied-строка, `SceneMatrixChangedEvent` |
| `DaliWriteAttributesCommand` | `DaliAttributesWrittenEvent` | прямой коммит реестра, `PhysicalDeviceChangedEvent` |
| `DaliWriteMemoryLuminaireCommand` | чанки банка 1 (read-back), сигнал операции | реестр: доказательства `memory_luminaire` и `memory_profile` |
| `DaliDiscoverDevicesCommand` | прогресс скана, итог сверки, сигнал операции | реестр: записи устройств |
| `DaliReadAttributesCommand` | чанки атрибутов, чанки банков, исходы по группам | реестр (доказательства) и проектор (runtime) |
| `DaliBusHealthProbeCommand` | `DaliBusHealthProbedEvent` или, без вердикта, подтверждение `ExecutionFailed` | счётчики поллера, дисплей; подтверждение освобождает слот probe |
| `DaliLampPowerReadCommand` | `DaliLampPowerReadEvent` | правила, rooms worker; в реестр не проецируется: ответ группы не называет, какая лампа горит |
| коммиссионинг | `DaliDeviceIdentifiedEvent`, `DaliAddressingCompletedEvent`, `DaliDeviceReplacedEvent`; шаг — подтверждение | трекер; реестр переносит запись и публикует `PhysicalDeviceChangedEvent` обоих адресов и `VirtualLampChangedEvent` каждой лампы, чья привязка или прибор сменились; если лампа отказавшего осталась на адресе — ещё один `GroupMatrixChangedEvent` и `SceneMatrixChangedEvent` каждой сцены |
| Part 103 | прогресс скана, `Dali103InstanceConfiguredEvent`, `Dali103DeviceConfiguredEvent`, `Dali103ManualConfigReadEvent`, сигнал операции | реестр устройств ввода |
| `Dali103ButtonStatusReadCommand` | `Dali103ButtonStatusReadEvent` | реестр: присутствие кнопки и группа контроллеров; поллер: слот вопроса и срок следующего |
| `Dali103ButtonSettingsReadCommand` | `Dali103ButtonSettingsChunkEvent`…, `Dali103ButtonSettingsReadEvent`, сигнал операции | реестр: копия записи; поллер: слот вопроса и срок следующего |
| `Dali103ButtonStatisticsReadCommand` | `Dali103ButtonStatisticsReadEvent`, сигнал операции | реестр: последнее чтение счётчиков, только в памяти |
| `Dali103ButtonSettingsWriteCommand` | `Dali103ButtonSettingsChunkEvent`…, `Dali103ButtonSettingsReadEvent`, `Dali103InstanceConfiguredEvent` при настройке событий, сигнал операции | реестр: копия записи и состав инстансов |
| `Dali103KeySaveCommand` | то же и `Dali103KeySavedEvent` после них; операцию закрывает реестр | реестр: действие клавиши вступает в силу |
| `Dali103ButtonReplaceCommand` | `Dali103ButtonReplacedEvent` или `Dali103ButtonReplaceAbandonedEvent`, сигнал операции | реестр: запись прежней кнопки достаётся новой, или намерение забыто |
| `Dali103ButtonResetCommand` | `Dali103ButtonResetEvent`, сигнал операции | реестр: стирает действия и прочитанное у инстансов |
| `Dali103EventSetupCommand` | `Dali103InstanceConfiguredEvent` на инстанс, сигнал операции | реестр устройств ввода |
| `Dali103KnobRecentreCommand` | подтверждение шины | воркер правил: не ждёт, отказ и молчание за 10 с повторяет позже |
| `Dali105FirmwareStepCommand`, `Dali105FirmwareBlockCommand` | `Dali105FirmwareStepEvent`, `Dali105FirmwareBlockEvent` | воркер обновления кнопок, по корреляции |
| арбитраж | `Dali103ArbitrationProbedEvent`, `Dali103HandoverSentEvent`; при первом «да» группы — `Dali103ControllersGroupAnsweredEvent` | воркер арбитража; реестр: подтверждение группы |
