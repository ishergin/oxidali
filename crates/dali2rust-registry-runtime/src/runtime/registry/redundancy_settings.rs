use dali2rust_contracts::msg::RedundancySettingsUpdateCommand;
use dali2rust_domain::dali::dev103::press_duty::{PRESS_SILENCE_MS, QUESTIONS_WITHIN_MS};
use dali2rust_domain::registry::{RedundancySettingsReadPort, RedundancySettingsView};

use dali2rust_platform::slice_store::StoreError;

use super::controllers_group::{persistable_confirmed_groups, restored_confirmed_groups, ConfirmedGroups};
use super::persistence_slices::{
    decode_grown_slice, PersistableRedundancySettingsSlice, RedundancySettingsBeforeConfirmedGroupsSlice,
    REDUNDANCY_SETTINGS_SLICE_VERSION,
};
use super::store::{Inner, RegistryStore};

const MAX_DEVICE_SHORT_ADDRESS: u8 = 63;

pub const MIN_PROBE_INTERVAL_MS: u32 = 250;
pub const MAX_PROBE_INTERVAL_MS: u32 = 60_000;
const DEFAULT_PROBE_INTERVAL_MS: u32 = 400;
pub const MIN_TAKEOVER_AFTER_MISSED: u8 = 1;
pub const MAX_TAKEOVER_AFTER_MISSED: u8 = 5;
pub const MAX_BOOT_LISTEN_MS: u32 = 120_000;

