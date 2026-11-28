use std::sync::Arc;

use dali2rust_contracts::msg::ClusterRecordKind;
use dali2rust_domain::registry::{ClusterPartKeys, ClusterPartLamps, ClusterPartReadPort, ClusterPartView, VIRTUAL_LAMP_COUNT};
use serde::ser::SerializeSeq;
use serde::{Serialize, Serializer};

use crate::http::cluster_records_state::ClusterBirthMarkDto;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ClusterPartRecordDto {
    pub number: u8,
    pub birth_mark: ClusterBirthMarkDto,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ClusterPartDto {
    pub adapter: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<u8>,
    pub record: ClusterPartRecordDto,
    pub send: bool,
    pub accept: bool,
    pub revision: u32,
    pub taken: bool,
    pub lamps: ClusterPartLampMarksDto,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClusterPartLampMarksDto(pub ClusterPartLamps);

#[derive(Clone, Copy, Debug, Serialize)]
struct LampMarkDto {
    virtual_lamp_id: u8,
    mark: &'static str,
}

impl ClusterPartLampMarksDto {
    pub fn marks(self) -> impl Iterator<Item = (u8, dali2rust_domain::registry::LampMark)> {
        (0..VIRTUAL_LAMP_COUNT).filter_map(move |lamp| self.0.mark(lamp).map(|mark| (lamp, mark)))
    }
}

impl Serialize for ClusterPartLampMarksDto {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(None)?;
        for (virtual_lamp_id, mark) in self.marks() {
            seq.serialize_element(&LampMarkDto { virtual_lamp_id, mark: mark.rest_name() })?;
        }
        seq.end()
    }
}

pub trait ClusterPartsHttpState: Send + Sync {
    fn cluster_part_dto(&self, kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartDto>;

    fn cluster_part_keys(&self, kind: ClusterRecordKind) -> ClusterPartKeys;
}

pub struct ClusterPartsHttpStateBridge {
    parts: Arc<dyn ClusterPartReadPort>,
}

impl ClusterPartsHttpStateBridge {
    pub fn new(parts: Arc<dyn ClusterPartReadPort>) -> Self {
        Self { parts }
    }
}

impl ClusterPartsHttpState for ClusterPartsHttpStateBridge {
    fn cluster_part_dto(&self, kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartDto> {
        self.parts.cluster_part(kind, adapter, local).map(cluster_part_view_to_dto)
    }

    fn cluster_part_keys(&self, kind: ClusterRecordKind) -> ClusterPartKeys {
        self.parts.cluster_part_keys(kind)
    }
}

pub fn cluster_part_view_to_dto(view: ClusterPartView) -> ClusterPartDto {
    let (group, scene) = match view.kind {
        ClusterRecordKind::Channel => (Some(view.local), None),
        ClusterRecordKind::Scene => (None, Some(view.local)),
    };
    let mark = view.record.mark;
    ClusterPartDto {
        adapter: view.adapter,
        group,
        scene,
        record: ClusterPartRecordDto {
            number: view.record.number,
            birth_mark: ClusterBirthMarkDto { generation: mark.generation, nonce: mark.nonce },
        },
        send: view.send,
        accept: view.accept,
        revision: view.revision,
        taken: view.lamps.taken,
        lamps: ClusterPartLampMarksDto(view.lamps),
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::{ClusterBirthMark, ClusterRecordRef};

    use super::*;

    const DTO_CEILING_BYTES: usize = 64;

    fn view(kind: ClusterRecordKind) -> ClusterPartView {
        ClusterPartView {
            kind,
            adapter: 2,
            local: 9,
            record: ClusterRecordRef { number: 40, mark: ClusterBirthMark { generation: 3, nonce: 0xdead_beef } },
            send: true,
            accept: false,
            revision: 6,
            lamps: ClusterPartLamps { taken: true, desired: 0b0110, written: 0b0011 },
        }
    }

    #[test]
    fn the_dto_stays_within_its_ceiling() {
        let bytes = core::mem::size_of::<ClusterPartDto>();
        assert!(bytes <= DTO_CEILING_BYTES, "ClusterPartDto is {bytes} B of {DTO_CEILING_BYTES} B");
    }

    #[test]
    fn every_field_comes_from_its_own_view_field() {
        let dto = cluster_part_view_to_dto(view(ClusterRecordKind::Channel));
        let record = (dto.record.number, dto.record.birth_mark.generation, dto.record.birth_mark.nonce);
        assert_eq!((dto.adapter, dto.group, dto.scene), (2, Some(9), None));
        assert_eq!(record, (40, 3, 0xdead_beef));
        assert_eq!((dto.send, dto.accept, dto.revision), (true, false, 6));
    }

    #[test]
    fn each_lamp_carries_the_mark_its_desired_and_written_bits_give() {
        let json = serde_json::to_value(cluster_part_view_to_dto(view(ClusterRecordKind::Channel))).expect("json");
        let expected = serde_json::json!([
            { "virtual_lamp_id": 0, "mark": "leaving" },
            { "virtual_lamp_id": 1, "mark": "written" },
            { "virtual_lamp_id": 2, "mark": "waiting" },
        ]);
        assert_eq!((json["taken"].as_bool(), &json["lamps"]), (Some(true), &expected));
    }

    #[test]
    fn a_scene_part_names_its_scene_and_no_group() {
        let json = serde_json::to_value(cluster_part_view_to_dto(view(ClusterRecordKind::Scene))).expect("json");
        assert_eq!((json.get("group"), json["scene"].as_u64()), (None, Some(9)));
    }
}
