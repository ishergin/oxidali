# Several masters on one line: conformance of the controller and the button

How the controller and the DB4B button meet IEC 62386-101 clauses 8 and 9, with the uses
of priority and quiescent mode of IEC 62386-103, and which test proves each requirement.
What is implemented differently or not at all →
[conformance gaps](iec62386-conformance-gaps.md); the rules themselves →
[09 DALI protocol rules](../architecture/09-dali-protocol-rules.md); the interrupt →
[08 DALI PHY and transport](../architecture/08-dali-phy-and-transport.md).

## How it is proved

`crates/dali2rust-button-sim` puts everybody on one simulated line at microsecond
resolution:

- **The controller** runs its own code from `DaliController` down: the transactions and
  retries, the wire session of `adapters` and the interrupt state machine of `dali-phy`,
  ticking every 104 µs on a clock with an error of its own. A standby is the same code,
  asking the arbitration question.
- **The button** runs `button-link` and `button-core` whole.
- **The foreign master** (`src/foreign.rs`) is written from the tables of 101 alone and
  shares no code with either: Table 22 settling, Tables 23 and 24 destroy areas, Table 25
  break and recovery.

A line level is the wired-AND of everybody's drive, so a collision, an overlap and a frame
merged from two transmitters come out of the waveform; none of them is scripted.

- `M` below is `crates/dali2rust-button-sim/tests/multimaster/`, `L` is
  `crates/dali2rust-button-link/tests/link/`, `C` is the controller's
  `dali-runtime/src/runtime/controller/tests.rs`, `P` is `dali-phy/src/`.
- **proved** — a test fails when the behaviour is broken. **bench** — only a line with real
  transceivers can prove it; the check is in the last section.

`M/sweep` plays random traffic of a controller, a second controller, a standby, two
buttons and one or two foreign masters from a seed, and checks after each run that no
valid frame was heard that nobody sent, that every transaction told as done is whole and
uninterrupted on the line, that every order was answered for, that every press was heard,
that a spare button never acted beside a live controller and that the standby never took a
live controller for a dead one. Over all its seeds together it bounds the orders reported as
lost and fails if nothing ever met on the line. It runs at the traffic of an evening, on an overloaded line,
and beside a master that starts before its settling time is over. A failure names its seed; to replay one seed or run more:

```bash
MULTIMASTER_SEEDS=17..17 cargo test -p dali2rust-button-sim --target aarch64-apple-darwin \
  --test multimaster sweep -- --nocapture
```

## The controller

