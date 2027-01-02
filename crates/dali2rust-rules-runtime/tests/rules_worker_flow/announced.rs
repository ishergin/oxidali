use std::sync::atomic::Ordering;
use std::sync::Arc;

use dali2rust_contracts::msg::{fixed_text_32, BusEventPayload, RegistrySliceReloadedEvent};
use dali2rust_contracts::CORRELATION_NONE;
use dali2rust_test_support::fs::temp_slice_store;
use dali2rust_test_support::recv_event_matching;

use crate::{
    disable_rule, empty_world, harness_on, harness_spawn, names_moved, publish_bus_event, publish_document, recompile_twice, recv_signal,
    Harness, NameSwitches, VanishingNames, EVENT_DEADLINE, TWO_NAMES_DOC,
};

fn next_announced(h: &Harness) -> (u32, u8) {
    let is_it = |payload: &BusEventPayload| matches!(payload, BusEventPayload::RulesChangedEvent(_));
    match &recv_event_matching(&h.ev_rx, EVENT_DEADLINE, is_it).payload {
        BusEventPayload::RulesChangedEvent(changed) => (changed.revision, changed.rule_count),
        other => panic!("{other:?}"),
    }
}

fn slices_replaced(h: &Harness) {
    publish_bus_event(h, CORRELATION_NONE, RegistrySliceReloadedEvent { slice_name: fixed_text_32("rules_b0") });
}

#[test]
fn a_document_a_rename_stops_or_brings_back_is_announced() {
    let switches = NameSwitches::default();
    let h = harness_spawn(Arc::new(temp_slice_store("rules-announced-rename")), empty_world(), Arc::new(VanishingNames::new(&switches)));
    publish_document(&h, 1, TWO_NAMES_DOC, 0);
    assert_eq!(next_announced(&h), (1, 2));
    switches.lamps_gone.store(true, Ordering::Relaxed);
    names_moved(&h);
    assert_eq!(next_announced(&h), (2, 0), "no rule runs any more, and the screens must say so");
    switches.lamps_gone.store(false, Ordering::Relaxed);
    names_moved(&h);
    assert_eq!(next_announced(&h), (3, 2));
    recompile_twice(&h, &switches.lamp_lookups);
    disable_rule(&h, 2, "г");
    assert_eq!(next_announced(&h), (4, 2), "a rename no rule depends on is no news of the document");
}

#[test]
fn a_document_that_came_with_the_slices_is_announced_and_the_same_one_is_not() {
    let files = Arc::new(temp_slice_store("rules-announced-slices"));
    let (standby, active) = (harness_on(Arc::clone(&files)), harness_on(files));
    publish_document(&active, 1, TWO_NAMES_DOC, 0);
    assert!(recv_signal(&active, 1).error.is_none());
    slices_replaced(&standby);
    assert_eq!(next_announced(&standby), (1, 2));
    slices_replaced(&standby);
    disable_rule(&standby, 2, "г");
    assert_eq!(next_announced(&standby), (2, 2), "another slice was replaced, the rules are the same");
}
