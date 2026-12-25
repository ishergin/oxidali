# Команды группам

Что продукт умеет сказать группе одним кадром, что при этом уходит на провод, откуда реестр
знает состояние каждого участника и чем доказано исполнение. Групп три вида: группа ламп
(Part 102), группа устройств или инстансов (Part 103), канал кластера.

Границы: тело и ответы маршрута — [`groups.md`](../../rest-api/resources/groups.md); кадры и
цвет — [09](../../../architecture/09-dali-protocol-rules.md) и
[ADR-026](../../../architecture/decisions/ADR-026-dt8-colour-activation.md); раскрытие на
участников — [`state-fanout`](../state-fanout/README.md); слияние в реестре —
[06](../../../architecture/06-registry-and-persistence.md); канал —
[`cluster`](../cluster/README.md); кнопка — [`dali-button`](../dali-button/README.md).

## Главное

- Команда группе — один кадр (с цветом — одна транзакция), и на него никто не отвечает.
  Подтверждение значит «кадр ушёл целиком», а не «все участники исполнили»: ответ маршрута —
  `202`, и состояние участников приходит позже.
- Состояние участника после групповой команды — предсказание по прочитанному с гиров членству.
  Настоящим его делает только чтение с короткого адреса.
- Настройки, членство и сцены группой не пишутся никогда: каждая лампа — своей записью с
  чтением обратно. Доказать запись по групповому адресу нечем.
- Вопрос группе задаётся только булев, и молчание на него проверяется вторым вопросом.

## Группа ламп: кто что может сказать

`+` — есть, `—` — нет.

| Вход | Уровень, выкл | Последний уровень | Макс, мин | `UP` / `DOWN`, шаги, стоп | Цвет и Tc | Вызов сцены | Состав группы |
|---|---|---|---|---|---|---|---|
| HTTP, web UI | + | + | + | + | + | + | матрица и apply |
| WebSocket | — | — | — | — | — | — | только лента изменений |
| Home Assistant | + | + | эффекты | — (у `light` такого нет) | + | — (сцены всей линии) | — |
| Правила, действие клавиши | + | + | + | + | + | + | — |
| Поворот ручки | + | — | — | + при неизвестном уровне | + | — | — |
| HCL | + | + | — | — | + | — | — |
| Кластер, часть канала | + | + | + | + | + | + | состав ламп канала |
| Кнопка DB4B сама | + | + | + | + | + | + | — |
| Чужой мастер | + | + | + | + | + | + | + |

Последние две строки контроллер не посылает, а слышит. Всей линии одним кадром командуют
правила, HCL, кластер, кнопка и вызов сцены; у HTTP и Home Assistant отдельной «группы всех
ламп» нет.

`fadeTime` и `fadeRate` принадлежат гиру: длительности у групповой команды нет, и участники с
разными настройками доходят до уровня в разное время.

## Группа ламп: провод, реестр, доказательство

Адрес группы `g`: `0x80 + 2g` у `DAPC`, `0x81 + 2g` у остальных кадров. Приоритет 101 — 2, действие
оператора; у HCL — 4, автоматика. Собственная очередь ставит Home Assistant, кластер и HCL после
оператора, но кадры, которые ведут лампы, местами не меняет.

