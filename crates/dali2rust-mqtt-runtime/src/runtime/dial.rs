use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_views::ha::face::FaceTopics;
use dali2rust_views::ha::HaTopics;
use dali2rust_bus::worker_counters::bump;
use dali2rust_bus::BusSubscriberRx;
use dali2rust_domain::registry::HomeAssistantSettingsView;
use dali2rust_platform::liveness::monotonic_ms;
use dali2rust_platform::mqtt::{MqttClient, MqttConnectionState, MqttLink, MqttQos};

use crate::runtime::bus_out::refuse_command;
use crate::runtime::discovery::{plan_discovery, DiscoveryJob};
use crate::runtime::face::{announce_face, leave_face, FaceMemory, FaceSync, Leaving, Retirement, Role};
use crate::runtime::intake::discard_bus;
use crate::runtime::rule_topics::{BridgeFilters, RuleTopicCache};
use crate::runtime::session::{
    announce_and_subscribe, announce_offline, session_config, session_settings_fingerprint,
    topics_of, Session, PAYLOAD_OFFLINE,
};
use crate::runtime::worker::{MqttWorkerPorts, WORKER_STACK};

pub const PARK: Duration = Duration::from_millis(500);

const REDIAL_BACKOFF: &[Duration] = &[Duration::from_secs(2), Duration::from_secs(8)];

const STALLED_JOB_DIAL_STREAK: u32 = 2;

#[derive(Clone, Copy)]
pub(super) struct DialFacts<'a> {
    pub(super) settings: &'a HomeAssistantSettingsView,
    pub(super) password: &'a str,
    pub(super) role: &'a Role,
}

impl DialFacts<'_> {
    fn fingerprint(self) -> u64 {
        session_settings_fingerprint(self.settings, self.password)
    }

    fn will_topic(self) -> String {
        topics_of(self.settings).availability_topic()
    }
}

pub(super) fn face_topics(settings: &HomeAssistantSettingsView, tag: u32) -> FaceTopics {
    FaceTopics::new(&settings.discovery_prefix, &settings.state_topic_prefix, tag)
}

fn state_vacancy(client: &mut dyn MqttClient, held: &Role, dial: DialFacts<'_>) -> bool {
    let Some(tag) = dial.role.entered_vacancy(held) else {
        return true;
    };
    let topic = face_topics(dial.settings, tag).availability_topic();
    let stated = client.publish(&topic, PAYLOAD_OFFLINE.as_bytes(), MqttQos::AtLeastOnce, true);
    if let Err(e) = &stated {
        log::warn!("mqtt: could not state the silent face's cluster offline: {e:?}");
    }
    stated.is_ok()
}

fn held_role(stated: bool, role: &Role) -> Role {
    if stated { role.clone() } else { Role::Own }
}

#[derive(Default)]
pub(super) struct DialPacer {
    last_attempt: Option<Instant>,
    failures: u32,
    dialled: u64,
}

impl DialPacer {
    fn defer_redial(&self, dial: DialFacts<'_>) -> bool {
        let Some(at) = self.last_attempt else {
            return false;
        };
        if self.failures == 0 {
            return false;
        }
        if self.dialled_other(dial) {
            return false;
        }
        let step = (self.failures.saturating_sub(1) as usize).min(REDIAL_BACKOFF.len() - 1);
        at.elapsed() < REDIAL_BACKOFF[step]
    }

    fn dialled_other(&self, dial: DialFacts<'_>) -> bool {
        self.dialled != dial.fingerprint()
    }

    fn note_attempt(&mut self, dial: DialFacts<'_>) {
        let dialled = dial.fingerprint();
        if self.dialled != dialled {
            self.failures = 0;
            self.dialled = dialled;
        }
        self.failures = self.failures.saturating_add(1);
        self.last_attempt = Some(Instant::now());
    }

    fn established(&mut self) {
        self.failures = 0;
    }
}

pub(super) fn ready(
    settings: &HomeAssistantSettingsView,
    role: &dyn dali2rust_domain::registry::DaliSettingsReadPort,
) -> bool {
    settings.enabled
        && !settings.broker_host.is_empty()
        && role.dali_settings_view().application_active
}

