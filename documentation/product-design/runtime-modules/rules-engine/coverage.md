# Правила: чем доказано поведение

Какой тест доказывает каждый триггер, условие, значение, действие, предел и отказ языка и
каждый случай движка. Словарь — [`operations.md`](operations.md), порядок активации —
[`README.md`](README.md).

Слои: **язык** — тесты `dali2rust-rules-lang` (текст в модель, место ошибки), **модель** —
`dali2rust-rules-model` (пределы графа), **движок** — `dali2rust-rules-runtime`, файлы
`engine_*` и `cluster_targets` (эффекты без шины), **воркер** — `rules_worker_flow` того же
крейта (команды на настоящей шине), **BDD** — `tests/dali2rust-bdd/features/rules/` (от HTTP,
кадра или соседа до кадра DALI).

Полноту держат тесты, а не эта таблица:

- `parser_coverage_consts_equal_the_registries` и `the_kitchen_sink_exercises_every_kind` —
  каждый вид реестра разбирается из текста;
- `a_stored_document_of_every_kind_compiles_to_the_model_it_compiled_to_before` — сохранённый
  документ со всеми видами даёт записанную рядом модель;
- `no_verb_is_missing_from_the_effects_and_the_ones_kept_inside` — у каждого вида действия
  есть проверенный эффект или проверенный след внутри движка;
- `every_action_kind_declares_where_it_lands` и `every_bus_landing_reaches_the_bus_as_declared` —
  каждый вид действия доходит до объявленной команды шины.

## Триггеры

У каждого триггера проверены обе стороны: свой вход будит, соседний — нет. Тест движка на каждый
вход сверяет ещё и то, что снимок мира читается только для входа, который будит правило.

