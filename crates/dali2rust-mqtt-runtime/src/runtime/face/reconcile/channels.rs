use dali2rust_views::ha::face::{face_channel_discovery_json, face_channel_state, face_scene_select_discovery_json};
use dali2rust_views::ha::SCENE_SELECT_NONE;
use dali2rust_views::http::cluster_info_state::{home_node, ClusterInfoSource, ClusterView};
use dali2rust_views::http::cluster_records_state::ClusterRecordDto;
use dali2rust_contracts::msg::{ClusterBirthMark, ClusterRecordKind};
use dali2rust_domain::registry::CLUSTER_NODE_COUNT;
use dali2rust_platform::small_sort::insertion_sort_by;

use super::{announced_homes, digest, ChannelMark, FaceSync};
use crate::runtime::ha_out::HaOut;
use crate::runtime::state::state_digest;

const CHANNEL_PUBLISHES: u32 = 6;

const SCENE_PUBLISHES: u32 = 2;

const CHANNEL_NUMBER_MASK: u8 = 127;

impl FaceSync {
    pub(super) fn sync_channels(&mut self, out: &mut HaOut<'_>, view: &ClusterView<'_>, reads: &mut u32) {
        while self.channels_due != 0 {
            if *reads == 0 || !self.bucket.holds(CHANNEL_PUBLISHES) {
                return;
            }
            *reads -= 1;
            let number = next_due(self.channels_due, self.channel_cursor);
            self.channel_cursor = number.wrapping_add(1) & CHANNEL_NUMBER_MASK;
            if !self.sync_channel(out, view, number) {
                return;
            }
            self.channels_due &= !(1_u128 << (number & CHANNEL_NUMBER_MASK));
        }
    }

    #[inline(never)]
    fn sync_channel(&mut self, out: &mut HaOut<'_>, view: &ClusterView<'_>, number: u8) -> bool {
        match view.record(ClusterRecordKind::Channel, number) {
            Some(record) => {
                let on = view.with_state(ClusterRecordKind::Channel, record.clone()).state.and_then(|state| state.on);
                let live = ClusterBirthMark { generation: record.birth_mark.generation, nonce: record.birth_mark.nonce };
                self.bury(out, view, number, Some(live)) && self.show_channel(out, &record, on)
            }
            None if view.source(home_node(number)).is_some() => self.bury(out, view, number, None) && self.retract_channel(out, number),
            None => true,
        }
    }

    fn bury(&mut self, out: &mut HaOut<'_>, view: &ClusterView<'_>, number: u8, live: Option<ClusterBirthMark>) -> bool {
        let Some(mark) = view.channel_tombstone(number).filter(|mark| Some(*mark) != live) else {
            return true;
        };
        if self.buried.get(&number) == Some(&mark) {
            return true;
        }
        let topics = self.topics.marked_channel_discovery_topics(number, mark);
        let held = self.channels.get(&number).is_some_and(|shown| topics.contains(&shown.topic));
        let loading = live.is_none() && out.ports.cluster.info.info_behind(home_node(number));
        let stateless = live.is_some() || loading;
        let state = (!stateless).then(|| self.topics.channel_topic(number, "state"));
        let buried = held || self.bury_configs(out, &topics) && self.retract_state(out, state.as_deref());
        if buried && !loading {
            self.buried.insert(number, mark);
        }
        buried
    }

    fn bury_configs(&mut self, out: &mut HaOut<'_>, configs: &[String]) -> bool {
        configs.iter().all(|config| self.spend_publish(out, config, "", true))
    }

    fn retract(&mut self, out: &mut HaOut<'_>, config: &str, state: Option<&str>) -> bool {
        self.spend_publish(out, config, "", true) && self.retract_state(out, state)
    }

    fn retract_state(&mut self, out: &mut HaOut<'_>, state: Option<&str>) -> bool {
        state.is_none_or(|state| self.spend_publish(out, state, "", true))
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
        let (said, published) = self.state_channel(out, record, held.map(|mark| mark.state), on);
        let state = if published { said } else { 0 };
        self.channels.insert(record.number, ChannelMark { topic, config: digest(&config), state });
        published
    }

    fn state_channel(&mut self, out: &mut HaOut<'_>, record: &ClusterRecordDto, held: Option<u64>, on: Option<bool>) -> (u64, bool) {
        let state = face_channel_state(record, on);
        let retain = out.settings.retain_state;
        let said = state_digest(&state, retain);
        let topic = self.topics.channel_topic(record.number, "state");
        (said, held == Some(said) || self.spend_publish(out, &topic, &state, retain))
    }

