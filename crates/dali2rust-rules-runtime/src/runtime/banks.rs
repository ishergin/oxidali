use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession, StoreError};
use dali2rust_rules_model::{CompileError, NameResolver, RuleCompiler};

use super::persistence::{
    apply_enable_table, fnv1a32, reassemble, text_banks, RulesManifest, RULES_MANIFEST_KEY, RULES_MANIFEST_VERSION,
    RULES_TEXT_BANKS,
};
use super::store::RulesDocument;

const BANK_WRITE_ATTEMPTS: u32 = 10;
const BANK_WRITE_RETRY: std::time::Duration = std::time::Duration::from_millis(50);

pub(crate) type BankWriter = fn(&dyn SliceStore, &RulesDocument) -> Result<(), usize>;

pub(crate) fn write_banks(slices: &dyn SliceStore, doc: &RulesDocument) -> Result<(), usize> {
    let mut written = 0;
    for (key, bytes) in text_banks(doc.source.as_bytes()) {
        if bytes.is_empty() && slices.load(key).map_or(true, |held| held.is_empty()) {
            continue;
        }
        write_one(slices, key, &bytes).map_err(|()| written)?;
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
    write_one(slices, RULES_MANIFEST_KEY, &bytes).map_err(|()| 0)
}

fn write_one(slices: &dyn SliceStore, key: SliceKey, bytes: &[u8]) -> Result<(), ()> {
    let mut session = begin_write_when_free(slices, key)?;
    session.append(bytes).map_err(|_| ())?;
    session.commit().map_err(|_| ())
}

fn begin_write_when_free(
    slices: &dyn SliceStore,
    key: SliceKey,
) -> Result<Box<dyn SliceWriteSession + '_>, ()> {
    for _ in 1..BANK_WRITE_ATTEMPTS {
        match slices.begin_write(key) {
            // sleep-ok: bounded back-off while another writer holds the bank's slot
            Err(StoreError::Deferred) => std::thread::sleep(BANK_WRITE_RETRY),
            other => return other.map_err(|_| ()),
        }
    }
    slices.begin_write(key).map_err(|_| ())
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use dali2rust_bsp::slice_store_files::InMemorySliceStore;
    use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession, StoreError};

    use super::{write_one, BANK_WRITE_ATTEMPTS};

    struct BusyFor {
        inner: InMemorySliceStore,
        refusals: AtomicU32,
    }

    impl SliceStore for BusyFor {
        fn load(&self, key: SliceKey) -> Result<Vec<u8>, StoreError> {
            self.inner.load(key)
        }

        fn begin_write(&self, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
            let left = self.refusals.load(Ordering::Relaxed);
            if left > 0 {
                self.refusals.store(left - 1, Ordering::Relaxed);
                return Err(StoreError::Deferred);
            }
            self.inner.begin_write(key)
        }
    }

    #[test]
    fn a_bank_write_waits_out_another_writer_of_its_slot() {
        let busy = BusyFor { inner: InMemorySliceStore::new(), refusals: AtomicU32::new(2) };
        assert_eq!(write_one(&busy, SliceKey::Rules { bank: 0 }, b"rule"), Ok(()));
        assert_eq!(busy.load(SliceKey::Rules { bank: 0 }).expect("written"), b"rule");

        let stuck = BusyFor { inner: InMemorySliceStore::new(), refusals: AtomicU32::new(BANK_WRITE_ATTEMPTS) };
        assert_eq!(write_one(&stuck, SliceKey::Rules { bank: 0 }, b"rule"), Err(()));
    }
}