| Вид | Движок | BDD |
|---|---|---|
| `input_event` | `an_event_word_hears_its_own_event_and_no_other`, `any_event_and_a_raw_code_hear_a_report_once_and_never_its_derived_edge`, `an_instance_is_its_adapter_its_device_and_its_number`, `an_instance_group_is_heard_from_any_of_the_three_slots_and_only_of_its_type` | `RULE-020`, `RULE-103` |
| `input_occupancy` | `a_becomes_word_hears_the_edge_and_no_report`, `a_still_occupancy_repeat_wakes_any_event_once_and_is_never_movement` | `RULE-102`, `RULE-103` |
| `input_light_cross` | `light_crosses_its_threshold_only_from_the_other_side`, `light_crossings_are_judged_by_the_rule_threshold_over_the_edge_cache` | `RULE-103` |
| `input_position_change` | `a_becomes_word_hears_the_edge_and_no_report`, `a_position_slider_carries_event_value_into_a_level` | `RULE-104` |
| `input_device_power_cycled` | `a_scene_a_device_and_an_input_device_are_heard_by_their_whole_address` | `RULE-105` |
| `input_device_manual_config_changed` | тот же; воркер — `a_manual_configuration_event_fires_the_rule_of_each_address_it_names` | нет: событие Part 333 доходит до правила тем же путём, что `power cycled` |
| `at_time` | `at_time_fires_on_crossing_with_the_day_filter_across_midnight`, `a_clock_set_back_replays_nothing_and_a_step_forward_catches_up`, `a_summer_time_step_catches_the_skipped_hour_and_a_winter_step_walks_it_twice` | `RULE-114` |
| `at_solar` | `sunrise_offset_fires_from_the_solar_table`, `sunset_waits_for_the_sun_and_counts_the_wait` | `RULE-114` |
| `every` | `every_fires_on_its_period_and_collapses_missed_periods` | `RULE-024`, `RULE-114` |
| `lamp_turns` | `a_lamp_turns_when_its_power_moves_and_crosses_when_its_level_does`, `an_event_that_states_no_power_is_no_edge_of_it` | `RULE-106` |
| `lamp_level_cross` | первый из них, `a_level_crossing_needs_two_known_levels` | `RULE-106` |
| `group_becomes` | `a_group_becomes_lit_or_dark_only_when_it_was_not`; воркер — `a_group_edge_arrives_with_the_event_that_moved_it`, `a_group_trigger_takes_its_baseline_when_the_rule_loads` | `RULE-025`, `RULE-107` |
| `scene_recalled` | `a_scene_a_device_and_an_input_device_are_heard_by_their_whole_address`; воркер — `a_recall_that_failed_wakes_no_scene_rule` | `RULE-034`, `RULE-035`, `RULE-108` |
| `device_online_transition` | тот же | `RULE-109` |
| `hcl_override` | `an_override_edge_is_heard_by_its_target_and_its_direction`; воркер — `an_override_edge_reaches_the_rule_that_watches_it`, `a_target_two_schedules_drive_fires_its_override_edge_once`, `an_override_whose_schedule_is_gone_is_cleared` | `RULE-061`, `RULE-110`, `RULE-140` |
| `timer_fires` | `the_engine_s_own_facts_are_heard_by_their_own_triggers`, `timer_start_keeps_a_running_deadline_and_restart_rearms_it` | `RULE-113` |
| `controller_starts` | `the_engine_s_own_facts_are_heard_by_their_own_triggers`, `boot_fires_controller_starts_and_the_active_edge_dedupes_on_cooldown` | `RULE-111` |
| `controller_becomes_active` | те же; воркер — `a_takeover_fires_the_controller_role_triggers_once_the_registry_holds_the_role`, `a_role_nobody_announced_is_found_within_a_tick`, `the_role_that_did_not_change_fires_nothing` | `RULE-112`, `RULE-138` |
| `rule_fails` | `a_rule_that_watches_a_failure_is_as_deep_as_the_rule_that_failed`; воркер — `a_failed_activation_fires_the_rule_that_watches_it`, `a_rule_that_watches_its_own_failure_does_not_recurse` | `RULE-115` |
| `http_trigger` | `a_wet_manual_run_requires_the_rule_enabled_and_a_dry_one_does_not` | `RULE-021`, `RULE-022` |
| `mqtt_message` | `a_broker_message_fires_the_rules_on_its_topic_by_payload`, `a_truncated_payload_never_equals_a_literal_it_starts_with` | `RULE-080`, `RULE-081`, `RULE-084`, `RULE-116` |
| `cluster_lamp_turns`, `cluster_lamp_level_cross` | `a_neighbour_s_lamp_turning_on_fires_its_trigger_and_no_other` | `RULE-117` |
| `cluster_channel_becomes` | `a_rule_that_flips_a_channel_on_its_member_lamp_s_announced_state_is_cut_at_the_depth` | `RULE-118` |
| `cluster_scene_recalled` | `a_rule_that_recalls_its_own_part_of_the_cluster_scene_it_hears_is_cut_at_the_depth` | `RULE-119` |
| `cluster_input_event`, `cluster_input_occupancy`, `cluster_input_light_cross` | `a_neighbour_s_input_fires_every_local_form_and_a_local_input_fires_none` | `RULE-120` |
| `cluster_input_position_change` | тот же | `RULE-121` |
| `night_turns` | `a_night_is_heard_in_its_own_room_and_as_a_whole_only_when_it_is_everywhere`; воркер — `a_rule_hears_the_night_start_in_its_room_then_in_the_house_and_end_there`, `a_night_found_after_a_restart_starts_no_rule_and_one_begun_by_hand_before_the_clock_does` | `NIGHT-044`, `NIGHT-045`, `NIGHT-047` |

## Условия и читаемые значения

Каждое условие проверено в трёх состояниях: верно, неверно и неизвестно, а сравнения — слева от
значения, на нём и справа (`every_comparison_is_true_and_false_on_its_own_side_of_the_value`). «И»
между условиями — `a_rule_runs_only_when_every_condition_holds`.

