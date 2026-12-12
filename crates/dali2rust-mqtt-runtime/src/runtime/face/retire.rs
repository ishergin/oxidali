use dali2rust_views::ha::face::cluster_id;
use dali2rust_platform::mqtt::{MqttClient, MqttQos};

use crate::runtime::discovery::EntityKey;
use crate::runtime::face::bucket::PublishBucket;
use crate::runtime::face::reconcile::FaceSync;
use crate::runtime::face::Role;
use crate::runtime::ha_out::HaOut;
use crate::runtime::moves::{acknowledge, advance_move, Move, Progress};
use crate::runtime::session::{Proof, PAYLOAD_OFFLINE};
use crate::runtime::worker::WORKER_STACK;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Probe {
    message_id: u32,
    session: u32,
    covered: usize,
}

pub(in crate::runtime) struct Retirement {
    offline: Vec<String>,
    topics: Vec<String>,
    moves: Vec<Move>,
    proving: Vec<Move>,
    probe: Option<Probe>,
    bucket: PublishBucket,
}

impl Retirement {
    fn of(topics: Vec<String>, now_ms: u32) -> Self {
        Self { offline: Vec::new(), topics, moves: Vec::new(), proving: Vec::new(), probe: None, bucket: PublishBucket::full(now_ms) }
    }

    pub(in crate::runtime) fn sparing(mut self: Box<Self>, shown: Option<u32>) -> Option<Box<Self>> {
        if let Some(tag) = shown {
            let device = format!("/{}/", cluster_id(tag));
            self.topics.retain(|topic| !topic.contains(&device));
            self.offline.retain(|topic| !topic.contains(&device));
        }
        self.holds_work().then_some(self)
    }

    pub(in crate::runtime) fn absorb(&mut self, carried: Option<Box<Self>>) {
        if let Some(carried) = carried {
            self.offline.extend(carried.offline);
            self.topics.extend(carried.topics);
            carried.moves.into_iter().for_each(|queued| self.enqueue(queued));
            carried.proving.into_iter().for_each(|queued| self.enqueue(queued.again()));
        }
    }

    pub(in crate::runtime) fn on_another_broker(mut self: Box<Self>) -> Option<Box<Self>> {
        self.offline.clear();
        self.holds_work().then_some(self)
    }

    fn holds_work(&self) -> bool {
        !self.offline.is_empty() || !self.topics.is_empty() || !self.moves.is_empty() || !self.proving.is_empty()
    }

    pub(in crate::runtime) fn moving(&self, (adapter_id, entity): EntityKey) -> bool {
        self.moves.iter().chain(&self.proving).any(|queued| queued.carries(adapter_id, entity))
    }

    fn supersedes(&self, done: &Move) -> bool {
        self.moves.iter().chain(&self.proving).any(|later| later.names(done))
    }

    fn resend_unproven(&mut self, session: u32) {
        if self.probe.is_some_and(|probe| probe.session != session) {
            self.probe = None;
        }
        let (kept, lost): (Vec<Move>, Vec<Move>) = self.proving.drain(..).partition(|queued| queued.sent_in(session));
        self.proving = kept;
        lost.into_iter().for_each(|queued| self.enqueue(queued.again()));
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
    let availability = face.topics.availability_topic();
    let stated = leaving == Leaving::Handover
        || client.publish(&availability, PAYLOAD_OFFLINE.as_bytes(), MqttQos::AtLeastOnce, true).is_ok();
    let topics = if leaving == Leaving::Retire { face.retired_topics() } else { Vec::new() };
    if stated && topics.is_empty() {
        return None;
    }
    let mut retiring = Box::new(Retirement::of(topics, now_ms));
    retiring.offline.extend((!stated).then_some(availability));
    Some(retiring)
}

#[inline(never)]
pub(in crate::runtime) fn advance_retirement(out: &mut HaOut<'_>, now_ms: u32) {
    let Some(mut retiring) = out.session.retiring.take() else {
        return;
    };
    retiring.bucket.refill(now_ms);
    retiring.resend_unproven(out.session.generation);
    if retire_topics(out, &mut retiring) {
        advance_moves(out, &mut retiring);
    }
    advance_proof(out, &mut retiring);
    WORKER_STACK.note("ha-moves");
    if let Some(arrived) = out.session.retiring.take() {
        retiring.absorb(Some(arrived));
    }
    if retiring.holds_work() {
        out.session.retiring = Some(retiring);
    }
}

fn state_offline(out: &mut HaOut<'_>, retiring: &mut Retirement) -> bool {
    while let Some(topic) = retiring.offline.last() {
        if !retiring.bucket.holds(1) {
            return false;
        }
        retiring.bucket.spend();
        if !out.publish(topic, PAYLOAD_OFFLINE, true) {
            return false;
        }
        retiring.offline.pop();
    }
    true
}

fn retire_topics(out: &mut HaOut<'_>, retiring: &mut Retirement) -> bool {
    if !state_offline(out, retiring) {
        return false;
    }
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
            Progress::Delivered => {
                let delivered = retiring.moves.remove(0);
                retiring.proving.push(delivered);
            }
            Progress::Failed => {
                let refused = retiring.moves.remove(0);
                retiring.moves.push(refused);
                return;
            }
            Progress::Waiting => return,
        }
    }
}