#[inline(never)]
fn restart_if_settings_changed(
    client: &mut Box<dyn MqttClient>,
    session: &mut Session,
    topics: &HaTopics,
    dial: DialFacts<'_>,
    pacer: &DialPacer,
) -> bool {
    if !pacer.dialled_other(dial) {
        return false;
    }
    let carried = session.retiring.take();
    let memory = session.face.as_deref().map(FaceSync::memory).or(session.face_memory);
    let mut retiring = None;
    if session.generation == client.link().session_generation() {
        let leaving = Leaving::between(&session.role, dial.role);
        retiring = leave_session(client.as_mut(), session, topics, leaving);
    }
    client.disconnect();
    *session = Session::default();
    session.face_memory = memory;
    session.retiring = carry_retirement(retiring, carried).and_then(Retirement::on_another_broker);
    true
}

fn carry_retirement(fresh: Option<Box<Retirement>>, carried: Option<Box<Retirement>>) -> Option<Box<Retirement>> {
    match fresh {
        Some(mut fresh) => {
            fresh.absorb(carried);
            Some(fresh)
        }
        None => carried,
    }
}

fn leave_session(client: &mut dyn MqttClient, session: &mut Session, topics: &HaTopics, leaving: Leaving) -> Option<Box<Retirement>> {
    let retiring = leave_face(client, session.face.take(), leaving, monotonic_ms());
    announce_offline(client, topics);
    retiring
}

#[allow(clippy::too_many_arguments, reason = "the loop's state is threaded, not rebuilt")]
#[inline(never)]
pub(super) fn ensure_session(
    client: &mut Box<dyn MqttClient>,
    session: &mut Session,
    topics: &mut HaTopics,
    job: &mut Option<DiscoveryJob>,
    dial_facts: DialFacts<'_>,
    pacer: &mut DialPacer,
    ports: &MqttWorkerPorts,
    rules: &mut RuleTopicCache,
) -> bool {
    let link = client.link();
    let redial = !link.is_connected()
        || restart_if_settings_changed(client, session, topics, dial_facts, pacer);
    if redial || link.session_generation() != session.generation {
        end_rule_session(rules, ports);
    }
    if redial {
        ports.counters.set_connected(false);
        if !dial(client, &link, dial_facts, pacer, ports) {
            return false;
        }
    }
    pacer.established();
    if link.session_generation() != session.generation
        && !begin_session(client, &link, session, topics, job, dial_facts, ports)
    {
        return false;
    }
    follow_role(client.as_mut(), session, topics, dial_facts);
    follow_rule_topics(client.as_mut(), session, rules, ports);
    settle_subacks(&link, session, ports);
    ports.counters.set_connected(
        session.subscriptions.all_granted() && session.rule_topics.complete(rules.topics()),
    );
    true
}

#[inline(never)]
fn begin_session(
    client: &mut Box<dyn MqttClient>,
    link: &MqttLink,
    session: &mut Session,
    topics: &mut HaTopics,
    job: &mut Option<DiscoveryJob>,
    dial: DialFacts<'_>,
    ports: &MqttWorkerPorts,
) -> bool {
    let announced = topics_of(dial.settings);
    let face = next_face(dial, session.face.as_deref().map(FaceSync::memory).or(session.face_memory));
    let sent = match announce_and_subscribe(client.as_mut(), &announced) {
        Ok(sent) => sent,
        Err(e) => {
            log::warn!("mqtt: could not announce on a fresh session: {e:?}");
            announce_offline(client.as_mut(), &announced);
            return false;
        }
    };
    let leaving = Leaving::between(&session.role, dial.role);
    let left = leave_face(client.as_mut(), session.face.take(), leaving, monotonic_ms());
    let stated = state_vacancy(client.as_mut(), &session.role.restated(), dial);
    let carried = carry_retirement(left, session.retiring.take());
    session.begin(link.session_generation(), &announced);
    session.retiring = carried.and_then(|retiring| retiring.sparing(dial.role.shown_tag()));
    take_face(session, dial.role, face);
    session.role = held_role(stated, dial.role);
    for (filter, message_id) in &sent {
        session.subscriptions.sent(filter, *message_id);
    }
    *topics = announced;
    plan_session_reannounce(job, ports);
    true
}

fn next_face(dial: DialFacts<'_>, last_session: Option<FaceMemory>) -> Option<Box<FaceSync>> {
    let identity = dial.role.identity()?;
    let face = FaceSync::new(face_topics(dial.settings, identity.tag), identity.clone(), monotonic_ms());
    Some(face.following(last_session))
}

