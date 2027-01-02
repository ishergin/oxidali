use std::io::{self, Write};

use dali2rust_rules_model::{Rule, RuleSet};
use serde::Serialize;

#[derive(Debug, Clone, Default)]
pub struct RulesDocumentView {
    pub source: String,
    pub lang_id: u8,
    pub revision: u32,
    pub compiled: Option<RuleSet>,
    pub diagnostic: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleRuntimeView {
    pub name: String,
    pub fire_count: u32,
    pub last_fired_at_ms: u64,
    pub last_latency_ms: u16,
    pub last_outcome: &'static str,
    pub last_error: Option<&'static str>,
}

pub trait RulesHttpState: Send + Sync {
    fn document(&self) -> RulesDocumentView;
    fn revision(&self) -> u32;
    fn has_rule(&self, name: &str) -> bool;
    fn does_not_compile(&self) -> bool;
    fn rule_runtime(&self) -> Vec<RuleRuntimeView>;
}

#[derive(Default, Serialize)]
struct RuleRuntimeDto {
    fire_count: u32,
    last_fired_at_ms: Option<u64>,
    last_latency_ms: Option<u16>,
    last_outcome: Option<&'static str>,
    last_error: Option<&'static str>,
}

#[derive(Serialize)]
struct RuleAndRuntime<'r> {
    #[serde(flatten)]
    rule: &'r Rule,
    runtime: RuleRuntimeDto,
}

impl From<&RuleRuntimeView> for RuleRuntimeDto {
    fn from(row: &RuleRuntimeView) -> Self {
        Self {
            fire_count: row.fire_count,
            last_fired_at_ms: Some(row.last_fired_at_ms),
            last_latency_ms: Some(row.last_latency_ms),
            last_outcome: Some(row.last_outcome),
            last_error: row.last_error,
        }
    }
}

pub fn write_rules(doc: &RulesDocumentView, runtime: &[RuleRuntimeView], out: &mut dyn Write) -> io::Result<()> {
    write!(out, r#"{{"lang_id":{},"revision":{},"diagnostic":"#, doc.lang_id, doc.revision)?;
    serde_json::to_writer(&mut *out, &doc.diagnostic)?;
    out.write_all(br#","rules":"#)?;
    match &doc.compiled {
        Some(set) => write_set(set, runtime, out)?,
        None => out.write_all(b"null")?,
    }
    out.write_all(b"}")
}

fn write_set(set: &RuleSet, runtime: &[RuleRuntimeView], out: &mut dyn Write) -> io::Result<()> {
    write!(out, r#"{{"lang_id":{},"blocks":"#, set.lang_id)?;
    serde_json::to_writer(&mut *out, &set.blocks)?;
    out.write_all(br#","rules":["#)?;
    for (at, rule) in set.rules.iter().enumerate() {
        out.write_all(if at == 0 { b"" } else { b"," })?;
        let told = runtime.iter().find(|row| row.name == rule.name);
        let dto = RuleAndRuntime { rule, runtime: told.map(RuleRuntimeDto::from).unwrap_or_default() };
        serde_json::to_writer(&mut *out, &dto)?;
    }
    out.write_all(b"]}")
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;

    fn rule(name: &str) -> Rule {
        let (triggers, conditions, actions) = (Vec::new(), Vec::new(), Vec::new());
        Rule { name: name.to_owned(), enabled: true, cooldown_ms: 500, hold_hcl: true, triggers, conditions, actions }
    }

    fn told(doc: &RulesDocumentView, runtime: &[RuleRuntimeView]) -> Value {
        let mut out = Vec::new();
        write_rules(doc, runtime, &mut out).expect("a write into memory");
        serde_json::from_slice(&out).expect("one whole JSON document")
    }

    #[test]
    fn each_rule_goes_out_with_what_it_did_and_one_that_did_nothing_with_zeroes() {
        let set = RuleSet { rules: vec![rule("a"), rule("b")], ..RuleSet::empty(1) };
        let doc = RulesDocumentView { lang_id: 1, revision: 7, compiled: Some(set.clone()), ..RulesDocumentView::default() };
        let did = RuleRuntimeView {
            name: "b".to_owned(),
            fire_count: 3,
            last_fired_at_ms: 9_000,
            last_latency_ms: 4,
            last_outcome: "refused",
            last_error: Some("cluster_off"),
        };
        let mut rules = serde_json::to_value(&set).expect("the set as it is");
        rules["rules"][0]["runtime"] =
            json!({ "fire_count": 0, "last_fired_at_ms": null, "last_latency_ms": null, "last_outcome": null, "last_error": null });
        rules["rules"][1]["runtime"] =
            json!({ "fire_count": 3, "last_fired_at_ms": 9000, "last_latency_ms": 4, "last_outcome": "refused", "last_error": "cluster_off" });
        assert_eq!(told(&doc, &[did]), json!({ "lang_id": 1, "revision": 7, "diagnostic": null, "rules": rules }));
    }

    #[test]
    fn a_document_that_does_not_compile_has_a_diagnostic_and_no_rules() {
        let doc = RulesDocumentView { revision: 2, diagnostic: Some("a \"lamp\"".to_owned()), ..RulesDocumentView::default() };
        assert_eq!(told(&doc, &[]), json!({ "lang_id": 0, "revision": 2, "diagnostic": "a \"lamp\"", "rules": null }));
    }
}