| Вид условия | Тест движка |
|---|---|
| `time_in_range` | `a_time_range_holds_from_its_first_minute_to_its_last_and_through_midnight` |
| `day_in`, `sun_is` | `a_day_and_the_sun_are_read_from_the_clock`, `without_a_clock_or_a_sun_nothing_about_them_can_be_judged` |
| `lamp_is`, `lamp_level`, `lamp_cct` | `a_lamp_is_judged_by_what_is_known_of_it`, `an_unknown_level_fails_every_comparison_on_it_including_not_equal`; BDD `RULE-027` |
| `group_state`, `broadcast_state` | `a_group_and_a_line_are_lit_by_any_lamp` |
| `input_occupancy`, `input_light` | `a_sensor_that_said_nothing_yet_can_not_be_judged` |
| `hcl_state` | `a_target_no_schedule_drives_is_neither_scheduled_nor_overridden` |
| `device_online`, `rule_enabled`, `last_fired_older_than`, `timer_running`, `controller_active` | `a_device_a_rule_a_timer_and_the_role_are_what_they_are_now` |
| `night_is` | `the_night_is_judged_in_the_whole_house_and_in_one_room`; BDD `NIGHT-044`, `NIGHT-045` |
| `var_compare` | `a_variable_that_is_absent_or_of_another_type_equals_nothing`; BDD `RULE-128` |
| `first_known_is` | `the_first_target_whose_state_is_known_answers`, `the_first_target_of_the_house_whose_state_is_known_answers_for_the_others` |
| `cluster_lamp_is`, `cluster_lamp_level`, `cluster_lamp_cct`, `cluster_channel_state`, `cluster_input_occupied`, `cluster_input_light` | `a_condition_on_an_unknown_value_is_false_and_the_dry_run_names_why`, `a_lamp_and_an_input_condition_read_the_cache_and_the_own_node_reads_local_state` |

Все читаемые значения — `every_reading_is_the_value_the_world_holds`; то же значение, когда его
никто не знает, — `a_reading_nobody_can_give_fails_its_own_step_and_no_other`; значения события —
`a_reading_of_the_event_is_what_the_event_carried`; число из сообщения брокера — BDD `RULE-083`.

## Действия

Эффект каждого глагола на каждой его цели — `every_verb_that_reaches_the_bus_states_its_own_effect`;
значение неизвестное или вне диапазона — `a_verb_whose_value_is_not_known_or_out_of_range_does_nothing_and_the_next_one_runs`;
`hold_hcl` — `a_rule_that_holds_no_schedule_says_so_in_every_verb_that_carries_it`. BDD доводит глагол
до кадров и проверяет весь след целиком: адрес, опкод, порядок и то, что за последним кадром
ничего не идёт.

