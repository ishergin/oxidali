use std::sync::{Arc, Mutex};

use dali2rust_contracts::msg::{ClusterBirthMark, ClusterRecordKind, ClusterRecordRef};
use dali2rust_rules_lang::RulesLangV1;
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_rules_model::{InputRef, RuleCompiler};

use dali2rust_rules_model::ReadScope;

use crate::runtime::cluster_port::{
    ClusterChannelReading, ClusterInputReading, ClusterLampReading, ClusterRead, ClusterReader, LinkedGroups, OwnParts,
    RulesClusterPort, MAX_OWN_PARTS,
};
use crate::runtime::engine::{ChangeOrigin, Engine, EngineInput, GroupState, PartialReason, WorldSnapshot};
use crate::runtime::funnel::FunnelState;

const GROUP: u16 = 2;
const CHANNEL: u8 = 9;
const MARK: ClusterBirthMark = ClusterBirthMark { generation: 1, nonce: 1 };

#[derive(Clone, Copy)]
struct Channel {
    linked: bool,
    number: u8,
    mark: ClusterBirthMark,
    refusal: Option<PartialReason>,
    any_on: Option<bool>,
    reachable: Option<bool>,
}

const ALL_DARK: Channel = Channel { linked: true, number: CHANNEL, mark: MARK, refusal: None, any_on: Some(false), reachable: Some(false) };

#[derive(Clone)]
struct Port(Arc<Mutex<Channel>>);

impl Port {
    fn set(&self, any_on: Option<bool>, reachable: Option<bool>) {
        let mut held = self.0.lock().expect("port");
        (held.any_on, held.reachable) = (any_on, reachable);
    }

    fn edit(&self, edit: impl FnOnce(&mut Channel)) {
        edit(&mut self.0.lock().expect("port"));
    }

    fn held(&self) -> Channel {
        *self.0.lock().expect("port")
    }
}

impl RulesClusterPort for Port {
    fn own_node(&self) -> u8 {
        1
    }
    fn refusal(&self) -> Option<PartialReason> {
        self.held().refusal
    }
    fn lamp(&self, _node: u8, _adapter: u8, _lamp: u8) -> ClusterRead<Option<ClusterLampReading>> {
        Err(PartialReason::ClusterTargetUnknown)
    }
    fn lamp_shared(&self, _node: u8, _adapter: u8, _lamp: u8) -> Option<bool> {
        None
    }
    fn channels(&self, wanted: &[(u8, ReadScope)], out: &mut [ClusterRead<ClusterChannelReading>]) {
        let held = self.held();
        for (slot, &(number, reads)) in out.iter_mut().zip(wanted) {
            let on = if reads == ReadScope::Reachable { held.reachable } else { held.any_on };
            *slot = Ok(ClusterChannelReading { record: ClusterRecordRef { number, mark: held.mark }, on });
        }
    }
    fn scene(&self, _number: u8) -> ClusterRead<ClusterRecordRef> {
        Err(PartialReason::ClusterTargetUnknown)
    }
    fn input(&self, _node: u8, _input: InputRef) -> ClusterRead<ClusterInputReading> {
        Err(PartialReason::ClusterTargetUnknown)
    }
    fn own_parts(&self, _kind: ClusterRecordKind, _number: u8) -> OwnParts {
        [None; MAX_OWN_PARTS]
    }
    fn part_nodes(&self, _kind: ClusterRecordKind, _number: u8) -> u8 {
        0
    }
    fn linked_groups(&self) -> LinkedGroups {
        let (held, mut linked) = (self.held(), LinkedGroups::default());
        if held.linked {
            linked.link(0, u8::try_from(GROUP).unwrap_or(u8::MAX), held.number);
        }
        linked
    }
}

struct Bench {
    port: Port,
    engine: Engine,
    funnel: FunnelState,
    own_lit: bool,
    active: bool,
    now_ms: u64,
}

const RULES: &str = "rule \"cluster on\" cooldown 0ms { when group(2) becomes any_on do log(\"x\") }\n\
     rule \"cluster off\" cooldown 0ms { when group(2) becomes all_off do log(\"x\") }\n\
     rule \"reachable on\" cooldown 0ms { when group(2, reachable) becomes any_on do log(\"x\") }\n\
     rule \"reachable off\" cooldown 0ms { when group(2, reachable) becomes all_off do log(\"x\") }\n\
     rule \"local on\" cooldown 0ms { when group(2, local) becomes any_on do log(\"x\") }\n\
     rule \"local off\" cooldown 0ms { when group(2, local) becomes all_off do log(\"x\") }\n";

fn bench(channel: Channel) -> Bench {
    let set = RulesLangV1.compile(RULES, &StubResolver::permissive()).expect("fixture compiles");
    let mut engine = Engine::new(0);
    engine.set_rules(Some(set), 0);
    let mut funnel = FunnelState::default();
    funnel.set_cluster_watch(engine.cluster_watch());
    let port = Port(Arc::new(Mutex::new(channel)));
    let mut bench = Bench { port, engine, funnel, own_lit: false, active: true, now_ms: 0 };
    bench.sweep();
    bench
}