fn take_face(session: &mut Session, role: &Role, face: Option<Box<FaceSync>>) {
    session.role = role.clone();
    if let Some(face) = face.as_deref() {
        session.filters.add_face(&face.topics);
    }
    session.face = face;
}

#[inline(never)]
fn follow_role(client: &mut dyn MqttClient, session: &mut Session, topics: &HaTopics, dial: DialFacts<'_>) {
    if session.role.identity() != dial.role.identity() {
        switch_face(client, session, topics, dial);
    }
    let stated = state_vacancy(client, &session.role, dial);
    session.role = held_role(stated, dial.role);
    if let Some(face) = session.face.as_deref_mut() {
        announce_face(client, face, &mut session.subscriptions);
    }
    if session.retiring.is_some() {
        session.retiring = session.retiring.take().and_then(|retiring| retiring.sparing(dial.role.shown_tag()));
    }
}

fn switch_face(client: &mut dyn MqttClient, session: &mut Session, topics: &HaTopics, dial: DialFacts<'_>) {
    let held = session.face.take();
    if let Some(held) = held.as_deref() {
        drop_face_subscriptions(client, session, held);
    }
    let left = leave_face(client, held, Leaving::between(&session.role, dial.role), monotonic_ms());
    session.retiring = carry_retirement(left, session.retiring.take());
    session.face = next_face(dial, None);
    session.filters = BridgeFilters::of(topics);
    if let Some(face) = session.face.as_deref() {
        session.filters.add_face(&face.topics);
    }
    session.rule_topics.refilter(client, &mut session.subscriptions, &session.filters);
}

fn drop_face_subscriptions(client: &mut dyn MqttClient, session: &mut Session, face: &FaceSync) {
    for filter in face.topics.command_subscriptions() {
        let _ = client.unsubscribe(&filter);
        session.subscriptions.forget(&filter);
    }
}

#[inline(never)]
fn plan_session_reannounce(job: &mut Option<DiscoveryJob>, ports: &MqttWorkerPorts) {
    let carried = job.take().and_then(|interrupted| interrupted.workflow);
    *job = Some(plan_discovery(ports, ports.adapter_count, carried));
}

fn dial(
    client: &mut Box<dyn MqttClient>,
    link: &Arc<MqttLink>,
    facts: DialFacts<'_>,
    pacer: &mut DialPacer,
    ports: &MqttWorkerPorts,
) -> bool {
    if link.state() == MqttConnectionState::Connecting {
        return false;
    }
    if pacer.defer_redial(facts) {
        return false;
    }
    pacer.note_attempt(facts);
    let config = session_config(facts.settings, facts.password.to_string(), facts.will_topic());
    if let Err(e) = client.connect(&config) {
        log::warn!("mqtt: connect refused: {e:?}");
        return false;
    }
    bump(&ports.counters.connects_total);
    link.is_connected()
}

#[inline(never)]
fn follow_rule_topics(
    client: &mut dyn MqttClient,
    session: &mut Session,
    rules: &mut RuleTopicCache,
    ports: &MqttWorkerPorts,
) {
    let lost = rules.refresh(ports.rule_topics.as_ref());
    dali2rust_bus::worker_counters::bump_by(&ports.counters.rule_messages_lost_total, lost);
    let refused =
        session.rule_topics.follow(client, &mut session.subscriptions, rules.topics(), &session.filters);
    dali2rust_bus::worker_counters::bump_by(&ports.counters.own_topics_refused_total, refused);
    ports.counters.set_own_topics_refused(session.rule_topics.own());
}

fn end_rule_session(rules: &mut RuleTopicCache, ports: &MqttWorkerPorts) {
    let lost = rules.pacer.clear();
    dali2rust_bus::worker_counters::bump_by(&ports.counters.rule_messages_lost_total, lost);
    ports.counters.set_own_topics_refused(&[]);
}

#[inline(never)]
fn settle_subacks(link: &MqttLink, session: &mut Session, ports: &MqttWorkerPorts) {
    for ack in link.take_subacks() {
        if session.answer_proof(ack) || session.sensor_topics.settle(ack, ports) {
            continue;
        }
        if let Some(filter) = session.subscriptions.settle(ack) {
            log::warn!("mqtt: the broker refused the subscription to {filter}");
            bump(&ports.counters.subscriptions_refused_total);
        }
    }
}