| Команда | Кадры | Что записано каждому участнику | Тест |
|---|---|---|---|
| Уровень, выключить | `DAPC` | заявленный уровень | GRP-070, SYS-210 |
| Уровень с цветом | временные регистры, затем `DAPC`; `ACTIVATE` нет | уровень всем; цвет тем, кто его умеет | `group_color_with_level_activates_by_dapc_alone`, `a_lamp_known_to_have_no_colour_part_keeps_out_of_the_groups_colour` |
| Только цвет | временные регистры, `ACTIVATE` | цвет тем, кто его умеет; тёмный остаётся тёмным | `group_color_only_without_power_activates_via_dt8_activate`, `applied_group_rgb_filters_cct_only_member_fan018` |
| Включить | `GO TO LAST ACTIVE LEVEL`; с цветом перед ним `ACTIVATE` | последний уровень, к которому лампу вели, пока она горела; неизвестен — `null`, и уровень приносит чтение поллера | `group_recall_addresses_the_named_group`, `target_state_group_color_only_power_on_sends_no_queries`, `a_recall_of_a_last_active_level_nobody_knows_is_read_back_from_that_gear_alone` |
| Макс, мин | `RECALL MAX LEVEL`, `RECALL MIN LEVEL` | граница самого участника; не прочитана — «горит», уровень `null`, и его приносит чтение поллера | GRP-078, `the_absolute_verbs_read_one_attribute_each`, `an_absolute_verb_whose_level_is_unread_still_lights_the_gear`, `a_recall_or_a_step_of_a_group_whose_limits_nobody_read_ends_with_what_the_gears_hold` |
| Шаг | `STEP UP`, `STEP DOWN`, `ON AND STEP UP`, `STEP DOWN AND OFF` | шаг от уровня внутри границ участника; границы не прочитаны — прежнее значение, кроме «включить и шаг»: «горит», уровень `null`; настоящий приносит чтение поллера | GRP-079, `a_step_counts_from_the_level_the_gear_holds_not_from_the_one_it_was_asked`, `a_step_without_bounds_is_unknown_not_a_guess`, `a_recall_or_a_step_of_a_gear_whose_limits_nobody_read_is_read_back_from_that_gear_alone` |
| `UP`, `DOWN` | один кадр | «горит», уровень `null`; уровень приносит чтение поллера | GRP-079, `an_up_or_down_leaves_a_lit_gear_on_at_a_level_nobody_computed`, `an_up_or_down_is_read_back_from_the_gear_it_reached_with_the_poller_off` |
| Остановить фейд | `DAPC` MASK | ничего: прежнее значение, пока поллер не прочитает уровень, на котором гир встал | GRP-079, `a_stopped_fade_is_read_back_whoever_stopped_it` |
| Вызов сцены | `GO TO SCENE` | строка сцены, прочитанная с гира | SYS-241, `group_scoped_scene_recall_projects_members_only_fan055` |
| Членство | на короткий адрес: `ADD TO GROUP` / `REMOVE FROM GROUP` дважды, `QUERY GROUPS` | прочитанная маска | `groups_membership_confirmed_double_accepted_and_clean_read_stays_single`, `successful_group_membership_event_updates_applied_matrix` |
| Сцена, настройка | на короткий адрес: `DTR` с проверкой, запись дважды, чтение | прочитанное значение | `a_collided_scene_level_read_back_does_not_program_the_scene_again`, `write_attributes_min_level_clamp_converges_to_accepted_value` |

Чужой групповой кадр сниффер разбирает в те же факты, и реестр записывает то же самое. Чужие
`ADD TO GROUP` и `REMOVE FROM GROUP` двигают applied-членство тех, чьё членство было прочитано, с
источником `write_confirmed`; `desired` не меняется, и группа становится `dirty`.

| Доказательство | Для чего | Тест |
|---|---|---|
| Чтением каждого участника | членство, сцены, настройки; любая команда — после чтения `runtime_status` | SYS-272 |
| Чтением без просьбы | команды, после которых уровень не вычислить, наши и чужие: `UP` и `DOWN`, остановка фейда, «включить» у участника с неизвестным последним уровнем, границы и шаги у участника с непрочитанными границами. Поллер читает таких участников, даже выключенный ([`poller`](../poller/README.md) §Чтение после UP и DOWN) | SYS-272, `a_foreign_dim_of_a_group_is_read_back_once_the_key_is_let_go`, `a_stopped_fade_is_read_back_whoever_stopped_it`, `a_dim_heard_while_passive_is_read_once_per_gear_after_the_takeover` |
| Обходом поллера | остальные команды, если обход включён | `a_cycle_reads_every_target_as_its_rest_ends_not_one_target_per_cycle` |
| Никак | остальные команды при выключенном обходе. Кадр ушёл, а исполнение предполагается | `a_command_whose_level_the_registry_knows_is_not_read_back` |

Последняя строка видна пользователю: ответ — `202 accepted`, а не «готово», у чтения и у команды
разные `value_source` и `source` в состоянии лампы.

## Группа ламп: трудные случаи

