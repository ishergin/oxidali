use std::sync::atomic::Ordering;

use dali2rust_contracts::msg::{ErrorCode, RuleCommitCommand, RuleEnableCommand, RuleStageCommand, MAX_RULES_SOURCE_BYTES};
use dali2rust_rules_model::RuleSet;

use super::RulesWorker;
use crate::runtime::banks::{load_document, write_banks, write_manifest, BankWriter};
use crate::runtime::persistence::{apply_enable_table, enable_table_of, fnv1a32};
use crate::runtime::store::RulesDocument;

const RULE_STORE_FAILED: &str = "rule_store_failed";

#[derive(Default)]
pub(super) struct Staging {
    correlation_id: u64,
    chunks: Vec<Option<Vec<u8>>>,
}

impl RulesWorker {
    pub(super) fn on_stage(&mut self, correlation_id: u64, chunk: &RuleStageCommand) {
        if self.staging.correlation_id != correlation_id {
            self.staging = Staging {
                correlation_id,
                chunks: vec![None; usize::from(chunk.chunk_count)],
            };
        }
        let slot = usize::from(chunk.chunk_index);
        if slot < self.staging.chunks.len() {
            self.staging.chunks[slot] = Some(chunk.bytes.as_slice().to_vec());
        }
    }

    pub(super) fn on_commit(&mut self, correlation_id: u64, commit: &RuleCommitCommand) {
        let staged = std::mem::take(&mut self.staging);
        match self.try_commit(correlation_id, commit, staged) {
            Ok(()) => {
                self.counters.commits_applied.fetch_add(1, Ordering::Relaxed);
                self.reload_engine_if_moved();
                self.signal(correlation_id, None);
                self.publish_changed();
            }
            Err(message) => {
                self.counters.commits_rejected.fetch_add(1, Ordering::Relaxed);
                self.signal(correlation_id, Some(message));
            }
        }
    }

