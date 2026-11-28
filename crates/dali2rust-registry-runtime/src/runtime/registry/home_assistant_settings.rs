use dali2rust_contracts::msg::{
    HomeAssistantControllerIdUpdateCommand, HomeAssistantCredentialsUpdateCommand,
    HomeAssistantSettingsUpdateCommand, HomeAssistantTopicsUpdateCommand,
};
use dali2rust_domain::registry::{
    HomeAssistantSecretReadPort, HomeAssistantSettingsReadPort, HomeAssistantSettingsView,
};
use dali2rust_platform::net::node_name;

use super::persistence_slices::{
    decode_versioned_slice, PersistableHomeAssistantSettingsSlice,
    SliceDecodeError, HOME_ASSISTANT_SETTINGS_SLICE_VERSION,
};
use super::store::{registry_unix_ms, Inner, RegistryStore, STAGE_MAX_AGE_MS};

const DEFAULT_BROKER_PORT: u16 = 1883;
const DEFAULT_DISCOVERY_PREFIX: &str = "homeassistant";
const DEFAULT_STATE_TOPIC_PREFIX: &str = "dali";
const DEFAULT_PUBLISH_QOS: u8 = 1;

const CONTROLLER_ID_FALLBACK: &str = "dali-controller";

const MAX_HOME_ASSISTANT_STAGED_FRAMES: usize = 4;

pub(crate) const HOME_ASSISTANT_STAGE_MAX_AGE_MS: u64 = STAGE_MAX_AGE_MS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HomeAssistantSettingsRecord {
    pub enabled: bool,
    pub broker_host: String,
    pub broker_port: u16,
    pub broker_username: String,
    pub broker_password: String,
    pub discovery_prefix: String,
    pub state_topic_prefix: String,
    pub controller_id: String,
    pub publish_qos: u8,
    pub retain_state: bool,
    pub retain_discovery: bool,
    pub expose_input_devices: bool,
    pub show_cluster: bool,
}

impl Default for HomeAssistantSettingsRecord {
    fn default() -> Self {
        Self {
            enabled: false,
            broker_host: String::new(),
            broker_port: DEFAULT_BROKER_PORT,
            broker_username: String::new(),
            broker_password: String::new(),
            discovery_prefix: DEFAULT_DISCOVERY_PREFIX.to_string(),
            state_topic_prefix: DEFAULT_STATE_TOPIC_PREFIX.to_string(),
            controller_id: CONTROLLER_ID_FALLBACK.to_string(),
            publish_qos: DEFAULT_PUBLISH_QOS,
            retain_state: true,
            retain_discovery: true,
            expose_input_devices: true,
            show_cluster: false,
        }
    }
}

pub(crate) enum HomeAssistantPatch {
    Settings(HomeAssistantSettingsUpdateCommand),
    Credentials(HomeAssistantCredentialsUpdateCommand),
    Topics(HomeAssistantTopicsUpdateCommand),
    ControllerId(HomeAssistantControllerIdUpdateCommand),
}

pub(crate) struct HomeAssistantStage {
    series: u64,
    patches: Vec<HomeAssistantPatch>,
    staged_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HomeAssistantStageRejection {
    TooManyFrames,
    NoStage,
    FrameCountMismatch,
}

impl HomeAssistantStageRejection {
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::TooManyFrames => "home_assistant_stage_limit",
            Self::NoStage => "home_assistant_no_stage",
            Self::FrameCountMismatch => "home_assistant_frame_mismatch",
        }
    }
}

impl HomeAssistantSettingsRecord {
    fn apply_patch(&mut self, patch: &HomeAssistantPatch) {
        match patch {
            HomeAssistantPatch::Settings(body) => self.apply_settings_patch(body),
            HomeAssistantPatch::Credentials(body) => self.apply_credentials_patch(body),
            HomeAssistantPatch::Topics(body) => self.apply_topics_patch(body),
            HomeAssistantPatch::ControllerId(body) => {
                self.controller_id = body.controller_id.as_str().to_string();
            }
        }
    }