| Requirement | What the code does | Proof | Verdict |
| --- | --- | --- | --- |
| 101 Table 22: settling time before the first frame | `next_settle` draws a whole tick inside the band of the class; the interrupt counts it from the last edge of any master | `M/timing::the_controller_opens_in_the_window_of_its_priority_and_goes_on_at_priority_1`, `M/timing::of_two_waiting_masters_the_higher_priority_goes_first` | proved; edges bench |
| Table 22 footnote c: a random time | drawn anew for every try; the seed is the chip's entropy, so two boards never draw alike | `C::two_boards_that_start_together_draw_different_settling_times`, `C::settling_is_drawn_at_random_from_inside_the_band` | proved |
| 103 §9.13.1: priority by purpose, never 1 for a first frame | `WIRE_CLASSES`, one row per command kind, no default | `priority::no_command_kind_opens_a_transaction_at_priority_one`, `priority::wire_priority_table_covers_every_handled_command` | proved |
| 101 §9.1.2: a foreign frame that starts first goes first | the interrupt listens through the arming lead, yields and voids the held frame; the controller waits for the line without spending an attempt. `LINE_WAIT_MS` bounds the waits and repeats of a whole operator command; past it only the run under way is finished (ADR-017 D7). A longer job has it anew after each frame it sent. A job that yields still yields, and honours a hold, while it waits; one that cannot yield waits no more once more urgent work is queued | `M/transactions::an_operator_waits_out_a_long_foreign_transaction`, `C::a_frame_that_never_left_waits_for_the_line_without_spending_an_attempt`, `C::a_line_that_never_falls_free_is_reported_once_the_wait_is_over`, `M/load::a_lamp_command_ends_within_its_wait_and_one_run_of_its_frames`, `controller/tests/line_wait.rs`, `dali-runtime/tests/line_wait.rs` | proved |
| §9.1.3–9.1.4: collision, break, recovery | detected while we drive recessive, a pulse shorter than a tick included; break and one restart after t_RECOVER in the interrupt; every collision is broken (gaps §1.9) | `M/collisions::a_pulse_shorter_than_a_tick_breaks_the_frame_off_before_its_tail`, `M/collisions::a_pulse_of_any_length_in_two_recessive_halves_breaks_the_frame_off`, `M/collisions::a_peer_with_the_same_question_a_little_apart_breaks_nothing`, `M/collisions::a_controller_hit_anywhere_in_its_frame_sends_it_again_whole`, `M/collisions::two_controllers_that_always_want_the_line_together_both_get_it`, `P/isr` `collision_recovery` | proved; edges and the edge latch bench |
| No livelock between equal priorities | three attempts, each with its own draws, then the command is reported as failed | `M/collisions::two_controllers_that_always_want_the_line_together_both_get_it`, `M/sweep` | proved |
| §9.2: nobody between the frames of a transaction | every frame after the first at priority 1, also after a question nobody answered: the wait for silence ends early enough (`SILENCE_AFTER_US`), and the task that waits parks to the next tick | `M/timing::the_frame_after_a_question_nobody_answered_still_goes_at_priority_1`, `M/transactions::a_waiting_master_gets_in_only_after_the_last_frame_of_a_transaction`, `M/sweep` | proved |
| §9.2: a broken transaction is repeated whole | `controller.unit` starts again at its prelude, also when a forward frame was heard between two of its own because our task was late. Every length from the fastest command of Table 16 up counts as one; a late answer is shorter, writes no register and breaks nothing | `M/transactions::a_controller_repeats_an_interrupted_unit_whole_from_its_prelude`, `M/transactions::a_task_that_stalls_inside_a_unit_notices_who_took_the_line_and_repeats_the_unit`, `M/transactions::a_command_from_a_master_with_a_fast_clock_breaks_a_unit_like_any_other`, `C::nothing_more_of_a_broken_attempt_reaches_the_wire`, `M/answers::an_answer_later_than_a_master_may_wait_breaks_no_transaction` | proved |
| §9.2: 400 ms, and the line left to others | units are cut to fit; `transaction_budget_exceeded` counts a breach; a pause above priority 5 is owed after continuous traffic | `M/transactions::a_controller_with_no_end_of_work_leaves_the_line_to_the_lowest_priority_in_time`, `C::continuous_traffic_earns_a_deliberate_release_every_budget` | proved |
| §9.3 with Tables 17 and 20: send twice | the copy follows at priority 1; a pair later than 94 ms, or with anything between, is repeated whole with its prelude | `M/send_twice::both_copies_of_every_length_lie_inside_the_window_of_a_pair`, `M/send_twice::a_foreign_frame_between_the_two_has_the_whole_unit_repeated`, `M/send_twice::a_second_copy_hit_in_flight_is_repeated_only_with_its_first`, `C::a_split_send_twice_pair_is_refused_at_the_acceptance_edge`, `C::a_pair_split_inside_a_unit_is_named_a_split_and_the_unit_runs_again` | proved |
| §8.2.5: overlapping answers are an answer | `Violation`: terminal, a yes, never a value | `M/answers::silence_an_answer_and_two_answers_at_once_are_three_different_things`, `C::a_violating_answer_is_terminal_after_one_frame` | proved |
| Silence against a window somebody else took | a foreign frame in the window is no answer; the query is asked again, and one that only waited behind a foreign frame is not | `M/answers::a_question_whose_window_another_master_took_is_asked_again`, `M/answers::a_question_that_only_waited_behind_another_masters_frame_is_asked_once`, `M/answers::a_frame_read_late_that_came_before_our_question_does_not_repeat_it` | proved |
| Table 20: an answer accepted up to 12.4 ms | the wait for silence ends 12.5 ms after the question | `M/answers::the_latest_answer_a_master_must_accept_is_received` | proved |
| Table 17: our own answers (ADR-030) | the interrupt answers from the published table, 5.5–10.5 ms after the question; one look of the sniffer both reads what was heard and publishes the table for it | `M/answers::our_answers_keep_their_window_while_other_masters_fill_the_line`, `M/answers::the_table_of_answers_is_ready_after_one_look_at_the_line`, `M/standby::a_standby_never_takes_a_busy_controller_for_a_dead_one` | proved; edges bench |
| 103 §9.9.3: quiescent mode | a hold stops every new unit and lets a started one end; answers go on; ends by STOP or by the timer | `M/quiescent` (three tests), `dali-runtime/tests/wire_hold.rs`, SET-DALI-010 | proved |
| Foreign use of the DTRs | operands and their command are one unit; the registers are read back before use | `M/dtr::masters_that_all_write_through_dtr0_at_once_never_store_each_others_value`, `dali-runtime/tests/handover_readback.rs` | proved |
| 102 §9.18: `ENABLE DEVICE TYPE` serves only the next command | a forward frame heard behind it has the pair repeated | `C::a_frame_heard_behind_enable_device_type_has_the_pair_repeated` | proved |
| Commissioning beside others | each probe is its own transaction | `M/commissioning::buttons_get_their_addresses_beside_a_master_that_never_stops`, `M/commissioning::gear_gets_its_addresses_beside_a_master_that_never_stops`, `M/commissioning::a_controller_that_silences_the_others_for_its_search_does_not_silence_itself` | proved |
| 24- and 32-bit traffic beside others | the same path for every length; a firmware block goes on from its first unsent frame | `M/commissioning::a_firmware_transfer_arrives_whole_beside_a_master_of_its_priority_that_never_stops` | proved |
| Power back with everybody waiting | the settling draws part the masters | `M/power::masters_queued_up_behind_a_dead_line_all_get_through_when_it_returns` | proved; supply bench |
| Background never delays an operator | a read yields between its frames | `M/load::background_reads_never_hold_an_operator_back_even_beside_another_master`, `dali-runtime/tests/background_priority.rs` | proved |