    pub(super) fn try_commit(
        &mut self,
        correlation_id: u64,
        commit: &RuleCommitCommand,
        staged: Staging,
    ) -> Result<(), &'static str> {
        if staged.correlation_id != correlation_id
            || staged.chunks.len() != usize::from(commit.chunk_count)
        {
            return Err("rule_write_chunk_count_mismatch");
        }
        let mut source = Vec::with_capacity(usize::from(commit.total_len));
        for chunk in &staged.chunks {
            source.extend_from_slice(chunk.as_deref().ok_or("rule_write_chunk_missing")?);
        }
        if source.len() != usize::from(commit.total_len)
            || source.len() > MAX_RULES_SOURCE_BYTES
            || fnv1a32(&source) != commit.source_hash
        {
            return Err("rule_write_integrity");
        }
        if commit.base_revision != self.store.revision() {
            return Err("rule_set_conflict");
        }
        if commit.lang_id != self.compiler.lang_id() {
            return Err("rule_lang_unknown");
        }
        let text = String::from_utf8(source).map_err(|_| "rule_write_not_utf8")?;
        let compiled = self
            .compiler
            .compile(&text, self.resolver.as_ref())
            .map_err(|_| "rule_compile_failed")?;
        let doc = RulesDocument {
            source: text,
            lang_id: commit.lang_id,
            revision: self.store.revision().wrapping_add(1),
            enable_table: enable_table_of(&compiled),
            compiled: Some(compiled),
            diagnostic: None,
        };
        self.persist_or_restore(&doc)?;
        self.store.replace(doc);
        Ok(())
    }

    pub(super) fn recompile_in_place(&mut self) {
        let doc = self.store.document();
        if doc.lang_id != self.compiler.lang_id() {
            return;
        }
        let (next, diagnostic) = self.recompiled(&doc);
        let graph_moved = next != doc.compiled;
        if !graph_moved && same_failure(doc.diagnostic.as_deref(), diagnostic.as_deref()) {
            return;
        }
        if graph_moved && next.is_none() {
            self.counters.hydrate_failed.fetch_add(1, Ordering::Relaxed);
        }
        let revision = if graph_moved { doc.revision.wrapping_add(1) } else { doc.revision };
        self.store.replace(RulesDocument { revision, compiled: next, diagnostic, ..doc });
        self.reload_engine_if_moved();
        self.publish_changed();
    }

    pub(super) fn recompiled(
        &self,
        doc: &RulesDocument,
    ) -> (Option<RuleSet>, Option<String>) {
        match self.compiler.compile(&doc.source, self.resolver.as_ref()) {
            Ok(mut set) => {
                apply_enable_table(&mut set, &doc.enable_table);
                (Some(set), None)
            }
            Err(error) => (None, Some(format!("rules_names_unresolved: {error}"))),
        }
    }

    pub(super) fn rehydrate_from_slices(&mut self) {
        if self.slices.is_none() {
            return;
        }
        let is_another = self.hydrate();
        self.reload_engine();
        if is_another {
            self.publish_changed();
        }
    }

    pub(super) fn reload_engine_if_moved(&mut self) {
        if self.store.revision() != self.engine_revision {
            self.reload_engine();
        }
    }

    fn reload_engine(&mut self) {
        self.switch_off_rules_on_new_keys();
        let doc = self.store.document();
        self.engine_revision = doc.revision;
        self.store.retain_runtime(doc.compiled.as_ref());
        self.engine.set_rules(doc.compiled, self.world.now_ms());
        self.follow_engine_watches();
        self.take_state_baselines();
        self.store_engine_cells();
    }

    pub(super) fn follow_engine_watches(&mut self) {
        self.funnel.set_watch_groups(self.engine.watches_groups());
        self.funnel.set_cluster_watch(self.engine.cluster_watch());
    }

    pub(super) fn on_enable(&mut self, correlation_id: u64, toggle: &RuleEnableCommand) {
        let switched = self.switch(toggle.name.as_str(), toggle.enabled);
        if switched.is_ok() {
            self.publish_changed();
        }
        self.confirm(correlation_id, switched);
    }

    pub(super) fn switch(&mut self, name: &str, enabled: bool) -> Result<(), (ErrorCode, &'static str)> {
        let Some(next) = self.store.toggled(name, enabled) else {
            self.counters.ignored_commands.fetch_add(1, Ordering::Relaxed);
            return Err((ErrorCode::NotFound, "rule_not_found"));
        };
        if self.persist(&next, write_manifest).is_err() {
            return Err((ErrorCode::OperationFailed, RULE_STORE_FAILED));
        }
        let revision = next.revision;
        self.store.replace(next);
        self.counters.enable_toggles.fetch_add(1, Ordering::Relaxed);
        self.flip_engine_bit(name, enabled, revision);
        Ok(())
    }

    pub(super) fn flip_engine_bit(&mut self, name: &str, enabled: bool, revision: u32) {
        let in_step = self.engine_revision == revision.wrapping_sub(1);
        if in_step && self.engine.set_rule_enabled(name, enabled) {
            self.engine_revision = revision;
            self.store_engine_cells();
        }
    }

    pub(super) fn persist(&self, doc: &RulesDocument, write: BankWriter) -> Result<(), usize> {
        let Some(slices) = &self.slices else { return Ok(()) };
        write(slices.as_ref(), doc).inspect_err(|_| {
            self.counters.persist_failed.fetch_add(1, Ordering::Relaxed);
        })
    }

    pub(super) fn persist_or_restore(&self, doc: &RulesDocument) -> Result<(), &'static str> {
        let Err(written) = self.persist(doc, write_banks) else {
            return Ok(());
        };
        if written > 0 && self.store.revision() != 0 {
            let _ = self.persist(&self.store.document(), write_banks);
        }
        Err(RULE_STORE_FAILED)
    }

    pub(super) fn hydrate(&mut self) -> bool {
        let Some(slices) = self.slices.clone() else { return false };
        match load_document(slices.as_ref(), self.compiler.as_ref(), self.resolver.as_ref()) {
            Ok(Some(doc)) => {
                if doc.compiled.is_none() {
                    self.counters.hydrate_failed.fetch_add(1, Ordering::Relaxed);
                }
                self.store.replace(doc)
            }
            Ok(None) => false,
            Err(diagnostic) => {
                self.counters.hydrate_failed.fetch_add(1, Ordering::Relaxed);
                self.store.replace(RulesDocument {
                    diagnostic: Some(diagnostic.to_string()),
                    ..RulesDocument::default()
                })
            }
        }
    }
}

fn same_failure(was: Option<&str>, now: Option<&str>) -> bool {
    let error = |diagnostic: &str| {
        diagnostic.split_once(": ").map_or(diagnostic, |(_, e)| e).to_owned()
    };
    was.map(error) == now.map(error)
}