| Случай | Что происходит | Тест |
|---|---|---|
| Участники разных типов | гир без DT8 цветовых кадров не принимает (102 §9.18); проектор не пишет цвет тем, кто его не умеет; гиру с непрочитанными типами — пишет. Возможности группы — объединение, поэтому запрос не отвергается, пока его умеет хоть один | GRP-072, GRP-073, `a_lamp_known_to_have_no_colour_part_keeps_out_of_the_groups_colour` |
| Разные `minLevel` и `maxLevel` | гир сам ограничивает уровень; реестр хранит заявленный до чтения, а шаги, `UP` и `DOWN` считает уже от ограниченного | `the_registry_ends_every_burst_of_group_traffic_with_what_the_gears_hold` |
| У участника выключена автоматическая активация цвета (209 §9.12.5) | «уровень с цветом» меняет ему только уровень. По группе бит не прочитать и не восстановить: его чинит запись цвета на короткий адрес | `a_level_only_setpoint_leaves_automatic_activation_alone`, `the_auto_activation_restore_arms_proves_writes_and_reads_back`; кадр группе с выключенным битом — не доказано |
| Участник молчит или неисправен | состояние записано, а отметка «не отвечает» остаётся, пока он не ответит сам; в Home Assistant такая лампа недоступна | `an_absence_verdict_does_not_relabel_the_level_it_leaves_alone`, `an_absent_gear_takes_its_bound_lamp_offline` |
| Участник читается или идёт скан | чтение уступает команде на границе кадра или шага; поиск и адресация линию не отдают ([ADR-013](../../../architecture/decisions/ADR-013-wire-priority-and-yield-granularity.md)): команда ждёт их конца, а маршрут отвечает `504`, если это дольше срока подтверждения | GRP-083, SYS-230, SYS-234 |
| Участник добавлен или убран чужим мастером | двойной кадр переписывает членство; одиночный гир не принимает (101 §9.3), и реестр тоже | GRP-081, GRP-082, `half_a_membership_pair_writes_nothing`, `a_membership_pair_split_by_another_command_writes_nothing` |
| Кадр группе сразу перед сменой её состава | участников проектор находит, когда разбирает кадр, а состав меняет другой поток. Проектор обычно успевает, пока на линии идёт двойной кадр состава; если он отстал дольше, кадр запишется и новому участнику — до следующего чтения | не доказано: порядок двух потоков; `group_traffic.rs` ждёт, пока кадр разобран |
| Чужой `RESET` | очищает группы гира (102 Table 14), но контроллер его не разбирает: членство верно после следующего чтения | не доказано |
| Пустая группа | кадр уходит, ответ `202`: на линии может быть гир, которого реестр не знает. Состояние не меняется ни у кого | `a_level_recall_on_a_group_without_members_has_nothing_to_project_and_one_without_a_snapshot_is_unresolved` |
| Гир в группе не привязан к лампе | исполняет, но реестр групповую команду ему не записывает: раскрытие идёт по лампам | `a_gear_of_the_group_with_no_lamp_obeys_and_its_record_waits_for_a_read` |
| Группа — часть канала | команда группе уходит каналу по переключателю своего источника; состав группы правится только в канале | `a_group_command_on_one_node_runs_on_the_other_and_nothing_comes_back`, `a_taken_group_leaves_the_groups_matrix_and_home_assistant` |
| 64 лампы | раскрытие идёт пачками по восемь, между ними семь пауз по 15 мс, то есть не меньше 0,1 с; один бюджет повторов на команду | `a_command_to_a_full_line_reaches_all_sixty_four_lamps_in_paced_batches` |
| Две группы с общими лампами | кадры уходят в порядке публикации, общая лампа остаётся с последним. Ждущая уставка группы снимается, только если следующие той же группы вместе повторяют её целиком; то, чего они не говорят, уходит на провод | `a_groups_level_outlives_a_later_colour_with_another_group_between_them`, `the_registry_ends_every_burst_of_group_traffic_with_what_the_gears_hold` |
| Последнее состояние неизвестно | абсолютная команда делает его известным, относительная уровня не называет | `a_step_without_bounds_is_unknown_not_a_guess`, `a_bare_level_records_the_power_it_commands` |
| Участник сцены не прочитан | вызов его не записывает: до чтения сцены видно прежнее состояние | не доказано |
| Две группы попеременно получают уровень и цвет быстрее линии | в очереди остаётся последнее от каждой: уставка, которую следующие той же группы вместе уже повторили, на провод не идёт, а её отправитель узнаёт об этом | `levels_and_colours_of_two_groups_by_turns_leave_the_last_of_each`, `every_command_of_a_backlog_is_either_kept_carried_or_answered` |
| «Включить» после `UP` и «выключить» | последний уровень никто не прочитал, поэтому участник горит с уровнем `null`, пока поллер не прочитает его, дождавшись конца фейда | `a_group_switched_off_before_its_dim_was_read_is_read_when_it_comes_on_again`, `a_gear_still_fading_to_its_level_is_read_until_it_arrives`, `a_read_says_whether_it_caught_the_gear_fading` |
| Чтение застало фейд на ходу | уровень показан, но последним горевшим не считается: гир ведёт его от цели (102 §9.4). Последнее чтение фейда, который кончился светом, его называет | `a_level_read_in_mid_fade_is_shown_and_is_no_last_active_level`, `a_dimmed_group_faded_dark_comes_back_to_its_last_level_and_not_to_one_the_fade_passed` |
| Команда застала фейд на ходу | гир встаёт, где был, и последним горевшим считает этот уровень (102 §9.5.9, §9.4); реестр держит цель оборванного фейда. «Включить» посреди угасания поэтому возвращает не тот уровень, что в реестре, — до следующего чтения | `a_command_that_stops_a_fade_leaves_the_level_the_light_had_reached` (модель гира); в реестре — не доказано |
| Питание пропало и вернулось | последним горевшим у гира становится `maxLevel` (102 Table 14), и уровень включения питания его не сдвигает: пока стоит `powerCycleSeen`, чтение последнего уровня не учит | `a_group_read_twice_after_a_power_cycle_comes_back_at_its_maximum`, `a_level_read_before_the_first_level_command_after_a_power_cycle_is_no_last_active_level` |
| `UP` активного контроллера, а затем смена роли | резервный запоминает, кого прочитать, и читает, когда становится активным; пассивный на провод не выходит. Гир, забытый за это время, и гир выключенного адаптера не читаются | `a_dim_heard_while_passive_is_read_once_per_gear_after_the_takeover`, `a_settle_read_refused_as_passive_waits_for_the_role_and_goes_out_with_it`, `a_settle_read_kept_while_passive_goes_to_no_forgotten_gear_and_no_disabled_adapter` |
| Чужие `UP` и `DOWN` по группе, которую ведёт HCL | это рука человека: расписание приостанавливается по ведомой яркости, как от любой чужой команды | `a_foreign_up_or_down_reaches_every_lamp_it_reached_on_the_wire`, `a_commit_says_whether_the_fact_behind_it_holds_the_schedule` |
| Долгое нажатие чужой клавиши на 64 лампы | подряд идущие повторы одного `UP` или `DOWN` раскрываются один раз, с меткой последнего | `the_repeats_of_a_held_key_are_projected_once_under_the_last_stamp`, `a_late_repeat_of_a_foreign_dim_pushes_its_read_back` |

