# Команды шины

Семейства команд, их владельцы и семантика, которую не видно из типов: кто ждёт
ответа, как длинные записи режутся на кадры, что потребитель вправе предполагать.

Границы: форма каждого payload'а — объявление в `declare_bus_payloads!`
(`dali2rust-contracts/src/msg/commands.rs`), и этот документ поля не перечисляет.
Семантические DALI-команды и Part 103 — [`semantic-dali-commands.md`](semantic-dali-commands.md);
события — [`events.md`](events.md); механика каналов, ёмкостей и маршрутизации —
[`../../architecture/03-bus-and-backpressure.md`](../../architecture/03-bus-and-backpressure.md).

## Как команда доходит до исполнителя

Один владелец на вид, синтетический `DeliveryRejected` вместо молчаливой потери и кадр
не больше 128 байт `postcard` — механика в
[`../../architecture/03-bus-and-backpressure.md`](../../architecture/03-bus-and-backpressure.md)
и [`../../architecture/04-contracts-and-api-bridge.md`](../../architecture/04-contracts-and-api-bridge.md),
рецепт нового вида — [`../../architecture/11-extension-recipes.md`](../../architecture/11-extension-recipes.md).
Всё, что больше кадра, едет серией со staging'ом и закрывающей скобкой (ниже).

## Дисциплины ответа

Как маршрут отвечает, зависит от вида команды, а не от того, кто её прислал. REST-сторона
тех же дисциплин — [`../rest-api/stability-and-versioning.md`](../rest-api/stability-and-versioning.md)
§Дисциплины ответа; кто слышит отказ доставки —
[`../../architecture/03-bus-and-backpressure.md`](../../architecture/03-bus-and-backpressure.md)
§A refusal needs a listener.

| Дисциплина | Кто ждёт | Чем заканчивается |
|---|---|---|
| Подтверждение запроса | HTTP-хендлер, один дедлайн на запрос | `DeliveryStatus` на канале подтверждений |
| Подтверждение + apply-watch | Хендлер настроек | Подтверждение, затем счётчик применения реестра |
| `202` + операция | Никто; оператор смотрит операцию | Исход работы — только `OperationWorkerSignalEvent` |
| Внутренний факт | Никто | `CORRELATION_NONE` или эхо команды правила (`rules_echo_correlation`); реестр не подтверждает |

## Семейства