const _: () = assert!(
    PRESS_SILENCE_MS < MIN_PROBE_INTERVAL_MS && QUESTIONS_WITHIN_MS <= DEFAULT_PROBE_INTERVAL_MS,
    "one silence of the peer after a press never covers two of our probes"
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RedundancySettingsRecord {
    pub enabled: bool,
    pub standby_role: bool,
    pub probe_interval_ms: u32,
    pub takeover_after_missed: u8,
    pub boot_listen_ms: u32,
    pub peer_device_short_address: Option<u8>,
    pub peer_url: String,
    pub confirmed_groups: ConfirmedGroups,
    pub joined_groups: u32,
}

impl Default for RedundancySettingsRecord {
    fn default() -> Self {
        Self {
            enabled: false,
            standby_role: false,
            probe_interval_ms: DEFAULT_PROBE_INTERVAL_MS,
            takeover_after_missed: 2,
            boot_listen_ms: 2_000,
            peer_device_short_address: None,
            peer_url: String::new(),
            confirmed_groups: ConfirmedGroups::default(),
            joined_groups: 0,
        }
    }
}

impl RedundancySettingsRecord {
    fn to_view(&self) -> RedundancySettingsView {
        RedundancySettingsView {
            enabled: self.enabled,
            standby_role: self.standby_role,
            probe_interval_ms: self.probe_interval_ms,
            takeover_after_missed: self.takeover_after_missed,
            boot_listen_ms: self.boot_listen_ms,
            peer_device_short_address: self.peer_device_short_address,
            peer_url: self.peer_url.clone(),
        }
    }

    fn apply_patch(&mut self, body: &RedundancySettingsUpdateCommand) {
        if body.patch_mask & RedundancySettingsUpdateCommand::PATCH_ENABLED != 0 {
            self.enabled = body.enabled;
        }
        if body.patch_mask & RedundancySettingsUpdateCommand::PATCH_ROLE != 0 {
            self.standby_role = body.standby_role;
        }
        if body.patch_mask & RedundancySettingsUpdateCommand::PATCH_PROBE_INTERVAL_MS != 0 {
            self.probe_interval_ms = body
                .probe_interval_ms
                .clamp(MIN_PROBE_INTERVAL_MS, MAX_PROBE_INTERVAL_MS);
        }
        if body.patch_mask & RedundancySettingsUpdateCommand::PATCH_TAKEOVER_AFTER_MISSED != 0 {
            self.takeover_after_missed = body
                .takeover_after_missed
                .clamp(MIN_TAKEOVER_AFTER_MISSED, MAX_TAKEOVER_AFTER_MISSED);
        }
        if body.patch_mask & RedundancySettingsUpdateCommand::PATCH_BOOT_LISTEN_MS != 0 {
            self.boot_listen_ms = body.boot_listen_ms.min(MAX_BOOT_LISTEN_MS);
        }
        if body.patch_mask & RedundancySettingsUpdateCommand::PATCH_PEER_URL != 0 {
            self.peer_url = body.peer_url.as_str().to_string();
        }
        if body.patch_mask & RedundancySettingsUpdateCommand::PATCH_PEER_SHORT_ADDRESS != 0 {
            self.peer_device_short_address = (body.peer_device_short_address
                <= MAX_DEVICE_SHORT_ADDRESS)
                .then_some(body.peer_device_short_address);
        }
    }
}

impl RegistryStore {
    pub(crate) fn apply_redundancy_settings_from_command(
        &self,
        body: &RedundancySettingsUpdateCommand,
    ) -> RedundancySettingsRecord {
        let mut g = self.write_inner();
        g.redundancy_settings.apply_patch(body);
        let applied = g.redundancy_settings.clone();
        drop(g);
        self.dirty.mark_redundancy_settings_dirty();
        self.join_the_controllers_group();
        applied
    }

    pub(crate) fn redundancy_settings_row(&self) -> RedundancySettingsRecord {
        self.read_inner().redundancy_settings.clone()
    }

    // IEC 62386-103 §9.2.3
    pub(crate) fn claims_our_own_address(&self, body: &RedundancySettingsUpdateCommand) -> bool {
        let inner = self.read_inner();
        let wanted = Some(body.peer_device_short_address);
        body.patch_mask & RedundancySettingsUpdateCommand::PATCH_PEER_SHORT_ADDRESS != 0
            && inner.dali_settings.device_short_address == wanted
            && inner.redundancy_settings.peer_device_short_address != wanted
    }
}

impl RedundancySettingsReadPort for RegistryStore {
    fn redundancy_settings_view(&self) -> RedundancySettingsView {
        self.redundancy_settings_row().to_view()
    }
}

pub(crate) fn persistable_snapshot(inner: &Inner) -> PersistableRedundancySettingsSlice {
    PersistableRedundancySettingsSlice {
        enabled: inner.redundancy_settings.enabled,
        standby_role: inner.redundancy_settings.standby_role,
        probe_interval_ms: inner.redundancy_settings.probe_interval_ms,
        takeover_after_missed: inner.redundancy_settings.takeover_after_missed,
        boot_listen_ms: inner.redundancy_settings.boot_listen_ms,
        peer_device_short_address: inner.redundancy_settings.peer_device_short_address,
        peer_url: inner.redundancy_settings.peer_url.clone(),
        confirmed_groups: persistable_confirmed_groups(&inner.redundancy_settings.confirmed_groups),
        joined_groups: inner.redundancy_settings.joined_groups,
    }
}

pub(crate) fn decode_redundancy_settings(bytes: &[u8]) -> Result<PersistableRedundancySettingsSlice, StoreError> {
    decode_grown_slice(bytes, REDUNDANCY_SETTINGS_SLICE_VERSION, with_no_group_confirmed)
        .map_err(|e| StoreError::Backend(e.to_string()))
}

fn with_no_group_confirmed(before: RedundancySettingsBeforeConfirmedGroupsSlice) -> PersistableRedundancySettingsSlice {
    PersistableRedundancySettingsSlice {
        enabled: before.enabled,
        standby_role: before.standby_role,
        probe_interval_ms: before.probe_interval_ms,
        takeover_after_missed: before.takeover_after_missed,
        boot_listen_ms: before.boot_listen_ms,
        peer_device_short_address: before.peer_device_short_address,
        peer_url: before.peer_url,
        confirmed_groups: Vec::new(),
        joined_groups: 0,
    }
}

pub(crate) fn hydrate_redundancy_settings_inner(
    inner: &mut Inner,
    slice: &PersistableRedundancySettingsSlice,
) {
    inner.redundancy_settings = RedundancySettingsRecord {
        enabled: slice.enabled,
        standby_role: slice.standby_role,
        probe_interval_ms: slice
            .probe_interval_ms
            .clamp(MIN_PROBE_INTERVAL_MS, MAX_PROBE_INTERVAL_MS),
        takeover_after_missed: slice
            .takeover_after_missed
            .clamp(MIN_TAKEOVER_AFTER_MISSED, MAX_TAKEOVER_AFTER_MISSED),
        boot_listen_ms: slice.boot_listen_ms.min(MAX_BOOT_LISTEN_MS),
        peer_device_short_address: slice
            .peer_device_short_address
            .filter(|a| *a <= MAX_DEVICE_SHORT_ADDRESS),
        peer_url: slice.peer_url.clone(),
        confirmed_groups: restored_confirmed_groups(&slice.confirmed_groups),
        joined_groups: slice.joined_groups | inner.redundancy_settings.joined_groups,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(mask: u8, mutate: impl FnOnce(&mut RedundancySettingsUpdateCommand)) -> RedundancySettingsUpdateCommand {
        let mut cmd = RedundancySettingsUpdateCommand {
            patch_mask: mask,
            enabled: false,
            standby_role: false,
            probe_interval_ms: 400,
            takeover_after_missed: 2,
            boot_listen_ms: 2_000,
            peer_device_short_address: 255,
            peer_url: dali2rust_contracts::msg::fixed_text_64(""),
        };
        mutate(&mut cmd);
        cmd
    }

    #[test]
    fn redundancy_is_off_and_primary_until_an_operator_says_otherwise() {
        let d = RedundancySettingsRecord::default();
        assert!(!d.enabled);
        assert!(!d.standby_role);
    }

    #[test]
    fn a_mask_touches_only_what_it_names() {
        let store = RegistryStore::with_adapter_count(1);
        let applied = store.apply_redundancy_settings_from_command(&patch(
            RedundancySettingsUpdateCommand::PATCH_ENABLED,
            |c| c.enabled = true,
        ));
        assert!(applied.enabled);
        assert!(!applied.standby_role);
        assert_eq!(applied.probe_interval_ms, 400);
    }

    #[test]
    fn a_stored_interval_out_of_band_is_clamped_rather_than_obeyed() {
        let store = RegistryStore::with_adapter_count(1);
        let fast = store.apply_redundancy_settings_from_command(&patch(
            RedundancySettingsUpdateCommand::PATCH_PROBE_INTERVAL_MS,
            |c| c.probe_interval_ms = 1,
        ));
        assert_eq!(fast.probe_interval_ms, MIN_PROBE_INTERVAL_MS);
        let slow = store.apply_redundancy_settings_from_command(&patch(
            RedundancySettingsUpdateCommand::PATCH_PROBE_INTERVAL_MS,
            |c| c.probe_interval_ms = u32::MAX,
        ));
        assert_eq!(slow.probe_interval_ms, MAX_PROBE_INTERVAL_MS);
    }

    #[test]
    fn zero_missed_probes_is_refused_by_the_clamp_not_accepted_as_instant() {
        let store = RegistryStore::with_adapter_count(1);
        let applied = store.apply_redundancy_settings_from_command(&patch(
            RedundancySettingsUpdateCommand::PATCH_TAKEOVER_AFTER_MISSED,
            |c| c.takeover_after_missed = 0,
        ));
        assert_eq!(applied.takeover_after_missed, MIN_TAKEOVER_AFTER_MISSED);
    }

    #[test]
    fn an_out_of_range_peer_address_reads_as_unset() {
        let store = RegistryStore::with_adapter_count(1);
        let applied = store.apply_redundancy_settings_from_command(&patch(
            RedundancySettingsUpdateCommand::PATCH_PEER_SHORT_ADDRESS,
            |c| c.peer_device_short_address = 200,
        ));
        assert_eq!(applied.peer_device_short_address, None);
        let set = store.apply_redundancy_settings_from_command(&patch(
            RedundancySettingsUpdateCommand::PATCH_PEER_SHORT_ADDRESS,
            |c| c.peer_device_short_address = 9,
        ));
        assert_eq!(set.peer_device_short_address, Some(9));
    }

    // IEC 62386-103 §9.2.3
    #[test]
    fn only_a_patch_that_moves_the_peer_onto_this_controller_s_address_is_refused() {
        let store = RegistryStore::with_adapter_count(1);
        store.write_inner().dali_settings.device_short_address = Some(0);
        let untouched = patch(RedundancySettingsUpdateCommand::PATCH_ENABLED, |c| c.peer_device_short_address = 0);
        assert!(!store.claims_our_own_address(&untouched), "a patch that leaves the peer's address alone");
        let elsewhere = patch(RedundancySettingsUpdateCommand::PATCH_PEER_SHORT_ADDRESS, |c| c.peer_device_short_address = 7);
        assert!(!store.claims_our_own_address(&elsewhere), "an address this controller does not hold");
        let onto_us = patch(RedundancySettingsUpdateCommand::PATCH_PEER_SHORT_ADDRESS, |c| c.peer_device_short_address = 0);
        assert!(store.claims_our_own_address(&onto_us));
        store.write_inner().redundancy_settings.peer_device_short_address = Some(0);
        assert!(!store.claims_our_own_address(&onto_us), "a clash this patch did not make");
    }

    #[test]
    fn hydration_clamps_the_same_way_a_patch_does() {
        let store = RegistryStore::with_adapter_count(1);
        let mut inner = store.write_inner();
        hydrate_redundancy_settings_inner(
            &mut inner,
            &PersistableRedundancySettingsSlice {
                enabled: true,
                standby_role: true,
                probe_interval_ms: 0,
                takeover_after_missed: 99,
                boot_listen_ms: u32::MAX,
                peer_device_short_address: Some(200),
                peer_url: "http://peer.example".to_string(),
                confirmed_groups: Vec::new(),
                joined_groups: 0,
            },
        );
        assert_eq!(inner.redundancy_settings.probe_interval_ms, MIN_PROBE_INTERVAL_MS);
        assert_eq!(
            inner.redundancy_settings.takeover_after_missed,
            MAX_TAKEOVER_AFTER_MISSED
        );
        assert_eq!(inner.redundancy_settings.boot_listen_ms, MAX_BOOT_LISTEN_MS);
        assert_eq!(inner.redundancy_settings.peer_device_short_address, None);
        assert_eq!(inner.redundancy_settings.peer_url, "http://peer.example");
    }

    fn slice_before_confirmed_groups() -> RedundancySettingsBeforeConfirmedGroupsSlice {
        RedundancySettingsBeforeConfirmedGroupsSlice {
            enabled: true,
            standby_role: true,
            probe_interval_ms: 500,
            takeover_after_missed: 3,
            boot_listen_ms: 1_000,
            peer_device_short_address: Some(3),
            peer_url: "http://peer.example".to_string(),
        }
    }

    fn stored_as(slice: &impl serde::Serialize) -> Vec<u8> {
        postcard::to_allocvec(&(REDUNDANCY_SETTINGS_SLICE_VERSION, slice)).expect("encode")
    }

    #[test]
    fn a_slice_stored_before_the_confirmed_groups_keeps_the_pair_s_settings() {
        let slice = decode_redundancy_settings(&stored_as(&slice_before_confirmed_groups())).expect("decode");
        assert!(slice.enabled && slice.standby_role);
        assert_eq!((slice.probe_interval_ms, slice.takeover_after_missed, slice.boot_listen_ms), (500, 3, 1_000));
        assert_eq!((slice.peer_device_short_address, slice.peer_url.as_str()), (Some(3), "http://peer.example"));
        assert!(slice.confirmed_groups.is_empty() && slice.joined_groups == 0);
    }

    #[test]
    fn a_slice_cut_short_of_its_older_fields_is_refused() {
        let bytes = stored_as(&slice_before_confirmed_groups());
        for cut in 0..bytes.len() {
            assert!(decode_redundancy_settings(&bytes[..cut]).is_err(), "{cut} bytes of {}", bytes.len());
        }
    }

    #[test]
    fn an_older_image_reads_the_slice_that_carries_the_confirmed_groups() {
        let store = RegistryStore::with_adapter_count(1);
        let mut inner = store.write_inner();
        inner.redundancy_settings.enabled = true;
        inner.redundancy_settings.confirmed_groups[0] = Some(31);
        inner.redundancy_settings.joined_groups = 1 << 31;
        let bytes = stored_as(&persistable_snapshot(&inner));
        let (_, older): (u32, RedundancySettingsBeforeConfirmedGroupsSlice) =
            postcard::from_bytes(&bytes).expect("decode");
        assert!(older.enabled);
        let slice = decode_redundancy_settings(&bytes).expect("decode");
        assert_eq!((slice.confirmed_groups.len(), slice.joined_groups), (1, 1 << 31));
    }
}
