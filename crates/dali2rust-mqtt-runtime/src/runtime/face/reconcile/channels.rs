use dali2rust_api::ha::face::{face_channel_discovery_json, face_channel_state_json, face_scene_select_discovery_json};
use dali2rust_api::ha::SCENE_SELECT_NONE;
use dali2rust_api::http::cluster_info_state::{home_node, ClusterView};
use dali2rust_api::http::cluster_records_state::ClusterRecordDto;
use dali2rust_contracts::msg::ClusterRecordKind;
use dali2rust_platform::small_sort::insertion_sort_by;

use super::{digest, ChannelMark, FaceSync, SelectMark};
use crate::runtime::ha_out::HaOut;

const CHANNEL_PUBLISHES: u32 = 3;

const SCENE_PUBLISHES: u32 = 2;

const CHANNEL_NUMBER_MASK: u8 = 127;

impl FaceSync {
    pub(super) fn sync_channels(&mut self, out: &mut HaOut<'_>, view: &ClusterView<'_>, reads: &mut u32) {
        while self.channels_due != 0 {
            if *reads == 0 || !self.bucket.holds(CHANNEL_PUBLISHES) {
                return;
            }
            *reads -= 1;
            let number = u8::try_from(self.channels_due.trailing_zeros()).unwrap_or(u8::MAX);
            if self.sync_channel(out, view, number) {
                self.channels_due &= !(1_u128 << (number & CHANNEL_NUMBER_MASK));
            }
        }
    }

    #[inline(never)]
    fn sync_channel(&mut self, out: &mut HaOut<'_>, view: &ClusterView<'_>, number: u8) -> bool {
        match view.record(ClusterRecordKind::Channel, number) {
            Some(record) => {
                let on = view.with_state(ClusterRecordKind::Channel, record.clone()).state.and_then(|state| state.on);
                self.show_channel(out, &record, on)
            }
            None if view.source(home_node(number)).is_some() => self.retract_channel(out, number),
            None => true,
        }
    }

    #[inline(never)]
    fn show_channel(&mut self, out: &mut HaOut<'_>, record: &ClusterRecordDto, on: Option<bool>) -> bool {
        let topic = self.topics.channel_discovery_topic(record);
        let reborn = self.channels.get(&record.number).is_some_and(|mark| mark.topic != topic);
        if reborn && !self.retract_channel(out, record.number) {
            return false;
        }
        let config = face_channel_discovery_json(&self.topics, &self.device(), record);
        let held = self.channels.get(&record.number).cloned();
        if held.as_ref().is_none_or(|mark| mark.config != digest(&config)) && !self.spend_publish(out, &topic, &config, true) {
            return false;
        }
        let state = face_channel_state_json(on);
        let state_topic = self.topics.channel_topic(record.number, "state");
        let stated = held.as_ref().is_some_and(|mark| mark.state == digest(&state));
        let retain = out.settings.retain_state;
        let published = stated || self.spend_publish(out, &state_topic, &state, retain);
        let state = if published { digest(&state) } else { 0 };
        self.channels.insert(record.number, ChannelMark { topic, config: digest(&config), state });
        published
    }

    fn retract_channel(&mut self, out: &mut HaOut<'_>, number: u8) -> bool {
        let Some(mark) = self.channels.get(&number).cloned() else {
            return true;
        };
        let retracted = self.spend_publish(out, &mark.topic, "", true);
        if retracted {
            self.channels.remove(&number);
        }
        retracted
    }

    #[inline(never)]
    pub(super) fn sync_scenes(&mut self, out: &mut HaOut<'_>, view: &ClusterView<'_>) {
        if !self.bucket.holds(SCENE_PUBLISHES) {
            return;
        }
        let scenes = scenes_by_number(view);
        let topic = self.topics.scene_select_discovery_topic();
        let settled = if scenes.is_empty() { self.retract_scenes(out, &topic) } else { self.show_scenes(out, &topic, &scenes) };
        self.scenes_due = !settled;
    }

    fn show_scenes(&mut self, out: &mut HaOut<'_>, topic: &str, scenes: &[ClusterRecordDto]) -> bool {
        let config = face_scene_select_discovery_json(&self.topics, &self.device(), scenes);
        if self.scenes == SelectMark::Shown(digest(&config)) {
            return true;
        }
        let fresh = !matches!(self.scenes, SelectMark::Shown(_));
        if !self.spend_publish(out, topic, &config, true) {
            return false;
        }
        self.scenes = SelectMark::Shown(digest(&config));
        let state_topic = self.topics.scene_select_topic("state");
        let retain = out.settings.retain_state;
        !fresh || self.spend_publish(out, &state_topic, SCENE_SELECT_NONE, retain)
    }

    fn retract_scenes(&mut self, out: &mut HaOut<'_>, topic: &str) -> bool {
        match self.scenes {
            SelectMark::Absent => return true,
            SelectMark::Unknown if out.ports.cluster.info.record_write_block().is_err() => return false,
            SelectMark::Unknown | SelectMark::Shown(_) => {}
        }
        let retracted = self.spend_publish(out, topic, "", true);
        if retracted {
            self.scenes = SelectMark::Absent;
        }
        retracted
    }
}

pub(crate) fn scenes_by_number(view: &ClusterView<'_>) -> Vec<ClusterRecordDto> {
    let mut scenes: Vec<ClusterRecordDto> = view.records(ClusterRecordKind::Scene).collect();
    insertion_sort_by(&mut scenes, |before, after| before.number > after.number);
    scenes
}