| Семейство | Виды | Владелец | Кто публикует | Дисциплина |
|---|---|---|---|---|
| Конфигурация реестра | адаптер; виртуальная лампа (метаданные, bind/rebind/unbind, удаление записи); физическое устройство (override, notes, удаление); устройство ввода (метаданные, notes); метаданные группы и сцены | registry worker | HTTP | подтверждение + apply-watch |
| Настройки контроллера | поллер, DALI, Home Assistant (настройки, пароль брокера, префиксы топиков, `controller_id` + `HomeAssistantSettingsCommitCommand`), отказоустойчивость, политики, дисплей | registry worker | HTTP; флип `applicationActive` — ещё воркер арбитража и `DaliWorker` после передачи шины | подтверждение + apply-watch; флип от воркеров — внутренний факт |
| Часовой пояс | `TimezoneUpdateCommand` | registry worker | HTTP | подтверждение, когда зона уже во флеше и в силе; отказ — `StoreFailed` с `flash_busy` или `store_failed` |
| Настройки и записи узла кластера | `ClusterSettingsUpdateCommand`, `ClusterRecordUpdateCommand` (создание, переименование, удаление записи канала или сцены), `ClusterTextUpdateCommand` (имя кластера, имя записи), `ClusterPartUpdateCommand` (связь группы или сцены адаптера с записью или её снятие) + `ClusterSettingsCommitCommand` | registry worker | HTTP | подтверждение + apply-watch |
| Копии чужих записей и возврат своего блока | `ClusterRecordCopyCommand` (сохранить копию записи другого узла, которую называет часть, или бросить её), `ClusterRecordTakeBackCommand` (забрать запись своего блока из копии соседа или поднять память поколения номера) | registry worker | воркер кластера | без подтверждения; изменение — `ClusterSettingsChangedEvent`, отказ на резервной плате и вне блока |
| Действие клавиши | `KeyActionStageCommand` (части действия), `KeyActionCommitCommand` (клавиша, длина, комната и что клавиша с ней делает, ждать ли кнопку, своя ли часть у кнопки), `KeyActionReleaseCommand` (запрос кончился отказом: отпустить то, что держится; без подтверждения) | registry worker | HTTP | подтверждение: проверенное действие держится до `Dali103KeySavedEvent`, а если кнопке писать нечего — вступает в силу сразу; `KeyActionsChangedEvent` |
| Светодиод клавиши | `KeyIndicatorCommitCommand` (клавиша и жест, что показывать или ничего, ждать ли кнопку) | registry worker | HTTP | подтверждение: как у действия, строка держится до `Dali103KeySavedEvent`, если на кнопке сначала открывают событие; `KeyActionsChangedEvent` |
| Своё состояние клавиши | `KeyOwnStateSetCommand` (адрес клавиши, включено ли) | rules worker | мост Home Assistant | подтверждение: `NotFound` `key_has_no_own_state`, если у клавиши своего состояния нет или оно общее; новое значение — `KeyIndicatorChangedEvent` |
| Намерение заменить кнопку | `ButtonReplacementIntentCommand` (адрес прежней и адрес новой) | registry worker | HTTP | подтверждение, когда намерение уже во флеше; только после него уходит `Dali103ButtonReplaceCommand` |
| Лампы канала | `ClusterLampsExecuteCommand` (канал пакета: запись, лампы, снять ли часть) | apply orchestrator | HTTP | операция `cluster_lamps`, слушатель — operation tracker |
| Запись ламп канала в реестр | `ClusterLampsUpdateCommand` (серия: взять, составить или снять часть) | registry worker | apply orchestrator | `ClusterLampsCommittedEvent`: весь пакет или ничего |
| Опрос группы | `DaliGroupPresenceProbeCommand` (`QUERY CONTROL GEAR PRESENT` группе и широковещательно) | `DaliWorker` | apply orchestrator | фоновый приоритет; ответ — `DaliGroupPresenceProbedEvent` |
| Горят ли лампы | `DaliLampPowerReadCommand` (лампа, группа или broadcast: `QUERY LAMP POWER ON`, на тишину — `QUERY CONTROL GEAR PRESENT`) | `DaliWorker` | правила: переключатель на лампах неизвестного состояния; rooms worker перед ночью | у правила приоритет оператора, у rooms worker — фонового опроса; ответ — `DaliLampPowerReadEvent`, без ответа правило решает само через 0,4 с |
| Узлы сцен выбора сцены лица | `ClusterSceneSelectHomesCommand` (маска узлов, на которых живут сцены опубликованного выбора) | воркер кластера | мост Home Assistant (лицо) | без подтверждения; лицо повторяет, пока шина не примет; маска уходит в сведения узла |
| Забыть узел кластера | `ClusterForgetNodeCommand` | воркер кластера | HTTP | подтверждение запроса (`204`; слышимый узел — `409 node_heard`) |
| Команда кластера | `ClusterCommandCommand` (уставка, пресет уровня, `UP`, `DOWN`, шаг, остановка фейда или вызов сцены каналу; вызов сцены на весь узел) | воркер кластера | HTTP, мост Home Assistant (лицо) | HTTP: подтверждение запроса — `200`, когда кадр ушёл в сеть, отказ до сети — `409` с причиной; лицо подтверждения не ждёт |
| Чанковые записи | матрица групп и матрица сцены (patch/replace) + `ConfigWriteCommitCommand`; `HclScheduleUpsertCommand` | registry worker | HTTP | `202` + операция `config_write` |
| Удаление расписания HCL | `HclScheduleDeleteCommand` | registry worker | HTTP | подтверждение запроса (`204`) |
| Runtime реестра | `RegistryRuntimeUpdateCommand`, `RegistryLevelTransitionCommand` | registry worker | только проектор state-fanout | подтверждение (short/VL) или внутренний факт |
| Перечитать слайс | `RegistrySliceReloadCommand` | registry worker | импорт конфигурации (HTTP), воркер репликации | `202` + операция `config_write` (импорт); от репликации — без ответа |
| Семантические DALI (102/207/209) | `Dali*Command` для control gear | `DaliWorker` | HTTP, MQTT, HCL, поллер, правила, оркестратор, воркер кластера | по виду, см. [`semantic-dali-commands.md`](semantic-dali-commands.md); исполненное по кластеру — внутренний факт, отказы которого считает воркер кластера |
| Part 103 | `Dali103*Command` | `DaliWorker` | HTTP, правила, арбитраж | по виду, там же |
| Диагностический сырой кадр | `DaliCommandPayload` (`raw_mode`) | `DaliWorker` | только диагностический REST | подтверждение запроса |
| Операции | `OperationBeginCommand`, `OperationRegistryResetCommand` | operation tracker | HTTP; правила и `DaliWorker` — начало своего применения (у `OperationRegistryResetCommand` продового издателя нет) | — |
| Массовое применение | `GroupApplyExecuteCommand`, `SceneApplyExecuteCommand`, `PolicyApplyExecuteCommand` | apply orchestrator | HTTP, правила (`scene(N).apply()`), `DaliWorker` (политики после скана, если взведён `apply_on_discovery`) | `202` + операция; открывает её публикующий, от правил и `DaliWorker` ответа нет |
| HCL | `HclOverrideClearCommand` (все флаги расписания), `HclOverrideHoldCommand`, `HclOverrideResumeCommand` (причины флагов внутри цели) | HCL scheduler | HTTP (снятие); правила (`hcl.hold`, `hcl.resume`) | подтверждение запроса; подтверждений от правил никто не ждёт |
| Бит расписания HCL | `HclScheduleEnableCommand` | registry worker | правила (`hcl.enable` / `hcl.disable`) | подтверждение; его никто не ждёт |
| Home Assistant | `HomeAssistantDiscoveryPublishCommand`, `MqttPublishCommand` | MQTT bridge | HTTP; правила (`mqtt.publish`) | `202` + операция; без ответа |
| Правила | `RuleStageCommand`, `RuleCommitCommand`, `RuleEnableCommand`, `RuleRunCommand` | rules worker | HTTP | `202` + операция `config_write`; включение — ожидание ревизии |
| Плавность комнаты | `RoomFadeExecuteCommand` (комната, значения: каждое задано или «как есть») | apply orchestrator | HTTP | `202` + операция `room_fade`; открывает её HTTP |
| Комнаты и мастер-выключатели | `RoomStageCommand`, `RoomCommitCommand`, `RoomDeleteCommand`, `RoomKeyChoiceCommand` | rooms worker | HTTP | подтверждение запроса |
| Свет комнаты и мастер-выключателя | `RoomLightCommand` | rooms worker | правила (`room(…)`, `master(…)`), HTTP и MQTT (мастер-выключатель) | подтверждение запроса у HTTP |
| Ночь комнат | `NightSettingsSetCommand`, `NightTurnCommand` (начать или закончить: дом, комната с ведомыми или маска комнат) | rooms worker | HTTP, движок правил, MQTT | подтверждение запроса |
| Ночь от пира | `NightAdoptCommand` | rooms worker | воркер репликации | — |
| Клавиши удалённой комнаты | `RoomKeysForgetCommand` | registry worker | rooms worker | — |
| Прошивка | `FirmwareUpdateBeginCommand` | OTA worker | HTTP | `202` + операция `firmware_update` |
| Прошивка кнопок | `ButtonFirmwarePackageCommand`, `ButtonFirmwareUpdateCommand`, `OperationCancelCommand` | воркер обновления | HTTP | `202` + операция `config_write` для пакета, `button_firmware_update` для обновления; отмена — подтверждение запроса |