## Группы Part 103

| Что | Состояние | Тест |
|---|---|---|
| Группа контроллеров — группа устройств, в которой состоит сам контроллер | есть: её ищет, занимает и хранит контроллер, а спрашивают её кнопки DB4B и резервный контроллер | `the_group_is_searched_until_a_button_answers_and_then_the_search_rests`, `the_first_yes_proves_the_group_and_spares_the_segment` |
| Команды контроллеру по группе устройств и `POWER NOTIFICATION` с группой | есть: их исполняет модель шинного блока ([ADR-030](../../../architecture/decisions/ADR-030-controller-as-a-part-103-bus-unit.md)) | `a_power_notification_carries_the_lowest_group_and_the_short_address`, `a_power_notification_is_encoded_from_the_unit_s_address_and_lowest_group` |
| Три группы инстанса | есть: запись по одному инстансу с чтением обратно | `a_whole_patch_is_written_in_table_order_with_the_instance_first_and_the_scheme_last` |
| Событие схем 1, 3 и 4 — от группы устройств или инстансов | есть: разбирается; правило может ждать `input(group=…)` и `cluster.input(…, group=…)` | `scheme_3_names_a_device_group`, `scheme_4_names_an_instance_group`, `an_instance_group_is_heard_from_any_of_the_three_slots_and_only_of_its_type` |
| Индикация по группе инстансов (Part 332) | есть: `ACTIVATE`, `STOP`, `SELECT FEEDBACK` одним кадром. Не доказывается | `select_lights_only_its_own_group` (модель устройства); команда продукта — не доказано |
| Состав групп чужих устройств: чтение и запись | нет | — |
| Настройка или режим по группе устройств | нет | — |

Последние две строки — решение, а не долг. DB4B группы не нужны: режим, скан, настройки и события
адресуются ей самой, у каждой записи есть чтение обратно, а у записи группе его нет. Чужая кнопка
сообщает событие схемой 2, где есть её адрес, и группа ничего не добавляет.

## Канал кластера

Канал — не адрес DALI: узел-источник рассылает намерение, и каждый узел исполняет его одним
групповым кадром на своём проводе. Всё сказанное о группе ламп верно для каждой части отдельно.