#[inline(never)]
pub(super) fn park_after_failed_dial(
    ev_rx: &BusSubscriberRx,
    job: &mut Option<DiscoveryJob>,
    pacer: &DialPacer,
    link: &Arc<MqttLink>,
    ports: &MqttWorkerPorts,
) -> bool {
    fail_job_after_dial_streak(job, pacer, link, ports);
    let running = discard_bus(ev_rx, ports);
    WORKER_STACK.note("dial");
    if running {
        link.wait_for_change(PARK);
    }
    running
}

#[inline(never)]
fn fail_job_after_dial_streak(
    job: &mut Option<DiscoveryJob>,
    pacer: &DialPacer,
    link: &Arc<MqttLink>,
    ports: &MqttWorkerPorts,
) {
    if pacer.failures < STALLED_JOB_DIAL_STREAK
        || link.state() != MqttConnectionState::Disconnected
    {
        return;
    }
    if let Some(workflow) = job.take().and_then(|stalled| stalled.workflow) {
        refuse_command(ports, workflow);
    }
}

#[inline(never)]
pub(super) fn stand_down(
    client: &mut Box<dyn MqttClient>,
    session: &mut Session,
    topics: &HaTopics,
    ports: &MqttWorkerPorts,
    link: &Arc<MqttLink>,
    job: &mut Option<DiscoveryJob>,
    rules: &mut RuleTopicCache,
) {
    end_rule_session(rules, ports);
    if let Some(workflow) = job.take().and_then(|stalled| stalled.workflow) {
        refuse_command(ports, workflow);
    }
    ports.counters.set_connected(false);
    if link.is_connected() {
        let left = if session.generation != 0 {
            leave_session(client.as_mut(), session, topics, Leaving::StandDown)
        } else {
            None
        };
        client.disconnect();
        let retiring = carry_retirement(left, session.retiring.take());
        *session = Session::default();
        session.retiring = retiring;
    } else if link.state() == MqttConnectionState::Disconnected {
        client.disconnect();
    }
    link.wait_for_change(PARK);
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_test_support::ActiveRole;
    use crate::client::{MockMqttClient, MockMqttHandle};
    use crate::counters::MqttCounters;
    use crate::runtime::rule_traffic::pace_rule_message;
    use crate::runtime::session::PAYLOAD_ONLINE;
    use dali2rust_bus::{BusId, BusPublisher};
    use dali2rust_domain::registry::{
        HaGroupView, HaLampView, HaPublishReadPort, HaSceneView, HomeAssistantSecretReadPort,
        HomeAssistantSettingsApplyWatchPort, HomeAssistantSettingsReadPort, RuntimeStateGroup,
    };
    use dali2rust_contracts::msg::IdSet;
    use dali2rust_platform::mqtt::MqttIncoming;

    struct EmptyReadPort;

    impl dali2rust_domain::registry::RuntimeStatesReadPort for EmptyReadPort {
        fn runtime_states(&self, _adapter_id: u8, _short_addresses: IdSet) -> Vec<RuntimeStateGroup> {
            Vec::new()
        }
    }

    impl HaPublishReadPort for EmptyReadPort {
        fn ha_input_views(
            &self,
            _adapter_id: u8,
        ) -> Vec<dali2rust_domain::registry::HaInputView> {
            Vec::new()
        }
        fn ha_input_view(
            &self,
            _adapter_id: u8,
            _short_address: u8,
        ) -> Option<dali2rust_domain::registry::HaInputView> {
            None
        }

        fn ha_lamp_views(&self, _adapter_id: u8) -> Vec<HaLampView> {
            Vec::new()
        }
        fn ha_group_views(&self, _adapter_id: u8) -> Vec<HaGroupView> {
            Vec::new()
        }
        fn ha_scene_views(&self, _adapter_id: u8) -> Vec<HaSceneView> {
            Vec::new()
        }
        fn ha_lamp_view(&self, _adapter_id: u8, _virtual_lamp_id: u8) -> Option<HaLampView> {
            None
        }
        fn ha_lamp_state(
            &self,
            _adapter_id: u8,
            _virtual_lamp_id: u8,
        ) -> Option<dali2rust_contracts::msg::LightSetpoint> {
            None
        }
        fn ha_input_state(
            &self,
            _adapter_id: u8,
            _short_address: u8,
            _instance_number: u8,
        ) -> Option<dali2rust_domain::registry::HaInputReading> {
            None
        }
        fn ha_group_view(&self, _adapter_id: u8, _group_id: u8) -> Option<HaGroupView> {
            None
        }
        fn ha_lamp_ids_for_short(&self, _adapter_id: u8, _short_address: u8) -> Vec<u8> {
            Vec::new()
        }
        fn ha_retracted_lamp_ids(&self, _adapter_id: u8) -> Vec<u8> {
            Vec::new()
        }
        fn ha_retracted_group_ids(&self, _adapter_id: u8) -> Vec<u8> {
            Vec::new()
        }
        fn ha_placement(
            &self,
            _adapter_id: u8,
            _entity: dali2rust_contracts::msg::ClusterPlacementEntity,
        ) -> dali2rust_domain::registry::HaPlacementView {
            dali2rust_domain::registry::HaPlacementView::on_controller()
        }
        fn ha_retracted_input_views(
            &self,
            _adapter_id: u8,
        ) -> Vec<dali2rust_domain::registry::HaInputView> {
            Vec::new()
        }
        fn ha_active_scene(&self, _adapter_id: u8) -> Option<u8> {
            None
        }
    }

    struct FixedSettings;

    impl HomeAssistantSettingsReadPort for FixedSettings {
        fn home_assistant_settings_view(&self) -> HomeAssistantSettingsView {
            HomeAssistantSettingsView::default()
        }
    }

    struct StillWatch;

    impl HomeAssistantSettingsApplyWatchPort for StillWatch {
        fn home_assistant_settings_applied_load(&self) -> u32 {
            0
        }
    }

    struct NoSecret;

    impl HomeAssistantSecretReadPort for NoSecret {
        fn home_assistant_broker_password(&self) -> String {
            String::new()
        }
    }

    fn test_ports() -> (MqttWorkerPorts, dali2rust_bus::BusHost) {
        let (host, publisher, ()) =
            dali2rust_bus::BusHost::spawn(dali2rust_bus::BusConfig::default(), |_reg| ());
        (ports_on(publisher), host)
    }

    fn ports_on(publisher: BusPublisher) -> MqttWorkerPorts {
        MqttWorkerPorts {
            publisher,
            bus_id: BusId::default(),
            correlation: Arc::new(dali2rust_bus::CorrelationIdAllocator::new()),
            read_port: Arc::new(EmptyReadPort),
            settings: Arc::new(FixedSettings),
            settings_watch: Arc::new(StillWatch),
            secret: Arc::new(NoSecret),
            counters: Arc::new(MqttCounters::default()),
            version: "test",
            adapter_count: 1,
            role: Arc::new(ActiveRole),
            rule_topics: Arc::new(crate::client::MockRuleTopics::default()),
            key_lights: Arc::new(crate::client::MockKeyLights::default()),
            rooms: Arc::new(dali2rust_test_support::HeldNight::default()),
            night: Arc::new(dali2rust_test_support::HeldNight::default()),
            masters: Arc::new(dali2rust_test_support::HeldNight::default()),
            cluster: crate::runtime::face::ClusterHaPorts::detached(),
        }
    }

    static OWN: Role = Role::Own;

    fn own_dial(settings: &HomeAssistantSettingsView) -> DialFacts<'_> {
        DialFacts { settings, password: "", role: &OWN }
    }

    struct PassiveRole;

    impl dali2rust_domain::registry::DaliSettingsReadPort for PassiveRole {
        fn dali_settings_view(&self) -> dali2rust_domain::registry::DaliSettingsView {
            dali2rust_domain::registry::DaliSettingsView {
                dt8_auto_activation_repair: false,
                dt8_rgbwaf_control_assert: false,
                application_active: false,
                device_short_address: None,
                power_cycle_notification: false,
                ..dali2rust_domain::registry::DaliSettingsView::default()
            }
        }
    }

    #[test]
    fn a_standby_holds_no_broker_session_however_configured_the_bridge_is() {
        let settings = HomeAssistantSettingsView {
            enabled: true,
            broker_host: "broker.example".to_string(),
            ..HomeAssistantSettingsView::default()
        };
        assert!(
            ready(&settings, &ActiveRole),
            "the fixture must be otherwise ready, or this proves nothing"
        );
        assert!(!ready(&settings, &PassiveRole));
    }

    #[test]
    fn connected_is_reported_only_after_the_broker_acks_the_command_subscriptions() {
        let (ports, _host) = test_ports();
        let (mock, _incoming) = MockMqttClient::new();
        mock.hold_subacks();
        let mut client: Box<dyn MqttClient> = Box::new(MockMqttHandle::new(Arc::clone(&mock)));
        let settings = HomeAssistantSettingsView {
            enabled: true,
            broker_host: "broker.example".to_string(),
            ..HomeAssistantSettingsView::default()
        };
        let mut session = Session::default();
        let mut topics = HaTopics::default();
        let mut job = None;
        let mut pacer = DialPacer::default();
        let mut rules = RuleTopicCache::default();
        assert!(ensure_session(
            &mut client, &mut session, &mut topics, &mut job, own_dial(&settings), &mut pacer, &ports,
            &mut rules,
        ));
        assert!(!mock.subscriptions().is_empty(), "the fresh session subscribed");
        assert!(
            !ports.counters.is_connected(),
            "subscribed but not acked: the gauge must not read 1 yet"
        );
        mock.release_subacks();
        assert!(ensure_session(
            &mut client, &mut session, &mut topics, &mut job, own_dial(&settings), &mut pacer, &ports,
            &mut rules,
        ));
        assert!(ports.counters.is_connected(), "every SUBACK in: the gauge reads 1");
    }

    fn settings_for(controller_id: &str) -> HomeAssistantSettingsView {
        HomeAssistantSettingsView {
            enabled: true,
            broker_host: "broker.example".to_string(),
            controller_id: controller_id.to_string(),
            ..HomeAssistantSettingsView::default()
        }
    }

    struct Turns {
        client: Box<dyn MqttClient>,
        session: Session,
        topics: HaTopics,
        job: Option<DiscoveryJob>,
        pacer: DialPacer,
        rules: RuleTopicCache,
    }

    impl Turns {
        fn on(mock: &Arc<MockMqttClient>) -> Self {
            Self {
                client: Box::new(MockMqttHandle::new(Arc::clone(mock))),
                session: Session::default(),
                topics: HaTopics::default(),
                job: None,
                pacer: DialPacer::default(),
                rules: RuleTopicCache::default(),
            }
        }

        fn turn(&mut self, settings: &HomeAssistantSettingsView, ports: &MqttWorkerPorts) -> bool {
            let Self { client, session, topics, job, pacer, rules } = self;
            ensure_session(client, session, topics, job, own_dial(settings), pacer, ports, rules)
        }
    }

    #[test]
    fn a_stale_link_says_nothing_on_the_topics_of_a_session_it_never_carried() {
        let (ports, _host) = test_ports();
        let (mock, _incoming) = MockMqttClient::new();
        let mut turns = Turns::on(&mock);
        let (first, dialled, current) = (settings_for("ctl1"), settings_for("ctl2"), settings_for("ctl3"));
        assert!(turns.turn(&first, &ports), "the first session opens at once");
        mock.stall_next_connects(1);
        mock.set_connected(false);
        assert!(!turns.turn(&dialled, &ports), "the redial is in flight");
        mock.set_connected(true);
        assert!(turns.turn(&current, &ports), "the stale link is replaced in the same turn");
        let first_said: Vec<_> =
            mock.published_on(&topics_of(&first).availability_topic()).into_iter().map(|m| m.payload).collect();
        assert_eq!(first_said, vec![PAYLOAD_ONLINE.as_bytes().to_vec()], "only the first session's own birth");
        assert!(mock.published_on(&topics_of(&dialled).availability_topic()).is_empty());
        assert_eq!(mock.session_config().map(|c| c.client_id), Some("ctl3".to_string()));
        assert_eq!(mock.connect_calls(), 3, "one dial per settings, no more");
    }

    const RULE_MESSAGE_WAIT_PROOF_MS: u32 = 1_000;

    struct Following {
        ports: MqttWorkerPorts,
        _host: dali2rust_bus::BusHost,
        rules: RuleTopicCache,
        published: BusSubscriberRx,
    }

    fn ports_following(topic: &str) -> Following {
        let (host, publisher, published) =
            dali2rust_bus::BusHost::spawn(dali2rust_bus::BusConfig::default(), |reg| {
                reg.subscribe_events(8, &["MqttRuleMessageEvent"])
            });
        let mut ports = ports_on(publisher);
        let followed = Arc::new(crate::client::MockRuleTopics::default());
        followed.set(&[topic]);
        ports.rule_topics = followed;
        let mut rules = RuleTopicCache::default();
        rules.refresh(ports.rule_topics.as_ref());
        Following { ports, _host: host, rules, published }
    }

    fn pace_two_rule_messages(f: &mut Following, topic: &str) {
        let now = monotonic_ms();
        for payload in ["first", "held"] {
            let message = MqttIncoming {
                topic: topic.to_string(),
                payload: payload.as_bytes().to_vec(),
                ..MqttIncoming::default()
            };
            pace_rule_message(&mut f.rules, &f.ports, message, now);
        }
    }

    fn assert_one_lost_and_the_count_adds_up(f: &mut Following) {
        let published = f.published.recv_timeout(Duration::from_secs(5)).is_ok();
        assert!(published, "the first message went out at once");
        let load = |counter: &std::sync::atomic::AtomicU32| MqttCounters::load(counter);
        let c = &f.ports.counters;
        let (total, coalesced, lost) =
            (load(&c.rule_messages_total), load(&c.rule_messages_coalesced_total), load(&c.rule_messages_lost_total));
        assert_eq!((total, coalesced, lost), (2, 0, 1));
        assert_eq!(total, 1 + coalesced + lost, "total = published + coalesced + lost");
        let later = monotonic_ms().wrapping_add(RULE_MESSAGE_WAIT_PROOF_MS);
        assert!(f.rules.pacer.take_due(later).is_empty(), "the held message never goes out");
    }

    #[test]
    fn a_message_held_when_the_session_ends_is_lost_and_never_reaches_the_next_session() {
        let mut f = ports_following("home/scene");
        pace_two_rule_messages(&mut f, "home/scene");
        let (mock, _incoming) = MockMqttClient::new();
        let mut client: Box<dyn MqttClient> = Box::new(MockMqttHandle::new(Arc::clone(&mock)));
        let settings = HomeAssistantSettingsView {
            enabled: true,
            broker_host: "broker.example".to_string(),
            ..HomeAssistantSettingsView::default()
        };
        let (mut session, mut topics, mut job) = (Session::default(), HaTopics::default(), None);
        let mut pacer = DialPacer::default();
        assert!(ensure_session(
            &mut client, &mut session, &mut topics, &mut job, own_dial(&settings), &mut pacer, &f.ports,
            &mut f.rules,
        ));
        assert_one_lost_and_the_count_adds_up(&mut f);
    }

    #[test]
    fn standing_down_loses_a_held_rule_message_with_a_count() {
        let mut f = ports_following("home/scene");
        pace_two_rule_messages(&mut f, "home/scene");
        let (mock, _incoming) = MockMqttClient::new();
        let mut client: Box<dyn MqttClient> = Box::new(MockMqttHandle::new(Arc::clone(&mock)));
        let link = client.link();
        let (mut session, mut job) = (Session::default(), None);
        stand_down(&mut client, &mut session, &HaTopics::default(), &f.ports, &link, &mut job, &mut f.rules);
        assert_one_lost_and_the_count_adds_up(&mut f);
    }

    #[test]
    fn stand_down_clears_the_connected_gauge_even_when_the_link_already_dropped() {
        let (ports, _host) = test_ports();
        let (mock, _incoming) = MockMqttClient::new();
        let mut client: Box<dyn MqttClient> = Box::new(MockMqttHandle::new(Arc::clone(&mock)));
        let link = client.link();
        assert!(!link.is_connected(), "precondition: the drop was already reported");
        ports.counters.set_connected(true);
        let mut session = Session::default();
        let mut job = None;
        stand_down(
            &mut client,
            &mut session,
            &HaTopics::default(),
            &ports,
            &link,
            &mut job,
            &mut RuleTopicCache::default(),
        );
        assert!(
            !ports.counters.is_connected(),
            "disabled with the link already down: the gauge must not stay 1"
        );
    }
}
