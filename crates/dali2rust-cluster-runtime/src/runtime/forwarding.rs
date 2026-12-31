use dali2rust_contracts::msg::{
    BusEventPayload, ClusterCommandCommand, ColorMode, ClusterForwarding, ClusterRecordKind, DaliObservedFrameEvent,
    DaliTargetScope, DaliTargetStateAppliedEvent, LevelSource, LevelTransition, LightSetpoint, ObservedKind, PowerState, RuntimeSource, CHAIN_ROOT_DEPTH,
};
use dali2rust_contracts::rules_chain_depth;
use dali2rust_domain::registry::{ClusterPartReadPort, ClusterSettingsView};

use crate::frame::{
    Action, LightVerb, NoteDeed as Deed, NoteReach as Reach, RecallScope, RecordRef, SourceClass, Target, WireNote,
};

#[cfg(test)]
mod tests;

const FOREIGN_HOLDS_HCL: bool = true;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Skip {
    ClusterOrigin,
    SourceOff,
    Wire,
    NotSent,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ForeignStanding {
    pub(crate) forwards: bool,
    pub(crate) shared: bool,
}

impl Reach {
    fn of(scope: DaliTargetScope, group: Option<u8>) -> Option<Self> {
        match scope {
            DaliTargetScope::Group => group.map(Self::Group),
            DaliTargetScope::Broadcast => Some(Self::Broadcast),
            DaliTargetScope::VirtualLamp | DaliTargetScope::Short | DaliTargetScope::AddressRange => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fact {
    adapter: u8,
    reach: Reach,
    deed: Deed,
    source: RuntimeSource,
    hold_hcl: bool,
    kept: bool,
    chain_depth: u8,
}

impl Fact {
    pub(crate) fn of(payload: &BusEventPayload, correlation_id: u64) -> Option<Self> {
        let mut kept = false;
        let (adapter, reach, deed, source, hold_hcl) = match payload {
            BusEventPayload::DaliTargetStateAppliedEvent(applied) => {
                let setpoint = Deed::Light(setpoint_verb(&as_told(applied))?);
                let reach = Reach::of(applied.scope, applied.group_id)?;
                (applied.registry_adapter_id, reach, setpoint, applied.source, applied.hold_hcl)
            }
            BusEventPayload::DaliLevelTransitionAppliedEvent(applied) => {
                kept = !travels(applied.transition);
                let deed = Deed::Light(foreign_transition(applied.transition));
                let reach = Reach::of(applied.scope, applied.group_id)?;
                (applied.registry_adapter_id, reach, deed, applied.source, applied.hold_hcl)
            }
            BusEventPayload::DaliStopFadeAppliedEvent(applied) => {
                let reach = Reach::of(applied.scope, applied.group_id)?;
                (applied.registry_adapter_id, reach, Deed::Light(LightVerb::StopFade), applied.source, false)
            }
            BusEventPayload::DaliObservedFrameEvent(observed) => {
                let deed = Deed::Light(observed_verb(observed)?);
                let reach = Reach::of(observed.scope, observed.group_id)?;
                (observed.registry_adapter_id, reach, deed, RuntimeSource::Sniffer, FOREIGN_HOLDS_HCL)
            }
            BusEventPayload::DaliSceneRecalledEvent(recalled) if recalled.error.is_none() => {
                let reach = Reach::of(recalled.scope, Some(recalled.group_id))?;
                (recalled.registry_adapter_id, reach, Deed::Scene(recalled.scene_id), recalled.source, recalled.hold_hcl)
            }
            _ => return None,
        };
        let chain_depth = rules_chain_depth(correlation_id).unwrap_or(CHAIN_ROOT_DEPTH);
        Some(Self { adapter, reach, deed, source, hold_hcl, kept, chain_depth })
    }

    pub(crate) fn noted(note: &WireNote, send_all_lamps: bool, parts: &dyn ClusterPartReadPort) -> Option<Action> {
        let (adapter, reach, deed) = (note.adapter, note.reach, note.deed.clone());
        let (source, chain_depth) = (RuntimeSource::Sniffer, CHAIN_ROOT_DEPTH);
        let fact = Self { adapter, reach, deed, source, hold_hcl: false, kept: false, chain_depth };
        fact.action(send_all_lamps, parts)
    }

    pub(crate) fn note(&self, wire: u8) -> WireNote {
        WireNote { wire, adapter: self.adapter, reach: self.reach, deed: self.deed.clone() }
    }

    pub(crate) const fn foreign(&self) -> bool {
        matches!(self.source, RuntimeSource::Sniffer)
    }

    fn action(&self, send_all_lamps: bool, parts: &dyn ClusterPartReadPort) -> Option<Action> {
        let sent = |kind, local| sent_record(parts, kind, self.adapter, local);
        match (&self.deed, self.reach) {
            (Deed::Light(verb), Reach::Group(group)) => {
                let channel = sent(ClusterRecordKind::Channel, group)?;
                Some(Action::Light { target: Target::Channel(channel), verb: verb.clone() })
            }
            (Deed::Light(verb), Reach::Broadcast) => send_all_lamps.then(|| Action::Light { target: Target::All, verb: verb.clone() }),
            (Deed::Scene(scene), Reach::Broadcast) => {
                let scene = sent(ClusterRecordKind::Scene, *scene)?;
                Some(Action::RecallScene { scene, scope: RecallScope::Node })
            }
            (Deed::Scene(scene), Reach::Group(group)) => {
                let scene = sent(ClusterRecordKind::Scene, *scene)?;
                let channel = sent(ClusterRecordKind::Channel, group)?;
                Some(Action::RecallScene { scene, scope: RecallScope::Channel(channel) })
            }
        }
    }
}

fn as_told(applied: &DaliTargetStateAppliedEvent) -> LightSetpoint {
    let level = applied.setpoint.level.filter(|_| applied.level_source != LevelSource::Table);
    LightSetpoint { level, ..applied.setpoint.clone() }
}

fn setpoint_verb(setpoint: &LightSetpoint) -> Option<LightVerb> {
    let known = setpoint.color.as_ref().filter(|color| color.mode != ColorMode::Unknown);
    let forwarded = LightSetpoint { color: known.cloned(), ..setpoint.clone() };
    forwarded.states_a_value().then_some(LightVerb::Setpoint(forwarded))
}

fn observed_verb(observed: &DaliObservedFrameEvent) -> Option<LightVerb> {
    match observed.observed_kind {
        ObservedKind::TargetStateObserved => setpoint_verb(observed.setpoint.as_ref()?),
        ObservedKind::LevelTransitionObserved | ObservedKind::DimmingObserved => {
            observed.level_transition.map(foreign_transition)
        }
        ObservedKind::FadeStopObserved => Some(LightVerb::StopFade),
        ObservedKind::SceneRecallObserved
        | ObservedKind::UnknownObserved
        | ObservedKind::SceneWriteObserved
        | ObservedKind::SceneRemovalObserved
        | ObservedKind::GroupAddObserved
        | ObservedKind::GroupRemovalObserved => None,
    }
}

const fn foreign_transition(transition: LevelTransition) -> LightVerb {
    match transition {
        LevelTransition::GoToLastActiveLevel => {
            LightVerb::Setpoint(LightSetpoint { power: PowerState::On, level: None, color: None })
        }
        other => LightVerb::Transition(other),
    }
}

const fn travels(transition: LevelTransition) -> bool {
    match transition {
        LevelTransition::RecallMaxLevel
        | LevelTransition::RecallMinLevel
        | LevelTransition::Up
        | LevelTransition::Down
        | LevelTransition::StepUp
        | LevelTransition::StepDown
        | LevelTransition::OnAndStepUp
        | LevelTransition::StepDownAndOff => true,
        LevelTransition::GoToLastActiveLevel => false,
    }
}

fn sent_record(parts: &dyn ClusterPartReadPort, kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<RecordRef> {
    parts.cluster_part(kind, adapter, local).filter(|part| part.send).map(|part| part.record)
}

fn source_class(source: RuntimeSource, allowed: &ClusterForwarding) -> Result<SourceClass, Skip> {
    let (class, switched_on) = match source {
        RuntimeSource::Api => (SourceClass::Operator, allowed.operator),
        RuntimeSource::Mqtt => (SourceClass::HomeAssistant, allowed.home_assistant),
        RuntimeSource::Hcl => (SourceClass::Hcl, allowed.hcl),
        RuntimeSource::Sniffer => (SourceClass::ForeignMaster, allowed.foreign_master),
        RuntimeSource::Rules | RuntimeSource::Rooms => (SourceClass::Rules, allowed.rules),
        RuntimeSource::Cluster | RuntimeSource::ClusterHcl => return Err(Skip::ClusterOrigin),
        RuntimeSource::Poller
        | RuntimeSource::Readback
        | RuntimeSource::AdapterProxy => return Err(Skip::SourceOff),
    };
    if switched_on {
        Ok(class)
    } else {
        Err(Skip::SourceOff)
    }
}

pub(crate) fn forwarding(
    fact: &Fact,
    settings: &ClusterSettingsView,
    parts: &dyn ClusterPartReadPort,
    wire: ForeignStanding,
) -> Result<ClusterCommandCommand, Skip> {
    let source = source_class(fact.source, &settings.forwarding)?;
    if source == SourceClass::ForeignMaster && !wire.forwards {
        return Err(Skip::Wire);
    }
    let action = (!fact.kept).then(|| fact.action(settings.send_all_lamps, parts)).flatten().ok_or(Skip::NotSent)?;
    let chain_depth = if source == SourceClass::Rules { fact.chain_depth } else { CHAIN_ROOT_DEPTH };
    Ok(ClusterCommandCommand { action, source, hold_hcl: fact.hold_hcl, chain_depth })
}
