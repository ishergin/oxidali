use dali2rust_contracts::msg::{fixed_text_64, RuleEnableCommand};

use crate::{harness, publish, publish_document, recv_changed, recv_signal, run_rule, Harness};

const SWITCHES: &str = "rule \"off\" { when http trigger do rule(\"light\").disable() }\n\
     rule \"on\" { when http trigger do rule(\"light\").enable() }\n\
     rule \"light\" { when http trigger do lamp(6).level(9) }";

fn ran(h: &Harness, corr: u64, name: &str) -> Option<String> {
    run_rule(h, corr, name);
    recv_signal(h, corr).error.map(|error| error.message.as_str().to_owned())
}

#[test]
fn a_run_is_answered_by_the_bit_the_engine_works_by() {
    let h = harness("rules-run-bit");
    publish_document(&h, 1, SWITCHES, 0);
    assert!(recv_signal(&h, 1).error.is_none());
    assert_eq!(ran(&h, 2, "light"), None);
    assert_eq!(ran(&h, 3, "off"), None);
    assert_eq!(ran(&h, 4, "light").as_deref(), Some("rule_disabled"), "another rule switched it off");
    publish(&h, 5, RuleEnableCommand { name: fixed_text_64("light"), enabled: false });
    recv_changed(&h, 2);
    assert_eq!(ran(&h, 6, "on"), None);
    assert_eq!(ran(&h, 7, "light"), None, "another rule switched it on over the document");
    assert_eq!(ran(&h, 8, "no such rule").as_deref(), Some("rule_not_found"));
}
