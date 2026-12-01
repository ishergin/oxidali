use dali2rust_contracts::msg::{ClusterPlacementEntity, ClusterPlacementSetting, ClusterPlacementUpdateCommand};
use serde_json::Value;

use crate::http::handlers::common::json_err;
use crate::http::types::HttpResponse;

pub const HA_DEVICE_CONTROLLER: &str = "controller";
pub const HA_DEVICE_CLUSTER: &str = "cluster";

#[must_use]
pub const fn ha_device_name(on_cluster: bool) -> &'static str {
    if on_cluster {
        HA_DEVICE_CLUSTER
    } else {
        HA_DEVICE_CONTROLLER
    }
}

pub fn parse_ha_device(value: &Value) -> Result<bool, HttpResponse> {
    match value.as_str() {
        Some(HA_DEVICE_CLUSTER) => Ok(true),
        Some(HA_DEVICE_CONTROLLER) => Ok(false),
        _ => Err(json_err(422, "invalid_value")),
    }
}

#[must_use]
pub const fn ha_device_placement(adapter_id: u8, entity: ClusterPlacementEntity, on: bool) -> ClusterPlacementUpdateCommand {
    ClusterPlacementUpdateCommand { adapter_id, entity, setting: ClusterPlacementSetting::HaDevice, on }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_device_names_are_read() {
        assert_eq!(parse_ha_device(&Value::from(HA_DEVICE_CLUSTER)).ok(), Some(true));
        assert_eq!(parse_ha_device(&Value::from(HA_DEVICE_CONTROLLER)).ok(), Some(false));
        for refused in [Value::from("Cluster"), Value::from(true), Value::Null] {
            assert!(parse_ha_device(&refused).is_err(), "{refused}");
        }
        assert_eq!(ha_device_name(true), HA_DEVICE_CLUSTER);
        assert_eq!(ha_device_name(false), HA_DEVICE_CONTROLLER);
    }
}
