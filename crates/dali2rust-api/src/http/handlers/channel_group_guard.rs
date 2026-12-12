use std::collections::HashMap;
use std::sync::Arc;

use dali2rust_contracts::msg::{ClusterRecordKind, GroupMatrixDesiredRow};
use dali2rust_domain::registry::{
    ClusterPartReadPort, ClusterRecordConflict, GroupReadPort, GROUP_COUNT, MAX_ADAPTERS, VIRTUAL_LAMP_COUNT,
};
use serde_json::Value;

use crate::http::handler::ApiHandler;
use dali2rust_views::http::types::HttpResponse;

use super::cluster_channel_lamps::conflict;
use super::common::{parse_json_body, parse_resource_id_param};
use super::groups::parse_matrix_rows;

const ADAPTER_PARAM: &str = "adapter_id";
const GROUP_PARAM: &str = "group_id";
const NAME_KEY: &str = "name";

pub trait ChannelGroupsHttpState: Send + Sync {
    fn channel_of_group(&self, adapter: u8, group: u8) -> Option<u8>;

    fn desired_groups(&self, adapter: u8) -> [u16; LAMPS];
}

const LAMPS: usize = VIRTUAL_LAMP_COUNT as usize;

pub struct ChannelGroupsHttpStateBridge {
    parts: Arc<dyn ClusterPartReadPort>,
    groups: Arc<dyn GroupReadPort>,
}

impl ChannelGroupsHttpStateBridge {
    pub fn new(parts: Arc<dyn ClusterPartReadPort>, groups: Arc<dyn GroupReadPort>) -> Self {
        Self { parts, groups }
    }
}

impl ChannelGroupsHttpState for ChannelGroupsHttpStateBridge {
    fn channel_of_group(&self, adapter: u8, group: u8) -> Option<u8> {
        self.parts.cluster_part(ClusterRecordKind::Channel, adapter, group).map(|view| view.record.number)
    }

    fn desired_groups(&self, adapter: u8) -> [u16; LAMPS] {
        let mut desired = [0; LAMPS];
        let rows = self.groups.channel_apply_snapshot(adapter).map(|snapshot| snapshot.rows).unwrap_or_default();
        for row in rows {
            if let Some(slot) = desired.get_mut(usize::from(row.virtual_lamp_id)) {
                *slot = row.desired_groups_mask;
            }
        }
        desired
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardedGroupRoute {
    Name,
    Matrix { full_replace: bool },
}

pub struct ChannelGroupGuard {
    state: Arc<dyn ChannelGroupsHttpState>,
    inner: Box<dyn ApiHandler>,
    route: GuardedGroupRoute,
}

impl ChannelGroupGuard {
    pub fn new(state: Arc<dyn ChannelGroupsHttpState>, inner: Box<dyn ApiHandler>, route: GuardedGroupRoute) -> Self {
        Self { state, inner, route }
    }

    fn refused(&self, body: &[u8], params: &HashMap<String, String>) -> Option<HttpResponse> {
        let adapter = parse_resource_id_param(params, ADAPTER_PARAM, u16::from(MAX_ADAPTERS) - 1).ok()?;
        let value = parse_json_body(body).ok()?;
        let group = match self.route {
            GuardedGroupRoute::Name => named_group(&value, params)?,
            GuardedGroupRoute::Matrix { full_replace } => {
                let rows = parse_matrix_rows(&value, full_replace).ok()?;
                self.moved_channel_group(adapter, &rows)?
            }
        };
        let channel = self.state.channel_of_group(adapter, group)?;
        let subject = serde_json::json!({ "channel": channel, "adapter_id": adapter, "group_id": group });
        Some(conflict(ClusterRecordConflict::GroupLinked.message(), subject))
    }

    fn moved_channel_group(&self, adapter: u8, rows: &[GroupMatrixDesiredRow]) -> Option<u8> {
        let linked = (0..GROUP_COUNT).filter(|group| self.state.channel_of_group(adapter, *group).is_some());
        let linked = linked.fold(0_u16, |mask, group| mask | 1 << group);
        let held = self.state.desired_groups(adapter);
        let held = |lamp: u8| held.get(usize::from(lamp)).copied().unwrap_or(0);
        let moved = rows.iter().map(|row| (row.desired_groups_mask ^ held(row.virtual_lamp_id)) & linked);
        let moved = moved.fold(0_u16, |mask, bits| mask | bits);
        (moved != 0).then(|| u8::try_from(moved.trailing_zeros()).unwrap_or(u8::MAX))
    }
}

fn named_group(value: &Value, params: &HashMap<String, String>) -> Option<u8> {
    value.as_object().filter(|object| object.contains_key(NAME_KEY))?;
    parse_resource_id_param(params, GROUP_PARAM, u16::from(GROUP_COUNT) - 1).ok()
}

impl ApiHandler for ChannelGroupGuard {
    fn handle_request(&self, method: &str, path: &str, body: &[u8], params: &HashMap<String, String>) -> HttpResponse {
        self.refused(body, params).unwrap_or_else(|| self.inner.handle_request(method, path, body, params))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANNEL: u8 = 40;
    const TAKEN: u8 = 9;

    struct Groups;

    impl ChannelGroupsHttpState for Groups {
        fn channel_of_group(&self, _adapter: u8, group: u8) -> Option<u8> {
            (group == TAKEN).then_some(CHANNEL)
        }

        fn desired_groups(&self, _adapter: u8) -> [u16; LAMPS] {
            let mut desired = [0; LAMPS];
            desired[1] = 1 << TAKEN | 1;
            desired
        }
    }

    struct Passed;

    impl ApiHandler for Passed {
        fn handle_request(&self, _: &str, _: &str, _: &[u8], _: &HashMap<String, String>) -> HttpResponse {
            HttpResponse::no_content()
        }
    }

    fn answer(route: GuardedGroupRoute, group: u8, body: &Value) -> u16 {
        let guard = ChannelGroupGuard::new(Arc::new(Groups), Box::new(Passed), route);
        let params = HashMap::from([(ADAPTER_PARAM.to_owned(), "0".to_owned()), (GROUP_PARAM.to_owned(), group.to_string())]);
        guard.handle_request("PATCH", "/", body.to_string().as_bytes(), &params).status
    }

    fn rows(lamp: u8, mask: u16) -> Value {
        let desired: Vec<bool> = (0..GROUP_COUNT).map(|group| mask & 1 << group != 0).collect();
        serde_json::json!({ "rows": [{ "virtual_lamp_id": lamp, "desired": desired }] })
    }

    #[test]
    fn a_name_for_a_channel_group_is_refused_and_any_other_patch_passes() {
        let name = serde_json::json!({ "name": "Kitchen" });
        assert_eq!(answer(GuardedGroupRoute::Name, TAKEN, &name), 409);
        assert_eq!(answer(GuardedGroupRoute::Name, TAKEN, &serde_json::json!({ "ha_entity_enabled": true })), 204);
        assert_eq!(answer(GuardedGroupRoute::Name, 3, &name), 204);
    }

    #[test]
    fn a_matrix_row_is_refused_only_when_it_moves_a_channel_bit() {
        let patch = GuardedGroupRoute::Matrix { full_replace: false };
        assert_eq!(answer(patch, 0, &rows(1, 1)), 409, "dropping the channel bit");
        assert_eq!(answer(patch, 0, &rows(2, 1 << TAKEN)), 409, "adding the channel bit");
        assert_eq!(answer(patch, 0, &rows(1, 1 << TAKEN | 0b110)), 204, "ordinary bits move, the channel bit stays");
    }
}