| Действие | Что ещё доказывает | BDD |
|---|---|---|
| `light_on`, `light_off`, `light_toggle`, `light_level`, `light_last_active` | воркер — `on_without_a_level_asks_the_gear_for_its_last_active_level`, `a_computed_level_of_zero_goes_out_as_dapc_zero` | `RULE-122`, `RULE-123` |
| `light_dim` | воркер — `a_dim_from_an_unknown_level_is_skipped_and_counted`, `relative_steps_of_one_activation_count_from_its_snapshot_and_not_from_each_other`; `a_relative_step_after_a_pause_counts_from_the_level_at_its_end` | `RULE-123` |
| `light_dim_hold`, `light_dim_alternate` | `an_alternating_hold_turns_at_each_start_and_keeps_its_way_while_it_repeats`, `an_alternating_hold_goes_one_way_over_a_pause_and_a_question`, `what_an_older_hold_left_for_later_follows_the_newest_hold_and_turns_nothing`, `an_alternating_hold_lights_only_what_is_dark_when_its_step_comes`, `the_first_lamp_decides_how_a_hold_dims_all_the_lamps` | `RULE-092`, `RULE-093`, `RULE-094`, `RULE-122`, `RULE-142` |
| `light_cct`, `light_xy`, `light_rgb` | воркер — `every_light_argument_reaches_the_setpoint` | `RULE-122` |
| `light_stop_fade`, `light_recall_max`, `light_recall_min`, `light_step_up`, `light_step_down`, `light_on_and_step_up`, `light_step_down_and_off` | воркер — `stop_fade_publishes_its_own_command_for_a_group`, `a_recall_publishes_its_own_command_and_carries_the_rule_s_hold`, `a_step_publishes_its_own_kind_on_its_scope_and_carries_the_rule_s_hold` | `RULE-122` |
| `scene_recall` | воркер — `a_scene_recall_on_a_lamp_is_one_recall_scoped_to_that_lamp` | `RULE-031`, `RULE-122` |
| `scene_apply` | воркер — `a_rule_scene_apply_opens_its_own_operation_before_the_run` | `RULE-124` |
| `scene_cycle` | `scene_cycle_advances_per_wet_run_and_a_dry_run_peeks_without_moving`, `a_scene_cycle_recalls_on_the_target_it_names` | `RULE-122` |
| `room_light` | воркер — `a_rule_asks_for_a_room_by_its_name_or_number_and_a_room_that_is_gone_refuses_that_command_alone`; воркер комнат — `a_rule_changes_the_room_in_one_step_and_every_command_carries_the_depth_of_its_chain` | `ROOM-090`, `ROOM-091` |
| `master_switch` | воркер — `a_rule_turns_a_master_switch_by_its_name_or_number_and_one_that_is_gone_refuses_that_command_alone` | `MASTER-092`…`MASTER-095` |
| `night_turn` | воркер — `a_rule_turns_the_night_of_the_house_or_of_a_room_and_a_room_that_is_gone_refuses_that_command_alone`; петля — `a_loop_of_the_night_through_any_way_back_is_cut_at_the_depth` | `NIGHT-046` |
| `hcl_resume`, `hcl_hold`, `hcl_enable`, `hcl_disable` | воркер — `a_schedule_switch_names_a_schedule_the_world_knows_whole_or_fails`, `a_hold_names_its_target_and_a_lamp_with_no_binding_holds_nothing`, `a_resume_names_its_target_and_a_lamp_with_no_binding_lifts_nothing` | `RULE-060`…`RULE-064` |
| `input_feedback_on`, `input_feedback_off`, `panel_select` | `scene_panel_routes_event_option_to_recall_and_radio_buttons` | `RULE-125` |
| `input_cancel_hold`, `input_catch_movement` | воркер — `an_instance_action_goes_to_an_occupancy_sensor_and_fails_on_any_other_instance` | `RULE-065`, `RULE-066` |
| `wait`, `after` | `an_after_runs_beside_the_rest_and_a_wait_holds_the_rest_back` | `RULE-126` |
| `timer_start`, `timer_restart`, `timer_cancel` | `timer_start_keeps_a_running_deadline_and_restart_rearms_it`, `a_timer_cancelled_by_one_due_in_the_same_tick_does_not_fire` | `RULE-113`, `RULE-130` |
| `call`, `repeat` | `a_block_a_repeat_and_their_nesting_run_in_the_written_order` | `RULE-127` |
| `conditional` | `an_else_runs_where_the_condition_is_false_and_neither_half_where_it_is_not_known` | `RULE-128` |
| `var_set`, `var_add` | `a_variable_takes_text_and_numbers_and_an_addition_to_text_is_refused` | `RULE-128` |
| `rule_enable`, `rule_disable` | `a_rule_switched_on_by_another_is_heard_from_then_on`, `a_run_is_answered_by_the_bit_the_engine_works_by` | `RULE-129` |
| `mqtt_publish` | воркер — `every_bus_landing_reaches_the_bus_as_declared` | `RULE-131` |
| `log`, `stat_count` | воркер — `every_counted_landing_moves_its_counter`, `a_named_count_reaches_the_cells_the_stats_are_read_from` | `RULE-067`, `RULE-068` |
| глаголы цели `cluster.lamp`, `cluster.channel`, `cluster_scene_recall` | `every_absolute_verb_on_a_cluster_lamp_maps_to_the_verb_the_cluster_carries`, `a_channel_takes_the_group_verbs_and_toggles_by_its_lit_members`, `a_cluster_scene_recall_names_its_record_and_scope` | `CLU-300` |

## Пределы

Каждый предел проверен с двух сторон: наибольшее допустимое проходит, следующее отвергается.

