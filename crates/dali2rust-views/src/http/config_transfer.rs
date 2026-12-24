pub trait ConfigTransferPort: Send + Sync {
    fn slice_manifest(&self) -> Vec<SliceManifestEntry>;
    fn export_slice(&self, name: &str) -> Option<Vec<u8>>;
    fn stage_import(&self, workflow: u64, name: &str, bytes: &[u8]) -> Result<(), ImportRefusal>;
    fn discard_import(&self, workflow: u64);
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offered: bool,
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