- Глаголы те же, что у группы: уставка, границы, `UP`, `DOWN`, шаги, остановка фейда, сцена.
- `202` значит «свой узел принял»; доставка по узлам и что делать с молчащим соседом —
  [`cluster`](../cluster/README.md) и [`failure-cases.md`](../cluster/failure-cases.md).
- Состояние канала складывается из частей, которые прислали узлы. Молчит сосед с частью — состояние
  канала неизвестно, и чего от него ждут относительные глаголы и переключатель, решает там же.
- Состав ламп канала пишет узел лампы, по одной лампе с чтением обратно; номер группы под канал
  занимается после вопроса линии (ниже).

## Вопросы, на которые отвечают многие

Ответ нескольких гиров разом складывается в нарушенный кадр. По правилам 09 это ответ «да» без
значения, а молчание само не доказывает ничего.

| Вопрос | Кому | Как понимается ответ | Чем проверено молчание | Тест |
|---|---|---|---|---|
| `QUERY CONTROL GEAR PRESENT` | группа, которую хочет занять канал | любой ответ, нарушенный тоже, — занята | тот же вопрос broadcast: ответили — группа пуста, нет — вывода нет | `silence_from_the_group_with_the_control_answering_is_empty`, `silence_from_the_group_and_from_the_control_proves_nothing` |
| `QUERY CONTROL GEAR PRESENT`, `QUERY LAMP FAILURE`, `QUERY POWER FAILURE` | broadcast, проверка линии | любой ответ — «хотя бы один» | первым вопросом: без ответа на него проба негодна | `pol_034_a_probe_without_its_control_is_void_not_clear`, `a_yes_without_its_control_reads_nothing_and_leaves_the_hold_off_alone` |
| `COMPARE` | все в поиске адреса | любой ответ — «да» | найденный адрес подтверждают ещё раз; «никого» — вопросом о безадресных | `a_violating_compare_answer_keeps_the_search_splitting`, `a_collided_compare_goes_again_with_its_search_address` |
| `QUERY MISSING SHORT ADDRESS`, 102 и 103 | broadcast после молчания на `COMPARE` | любой ответ — безадресный есть, поиск неудачен; у Part 103 нарушенный ответ переспрашивается один раз, и решает второй | два разных вопроса без ответа | `a_search_that_finds_nothing_while_a_gear_is_unaddressed_fails_the_run`, `a_search_that_reaches_nobody_while_a_device_has_no_address_does_not_end_as_done`, `noise_in_the_last_window_of_a_search_does_not_fail_a_run_that_addressed_everyone` |
| `QUERY DEVICE STATUS` | группа устройств, которую хочет занять контроллер | любой ответ — занята | два вопроса группе, затем ответ самой кнопки | `a_member_heard_only_the_second_time_still_takes_the_group`, `a_silence_the_button_does_not_answer_after_proves_no_group` |
| `QUERY APPLICATION CONTROLLER ENABLED` | группа контроллеров или сегмент | «да» словом подтверждает группу; нарушенный ответ — владелец есть | молчание группы — вопросом сегменту; смерть — только подряд несколько молчаний | `a_garbled_answer_means_owned_and_proves_no_group`, `an_unproved_group_s_silence_is_decided_by_the_segment` |
| `QUERY BLOCK FAULT`, `QUERY FW UPDATE RUNNING` | участники передачи прошивки | любой ответ — «хотя бы один» | второй вопрос после молчания на первый | `a_damaged_block_is_faulty_and_the_same_block_goes_again`, `a_block_nobody_receives_is_not_taken_for_an_accepted_one` |
| `QUERY LAMP POWER ON` | группа, спрашивает кнопка без контроллера | любой ответ — горит хотя бы одна | `QUERY CONTROL GEAR PRESENT` той же группе | `a_hold_that_asks_one_lamp_of_its_group_lights_and_then_fades` |

Значение — уровень, маску групп, байт статуса — у группы и broadcast не спрашивает никто.

## Чем проверено

В таблицах назван тест, который держит строку: имя функции или номер сценария. «Не доказано» —
теста нет, строка описывает устройство кода.

Случайный групповой трафик с чужим мастером и пропавшими гирами сверяет реестр с состоянием гиров
в `group_traffic.rs`; среди команд — цвет без уровня и пары групп с общими лампами, которые копятся,
пока линия занята, и у общих ламп проверяется последний уровень. Число запусков задаёт `GROUP_SEEDS`.