    fn to_view(&self) -> HomeAssistantSettingsView {
        HomeAssistantSettingsView {
            enabled: self.enabled,
            broker_host: self.broker_host.clone(),
            broker_port: self.broker_port,
            broker_username: self.broker_username.clone(),
            broker_password_set: !self.broker_password.is_empty(),
            discovery_prefix: self.discovery_prefix.clone(),
            state_topic_prefix: self.state_topic_prefix.clone(),
            controller_id: self.controller_id.clone(),
            publish_qos: self.publish_qos,
            retain_state: self.retain_state,
            retain_discovery: self.retain_discovery,
            expose_input_devices: self.expose_input_devices,
            show_cluster: self.show_cluster,
        }
    }

    fn apply_settings_patch(&mut self, body: &HomeAssistantSettingsUpdateCommand) {
        if body.patch_mask & HomeAssistantSettingsUpdateCommand::PATCH_ENABLED != 0 {
            self.enabled = body.enabled;
        }
        if body.patch_mask & HomeAssistantSettingsUpdateCommand::PATCH_BROKER_HOST != 0 {
            self.broker_host = body.broker_host.as_str().to_string();
        }
        if body.patch_mask & HomeAssistantSettingsUpdateCommand::PATCH_BROKER_PORT != 0 {
            self.broker_port = body.broker_port;
        }
        if body.patch_mask & HomeAssistantSettingsUpdateCommand::PATCH_PUBLISH_QOS != 0 {
            self.publish_qos = body.publish_qos;
        }
        if body.patch_mask & HomeAssistantSettingsUpdateCommand::PATCH_RETAIN_STATE != 0 {
            self.retain_state = body.retain_state;
        }
        if body.patch_mask & HomeAssistantSettingsUpdateCommand::PATCH_RETAIN_DISCOVERY != 0 {
            self.retain_discovery = body.retain_discovery;
        }
        if body.patch_mask & HomeAssistantSettingsUpdateCommand::PATCH_EXPOSE_INPUT_DEVICES != 0 {
            self.expose_input_devices = body.expose_input_devices;
        }
        if body.patch_mask & HomeAssistantSettingsUpdateCommand::PATCH_SHOW_CLUSTER != 0 {
            self.show_cluster = body.show_cluster;
        }
    }

    fn apply_credentials_patch(&mut self, body: &HomeAssistantCredentialsUpdateCommand) {
        if body.patch_mask & HomeAssistantCredentialsUpdateCommand::PATCH_BROKER_USERNAME != 0 {
            self.broker_username = body.broker_username.as_str().to_string();
        }
        if body.patch_mask & HomeAssistantCredentialsUpdateCommand::PATCH_BROKER_PASSWORD != 0 {
            self.broker_password = body.broker_password.as_str().to_string();
        }
    }

    fn apply_topics_patch(&mut self, body: &HomeAssistantTopicsUpdateCommand) {
        if body.patch_mask & HomeAssistantTopicsUpdateCommand::PATCH_DISCOVERY_PREFIX != 0 {
            self.discovery_prefix = body.discovery_prefix.as_str().to_string();
        }
        if body.patch_mask & HomeAssistantTopicsUpdateCommand::PATCH_STATE_TOPIC_PREFIX != 0 {
            self.state_topic_prefix = body.state_topic_prefix.as_str().to_string();
        }
    }
}

impl RegistryStore {
    pub fn seed_home_assistant_controller_id(&self, mac: [u8; 6]) {
        let mut g = self.write_inner();
        g.home_assistant_settings.controller_id = node_name(mac);
    }

    pub(crate) fn stage_home_assistant_patch(
        &self,
        series: u64,
        patch: HomeAssistantPatch,
    ) -> Result<(), HomeAssistantStageRejection> {
        let mut g = self.write_inner();
        let slot = &mut g.home_assistant_stage;
        if slot.as_ref().is_some_and(|stage| stage.series != series) {
            *slot = None;
        }
        let stage = slot.get_or_insert_with(|| HomeAssistantStage {
            series,
            patches: Vec::with_capacity(MAX_HOME_ASSISTANT_STAGED_FRAMES),
            staged_at_ms: registry_unix_ms(),
        });
        if stage.patches.len() >= MAX_HOME_ASSISTANT_STAGED_FRAMES {
            *slot = None;
            return Err(HomeAssistantStageRejection::TooManyFrames);
        }
        stage.patches.push(patch);
        Ok(())
    }