| Предел | Тест |
|---|---|
| `MAX_RULES`, `MAX_BLOCKS`, повтор имени | `a_document_holds_so_many_rules_and_blocks_of_different_names` |
| `MAX_NAME_BYTES` | `a_name_of_a_rule_and_of_a_block_is_bounded_in_bytes`, `the_docs_own_examples_exceed_its_own_byte_limits` |
| `MAX_TRIGGERS_PER_RULE` | `a_rule_has_one_trigger_to_four` |
| `MAX_CONDITIONS_PER_RULE` | `a_rule_has_no_condition_to_four` |
| `MAX_ACTIONS_PER_RULE`, действия блока | `a_rule_has_one_action_to_eight_and_a_block_as_many_as_an_activation` |
| `MAX_ACTIONS_EXPANDED` | `exactly_thirty_two_expanded_actions_are_accepted`, `repeat_eight_of_a_five_action_def_is_rejected` |
| `MAX_BLOCK_CALL_DEPTH` | `a_def_calling_a_def_is_depth_two_and_legal`, `call_depth_three_is_rejected` |
| `MAX_REPEAT`, вложенность | `a_repeat_counts_one_to_eight`, `a_structure_does_not_hold_another_of_its_kind_in_either_branch` |
| `MIN_EVERY_PERIOD_MS` | `a_period_is_a_second_or_longer` |
| `MAX_VAR_TEXT_BYTES` | `a_text_of_a_variable_is_bounded_where_it_is_set_and_where_it_is_compared` |
| `MAX_ASKED_TARGETS` | `first_known_asks_up_to_eight_targets` |
| `MAX_SCENE`, `MAX_SCENE_CYCLE_ENTRIES` | `a_literal_scene_and_a_cycle_stay_within_the_scenes_there_are` |
| `MAX_SCHEDULE_ID_BYTES` | `a_schedule_id_past_the_bus_field_is_refused_at_its_rule` |
| `MAX_MQTT_TOPIC_BYTES`, `MAX_MQTT_PAYLOAD_BYTES`, `MAX_MQTT_TRIGGER_TOPICS` | `an_mqtt_trigger_topic_and_payload_stop_at_the_frame_budget`, `an_mqtt_topic_and_payload_of_exactly_the_frame_are_accepted`, `the_ninth_distinct_topic_is_refused_at_the_rule_that_names_it` |
| `MAX_STAT_NAMES` | `one_stat_counter_past_the_limit_is_refused_at_the_owner_that_names_it` |
| `MAX_RULES_SOURCE_BYTES` | `an_oversized_source_is_rejected_before_parsing`; BDD `RULE-009` |
| `MAX_CHAIN_DEPTH`, `CHAIN_WINDOW_MS` | `every_effect_that_moves_what_its_trigger_hears_is_cut_at_the_depth`, `a_chain_link_holds_for_its_window_to_the_millisecond`, `a_ring_of_wide_effects_is_cut_at_the_depth_however_slow_it_is`; BDD `RULE-132`, `RULE-136` |
| `MAX_KEY_ROUNDS` | `a_light_another_system_puts_back_each_time_is_left_alone_in_the_end`, `a_rule_cut_against_another_system_works_again_after_a_pause`, `a_chain_that_branches_starts_from_one_lamp_only_so_often_in_a_window`; BDD `RULE-134` |
| `MAX_PENDING_CONTINUATIONS` | `the_thirty_third_pending_continuation_is_dropped_by_name_and_count`, `a_continuation_due_now_leaves_its_room_to_what_it_schedules` |
| `DOCUMENT_ABSENCE_MIN` | `a_short_absence_of_the_document_loses_no_schedule` |
| `MAX_TIMERS` | `the_seventeenth_timer_is_refused_and_a_dry_run_says_so_first` |
| `MAX_VARS` | `the_seventeenth_variable_is_refused_and_a_dry_run_says_so_first` |
| cooldown | `a_rule_reaches_its_cooldown_to_the_millisecond` |

## Отказы компилятора

Каждый отказ записан фрагментом текста рядом с ожидаемыми строкой, столбцом и сообщением:
`crates/dali2rust-rules-lang/tests/refusals/` — `triggers.txt`, `conditions.txt`, `actions.txt`,
`documents.txt`. Текст и виновник каждой `ModelError` — `every_error_names_who_broke_the_limit_and_says_which`.
Через HTTP — `RULE-002`, `RULE-089`, `RULE-097`, `RULE-099`.

## Случаи движка