## The button

| Requirement | What the code does | Proof | Verdict |
| --- | --- | --- | --- |
| Table 22: settling time | `wire/timing.rs` `settle`, inside each band | `M/timing::a_button_opens_at_priority_2_and_goes_on_at_priority_1`, `L/bus::simultaneous_keys_wait_for_the_master_and_are_each_sent_once` | proved; edges bench |
| Footnote c: a random time | drawn anew whenever another master takes the line | `L/bus::a_frame_that_lost_the_line_draws_another_settling_time_every_time`, `M/load::a_button_is_heard_soon_by_the_side_of_a_master_of_its_own_priority_that_never_rests` | proved |
| 103 §9.13.1: priority by purpose | a key's command 2, an event the priority its instance is set to, inner frames 1 | `button-core` `conformance::own_frames_take_their_priority_and_expect_no_answer` | proved |
| §9.1.2: a foreign frame that starts first goes first | any foreign edge while waiting or arming starts the wait again | `L/schedule::a_foreign_edge_while_arming_and_a_lost_supply_both_stop_the_frame`, `M/transactions::a_button_stays_out_of_a_transaction_and_keeps_others_out_of_its_own` | proved |
| §9.1.3: destroy areas | `verify_collision` breaks inside them and yields outside, as Tables 23 and 24 ask | `M/collisions::a_button_hit_anywhere_in_its_event_sends_it_again_whole`, `L/schedule::a_start_bit_held_low_by_another_unit_becomes_a_break` | proved; edges bench |
| §9.1.4: break and recovery | the first retry after t_RECOVER, the next at its priority | `L/bus::a_destroyed_frame_is_broken_and_sent_again`, `L/schedule::a_frame_that_took_the_line_in_recovery_restores_the_wait_of_the_priority` | proved |
| Bounded retry | twenty tries or three seconds; the last event of a key is kept, because its receiver waits for the end of the gesture | `button-core` `outbox`, `L/device::a_congested_bus_delays_the_last_event_of_every_key_and_loses_none` | proved |
| §9.2: a broken transaction is repeated whole | the outbox starts the work again at its first frame | `M/transactions::a_button_stays_out_of_a_transaction_and_keeps_others_out_of_its_own`, `button-sim/tests/transactions.rs` | proved |
| §9.2: 400 ms | one action step is one transaction | `M/transactions::the_longest_action_of_a_button_is_cut_into_transactions_that_leave_the_line_in_time` | proved |
| §9.3: send twice, as a receiver | the same frame within the window of Table 20, nothing between | `button-core` `frame::a_pair_needs_the_same_frame_in_time_and_is_used_once`, `device::an_interrupted_reception_breaks_a_pair` | proved |
| §8.2.5: overlapping answers to its question | any activity in the window means that a controller lives | `M/answers::a_spare_button_yields_to_one_controller_and_to_two_that_answer_at_once` | proved |
| Its question's window taken by somebody | asked again | `button-sim/tests/transactions.rs` `a_question_whose_window_another_master_took_is_put_again` | proved |
| Table 17: its own answers | 8 ms after the question, dropped when it cannot be in time | `L/device::a_query_is_answered_in_the_backward_window` | proved; edges bench |
| 103 §9.9.3: quiescent mode | no event, no command, no question; answers go on; nothing held back is told late | `M/quiescent` (three tests), BTN-005, BTN-027 | proved |
| Power lost and back | the queue is dropped; the line is left alone for 110 ms | `M/power::masters_queued_up_behind_a_dead_line_all_get_through_when_it_returns`, `L/device::a_bus_failure_discards_the_events_and_the_held_key` | proved; supply bench |

