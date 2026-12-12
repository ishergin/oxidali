use std::collections::HashMap;
use std::io::{self, Write};
use std::sync::Arc;

use dali2rust_domain::registry::{CLUSTER_NODE_COUNT, GROUP_COUNT, MAX_ADAPTERS};
use serde::ser::SerializeSeq;
use serde::{Serialize, Serializer};

use dali2rust_views::http::cluster_info_state::{ClusterGroupMap, ClusterInfoHttpState, ClusterInfoSource};
use crate::http::handler::ApiHandler;
use crate::http::handlers::resource_surface::declare_handler_shell;
use dali2rust_views::http::types::HttpResponse;

use super::common::{json_err, parse_resource_id_param, require_get, write_json_array_items};

const NODE_PARAM: &str = "node";

const LAST_NODE: u16 = CLUSTER_NODE_COUNT as u16 - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupListDto(pub u16);

impl Serialize for GroupListDto {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(None)?;
        for group in (0..GROUP_COUNT).filter(|group| self.0 & 1 << group != 0) {
            seq.serialize_element(&group)?;
        }
        seq.end()
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct GroupHeldDto {
    pub gear: GroupListDto,
    pub desired: GroupListDto,
    pub named: GroupListDto,
    pub channel_parts: GroupListDto,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct GroupNameDto {
    pub group_id: u8,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct AdapterGroupMapDto {
    pub adapter_id: u8,
    pub occupied: GroupListDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<GroupHeldDto>,
    pub names: Vec<GroupNameDto>,
}

fn adapter_dto(state: &dyn ClusterInfoHttpState, node: u8, adapter_id: u8, map: ClusterGroupMap) -> AdapterGroupMapDto {
    let held = map.held.map(|held| GroupHeldDto {
        gear: GroupListDto(held.gear),
        desired: GroupListDto(held.desired),
        named: GroupListDto(held.named),
        channel_parts: GroupListDto(held.parts),
    });
    let name = |group_id: u8| state.group_name(node, adapter_id, group_id).map(|name| GroupNameDto { group_id, name: name.as_str().to_owned() });
    AdapterGroupMapDto { adapter_id, occupied: GroupListDto(map.occupied), held, names: (0..GROUP_COUNT).filter_map(name).collect() }
}

pub fn write_group_map(state: &dyn ClusterInfoHttpState, node: u8, source: ClusterInfoSource, out: &mut dyn Write) -> io::Result<()> {
    write!(out, "{{\"node\":{node},\"source\":")?;
    serde_json::to_writer(&mut *out, &source)?;
    out.write_all(br#","adapters":["#)?;
    let maps = (0..MAX_ADAPTERS).filter_map(|adapter| state.group_map(node, adapter).map(|map| adapter_dto(state, node, adapter, map)));
    write_json_array_items(out, maps)?;
    out.write_all(b"]}")
}

declare_handler_shell! {
    ClusterNodeGroupMapHandler {
        state: Arc<dyn ClusterInfoHttpState>,
    }
}

impl ApiHandler for ClusterNodeGroupMapHandler {
    fn handle_request(&self, method: &str, _path: &str, _body: &[u8], params: &HashMap<String, String>) -> HttpResponse {
        if let Err(error) = require_get(method) {
            return error;
        }
        let node = match parse_resource_id_param(params, NODE_PARAM, LAST_NODE) {
            Ok(node) => node,
            Err(refusal) => return refusal,
        };
        let Some(source) = self.state.node_info(node).map(|info| info.source) else {
            return json_err(404, "not_found");
        };
        let state = Arc::clone(&self.state);
        HttpResponse::json_stream(200, Box::new(move |out| write_group_map(state.as_ref(), node, source, out)))
    }
}