| Случай | Что происходит | Тест |
|---|---|---|
| правило само двигает то, что слышит: лампа, её группа, канал, сцена, топик | каждый эффект — звено цепочки, пятая активация последняя | `every_effect_that_moves_what_its_trigger_hears_is_cut_at_the_depth`, `a_command_to_a_lamp_is_a_link_to_the_groups_it_is_a_member_of` |
| человек, другой мастер или Home Assistant повторяет действие чаще окна цепочки | каждый раз с нуля, отказа нет | `eight_lamps_lit_by_one_command_each_recall_their_own_scene`, `a_person_is_answered_however_often_they_act`, `a_person_in_home_assistant_is_answered_beside_a_rule_that_publishes_elsewhere`, `a_group_a_person_flips_is_answered_every_time_and_one_the_rules_flip_until_the_depth`, `a_scene_a_person_recalls_is_answered_every_time_and_one_a_rule_recalled_until_the_depth`; BDD `RULE-133` |
| другая система возвращает то, что правило отменило | двадцать кругов подряд, затем отказ; пауза дольше окна начинает счёт заново | `a_light_another_system_puts_back_each_time_is_left_alone_in_the_end`, `a_house_that_undoes_a_group_is_left_alone_in_the_end`, `a_person_who_puts_the_light_back_fifteen_times_loses_nothing`, `the_rounds_of_one_lamp_are_not_those_of_the_next`, `a_change_nobody_answered_starts_the_count_again`; BDD `RULE-134` |
| свет ламп прочитан с провода, причина не названа | лампы, прочитанные одна за другой, отвечают все; круг через чтение кончается по глубине или по счёту | `lamps_whose_light_is_read_one_after_another_are_all_answered`, `two_lamps_that_light_each_other_s_groups_are_left_alone_in_the_end`, `a_world_whose_answers_are_only_read_falls_silent_too` |
| лампа мигает, правило повторяет её группе | круга нет, если лампа не в группе | `a_lamp_that_flashes_beside_the_group_that_mirrors_it_is_answered_every_time` |
| много вызовов одной сцены, повторы под cooldown | каждый вызов — запуск; подавленный cooldown повтор в предел не идёт | `a_scene_sixty_lamps_recall_is_answered_each_time`, `a_change_the_cooldown_swallowed_is_no_start` |
| одна команда меняет восемь ламп, у каждой своё правило | все восемь на одной глубине | `eight_lamps_one_command_of_a_rule_lights_are_all_answered`, `siblings_of_one_cause_run_at_its_depth_and_one`, `a_mass_command_of_a_rule_tells_its_lamps_how_deep_it_was`, `what_one_message_told_at_once_is_not_the_answer_to_its_own_rules`, `a_lamp_and_the_group_it_flips_are_one_message_and_not_an_answer_to_each_other`; BDD `RULE-135` |
| эффект возвращается по проводу, через кластер или через командный топик | звено, пятая активация последняя | `a_loop_through_any_way_back_to_the_lamp_is_cut_at_the_depth`, `a_loop_half_on_the_wire_and_half_through_the_broker_is_cut_at_the_depth`, `a_loop_through_the_cluster_s_topics_and_a_neighbour_s_lamp_is_cut_at_the_depth`, `a_rule_that_selects_the_cluster_scene_it_hears_is_cut_at_the_depth`, `a_neighbour_s_rule_that_answers_this_one_s_lamp_deepens_the_chain` |
| команда каналу или всему кластеру | звено у ламп узлов, которые держат канал, и у всех ламп своего узла | `a_command_to_a_channel_is_a_link_to_the_nodes_that_hold_it_and_to_no_other`, `a_rules_command_received_for_the_whole_cluster_chains_every_lamp_of_this_node` |
| эффект в другом месте, запись сцены в гир | звена нет | `an_effect_elsewhere_makes_no_link_of_a_chain` |
| `rule fails` за цепочкой | глубина та же, что у отказавшего | `a_cut_loop_wakes_the_rule_that_watches_it_once_and_stays_cut` |
| правило выключают, пока оно ждёт | отложенное отменяется, даже созревшее в том же тике | `a_rule_switched_off_by_a_continuation_loses_its_own_due_in_the_same_tick` |
| правило выключает само себя | начатая активация доходит до конца, ждавшее раньше — отменяется | `a_rule_that_switches_itself_off_finishes_what_it_has_begun_and_loses_what_was_waiting` |
| документ заменили в середине цепочки | продолжения отменены, таймеры живы | `replacing_the_document_cancels_pending_continuations`, `the_timers_of_the_document_leave_room_for_a_key` |
| имя в документе перестало или снова начало разрешаться, документ пришёл со слайсами | экраны узнают об этом событием; переименование, которое документа не касается, и перечитанный тот же документ события не дают | `a_document_a_rename_stops_or_brings_back_is_announced`, `a_document_that_came_with_the_slices_is_announced_and_the_same_one_is_not`; BDD `RULE-139` |
| документ заменили между срабатываниями `every` | тот же триггер того же правила с тем же периодом сохраняет срок, любой другой заводится заново | `a_replaced_document_keeps_the_period_of_the_same_trigger_and_winds_any_other_anew` |
| правило включили снова | его ожидания остаются | `a_rule_switched_on_again_keeps_what_it_waits_for` |
| структура, которой компилятор не пропускает | шаг отказан, следующее действие идёт | `a_structure_the_compiler_refuses_is_a_failed_step_and_the_next_action_runs` |
| срок таймера вышел, пока документ не компилировался | таймер ждёт документа и срабатывает после его загрузки, таймеры клавиш идут своим чередом | `a_document_that_no_longer_compiles_leaves_no_deadline_behind`, `a_timer_of_the_document_waits_for_it_to_compile_again_while_a_key_goes_on` |
| документа не было до пяти минут | пропущенное расписание срабатывает один раз | `a_short_absence_of_the_document_loses_no_schedule`, `a_key_rule_that_stays_does_not_walk_the_clock_past_an_absent_document` |
| документа не было несколько часов | пропущенные расписания не повторяются | `a_document_that_comes_back_after_hours_without_one_replays_no_schedule` |
| часов нет, часы выставили, часы потеряли | до первой минуты ничего; первая минута ничего не догоняет | `the_first_clock_a_controller_gets_fires_nothing_it_missed`, `a_clock_that_is_lost_and_found_starts_from_the_minute_it_shows` |
| сухой прогон | состояние движка не меняется; предел, который остановил бы настоящий, назван | `a_dry_run_previews_the_whole_walk_and_executes_nothing`, `a_dry_run_stops_at_the_pause_there_is_no_room_for` |
| пассивный контроллер | кластер не слышит и ему не пишет, местные триггеры слышит | `the_standby_sends_no_cluster_action_and_fires_no_cluster_trigger`, `a_standby_hears_the_local_trigger_of_a_rule_whose_first_trigger_names_the_cluster` |
| два триггера правила на одно событие | одна активация | `a_rule_with_two_triggers_on_one_event_runs_once` |
| правило и действие клавиши на одном событии | клавиша раньше, документ её не гасит | `a_saved_document_leaves_the_keys_at_work_and_a_saved_key_leaves_the_document` |
| команда с неполной привязкой | эффект отказан, остальные идут | `an_effect_on_a_lamp_with_no_binding_fails_its_activation_and_reaches_no_bus` |

