use dali2rust_api::ha::face::cluster_id;
use dali2rust_platform::mqtt::{MqttClient, MqttQos};

use crate::runtime::face::bucket::PublishBucket;
use crate::runtime::face::reconcile::FaceSync;
use crate::runtime::face::Role;
use crate::runtime::ha_out::HaOut;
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
    bucket: PublishBucket,
}

impl Retirement {
    pub(in crate::runtime) fn sparing(mut self: Box<Self>, shown: Option<u32>) -> Option<Box<Self>> {
        if let Some(tag) = shown {
            let device = format!("/{}/", cluster_id(tag));
            self.topics.retain(|topic| !topic.contains(&device));
        }
        (!self.topics.is_empty()).then_some(self)
    }

    pub(in crate::runtime) fn absorb(&mut self, carried: Option<Box<Self>>) {
        if let Some(carried) = carried {
            self.topics.extend(carried.topics);
        }
    }
}

pub(in crate::runtime) fn leave_face(client: &mut dyn MqttClient, face: Option<Box<FaceSync>>, leaving: Leaving, now_ms: u32) -> Option<Box<Retirement>> {
    let face = face?;
    if leaving != Leaving::Handover {
        let _ = client.publish(&face.topics.availability_topic(), PAYLOAD_OFFLINE.as_bytes(), MqttQos::AtLeastOnce, true);
    }
    let topics = face.retired_topics();
    (leaving == Leaving::Retire && !topics.is_empty()).then(|| Box::new(Retirement { topics, bucket: PublishBucket::full(now_ms) }))
}

#[inline(never)]
pub(in crate::runtime) fn advance_retirement(out: &mut HaOut<'_>, now_ms: u32) {
    let Some(mut retiring) = out.session.retiring.take() else {
        return;
    };
    retiring.bucket.refill(now_ms);
    while retiring.bucket.holds(1) {
        let Some(topic) = retiring.topics.last() else {
            break;
        };
        retiring.bucket.spend();
        if !out.publish(topic, "", true) {
            break;
        }
        retiring.topics.pop();
    }
    if !retiring.topics.is_empty() {
        out.session.retiring = Some(retiring);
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