Кого обновлять и каким пакетом, `ButtonFirmwareUpdateCommand` не несёт: список номеров в кадр не
помещается. HTTP кладёт заказ в общий с воркером слот под ключом операции, а команда его называет.

`OperationRegistryResetCommand` (терминирует все активные операции с
`registry_reset`) продового издателя не имеет.

## Конфигурационные команды

- **Маска patch.** Команды настроек и метаданных несут `patch_mask`; биты — связанные
  константы `PATCH_*` на типе. У команд конфигурации инстанса и обратной связи Part 103
  биты — таблицы `InstancePatchField` и `FeedbackPatchField`: порядок таблицы — порядок
  записи в прибор, и от неё идут и разбор REST, и запись. Бит поля, снятого с контракта, остаётся
  зарезервированным и не переиспользуется.
- **Текст — в байтах.** Имена и заметки — `FixedText*` фиксированной ёмкости
  (кириллица занимает два байта на символ); переполнение отвергается на REST-границе
  `422 invalid_value`, а у физического устройства отказ называет обе величины в байтах.
- **Заметки — отдельная команда.** `notes` физического устройства и устройства ввода
  едут своими командами, потому что оба текста в одном payload'е не помещаются в
  бюджет кадра. PATCH, несущий и `notes`, и другие поля, публикует две команды под
  одним дедлайном и атомарным не является.