## Случайные тексты и входы

Семена зафиксированы, прогон занимает секунды.

| Тест | Что держится на любом тексте или последовательности |
|---|---|
| `arbitrary_characters_never_panic`, `a_soup_of_the_language_s_own_words_never_panics`, `a_document_with_words_dropped_doubled_and_replaced_is_compiled_or_refused_inside_its_text` | разбор кончается набором или ошибкой, место которой лежит внутри текста |
| `a_rule_that_is_off_and_that_nobody_switches_on_does_nothing` | выключенное правило молчит |
| `a_passive_controller_neither_hears_the_cluster_nor_speaks_to_it` | пассивный контроллер кластера не касается |
| `one_cause_starts_a_rule_once` | одна причина — не больше одной активации правила |
| `a_tick_leaves_no_deadline_behind_it_and_the_limits_hold` | после тика нет прошедшего срока, пределы не превышены |
| `an_input_said_to_read_no_view_starts_nothing` | вход, для которого снимок не читали, ничего не будит |
| `a_dry_run_between_the_steps_changes_none_of_them` | сухой прогон не оставляет следа |
| `a_world_that_answers_every_effect_at_once_falls_silent_within_the_chain_depth` | мир, который отвечает на каждый эффект, замолкает |

## Что показывает только железо

- Видимый цвет и яркость прибора после `cct`, `xy`, `rgb` и команд шага: мок принимает кадры, но не
  светит.
- Глубина стека воркера на образе — строка `rules-worker` в `tools/hil/stack_budget.txt`.
- Задержка от нажатия до кадра — `trigger_to_publish_ms` на живой панели.