impl Bench {
    fn world(&self) -> WorldSnapshot {
        let group = GroupState { adapter_id: 0, id: GROUP, any_on: self.own_lit, all_off: !self.own_lit, members: 1, power_known: true };
        let cluster = Some(ClusterReader(Arc::new(self.port.clone())));
        WorldSnapshot { cluster, controller_active: self.active, ..WorldSnapshot::empty(self.now_ms) }
            .with_view(|view| view.groups.push(group))
    }

    fn fired(&mut self, inputs: Vec<EngineInput<'_>>) -> Vec<String> {
        let mut fired = Vec::new();
        for input in inputs {
            self.now_ms += 1_000;
            let world = self.world();
            fired.extend(self.engine.handle(input, &world).into_iter().map(|outcome| outcome.rule));
        }
        fired.sort();
        fired
    }

    fn sweep(&mut self) -> Vec<String> {
        let edges = self.funnel.cluster_edges(Some(&self.port as &dyn RulesClusterPort));
        self.fired(edges)
    }

    fn own_wire(&mut self, lit: bool) -> Vec<String> {
        let was = std::mem::replace(&mut self.own_lit, lit);
        let edge = EngineInput::GroupChanged { adapter_id: 0, group_id: GROUP, any_on: lit, was_any_on: was, origin: ChangeOrigin::Unproven };
        let mut fired = self.fired(vec![edge]);
        fired.extend(self.sweep());
        fired.sort();
        fired
    }

    fn run(&self, source: &str, dry: bool) -> Option<crate::runtime::engine::ActivationOutcome> {
        let set = RulesLangV1.compile(source, &StubResolver::permissive()).expect("fixture compiles");
        let mut engine = Engine::new(0);
        engine.set_rules(Some(set), 0);
        engine.handle(EngineInput::RunRule { name: "c", dry }, &self.world()).into_iter().next()
    }

    fn condition(&self, condition: &str) -> (bool, Option<PartialReason>) {
        let source = format!("rule \"c\" {{ when http trigger if {condition} do log(\"x\") }}");
        let ran = self.run(&source, false).is_some_and(|outcome| !outcome.effects.is_empty());
        (ran, self.run(&source, true).and_then(|outcome| outcome.partial))
    }

    fn value(&self, reading: &str) -> Option<PartialReason> {
        let source = format!("rule \"c\" {{ when http trigger do var(\"x\").add({reading}) }}");
        self.run(&source, false).and_then(|outcome| outcome.partial)
    }
}

#[test]
fn a_linked_group_s_triggers_follow_the_channel_and_local_follows_the_own_wire() {
    let mut b = bench(ALL_DARK);
    b.port.set(Some(true), Some(true));
    assert_eq!(b.own_wire(true), ["cluster on", "local on", "reachable on"]);
    b.port.set(Some(true), Some(true));
    assert_eq!(b.own_wire(false), ["local off"], "a neighbour's part is still lit: the channel is not all off");
    b.port.set(Some(false), Some(false));
    assert_eq!(b.sweep(), ["cluster off", "reachable off"], "the neighbour's part goes dark");
}

#[test]
fn the_standby_fires_no_group_trigger_read_from_the_channel() {
    let mut b = bench(ALL_DARK);
    b.active = false;
    b.port.set(Some(true), Some(true));
    assert_eq!(b.own_wire(true), ["local on"], "the own wire fires on the standby, the channel does not");
    b.port.set(Some(false), Some(false));
    assert_eq!(b.own_wire(false), ["local off"]);
}

#[test]
fn a_silent_neighbour_lets_any_on_fire_and_all_off_wait_under_cluster_only() {
    let mut b = bench(ALL_DARK);
    b.port.set(None, Some(false));
    assert!(b.sweep().is_empty(), "the neighbour falls silent");
    b.port.set(Some(true), Some(true));
    assert_eq!(b.own_wire(true), ["cluster on", "local on", "reachable on"], "one known lit part is any_on");
    b.port.set(None, Some(false));
    assert_eq!(b.own_wire(false), ["local off", "reachable off"], "the silent neighbour's part is unknown");
    b.port.set(Some(false), Some(false));
    assert_eq!(b.sweep(), ["cluster off"], "the neighbour is heard again, dark: all_off fires late");
}

#[test]
fn a_neighbour_that_returns_lit_makes_an_any_on_transition() {
    let mut b = bench(ALL_DARK);
    b.port.set(None, Some(false));
    assert!(b.sweep().is_empty(), "the neighbour falls silent");
    b.port.set(Some(true), Some(true));
    assert_eq!(b.sweep(), ["cluster on", "reachable on"], "it returns with its part lit");
}

