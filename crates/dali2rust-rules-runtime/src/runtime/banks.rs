use dali2rust_bsp::slice_write::write_slice;
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_rules_model::{CompileError, NameResolver, RuleCompiler};

use super::persistence::{
    apply_enable_table, fnv1a32, reassemble, text_banks, RulesManifest, RULES_MANIFEST_KEY, RULES_MANIFEST_VERSION,
    RULES_TEXT_BANKS,
};
use super::store::RulesDocument;

pub(crate) type BankWriter = fn(&dyn SliceStore, &RulesDocument) -> Result<(), usize>;

pub(crate) fn write_banks(slices: &dyn SliceStore, doc: &RulesDocument) -> Result<(), usize> {
    let mut written = 0;
    for (key, bytes) in text_banks(doc.source.as_bytes()) {
        if bytes.is_empty() && slices.load(key).map_or(true, |held| held.is_empty()) {
            continue;
        }
        write_slice(slices, key, &bytes).map_err(|_| written)?;
        written += 1;
    }
    write_manifest(slices, doc).map_err(|_| written)
}

pub(crate) fn write_manifest(slices: &dyn SliceStore, doc: &RulesDocument) -> Result<(), usize> {
    let entries = doc.enable_table.clone();
    let manifest = RulesManifest {
        version: RULES_MANIFEST_VERSION,
        lang_id: doc.lang_id,
        total_len: u16::try_from(doc.source.len()).unwrap_or(u16::MAX),
        source_hash: fnv1a32(doc.source.as_bytes()),
        revision: doc.revision,
        entries,
    };
    let bytes = postcard::to_allocvec(&manifest).map_err(|_| 0_usize)?;
    write_slice(slices, RULES_MANIFEST_KEY, &bytes).map_err(|_| 0)
}

pub(crate) fn load_document(
    slices: &dyn SliceStore,
    compiler: &dyn RuleCompiler,
    resolver: &dyn NameResolver,
) -> Result<Option<RulesDocument>, &'static str> {
    let manifest_bytes = match slices.load(RULES_MANIFEST_KEY) {
        Ok(bytes) => bytes,
        Err(_) => return Ok(None),
    };
    let manifest: RulesManifest =
        postcard::from_bytes(&manifest_bytes).map_err(|_| "rules_manifest_undecodable")?;
    if manifest.version != RULES_MANIFEST_VERSION {
        return Err("rules_manifest_version");
    }
    let mut banks = Vec::new();
    for bank in 0..RULES_TEXT_BANKS {
        banks.push(slices.load(SliceKey::Rules { bank }).ok());
    }
    let source = reassemble(&manifest, &banks).ok_or("rules_banks_torn")?;
    let text = String::from_utf8(source).map_err(|_| "rules_source_not_utf8")?;
    if manifest.lang_id != compiler.lang_id() {
        return Err("rules_lang_unknown");
    }
    let mut compiled = match compiler.compile(&text, resolver) {
        Ok(set) => set,
        Err(e) => return Ok(Some(uncompiled_document(text, &manifest, &e))),
    };
    apply_enable_table(&mut compiled, &manifest.entries);
    Ok(Some(RulesDocument {
        source: text,
        lang_id: manifest.lang_id,
        revision: manifest.revision,
        compiled: Some(compiled),
        diagnostic: None,
        enable_table: manifest.entries,
    }))
}

fn uncompiled_document(
    text: String,
    manifest: &RulesManifest,
    error: &CompileError,
) -> RulesDocument {
    RulesDocument {
        source: text,
        lang_id: manifest.lang_id,
        revision: manifest.revision,
        compiled: None,
        diagnostic: Some(format!("rules_compile_failed: {error}")),
        enable_table: manifest.entries.clone(),
    }
}