- **Данные светильника.** `DaliWriteMemoryLuminaireCommand` несёт числовые поля Part 251
  маской `LuminaireNumbers::PATCH_*` (порядок бит — порядок полей в банке) и не больше
  одного текстового поля: худший кадр с числами и полным текстом укладывается в бюджет,
  второй текст — нет.
- **Пароль брокера** ходит только в `HomeAssistantCredentialsUpdateCommand` — это
  единственный payload шины, несущий секрет; событие настроек его не несёт.
- **Home Assistant — одна запись на `PATCH`.** Четыре команды настроек Home Assistant
  несут `series` и только складывают patch в staging реестра: ни применения, ни события,
  ни сдвига счётчика. `HomeAssistantSettingsCommitCommand` с той же серией и числом
  кадров применяет их одной записью, и мост, который перечитывает настройки по счётчику
  применения, видит один сдвиг. Серия — correlation id коммита; кадр другой серии
  выбрасывает незакрытый staging, а коммит чужой серии или с другим числом кадров не
  применяет ничего.
- **Узел кластера — одна запись на `PATCH`** по той же схеме серии: настройки и текст
  складываются в staging, `ClusterSettingsCommitCommand` применяет их, только если
  получившаяся запись в диапазоне (`422`) и не нарушает правил, связывающих поля
  (`409` с причиной). Резервная плата отвергает коммит `controller_passive`.
  Запись канала или сцены едет той же серией: одна `ClusterRecordUpdateCommand` и
  не больше одного имени записи. Номер, поколение и ревизию выдаёт реестр при коммите;
  `nonce` метки рождения берёт обработчик, и по нему же он находит созданную запись.
  Часть едет своей серией: одна `ClusterPartUpdateCommand` и коммит; ревизию выдаёт
  реестр, а живость записи своего блока он проверяет при коммите.
- `HomeAssistantControllerIdUpdateCommand` маски не имеет — публикация и есть patch;
  пустой `controller_id` отвергается на REST. Что мост делает при смене префиксов и
  `controller_id` — [`../runtime-modules/mqtt-home-assistant/README.md`](../runtime-modules/mqtt-home-assistant/README.md).
- **Удаление.** `VirtualLampDeleteCommand` удаляет запись лампы, а не привязку;
  `PhysicalDeviceDeleteCommand` забывает устройство и каскадом снимает привязки ламп.
- **Политики** (`PoliciesUpdateCommand`): `UNMANAGED` — это отсутствие уровня, а не
  уровень; список исключений едет в кадре целиком и заменяет сохранённый
  ([`policies.md`](../rest-api/resources/policies.md) §Исключения); применение ко всем
  устройствам — отдельная `PolicyApplyExecuteCommand`, которую разворачивает
  оркестратор, помечая исключённые ячейки.

## Чанковые записи

Матрица групп (64 × 16), матрица сцены и расписание HCL не помещаются в кадр. Решение и
его причины — [`ADR-012`](../../architecture/decisions/ADR-012-async-chunked-config-writes.md).

**Матрицы.** `GroupMatrixDesired{Patch,Replace}Command` и
`SceneMatrixDesired{Patch,Replace}Command` только складывают строки в staging реестра:
ни применения, ни бампа ревизии, ни события. Серию закрывает
`ConfigWriteCommitCommand`, и коммит происходит целиком или не происходит:

- все кадры серии несут один correlation id — id закрывающей команды; под ним же HTTP
  публикует `OperationBeginCommand`, и реестр закрывает операцию прямо из коммита;
- закрывающая команда несёт число чанков, и реестр сверяет его со staged-счётчиком;
- staging ключуется ресурсом и помнит свою серию: чанк другой серии выбрасывает
  незакрытый staging, а скобка закрывает только свою серию — из двух одновременных
  записей выигрывает последняя, скобка старой отвергается;
