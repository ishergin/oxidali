#![allow(dead_code, reason = "Shared across several test binaries; each uses a subset")]

pub mod cluster;
pub mod random;

use dali2rust_domain::registry::LevelLimits;
use dali2rust_domain::rooms::night::RoomSet;
use dali2rust_domain::rooms::FIRST_ROOM_ID;
use dali2rust_rules_lang::RulesLangV1;
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_rules_model::{LightTarget, NightTransition, RuleCompiler, RuleSet};
use dali2rust_rules_runtime::runtime::engine::{
    ActivationOutcome, ChangeOrigin, Engine, EngineInput, GroupState, InputEventKind, LampState, NightTurned, PartialReason, WorldSnapshot,
};
use dali2rust_rules_runtime::Effect;

pub fn compile(source: &str) -> RuleSet {
    let resolver = StubResolver::permissive().with_adapter(1);
    RulesLangV1
        .compile(source, &resolver)
        .unwrap_or_else(|e| panic!("the test document must compile, got {e}\n---\n{source}"))
}

pub fn engine(source: &str) -> Engine {
    let mut eng = Engine::new(0);
    eng.set_rules(Some(compile(source)), 0);
    eng
}

pub const NEWS_WITHIN_MS: u64 = 100;

pub fn answered(engine: &mut Engine, target: LightTarget, lit: Option<bool>, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
    assert_eq!(engine.handle(EngineInput::LitAnswered { target, lit }, world), [], "news of another controller may be on its way");
    engine.handle(EngineInput::Tick, &WorldSnapshot { now_ms: world.now_ms + NEWS_WITHIN_MS, ..world.clone() })
}

pub fn world(now_ms: u64) -> WorldSnapshot {
    WorldSnapshot::empty(now_ms)
}

pub fn lamp(id: u16, is_on: bool, level: Option<u8>) -> LampState {
    LampState {
        adapter_id: 0,
        id,
        is_on,
        level,
        cct_kelvin: None,
        last_level: level,
        bound: true,
        power_known: true,
        limits: LevelLimits::default(),
    }
}

pub fn group(id: u16, any_on: bool, members: u64) -> GroupState {
    GroupState { adapter_id: 0, id, any_on, all_off: !any_on, members, power_known: true }
}

pub fn lamp_turned(lamp_id: u16, on: bool) -> EngineInput<'static> {
    let level = |lit: bool| Some(if lit { 200 } else { 0 });
    EngineInput::LampChanged {
        adapter_id: 0,
        lamp_id,
        is_on: on,
        level: level(on),
        was_on: !on,
        previous_level: level(!on),
        origin: ChangeOrigin::Unproven,
    }
}

pub fn group_turned(group_id: u16, any_on: bool) -> EngineInput<'static> {
    EngineInput::GroupChanged { adapter_id: 0, group_id, any_on, was_any_on: !any_on, origin: ChangeOrigin::Unproven }
}

pub fn scene_recalled(scene_id: u8) -> EngineInput<'static> {
    EngineInput::SceneRecalled { adapter_id: 0, scene_id, origin: ChangeOrigin::Unproven }
}

pub fn night_turned(is_night: bool) -> EngineInput<'static> {
    let hall = RoomSet::one(FIRST_ROOM_ID);
    let (started, ended) = if is_night { (hall, RoomSet::default()) } else { (RoomSet::default(), hall) };
    let everywhere = Some(if is_night { NightTransition::Starts } else { NightTransition::Ends });
    EngineInput::NightTurned { turned: NightTurned { started, ended, everywhere }, origin: ChangeOrigin::Unproven }
}

pub fn made_by(from: ChangeOrigin, mut change: EngineInput<'static>) -> EngineInput<'static> {
    match &mut change {
        EngineInput::LampChanged { origin, .. }
        | EngineInput::GroupChanged { origin, .. }
        | EngineInput::SceneRecalled { origin, .. }
        | EngineInput::NightTurned { origin, .. } => *origin = from,
        other => panic!("{other:?} names no origin"),
    }
    change
}

pub fn event_at((short, instance): (u8, u8), kind: InputEventKind, value: u16) -> EngineInput<'static> {
    EngineInput::InputEvent {
        adapter_id: 0,
        short_address: Some(short),
        instance_number: Some(instance),
        instance_type: None,
        instance_groups: [None; 3],
        kind,
        value,
    }
}

pub fn run(name: &str) -> EngineInput<'_> {
    EngineInput::RunRule { name, dry: false }
}

pub fn dry_run(name: &str) -> EngineInput<'_> {
    EngineInput::RunRule { name, dry: true }
}

pub fn fired(out: &[ActivationOutcome]) -> Vec<&str> {
    out.iter().map(|outcome| outcome.rule.as_str()).collect()
}

pub fn effects_of(out: &[ActivationOutcome]) -> Vec<Effect> {
    out.iter().flat_map(|outcome| outcome.effects.clone()).collect()
}

pub fn is_cut(out: &[ActivationOutcome]) -> bool {
    out.iter().any(|outcome| outcome.partial == Some(PartialReason::ChainDepth))
}

pub const LINE: LightTarget = LightTarget::Broadcast { adapter_id: 0 };
