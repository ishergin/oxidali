use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use dali2rust_api::confirmation_bridge::PendingConfirmationSlots;
use dali2rust_api::http::handler::ApiHandler;
use dali2rust_api::http::handlers::rules::{RulesAction, RulesConfirmation, RulesHandler, RulesHandlerShared};
use dali2rust_bus::{BusConfig, BusHost, BusId, CorrelationIdAllocator};
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_rules_model::{CompileError, NameResolver, Rule, RuleCompiler, RuleSet};
use dali2rust_views::http::rules_state::{RuleRuntimeView, RulesDocumentView, RulesHttpState};
use dali2rust_views::http::types::{HttpBody, HttpResponse};

const NOBODY_CONFIRMS_MS: u64 = 20;

#[derive(Default)]
struct Held {
    document: RulesDocumentView,
    copies: AtomicU32,
}

impl RulesHttpState for Held {
    fn document(&self) -> RulesDocumentView {
        self.copies.fetch_add(1, Ordering::Relaxed);
        self.document.clone()
    }

    fn revision(&self) -> u32 {
        self.document.revision
    }

    fn has_rule(&self, name: &str) -> bool {
        self.document.compiled.as_ref().is_some_and(|set| set.rule(name).is_some())
    }

    fn does_not_compile(&self) -> bool {
        self.document.compiled.is_none()
    }

    fn rule_runtime(&self) -> Vec<RuleRuntimeView> {
        Vec::new()
    }
}

struct NothingToCompile;

impl RuleCompiler for NothingToCompile {
    fn lang_id(&self) -> u8 {
        1
    }

    fn compile(&self, _source: &str, _resolver: &dyn NameResolver) -> Result<RuleSet, CompileError> {
        unreachable!("no document is written here")
    }
}

fn holding(rules: Option<&[&str]>) -> Arc<Held> {
    let rule = |name: &&str| {
        let (triggers, conditions, actions) = (Vec::new(), Vec::new(), Vec::new());
        Rule { name: (*name).to_owned(), enabled: true, cooldown_ms: 0, hold_hcl: true, triggers, conditions, actions }
    };
    let compiled = rules.map(|names| RuleSet { rules: names.iter().map(rule).collect(), ..RuleSet::empty(1) });
    Arc::new(Held { document: RulesDocumentView { compiled, ..RulesDocumentView::default() }, ..Held::default() })
}

fn ask(held: &Arc<Held>, action: RulesAction, params: &[(&str, &str)], body: &str) -> HttpResponse {
    let (_host, publisher, ()) = BusHost::spawn(BusConfig::default(), |_| ());
    let shared = RulesHandlerShared::new(
        Arc::clone(held) as Arc<dyn RulesHttpState>,
        Arc::new(NothingToCompile),
        Arc::new(StubResolver::strict()),
        publisher,
        BusId::default(),
        Arc::new(CorrelationIdAllocator::new()),
        RulesConfirmation { slots: Arc::new(PendingConfirmationSlots::new()), timeout_ms: NOBODY_CONFIRMS_MS },
    );
    let params: HashMap<String, String> = params.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect();
    RulesHandler::new(Arc::new(shared), action).handle_request("", "", body.as_bytes(), &params)
}

#[test]
fn the_compiled_rules_are_written_as_they_go_and_not_built_first() {
    let answer = ask(&holding(Some(&["a", "b"])), RulesAction::Get, &[("format", "json")], "");
    assert!(answer.status == 200 && matches!(answer.body, HttpBody::Stream(_)));
}

#[test]
fn a_rule_is_looked_up_by_name_without_a_copy_of_the_document() {
    let switched_off = r#"{"enabled":false}"#;
    for (rules, switched, started) in [(Some(&["a"][..]), 504, 202), (Some(&["b"][..]), 404, 404), (None, 409, 404)] {
        let held = holding(rules);
        let named = [("rule_name", "a")];
        assert_eq!(ask(&held, RulesAction::PatchRule, &named, switched_off).status, switched, "{rules:?}");
        assert_eq!(ask(&held, RulesAction::RunRule, &named, "").status, started, "{rules:?}");
        assert_eq!(held.copies.load(Ordering::Relaxed), 0, "{rules:?}");
    }
}