    pub(crate) fn commit_home_assistant_settings(
        &self,
        series: u64,
        frames: u8,
    ) -> Result<HomeAssistantSettingsRecord, HomeAssistantStageRejection> {
        let mut g = self.write_inner();
        let stage = g
            .home_assistant_stage
            .take_if(|stage| stage.series == series)
            .ok_or(HomeAssistantStageRejection::NoStage)?;
        if stage.patches.len() != usize::from(frames) {
            return Err(HomeAssistantStageRejection::FrameCountMismatch);
        }
        for patch in &stage.patches {
            g.home_assistant_settings.apply_patch(patch);
        }
        let applied = g.home_assistant_settings.clone();
        drop(g);
        self.dirty.mark_home_assistant_settings_dirty();
        Ok(applied)
    }

    pub(crate) fn evict_stale_home_assistant_stage(&self, max_age_ms: u64) {
        let now = registry_unix_ms();
        self.write_inner()
            .home_assistant_stage
            .take_if(|stage| now.saturating_sub(stage.staged_at_ms) > max_age_ms);
    }
}

impl HomeAssistantSettingsReadPort for RegistryStore {
    fn home_assistant_settings_view(&self) -> HomeAssistantSettingsView {
        self.read_inner().home_assistant_settings.to_view()
    }
}

impl HomeAssistantSecretReadPort for RegistryStore {
    fn home_assistant_broker_password(&self) -> String {
        self.read_inner().home_assistant_settings.broker_password.clone()
    }
}

pub(crate) fn persistable_snapshot(inner: &Inner) -> PersistableHomeAssistantSettingsSlice {
    let r = &inner.home_assistant_settings;
    PersistableHomeAssistantSettingsSlice {
        enabled: r.enabled,
        broker_host: r.broker_host.clone(),
        broker_port: r.broker_port,
        broker_username: r.broker_username.clone(),
        broker_password: r.broker_password.clone(),
        discovery_prefix: r.discovery_prefix.clone(),
        state_topic_prefix: r.state_topic_prefix.clone(),
        controller_id: r.controller_id.clone(),
        publish_qos: r.publish_qos,
        retain_state: r.retain_state,
        retain_discovery: r.retain_discovery,
        expose_input_devices: r.expose_input_devices,
        show_cluster: r.show_cluster,
    }
}

pub(crate) fn hydrate_home_assistant_settings_inner(
    inner: &mut Inner,
    slice: &PersistableHomeAssistantSettingsSlice,
) {
    inner.home_assistant_settings = HomeAssistantSettingsRecord {
        enabled: slice.enabled,
        broker_host: slice.broker_host.clone(),
        broker_port: slice.broker_port,
        broker_username: slice.broker_username.clone(),
        broker_password: slice.broker_password.clone(),
        discovery_prefix: slice.discovery_prefix.clone(),
        state_topic_prefix: slice.state_topic_prefix.clone(),
        controller_id: slice.controller_id.clone(),
        publish_qos: slice.publish_qos,
        retain_state: slice.retain_state,
        retain_discovery: slice.retain_discovery,
        expose_input_devices: slice.expose_input_devices,
        show_cluster: slice.show_cluster,
    };
}

pub(crate) fn decode_home_assistant_settings_slice(
    bytes: &[u8],
) -> Result<PersistableHomeAssistantSettingsSlice, SliceDecodeError> {
    decode_versioned_slice(bytes, HOME_ASSISTANT_SETTINGS_SLICE_VERSION).or_else(|whole| {
        let factory_tail = u8::from(HomeAssistantSettingsRecord::default().show_cluster);
        let with_tail: Vec<u8> = bytes.iter().copied().chain([factory_tail]).collect();
        decode_versioned_slice(&with_tail, HOME_ASSISTANT_SETTINGS_SLICE_VERSION).map_err(|_| whole)
    })
}

