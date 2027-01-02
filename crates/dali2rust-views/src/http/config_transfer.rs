pub trait ConfigTransferPort: Send + Sync {
    fn slice_manifest(&self) -> Vec<SliceManifestEntry>;
    fn export_slice(&self, name: &str) -> Result<Vec<u8>, ExportRefusal>;
    fn stage_import(&self, workflow: u64, name: &str, bytes: &[u8]) -> Result<(), ImportRefusal>;
    fn discard_import(&self, workflow: u64);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportRefusal {
    NoSuchSlice,
    Unreadable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportRefusal {
    UnknownSlice,
    PersistenceDisabled,
    ImportBusy,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SliceManifestEntry {
    pub name: String,
    pub bytes: Option<usize>,
    pub crc32: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Vec<SliceVersion>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_over: Option<Vec<SliceVersion>>,
}

impl SliceManifestEntry {
    #[must_use]
    pub fn version(&self) -> Option<SliceVersion> {
        Some(SliceVersion { bytes: self.bytes?, crc32: self.crc32 })
    }

    fn grew_out_of(&self) -> Option<&Vec<SliceVersion>> {
        self.base.as_ref().or(self.observed_over.as_ref())
    }

    fn versions(&self) -> impl Iterator<Item = SliceVersion> + '_ {
        self.version().into_iter().chain(self.grew_out_of().into_iter().flatten().copied())
    }

    #[must_use]
    pub fn changed_apart_from(&self, standby: &Self) -> bool {
        let from_nothing = self.grew_out_of().is_some_and(Vec::is_empty);
        self.bytes.is_some() && !from_nothing && !self.versions().any(|ours| standby.versions().any(|theirs| theirs == ours))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SliceVersion {
    pub bytes: usize,
    pub crc32: u32,
}

impl SliceVersion {
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self { bytes: bytes.len(), crc32: dali2rust_platform::http_fetch::crc32(bytes) }
    }
}

#[must_use]
pub fn parse_slice_manifest(body: &[u8]) -> Option<Vec<SliceManifestEntry>> {
    let rows: Vec<serde_json::Value> = serde_json::from_slice(body).ok()?;
    Some(
        rows.into_iter()
            .filter_map(|row| serde_json::from_value(row).ok())
            .collect(),
    )
}