fn advance_proof(out: &mut HaOut<'_>, retiring: &mut Retirement) {
    match retiring.probe {
        Some(probe) if out.session.proof_answered(probe.message_id) => {
            let proven: Vec<Move> = retiring.proving.drain(..probe.covered).collect();
            proven.iter().filter(|done| !retiring.supersedes(done)).for_each(|done| acknowledge(out, done));
            retiring.probe = None;
            out.session.proof = None;
        }
        Some(_) => {}
        None if !retiring.proving.is_empty() && retiring.bucket.holds(1) => send_probe(out, retiring),
        None => {}
    }
}

fn send_probe(out: &mut HaOut<'_>, retiring: &mut Retirement) {
    let Ok(message_id) = out.client.subscribe(&out.topics.delivery_proof_topic(), MqttQos::AtLeastOnce) else {
        return;
    };
    retiring.bucket.spend();
    let session = out.session.generation;
    retiring.probe = Some(Probe { message_id, session, covered: retiring.proving.len() });
    out.session.proof = Some(Proof { message_id, answered: false });
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_contracts::msg::ClusterPlacementEntity as Placed;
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

    #[test]
    fn a_pair_sent_in_a_lost_session_is_sent_again_and_its_probe_forgotten() {
        let mut retiring = Retirement::of(Vec::new(), 0);
        retiring.proving = vec![Move::sent(Placed::Lamp(1), 1, 2), Move::sent(Placed::Lamp(2), 2, 2)];
        retiring.probe = Some(Probe { message_id: 7, session: 1, covered: 1 });
        retiring.resend_unproven(2);
        assert_eq!(retiring.probe, None, "a probe of the lost session proves nothing");
        assert_eq!(retiring.proving, vec![Move::sent(Placed::Lamp(2), 2, 2)], "a pair of this session still waits");
        assert_eq!(retiring.moves, vec![Move::sent(Placed::Lamp(1), 1, 0)], "the lost pair starts again from its retraction");
        retiring.probe = Some(Probe { message_id: 8, session: 2, covered: 1 });
        retiring.resend_unproven(2);
        assert!(retiring.probe.is_some(), "a probe of this session stands");
    }

    #[test]
    fn a_proof_does_not_record_a_move_a_later_move_of_the_same_entity_replaced() {
        let mut retiring = Retirement::of(Vec::new(), 0);
        let proven = Move::sent(Placed::Lamp(1), 1, 2);
        assert!(!retiring.supersedes(&proven));
        retiring.moves.push(Move::sent(Placed::Lamp(1), 1, 0));
        assert!(retiring.supersedes(&proven), "a move still on its way");
        retiring.moves.clear();
        retiring.proving.push(Move::sent(Placed::Lamp(1), 1, 2));
        assert!(retiring.supersedes(&proven), "a move sent after the probe");
        assert!(!retiring.supersedes(&Move::sent(Placed::Lamp(2), 1, 2)), "another entity");
    }
}
