use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct LampRef {
    pub adapter_id: u8,
    pub id: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct GroupRef {
    pub adapter_id: u8,
    pub id: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadScope {
    #[default]
    Cluster,
    Local,
    Reachable,
}

impl ReadScope {
    pub const ALL: [ReadScope; 3] = [ReadScope::Cluster, ReadScope::Local, ReadScope::Reachable];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            ReadScope::Cluster => "cluster",
            ReadScope::Local => "local",
            ReadScope::Reachable => "reachable",
        }
    }

    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == ReadScope::Cluster
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DeviceRef {
    pub adapter_id: u8,
    pub short_address: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SceneRef {
    pub adapter_id: u8,
    pub id: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct InputRef {
    pub adapter_id: u8,
    pub device_short_address: u8,
    pub instance_number: u8,
}

impl InputRef {
    pub const fn device(&self) -> InputDeviceRef {
        InputDeviceRef { adapter_id: self.adapter_id, device_short_address: self.device_short_address }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct InputDeviceRef {
    pub adapter_id: u8,
    pub device_short_address: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct InputGroupSelector {
    pub adapter_id: u8,
    pub instance_group: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance_type: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum InputSelector {
    Instance(InputRef),
    Group(InputGroupSelector),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum RoomRef {
    Number(u8),
    Name(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum LightTarget {
    #[serde(rename = "virtual_lamp")]
    Lamp(LampRef),
    Group(GroupRef),
    Broadcast { adapter_id: u8 },
}
