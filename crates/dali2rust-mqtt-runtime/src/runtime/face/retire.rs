use dali2rust_api::ha::face::cluster_id;
use dali2rust_platform::mqtt::{MqttClient, MqttQos};

use crate::runtime::face::bucket::PublishBucket;
use crate::runtime::face::reconcile::FaceSync;
use crate::runtime::face::Role;
use crate::runtime::ha_out::HaOut;
use crate::runtime::moves::{advance_move, Move, Progress};
use crate::runtime::session::PAYLOAD_OFFLINE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) enum Leaving {
    Retire,
    StandDown,
    Handover,
}

impl Leaving {
    pub(in crate::runtime) fn between(held: &Role, next: &Role) -> Self {
        match held.identity() {
            Some(held) if next.shown_tag() != Some(held.tag) => Self::Retire,
            _ => Self::Handover,
        }
    }
}

pub(in crate::runtime) struct Retirement {
    topics: Vec<String>,
    moves: Vec<Move>,
    bucket: PublishBucket,
}

impl Retirement {
    fn of(topics: Vec<String>, now_ms: u32) -> Self {
        Self { topics, moves: Vec::new(), bucket: PublishBucket::full(now_ms) }
    }

    pub(in crate::runtime) fn sparing(mut self: Box<Self>, shown: Option<u32>) -> Option<Box<Self>> {
        if let Some(tag) = shown {
            let device = format!("/{}/", cluster_id(tag));
            self.topics.retain(|topic| !topic.contains(&device));
        }
        self.holds_work().then_some(self)
    }

    pub(in crate::runtime) fn absorb(&mut self, carried: Option<Box<Self>>) {
        if let Some(carried) = carried {
            self.topics.extend(carried.topics);
            carried.moves.into_iter().for_each(|queued| self.enqueue(queued));
        }
    }

    fn holds_work(&self) -> bool {
        !self.topics.is_empty() || !self.moves.is_empty()
    }

    fn enqueue(&mut self, queued: Move) {
        if !self.moves.iter().any(|held| held.names(&queued)) {
            self.moves.push(queued);
        }
    }
}

pub(in crate::runtime) fn enqueue_move(retiring: &mut Option<Box<Retirement>>, queued: Move, now_ms: u32) {
    retiring.get_or_insert_with(|| Box::new(Retirement::of(Vec::new(), now_ms))).enqueue(queued);
}

pub(in crate::runtime) fn leave_face(client: &mut dyn MqttClient, face: Option<Box<FaceSync>>, leaving: Leaving, now_ms: u32) -> Option<Box<Retirement>> {
    let face = face?;
    if leaving != Leaving::Handover {
        let _ = client.publish(&face.topics.availability_topic(), PAYLOAD_OFFLINE.as_bytes(), MqttQos::AtLeastOnce, true);
    }
    let topics = face.retired_topics();
    (leaving == Leaving::Retire && !topics.is_empty()).then(|| Box::new(Retirement::of(topics, now_ms)))
}

#[inline(never)]
pub(in crate::runtime) fn advance_retirement(out: &mut HaOut<'_>, now_ms: u32) {
    let Some(mut retiring) = out.session.retiring.take() else {
        return;
    };
    retiring.bucket.refill(now_ms);
    if retire_topics(out, &mut retiring) {
        advance_moves(out, &mut retiring);
    }
    if let Some(arrived) = out.session.retiring.take() {
        retiring.absorb(Some(arrived));
    }
    if retiring.holds_work() {
        out.session.retiring = Some(retiring);
    }
}

fn retire_topics(out: &mut HaOut<'_>, retiring: &mut Retirement) -> bool {
    while retiring.bucket.holds(1) {
        let Some(topic) = retiring.topics.last() else {
            return true;
        };
        retiring.bucket.spend();
        if !out.publish(topic, "", true) {
            return false;
        }
        retiring.topics.pop();
    }
    false
}

fn advance_moves(out: &mut HaOut<'_>, retiring: &mut Retirement) {
    while retiring.bucket.holds(1) {
        let Some(head) = retiring.moves.first_mut() else {
            return;
        };
        match advance_move(out, head) {
            Progress::Spent => retiring.bucket.spend(),
            Progress::Done => {
                retiring.moves.remove(0);
            }
            Progress::Waiting | Progress::Failed => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_domain::registry::ClusterIdentity;

    fn face(tag: u32) -> Role {
        Role::Face { identity: ClusterIdentity { tag, name: format!("cluster {tag}") } }
    }

    #[test]
    fn leaving_the_face_retracts_nothing_only_for_a_live_face_of_the_same_cluster() {
        assert_eq!(Leaving::between(&face(1), &Role::Beside { tag: Some(1) }), Leaving::Handover);
        assert_eq!(Leaving::between(&face(1), &face(1)), Leaving::Handover);
        for next in [Role::Beside { tag: Some(2) }, Role::Beside { tag: None }, face(2), Role::Own] {
            assert_eq!(Leaving::between(&face(1), &next), Leaving::Retire, "{next:?}");
        }
        assert_eq!(Leaving::between(&Role::Own, &face(1)), Leaving::Handover, "a node that was not the face leaves nothing");
    }
}