- брошенная серия выселяется по возрасту.

**Расписание HCL** — собственный протокол без закрывающей команды: заголовок
расписания повторяется в каждом чанке; чанк с нулевыми начальными индексами targets и
points открывает серию; индексы остальных обязаны равняться накопленной длине
(`conflict`, `chunk_out_of_order`); чанк с `last_chunk` коммитит, и
`HclScheduleChangedEvent` публикуется один раз — на коммите, удалении или смене бита
`enabled` (`HclScheduleEnableCommand`; бит, который уже стоит, ничего не публикует, а
неизвестное расписание отвергается `schedule_not_found`). Координаты
едут микроградусами (`i32`), чтобы payload оставался `Eq`. Реестр как единственный
писатель отвергает неисполнимое расписание (`invalid_value`) и девятое (`conflict`,
`schedule_limit_reached`): запись кончается операцией `failed`, HTTP-ответа с этими
кодами нет. Staging не персистится и выселяется по возрасту.

**Документ правил** — та же схема staging + скобка: `RuleStageCommand` несёт куски
исходника, `RuleCommitCommand` применяет документ одним разбором, одной заменой
набора, одним бампом ревизии и одним `RulesChangedEvent`. Новая серия (другой
correlation id) вытесняет незакрытую. Серия может быть длиннее ingress-очереди,
поэтому HTTP публикует её с ограниченным ретраем (`publish_required`).

**Комната** — куски её байтов (`RoomStageCommand`) и закрывающая `RoomCommitCommand` с длиной,
ревизией и той ревизией, которую видел пишущий. Мастер-выключатель пишется и удаляется теми же
командами: его номер в `room_id` — 101–108. Кусок с индексом 0 открывает серию и вытесняет
прежнюю; кусок не по порядку пропускается, и серия, чья длина или ревизия не сошлись, отвергается
`room_write_incomplete`. Воркер комнат проверяет таблицу ещё раз, пишет слайс и только потом
заменяет её в памяти и подтверждает.

## Runtime-команды реестра

Volatile runtime-состояние меняют только `RegistryRuntimeUpdateCommand` (RRUC) и
`RegistryLevelTransitionCommand` (арк-команда без уровня, чужая или наша: уровень
считает реестр, — ниже); единственный издатель обеих в проде — проектор state-fanout. Как реестр
сливает запись (частичное наблюдение, порядок по `observed_at_mono_ms`, отсутствие,
цвет) и какие факты несут корреляцию запроса —
[`../../architecture/06-registry-and-persistence.md`](../../architecture/06-registry-and-persistence.md).

Признак `hold_hcl` записи реестр не хранит: он уходит в `commit_holds_hcl` события
коммита.

**Идентичность** записи — набор ламп `virtual_lamps` (маска номеров одной линии), только
`short_address` или одна лампа и её `short_address`, когда один факт относится к
привязанной лампе и её устройству; другая пара отвергается
(`runtime_binding_mismatch`). Непривязанная лампа набора пропускается, а набор, в котором
не привязана ни одна, отвергается (`vl_unbound`). Каждую лампу набора реестр коммитит по
её собственной записи.

`RegistryLevelTransitionCommand` несёт глагол, а не уровень: арк-команду, которая
двигает уровень, не называя его (`RECALL MAX/MIN LEVEL`, четыре шаговые,
`GO TO LAST ACTIVE LEVEL`, `UP`/`DOWN`; IEC 62386-102 §11.3). Её
`hold_hcl` у чужого кадра всегда истинен, у нашего — признак команды. Шаговые глаголы определены через
`targetLevel`, поэтому разрешить их может только единственный писатель реестра —
чтением-модификацией-записью своей копии; производитель, посчитавший уровень сам,
терял бы шаги при потоке кадров от поворотной ручки. Достигнутый `UP`/`DOWN` уровень
стандарт не определяет: кадр, наш или чужой, оставляет горящий гир включённым с уровнем
`null`, и после нашего уровень читает поллер
([`poller`](../runtime-modules/poller/README.md) §Чтение после UP и DOWN); повтор
итерации, который ничего известного не двигает, реестр не объявляет.

## Команды и операции

Виды, чья дисциплина — `202` + операция, и тип операции, который видит оператор:

