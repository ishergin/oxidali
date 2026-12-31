# Матрица покрытия семантических DALI-команд

Каждый продуктовый сценарий, который трогает DALI, отображается ровно на одно
семейство команд или на явное диагностическое исключение. Матрица отвечает на вопрос
«какой payload этот источник вправе опубликовать».

Границы: смысл команд — [`semantic-dali-commands.md`](semantic-dali-commands.md);
владельцы и дисциплины ответа — [`commands.md`](commands.md). Планируемый источник
(adapter proxy) — в [`../roadmap.md`](../roadmap.md).

| Источник | Сценарий | Payload |
|---|---|---|
| REST | target-state лампы | `DaliSetTargetStateCommand` или `DaliRecallLevelPresetCommand`, `scope = VirtualLamp`; непривязанная лампа — ничего |
| REST | target-state устройства | `DaliSetTargetStateCommand` или `DaliRecallLevelPresetCommand`, `scope = Short` |
| REST | target-state группы | `DaliSetTargetStateCommand` или `DaliRecallLevelPresetCommand`, `scope = Group`; поле `dim` — `DaliDimCommand`, `DaliStepCommand` или `DaliStopFadeCommand` |
| REST | apply матрицы групп / сцены | `GroupApplyExecuteCommand` / `SceneApplyExecuteCommand` (ячейки публикует оркестратор) |
| REST | recall сцены | `DaliRecallSceneCommand`, `scope = Broadcast` (пустое тело) или `Group` |
| REST | запись атрибутов | `DaliWriteAttributesCommand` (`signals_operation = true`) |
| REST | запись данных светильника (банк 1) | `DaliWriteMemoryLuminaireCommand` |
| REST | discovery-run | `DaliDiscoverDevicesCommand` |
| REST | чтение атрибутов | `DaliReadAttributesCommand` (с пресетом банков) |
| REST | identify / смена адреса / замена / экспертный шаг | `DaliIdentifyDeviceCommand` / `DaliAddressingCommand` / `DaliReplaceDeviceCommand` / `DaliCommissioningStepCommand` |
| REST | устройства ввода: скан, коммиссионинг, identify | `Dali103ScanCommand`, `Dali103CommissionCommand`, `Dali103IdentifyCommand` |
| REST | устройства ввода: инстанс, индикация, контроллер приложения, ручная настройка | `Dali103InstanceConfigureCommand`, `Dali103FeedbackConfigureCommand`, `Dali103ApplicationControllerSetCommand`, `Dali103ManualConfigSetCommand` |
| REST | применить политики ко всем | `PolicyApplyExecuteCommand` |
| REST | плавность всех ламп комнаты | `RoomFadeExecuteCommand` |
| REST | плановое переключение роли | `Dali103HandoverCommand` |
| REST | диагностика `/api/v1/dali/*` | `DaliCommandPayload` с `raw_mode` — **диагностическое исключение** |
| Home Assistant | свет лампы | `DaliSetTargetStateCommand`, `scope = VirtualLamp`; effect `max_level` / `min_level` — `DaliRecallLevelPresetCommand` |
| Home Assistant | свет группы | `DaliSetTargetStateCommand`, `scope = Group`; effect `max_level` / `min_level` — `DaliRecallLevelPresetCommand` |
| Home Assistant | выбор сцены | `DaliRecallSceneCommand`, `scope = Broadcast` |
| HCL | точка `level_mode = absolute` или `none` | `DaliSetTargetStateCommand`, `scope ∈ {Group, Broadcast}` (при `none` — только цвет) |
| HCL | точка `level_mode = last_active` | `DaliRecallLastActiveLevelCommand` на ту же цель + отдельная команда цвета |
| Кластер | команда соседа каналу или всем лампам | на группу части или broadcast: `DaliSetTargetStateCommand`, `DaliRecallLevelPresetCommand`, `DaliDimCommand`, `DaliStepCommand`, `DaliStopFadeCommand`; вызов сцены — `DaliRecallSceneCommand`; `Origin::Cluster`, тик HCL — `Origin::ClusterHcl` |
| Правила | световые действия | `DaliSetTargetStateCommand` (лампа, группа, broadcast), `DaliStopFadeCommand`, `DaliRecallLevelPresetCommand`, `DaliDimCommand`, `DaliStepCommand` |
| Правила | сцены | `DaliRecallSceneCommand` (`Group` / `Broadcast` / `VirtualLamp`), `SceneApplyExecuteCommand` |
| Правила | индикация панелей; светодиод клавиши, которому выбрали, что показывать | `Dali103FeedbackDriveCommand` |
| Правила | датчик присутствия (303) | `Dali103InstanceActionCommand` |
| Поллер | фоновое чтение | `DaliReadAttributesCommand` на короткий адрес, `Origin::Poller` (серии банков 202-207 — пресетом) |
| Поллер | health-probe сегмента | `DaliBusHealthProbeCommand` |
| Поллер | статус узнанных кнопок DB4B | `Dali103ButtonStatusReadCommand` |
| Поллер, HTTP | настройки кнопки DB4B | `Dali103ButtonSettingsReadCommand` |
| HTTP | счётчики кнопки DB4B | `Dali103ButtonStatisticsReadCommand` |
| HTTP | запись настроек кнопки DB4B | `Dali103ButtonSettingsStageCommand`, `Dali103ButtonSettingsWriteCommand` |
| HTTP | действие клавиши и часть кнопки в нём | `Dali103ButtonSettingsStageCommand`, `Dali103KeySaveCommand` |
| HTTP | замена сгоревшей кнопки DB4B, заводские настройки | `Dali103ButtonReplaceCommand`, `Dali103ButtonResetCommand` |
| HTTP | схема событий всех инстансов устройства | `Dali103EventSetupCommand` |
| Воркер правил | ушедшее к краю положение ручки DB4B — обратно на середину | `Dali103KnobRecentreCommand` |
| Apply orchestrator | ячейки apply | `DaliProgramGroupMembershipCommand`, `DaliProgramSceneCommand` (`target = VirtualLamp`) |
| Apply orchestrator | ячейки политики | `DaliWriteAttributesCommand` (`signals_operation = false`) |
| Воркер арбитража | зонд владельца шины | `Dali103ArbitrationProbeCommand` |
| DALI-воркер | успешный discovery при `apply_on_discovery` | `PolicyApplyExecuteCommand` (ячейки публикует оркестратор) |
| Проектор state-fanout | проекция фактов в реестр | `RegistryRuntimeUpdateCommand`, `RegistryLevelTransitionCommand` — DALI-команд не публикует |
| Sniffer translator | чужие кадры | только события (`DaliObservedFrameEvent`, вход Part 103, `DaliSceneRecalledEvent` чужого `GO TO SCENE`) — из чужого кадра команд не публикует |
| Sniffer translator | `SEND TESTFRAME`, принятый моделью шинного блока | `Dali103TestFrameCommand` |
| Sniffer translator | `POWER NOTIFICATION`, который модель шинного блока подняла после загрузки | `Dali103PowerNotificationCommand` |

`DaliProgramTarget = Short` и `DaliRecallSceneCommand` со `scope = Short` допустимы
контрактом, но ни один документированный продуктовый сценарий их сейчас не использует.

## Правило тестирования

Каждую строку покрывают хотя бы один BDD-сценарий, утверждающий ответ HTTP и кадры
`MockDaliTransport`, тест крейта-владельца, утверждающий опубликованный payload, и
контрактный тест сериализации (границы слоёв —
[`05`](../../architecture/05-testing-and-bdd.md)). Сырой payload не появляется нигде,
кроме диагностической строки.