## Limits that remain

- **An answer that begins 12.4–13.4 ms after its question.** Table 20 leaves it to the
  receiver. We call silence at 12.5 ms: waiting to the end of that band would push our next
  frame past the 14.7 ms of priority 1 and let another master into the transaction. Such an
  answer is read as silence, though Table 17 allows no gear to answer that late.
- **A foreign frame just before the last command of a unit, on its last attempt.** The
  command was sent, but its operand may be somebody else's, so the unit is told as failed
  (`BusBusy`) although the gear may have carried it out.
- **Two boards of ours, the same frame, 60–210 µs apart.** The interrupt samples the line
  every 104 µs and may see no conflict, while a receiver may reject the sum. Both believe
  the frame sent. A command that is read back finds it; an event or a level that nobody
  proves can be lost, and a question both ask reads as silence.
- **A foreign command at the fastest clock of Table 16, in the window of our question.** The
  interrupt tells an answer from a command at the length of a nominal frame, so such a
  command may be taken for a violating answer: a "yes" nobody gave
  ([ISSUE-216](../product-design/known-issues.md)). At 380 µs a half bit and slower it is
  told apart.
- **A line touched inside the stop condition of our frame** (the first 2.4 ms after its last
  edge) in the last 0.75 ms of it, or by a pulse shorter than a tick within the first tick,
  leaves the frame told as sent though receivers reject it. Only a transmitter that ignores
  Table 22 can do this.
- **A transmitter that is no multi-master** and starts inside a button's frame can form a
  valid frame with it. The button yields, as §9.1.3 asks; the standard relies on every
  other transmitter listening first.
- **Two buttons without an address** that are pressed in the same instant send the same
  event, and the line carries one.
- **Permanent contention at one priority.** A command that collides three times in a row is
  reported as failed.
- **Traffic of priorities 2 to 4 without a gap** holds back everything at priority 5: a
  poll, a probe, a firmware transfer. Traffic of 2 and 3 does the same to an automatic
  command of priority 4. Whoever waits longer than `LINE_WAIT_MS` is told that the line was
  busy; on the overloaded line of `M/sweep` that is under 30 orders in a thousand, all but a
  stray one of them at priority 5.

## What only the bench proves

The simulation has ideal edges, one line capacitance and one supply. With two boards, a
button and a foreign master on a real line:

- Settling times and half-bits of the controller and the button on an oscilloscope against
  Tables 21 and 22, on the shortest and on the longest line.
- The frame after an unanswered question inside a transaction: at most 14.7 ms after the
  question, with the network and the web UI busy. The simulation wakes the task that waits
  at the next tick and up to 0.2 ms late; the limit leaves room for 0.5 ms.
- Break and recovery against Table 25 with two boards started on one trigger.
- `dali.wire.collisions`, `dali.collision_restarts_total` and `dali.wire.retry_exhausted`
  over an hour of polling beside the foreign master, before and after the change.
- The answer window of the controller while another master polls: the arbitration counters
  `window_closed` and `out_of_window` stay at zero.
- The supply switched off and on with a command waiting in every master.