#[test]
fn a_forgotten_neighbour_s_part_leaving_the_channel_completes_all_off() {
    let mut b = bench(Channel { any_on: Some(true), reachable: Some(true), ..ALL_DARK });
    b.port.set(None, Some(false));
    assert_eq!(b.sweep(), ["reachable off"]);
    b.port.set(Some(false), Some(false));
    assert_eq!(b.sweep(), ["cluster off"], "the forgotten node's part is gone: every part left is dark");
}

#[test]
fn a_group_the_port_names_no_channel_for_reads_the_own_wire() {
    let mut b = bench(Channel { linked: false, ..ALL_DARK });
    b.port.set(Some(false), Some(false));
    assert_eq!(b.own_wire(true), ["cluster on", "local on", "reachable on"]);
    assert_eq!(b.condition("group(2) any_on"), (true, None));
    assert_eq!(b.own_wire(false), ["cluster off", "local off", "reachable off"]);
}

#[test]
fn a_cluster_that_is_not_running_yet_still_reads_the_channel() {
    let mut b = bench(Channel { refusal: Some(PartialReason::ClusterNotRunning), any_on: None, reachable: None, ..ALL_DARK });
    assert_eq!(b.own_wire(true), ["local on"]);
    assert_eq!(b.condition("group(2) any_on"), (false, Some(PartialReason::ClusterStateUnknown)));
}

#[test]
fn a_linking_or_an_unlinking_is_no_edge() {
    let mut b = bench(Channel { linked: false, ..ALL_DARK });
    b.own_wire(true);
    b.port.edit(|c| c.linked = true);
    assert!(b.sweep().is_empty(), "the own wire's lit and the channel's dark are two sources, not an edge");
    b.port.edit(|c| c.linked = false);
    b.port.set(Some(true), Some(true));
    assert!(b.sweep().is_empty());
    b.port.edit(|c| c.linked = true);
    assert!(b.sweep().is_empty(), "a new link starts a new baseline");
    b.port.edit(|c| c.number = CHANNEL + 1);
    b.port.set(Some(false), Some(false));
    assert!(b.sweep().is_empty(), "a part moved to another channel starts a new baseline");
}

#[test]
fn a_channel_recreated_under_the_same_number_starts_a_new_baseline() {
    let source = format!("{RULES}rule \"channel on\" cooldown 0ms {{ when cluster.channel(9) becomes any_on do log(\"x\") }}");
    let set = RulesLangV1.compile(&source, &StubResolver::permissive()).expect("fixture compiles");
    let mut b = bench(ALL_DARK);
    b.engine.set_rules(Some(set), 0);
    b.funnel.set_cluster_watch(b.engine.cluster_watch());
    b.sweep();
    b.port.edit(|c| (c.mark, c.any_on, c.reachable) = (ClusterBirthMark { generation: 2, nonce: 7 }, Some(true), Some(true)));
    assert!(b.sweep().is_empty(), "a deleted channel's dark is not the new record's baseline");
    b.port.set(Some(false), Some(false));
    assert_eq!(b.sweep(), ["cluster off", "reachable off"], "the new record moves from its own baseline");
}

#[test]
fn a_condition_reads_the_channel_under_its_scope() {
    let mut b = bench(Channel { any_on: None, reachable: Some(false), ..ALL_DARK });
    b.own_lit = false;
    assert_eq!(b.condition("group(2) all_off"), (false, Some(PartialReason::ClusterStateUnknown)));
    assert_eq!(b.condition("group(2, reachable) all_off"), (true, None));
    assert_eq!(b.condition("group(2, local) all_off"), (true, None));
    assert_eq!(b.value("group(2).all_off"), Some(PartialReason::ConditionUnevaluable), "an unknown value");
    assert_eq!(b.value("group(2, reachable).all_off"), None);
    assert_eq!(b.value("group(2).member_count"), None, "the own wire's count");
    b.own_lit = true;
    b.port.set(Some(false), Some(false));
    assert_eq!(b.condition("group(2) all_off"), (true, None), "the channel, not the own wire");
    assert_eq!(b.condition("group(2, local) all_off"), (false, None));
}

#[test]
fn a_channel_trigger_takes_the_reachable_reading() {
    let source = "rule \"r\" cooldown 0ms { when cluster.channel(9, reachable) becomes all_off do log(\"x\") }\n\
                  rule \"c\" cooldown 0ms { when cluster.channel(9) becomes all_off do log(\"x\") }";
    let set = RulesLangV1.compile(source, &StubResolver::permissive()).expect("fixture compiles");
    let mut b = bench(Channel { any_on: Some(true), reachable: Some(true), ..ALL_DARK });
    b.engine.set_rules(Some(set), 0);
    b.funnel.set_cluster_watch(b.engine.cluster_watch());
    b.sweep();
    b.port.set(None, Some(false));
    assert_eq!(b.sweep(), ["r"]);
    b.port.set(Some(false), Some(false));
    assert_eq!(b.sweep(), ["c"]);
}