    fn retract_channel(&mut self, out: &mut HaOut<'_>, number: u8) -> bool {
        let Some(mark) = self.channels.get(&number).cloned() else {
            return true;
        };
        let state_topic = self.topics.channel_topic(number, "state");
        let retracted = self.retract(out, &mark.topic, Some(&state_topic));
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
        let settled = if scenes.is_empty() { self.retract_scenes(out, &topic, view) } else { self.show_scenes(out, &topic, &scenes, view) };
        self.scenes_due = !settled;
    }

    fn show_scenes(&mut self, out: &mut HaOut<'_>, topic: &str, scenes: &[ClusterRecordDto], view: &ClusterView<'_>) -> bool {
        self.mask.scene_homes = homes_of(scenes) | self.unsettled(view, self.mask.scene_homes);
        if self.mask.scene_homes & !announced_homes(out) != 0 {
            return false;
        }
        let config = face_scene_select_discovery_json(&self.topics, &self.device(), scenes);
        if self.scenes != Some(digest(&config)) {
            let fresh = self.scenes.is_none();
            if !self.spend_publish(out, topic, &config, true) {
                return false;
            }
            self.scenes = Some(digest(&config));
            self.scene_state_owed |= fresh;
        }
        if self.scene_state_owed {
            let state_topic = self.topics.scene_select_topic("state");
            let retain = out.settings.retain_state;
            self.scene_state_owed = !self.spend_publish(out, &state_topic, SCENE_SELECT_NONE, retain);
        }
        !self.scene_state_owed
    }

    fn retract_scenes(&mut self, out: &mut HaOut<'_>, topic: &str, view: &ClusterView<'_>) -> bool {
        if self.mask.doubt || self.mask.adopting != 0 || self.mask.scene_homes == 0 || self.unsettled(view, self.mask.scene_homes) != 0 {
            return true;
        }
        let state_topic = self.topics.scene_select_topic("state");
        let retracted = self.retract(out, topic, Some(&state_topic));
        if retracted {
            self.scenes = None;
            self.scene_state_owed = false;
            self.mask.scene_homes = 0;
        }
        retracted
    }
}

fn next_due(due: u128, cursor: u8) -> u8 {
    let ahead = due & (u128::MAX << (cursor & CHANNEL_NUMBER_MASK));
    let chosen = if ahead == 0 { due } else { ahead };
    u8::try_from(chosen.trailing_zeros()).unwrap_or(u8::MAX) & CHANNEL_NUMBER_MASK
}

fn homes_of(scenes: &[ClusterRecordDto]) -> u8 {
    scenes.iter().fold(0, |homes, scene| homes | 1_u8.checked_shl(u32::from(home_node(scene.number))).unwrap_or(0))
}

impl FaceSync {
    fn unsettled(&self, view: &ClusterView<'_>, homes: u8) -> u8 {
        let open = |node: &u8| homes & node_bit(*node) != 0 && !self.settled(view, *node);
        (0..CLUSTER_NODE_COUNT).filter(open).fold(0, |mask, node| mask | node_bit(node))
    }

    fn settled(&self, view: &ClusterView<'_>, node: u8) -> bool {
        let index = usize::from(node);
        let fresh = || match self.mask.inherited.get(index).copied().flatten() {
            Some(adopted) => self.records.get(index).copied().flatten().is_some_and(|(_, set)| set != adopted),
            None => true,
        };
        match view.source(node) {
            Some(ClusterInfoSource::Own) => true,
            Some(ClusterInfoSource::Cached) => fresh(),
            _ => false,
        }
    }
}

pub(super) fn node_bit(node: u8) -> u8 {
    1_u8.checked_shl(u32::from(node)).unwrap_or(0)
}

pub(crate) fn scenes_by_number(view: &ClusterView<'_>) -> Vec<ClusterRecordDto> {
    let mut scenes: Vec<ClusterRecordDto> = view.records(ClusterRecordKind::Scene).collect();
    insertion_sort_by(&mut scenes, |before, after| before.number > after.number);
    scenes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_due_channel_is_the_first_at_or_after_the_cursor_and_wraps() {
        let due = 1_u128 << 3 | 1_u128 << 40 | 1_u128 << 127;
        assert_eq!(next_due(due, 0), 3);
        assert_eq!(next_due(due, 3), 3);
        assert_eq!(next_due(due, 4), 40);
        assert_eq!(next_due(due, 41), 127);
        assert_eq!(next_due(due & !(1_u128 << 127), 41), 3, "past the last due number the pass starts over");
        assert_eq!(next_due(u128::MAX, 127), 127);
    }
}