#[cfg(test)]
mod tests {
    use super::super::persistence_slices::{encode_persistence_blob, PersistenceEnvelope};
    use super::*;

    fn slice_blob(show_cluster: bool) -> Vec<u8> {
        let slice = PersistableHomeAssistantSettingsSlice {
            show_cluster,
            controller_id: "ctl1".to_owned(),
            ..PersistableHomeAssistantSettingsSlice::default()
        };
        encode_persistence_blob(&PersistenceEnvelope::new(HOME_ASSISTANT_SETTINGS_SLICE_VERSION, slice)).unwrap()
    }

    #[test]
    fn a_slice_written_before_the_cluster_setting_keeps_its_settings_and_shows_no_cluster() {
        let mut before = slice_blob(false);
        before.pop();
        let decoded = decode_home_assistant_settings_slice(&before).unwrap();
        assert_eq!((decoded.controller_id.as_str(), decoded.show_cluster), ("ctl1", false));
    }

    #[test]
    fn the_cluster_setting_survives_a_round_trip() {
        assert!(decode_home_assistant_settings_slice(&slice_blob(true)).unwrap().show_cluster);
    }

    #[test]
    fn the_seed_names_the_installation_after_the_last_three_mac_bytes() {
        let store = RegistryStore::new();
        store.seed_home_assistant_controller_id([0x3c, 0x84, 0x27, 0xA1, 0xB2, 0xC3]);
        assert_eq!(store.home_assistant_settings_view().controller_id, "dali-a1b2c3");
    }

    #[test]
    fn a_mac_derived_controller_id_is_always_topic_safe() {
        for byte in 0u8..=255 {
            let id = node_name([0, 0, 0, byte, byte, byte]);
            assert!(
                id.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                "unsafe controller_id: {id}"
            );
        }
    }

    fn stage_a_password(store: &RegistryStore, series: u64) {
        let patch = HomeAssistantPatch::Credentials(HomeAssistantCredentialsUpdateCommand {
            series,
            patch_mask: HomeAssistantCredentialsUpdateCommand::PATCH_BROKER_PASSWORD,
            broker_username: dali2rust_contracts::msg::fixed_text_32(""),
            broker_password: dali2rust_contracts::msg::fixed_text_48("hunter2"),
        });
        store.stage_home_assistant_patch(series, patch).expect("staged");
    }

    #[test]
    fn an_abandoned_stage_and_its_password_are_reaped_by_age() {
        let store = RegistryStore::new();
        stage_a_password(&store, 7);
        if let Some(stage) = store.write_inner().home_assistant_stage.as_mut() {
            stage.staged_at_ms = stage.staged_at_ms.saturating_sub(HOME_ASSISTANT_STAGE_MAX_AGE_MS + 1);
        }
        store.evict_stale_home_assistant_stage(HOME_ASSISTANT_STAGE_MAX_AGE_MS);
        assert_eq!(
            store.commit_home_assistant_settings(7, 1),
            Err(HomeAssistantStageRejection::NoStage)
        );
    }

    #[test]
    fn a_fresh_stage_outlives_the_idle_reaper() {
        let store = RegistryStore::new();
        stage_a_password(&store, 8);
        store.evict_stale_home_assistant_stage(HOME_ASSISTANT_STAGE_MAX_AGE_MS);
        assert!(store.commit_home_assistant_settings(8, 1).is_ok());
        assert_eq!(store.home_assistant_broker_password(), "hunter2");
    }

    #[test]
    fn the_view_reports_that_a_password_is_set_without_carrying_it() {
        let mut rec = HomeAssistantSettingsRecord::default();
        assert!(!rec.to_view().broker_password_set);
        rec.broker_password = "hunter2".to_string();
        assert!(rec.to_view().broker_password_set);
    }
}