| Тип операции | Команды |
|---|---|
| `discovery` | `DaliDiscoverDevicesCommand`, `Dali103ScanCommand` |
| `attribute_read` | `DaliReadAttributesCommand` (банки памяти — через пресет в этой же команде) |
| `memory_bank_read` | `Dali103ButtonSettingsReadCommand`, `Dali103ButtonStatisticsReadCommand` |
| `attribute_write` | `DaliWriteAttributesCommand` с `signals_operation = true`, `DaliWriteMemoryLuminaireCommand` |
| `group_apply` / `scene_apply` | `GroupApplyExecuteCommand` / `SceneApplyExecuteCommand` → ячейки `DaliProgram*Command` |
| `policy_apply` | `PolicyApplyExecuteCommand` → ячейки `DaliWriteAttributesCommand` с `signals_operation = false` |
| `room_fade` | `RoomFadeExecuteCommand` → `DaliWriteAttributesCommand` на лампу, с `signals_operation = false` |
| `commissioning_identify` | `DaliIdentifyDeviceCommand`, `Dali103IdentifyCommand` |
| `commissioning_address_change` | `DaliAddressingCommand`, `Dali103CommissionCommand` |
| `commissioning_replace_device` | `DaliReplaceDeviceCommand` |
| `config_write` | чанковые записи матриц и HCL, документ и ручной запуск правил, конфигурация инстансов и индикации Part 103, контроллер приложения и ручная настройка (Part 333) блока Part 103, замена и сброс кнопки DB4B, пакет её прошивки |
| `ha_discovery_publish` | `HomeAssistantDiscoveryPublishCommand` |
| `firmware_update` | `FirmwareUpdateBeginCommand` |
| `button_firmware_update` | `ButtonFirmwareUpdateCommand` → `Dali105FirmwareStepCommand`, `Dali105FirmwareBlockCommand` |

`signals_operation` говорит, чья операция: у маршрута `write-attributes` терминал —
сигнал `DaliWorker`, у ячейки применения политики корреляция принадлежит прогону, и
операцию закрывает оркестратор после последней ячейки. Публичного маршрута у
`DaliReadMemoryBankCommand` нет.

## Конверт

`BusEnvelope` несёт транспорт и маршрутизацию; payload'ы эти поля не дублируют.

- `correlation_id` — связь с ожидающим подтверждением или с операцией;
  `CORRELATION_NONE` — факт, которого никто не ждёт.
- `origin` — кто попросил: `Api`, `Mqtt`, `Hcl`, `Rules`, `Poller`, `Sniffer`,
  `Registry`, `Internal`, `Cluster` — команда, которую узел исполняет по кадру кластера,
  `ClusterHcl` — такая же команда, отправленная соседом как тик HCL, — а также
  зарезервированный `AdapterProxy`.
  Происхождение отображается в `RuntimeSource` провенанса и уточняет приоритет
  провода для нескольких видов (см. [`semantic-dali-commands.md`](semantic-dali-commands.md)).
- `target_adapter_id` — адаптер-адресат, его фильтрует потребитель. `bus_id`,
  `sequence_no` и `timestamp_ms` после сборки никто не ставит
  ([04](../../architecture/04-contracts-and-api-bridge.md)); время кадра WebSocket ставит
  воркер WebSocket.
- `cluster_origin_id` / `adapter_proxy_origin_id` — всегда `0`. Кластер несёт MAC платы
  в заголовке своей датаграммы, а не в конверте
  ([ADR-035](../../architecture/decisions/ADR-035-cluster-of-installations-over-udp.md));
  второе поле зарезервировано под `I7`.
- `error` — только на пути отказа, в куче. `ErrorPayload` (код, текст до 64 байт,
  детали) едет по подтверждениям в HTTP; внутри событий используется
  `CompactErrorPayload` (код и текст до 32 байт).

## Вне шины

Экспорт и импорт конфигурации (`/api/v1/config/slices`) переносят байты слайсов мимо
шины: слайс до 32 КиБ не проходит через 128-байтный кадр. Экспорт читает слайс-стор;
импорт и проход репликации кладут байты в стейдж импорта реестра, а по шине едет только
`RegistrySliceReloadCommand` с id операции — к единственному писателю, который проверяет
байты, пишет их и перечитывает реестр
([ADR-012](../../architecture/decisions/ADR-012-async-chunked-config-writes.md)).
