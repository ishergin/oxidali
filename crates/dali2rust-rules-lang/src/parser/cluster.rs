use crate::cursor::Cursor;
use crate::lexer::{Pos, TokenKind};
use crate::parser::action_light::light_call;
use crate::parser::condition::{
    input_condition_tail, lamp_condition_tail, InputConditionTail, LampConditionTail,
};
use crate::parser::refs::{input_type_value, put_scope, read_scope_word, scope_only_where_read, ScopeAt};
use crate::parser::trigger::{
    group_aggregate, input_tail, lamp_tail, require_instance, InputTail, LampTail,
};
use dali2rust_rules_model::limits::{
    MAX_CLUSTER_ADAPTER, MAX_CLUSTER_NODE, MAX_CLUSTER_RECORD_NUMBER, MAX_INSTANCE_GROUP,
    MAX_INSTANCE_NUMBER, MAX_LAMP_ID, MAX_SHORT_ADDRESS,
};
use dali2rust_rules_model::{
    Action, ActionKind, ClusterChannelRef, ClusterInputRef, ClusterInputSelector, ClusterLampRef,
    ClusterLightAction, ClusterLightTarget, ClusterSceneAction, ClusterSceneRef, CompileError,
    Condition, ConditionKind, InputGroupSelector, InputRef, InputSelector, ReadScope, Trigger, TriggerKind,
};

pub const PARSED_CLUSTER_TRIGGER_KINDS: &[TriggerKind] = &[
    TriggerKind::ClusterLampTurns,
    TriggerKind::ClusterLampLevelCross,
    TriggerKind::ClusterChannelBecomes,
    TriggerKind::ClusterSceneRecalled,
    TriggerKind::ClusterInputEvent,
    TriggerKind::ClusterInputOccupancy,
    TriggerKind::ClusterInputLightCross,
    TriggerKind::ClusterInputPositionChange,
];

pub const PARSED_CLUSTER_CONDITION_KINDS: &[ConditionKind] = &[
    ConditionKind::ClusterLampIs,
    ConditionKind::ClusterLampLevel,
    ConditionKind::ClusterLampCct,
    ConditionKind::ClusterChannelState,
    ConditionKind::ClusterInputOccupied,
    ConditionKind::ClusterInputLight,
];

pub const PARSED_CLUSTER_ACTION_KINDS: &[ActionKind] = &[
    ActionKind::ClusterSceneRecall,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Lamp,
    Channel,
    Scene,
    Input,
}

struct Form {
    call: &'static str,
    usage: &'static str,
    slots: &'static [(&'static str, u8)],
    named: &'static [&'static str],
    scoped: bool,
}

const LAMP: Form = Form {
    call: "cluster.lamp",
    usage: "cluster.lamp(node, lamp[, adapter=N])",
    slots: &[("node", MAX_CLUSTER_NODE), ("lamp", MAX_LAMP_ID)],
    named: &["adapter"],
    scoped: false,
};

const CHANNEL: Form = Form {
    call: "cluster.channel",
    usage: "cluster.channel(channel[, reachable])",
    slots: &[("channel", MAX_CLUSTER_RECORD_NUMBER)],
    named: &[],
    scoped: true,
};

const SCENE: Form = Form {
    call: "cluster.scene",
    usage: "cluster.scene(scene)",
    slots: &[("scene", MAX_CLUSTER_RECORD_NUMBER)],
    named: &[],
    scoped: false,
};

const INPUT: Form = Form {
    call: "cluster.input",
    usage: "cluster.input(node, device, instance[, adapter=N]) or cluster.input(node, group=G[, type=T][, adapter=N])",
    slots: &[("node", MAX_CLUSTER_NODE), ("device", MAX_SHORT_ADDRESS), ("instance", MAX_INSTANCE_NUMBER)],
    named: &["adapter", "dev", "inst", "group", "type"],
    scoped: false,
};

#[derive(Default)]
struct Address {
    numbers: Vec<(i64, Pos)>,
    adapter: Option<u8>,
    dev: Option<(i64, Pos)>,
    inst: Option<(i64, Pos)>,
    group: Option<(i64, Pos)>,
    instance_type: Option<(u8, Pos)>,
    named_seen: bool,
    scope: ScopeAt,
}

fn target(c: &mut Cursor<'_>) -> Result<(Target, Pos), CompileError> {
    c.expect(
        &TokenKind::Dot,
        "`.` and a cluster target: cluster.lamp(…), cluster.channel(…), cluster.scene(…) or cluster.input(…)",
    )?;
    let (word, pos) = c.expect_ident("lamp, channel, scene or input after `cluster.`")?;
    let target = match word.as_str() {
        "lamp" => Target::Lamp,
        "channel" => Target::Channel,
        "scene" => Target::Scene,
        "input" => Target::Input,
        _ => return Err(pos.err(format!(
            "unknown cluster target \"{word}\": cluster.lamp(…), cluster.channel(…), cluster.scene(…) or cluster.input(…)"
        ))),
    };
    Ok((target, pos))
}

fn number(c: &mut Cursor<'_>, form: &Form) -> Result<(i64, Pos), CompileError> {
    let pos = c.here();
    match c.peek().map(|t| &t.kind) {
        Some(TokenKind::Int(_)) => c.expect_int("number"),
        Some(TokenKind::Decimal1e4(_)) => Err(pos.err(format!(
            "write a cluster address as separate numbers, {}: a dotted `1.6` reads as one decimal number",
            form.usage
        ))),
        Some(TokenKind::Str(_)) => Err(pos.err(format!(
            "{} takes numbers, not names: another node may rename its lamps and devices without this node knowing; write {}",
            form.call, form.usage
        ))),
        _ => Err(pos.err(format!("expected a number in {}", form.usage))),
    }
}

fn in_range(value: i64, pos: Pos, what: &str, max: u8) -> Result<u8, CompileError> {
    u8::try_from(value)
        .ok()
        .filter(|v| *v <= max)
        .ok_or_else(|| pos.err(format!("{what} must be 0..={max}, got {value}")))
}

fn once<T>(slot: &mut Option<T>, value: T, key: &str, pos: Pos) -> Result<(), CompileError> {
    if slot.is_some() {
        return Err(pos.err(format!("{key} given twice")));
    }
    *slot = Some(value);
    Ok(())
}

fn named_arg(c: &mut Cursor<'_>, form: &Form, key: &str, pos: Pos, a: &mut Address) -> Result<(), CompileError> {
    if !form.named.contains(&key) {
        return Err(pos.err(format!("unknown {} argument \"{key}\": write {}", form.call, form.usage)));
    }
    match key {
        "adapter" => {
            let (value, at) = number(c, form)?;
            once(&mut a.adapter, in_range(value, at, "adapter", MAX_CLUSTER_ADAPTER)?, key, pos)
        }
        "type" => {
            let at = c.here();
            once(&mut a.instance_type, (input_type_value(c)?, at), key, pos)
        }
        "dev" => once(&mut a.dev, number(c, form)?, key, pos),
        "inst" => once(&mut a.inst, number(c, form)?, key, pos),
        _ => once(&mut a.group, number(c, form)?, key, pos),
    }
}

fn one_arg(c: &mut Cursor<'_>, form: &Form, a: &mut Address) -> Result<(), CompileError> {
    let named_key = match (c.peek().map(|t| &t.kind), c.peek_second().map(|t| &t.kind)) {
        (Some(TokenKind::Ident(key)), Some(TokenKind::Assign)) => Some(key.clone()),
        _ => None,
    };
    let Some(key) = named_key else {
        if form.scoped && matches!(c.peek().map(|t| &t.kind), Some(TokenKind::Ident(_))) {
            if a.numbers.is_empty() {
                return Err(c.err_here(format!("write the number before the reading: {}", form.usage)));
            }
            return put_scope(&mut a.scope, channel_scope(c)?);
        }
        if a.named_seen {
            return Err(c.err_here(format!("write the numbers before the named arguments: {}", form.usage)));
        }
        let arg = number(c, form)?;
        a.numbers.push(arg);
        return Ok(());
    };
    a.named_seen = true;
    let pos = c.here();
    c.advance();
    c.advance();
    named_arg(c, form, &key, pos, a)
}

fn address(c: &mut Cursor<'_>, form: &Form) -> Result<(Address, Pos), CompileError> {
    c.expect(&TokenKind::LParen, &format!("`(` after {}", form.call))?;
    let mut a = Address::default();
    if !matches!(c.peek().map(|t| &t.kind), Some(TokenKind::RParen)) {
        loop {
            one_arg(c, form, &mut a)?;
            if !c.accept(&TokenKind::Comma) {
                break;
            }
        }
    }
    let close = c.expect(&TokenKind::RParen, "`)`")?;
    Ok((a, close))
}

fn take_slots(form: &Form, numbers: &[(i64, Pos)], close: Pos) -> Result<Vec<u8>, CompileError> {
    if let Some((_, pos)) = numbers.get(form.slots.len()) {
        return Err(pos.err(format!(
            "{} takes {} number(s); write {}",
            form.call,
            form.slots.len(),
            form.usage
        )));
    }
    if numbers.len() < form.slots.len() {
        let missing = form.slots[numbers.len()].0;
        return Err(close.err(format!("{} needs its {missing}: write {}", form.call, form.usage)));
    }
    numbers
        .iter()
        .zip(form.slots)
        .map(|((value, pos), (what, max))| in_range(*value, *pos, what, *max))
        .collect()
}

fn lamp_ref(c: &mut Cursor<'_>) -> Result<ClusterLampRef, CompileError> {
    let (a, close) = address(c, &LAMP)?;
    let slots = take_slots(&LAMP, &a.numbers, close)?;
    ClusterLampRef::new(slots[0], a.adapter.unwrap_or(0), slots[1])
        .ok_or_else(|| close.err(format!("address out of range: write {}", LAMP.usage)))
}

fn record_number(c: &mut Cursor<'_>, form: &Form) -> Result<(u8, Pos, ScopeAt), CompileError> {
    let (a, close) = address(c, form)?;
    let slots = take_slots(form, &a.numbers, close)?;
    Ok((slots[0], close, a.scope))
}

const CHANNEL_SCOPES: &str = "cluster or reachable";

fn channel_scope(c: &mut Cursor<'_>) -> Result<(ReadScope, Pos), CompileError> {
    match read_scope_word(c, CHANNEL_SCOPES)? {
        (ReadScope::Local, pos) => Err(pos.err(
            "a cluster channel has no local reading: this node's own part is read as group(n, local)",
        )),
        scope => Ok(scope),
    }
}

fn channel_args(c: &mut Cursor<'_>) -> Result<(ClusterChannelRef, ScopeAt), CompileError> {
    let (number, close, scope) = record_number(c, &CHANNEL)?;
    let channel = ClusterChannelRef::new(number).ok_or_else(|| close.err(format!("write {}", CHANNEL.usage)))?;
    Ok((channel, scope))
}

fn channel_ref(c: &mut Cursor<'_>) -> Result<ClusterChannelRef, CompileError> {
    match channel_args(c)? {
        (_, Some((_, pos))) => Err(scope_only_where_read("a channel", pos)),
        (channel, None) => Ok(channel),
    }
}

fn channel_read(c: &mut Cursor<'_>) -> Result<(ClusterChannelRef, ReadScope), CompileError> {
    let (channel, scope) = channel_args(c)?;
    Ok((channel, scope.map_or(ReadScope::Cluster, |(scope, _)| scope)))
}

fn scene_ref(c: &mut Cursor<'_>) -> Result<ClusterSceneRef, CompileError> {
    let (number, close, _) = record_number(c, &SCENE)?;
    ClusterSceneRef::new(number).ok_or_else(|| close.err(format!("write {}", SCENE.usage)))
}

fn instance_numbers(a: &Address, close: Pos) -> Result<Vec<(i64, Pos)>, CompileError> {
    let Some(node) = a.numbers.first() else {
        return Err(close.err(format!("{} needs its node: write {}", INPUT.call, INPUT.usage)));
    };
    let mut numbers = vec![*node];
    for (index, named) in [(1, a.dev), (2, a.inst)] {
        let arg = match (a.numbers.get(index), named) {
            (Some(_), Some((_, pos))) => {
                let what = INPUT.slots[index].0;
                return Err(pos.err(format!("{what} given twice: write {}", INPUT.usage)));
            }
            (Some(arg), None) => *arg,
            (None, Some(arg)) => arg,
            (None, None) => break,
        };
        numbers.push(arg);
    }
    numbers.extend(a.numbers.iter().skip(INPUT.slots.len()).copied());
    Ok(numbers)
}

fn instance_selector(a: &Address, close: Pos) -> Result<(u8, InputSelector), CompileError> {
    if let Some((_, pos)) = a.instance_type {
        return Err(pos.err("type=… narrows group addressing only: write cluster.input(node, group=G, type=T)"));
    }
    let slots = take_slots(&INPUT, &instance_numbers(a, close)?, close)?;
    let input = InputRef {
        adapter_id: a.adapter.unwrap_or(0),
        device_short_address: slots[1],
        instance_number: slots[2],
    };
    Ok((slots[0], InputSelector::Instance(input)))
}

fn group_selector(a: &Address, group: (i64, Pos), close: Pos) -> Result<(u8, InputSelector), CompileError> {
    if a.numbers.len() > 1 || a.dev.is_some() || a.inst.is_some() {
        return Err(group.1.err("group addressing excludes device and instance: write cluster.input(node, group=G[, type=T][, adapter=N])"));
    }
    let Some((node, pos)) = a.numbers.first() else {
        return Err(close.err(format!("{} needs its node: write {}", INPUT.call, INPUT.usage)));
    };
    let selector = InputSelector::Group(InputGroupSelector {
        adapter_id: a.adapter.unwrap_or(0),
        instance_group: in_range(group.0, group.1, "group", MAX_INSTANCE_GROUP)?,
        instance_type: a.instance_type.map(|(t, _)| t),
    });
    Ok((in_range(*node, *pos, "node", MAX_CLUSTER_NODE)?, selector))
}

fn input_selector(c: &mut Cursor<'_>) -> Result<ClusterInputSelector, CompileError> {
    let (a, close) = address(c, &INPUT)?;
    let (node, source) = match a.group {
        Some(group) => group_selector(&a, group, close)?,
        None => instance_selector(&a, close)?,
    };
    ClusterInputSelector::new(node, source)
        .ok_or_else(|| close.err(format!("address out of range: write {}", INPUT.usage)))
}

pub fn trigger(c: &mut Cursor<'_>) -> Result<Trigger, CompileError> {
    match target(c)?.0 {
        Target::Lamp => {
            let lamp = lamp_ref(c)?;
            Ok(match lamp_tail(c)? {
                LampTail::Turns(to) => Trigger::ClusterLampTurns { lamp, to },
                LampTail::Crosses(direction, threshold) => {
                    Trigger::ClusterLampLevelCross { lamp, direction, threshold }
                }
            })
        }
        Target::Channel => {
            let (channel, reads) = channel_read(c)?;
            c.expect_kw("becomes")?;
            Ok(Trigger::ClusterChannelBecomes { channel, becomes: group_aggregate(c)?, reads })
        }
        Target::Scene => {
            let scene = scene_ref(c)?;
            c.expect_kw("recalled")?;
            Ok(Trigger::ClusterSceneRecalled { scene })
        }
        Target::Input => input_trigger(c),
    }
}

fn instance_of(source: ClusterInputSelector, pos: Pos) -> Result<ClusterInputRef, CompileError> {
    let input = require_instance(source.source(), pos)?;
    ClusterInputRef::new(source.node(), input)
        .ok_or_else(|| pos.err(format!("address out of range: write {}", INPUT.usage)))
}

fn input_trigger(c: &mut Cursor<'_>) -> Result<Trigger, CompileError> {
    if c.peek_kw("device") {
        return Err(c.err_here(
            "a device's own events (power cycled, manual config changed) stay on its node; \
             cluster.input(node, device, instance) is heard by its instance events",
        ));
    }
    let pos = c.here();
    let source = input_selector(c)?;
    Ok(match input_tail(c)? {
        InputTail::Event(event) => Trigger::ClusterInputEvent { source, event },
        InputTail::Occupancy(becomes) => {
            Trigger::ClusterInputOccupancy { source: instance_of(source, pos)?, becomes }
        }
        InputTail::LightCross(direction, threshold) => Trigger::ClusterInputLightCross {
            source: instance_of(source, pos)?,
            direction,
            threshold,
        },
        InputTail::PositionChange => {
            Trigger::ClusterInputPositionChange { source: instance_of(source, pos)? }
        }
    })
}

pub fn condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let (target, at) = target(c)?;
    match target {
        Target::Lamp => {
            let lamp = lamp_ref(c)?;
            Ok(match lamp_condition_tail(c)? {
                LampConditionTail::Is(on) => Condition::ClusterLampIs { lamp, on },
                LampConditionTail::Level(cmp, value) => Condition::ClusterLampLevel { lamp, cmp, value },
                LampConditionTail::Cct(cmp, value) => Condition::ClusterLampCct { lamp, cmp, value },
            })
        }
        Target::Channel => {
            let (channel, reads) = channel_read(c)?;
            Ok(Condition::ClusterChannelState { channel, state: group_aggregate(c)?, reads })
        }
        Target::Scene => Err(at.err("cluster.scene(…) is not a condition: a scene has no state to test")),
        Target::Input => {
            let pos = c.here();
            let input = instance_of(input_selector(c)?, pos)?;
            Ok(match input_condition_tail(c)? {
                InputConditionTail::Occupied(occupied) => Condition::ClusterInputOccupied { input, occupied },
                InputConditionTail::Light(above, threshold) => {
                    Condition::ClusterInputLight { input, above, threshold }
                }
            })
        }
    }
}

pub(crate) fn light_target(c: &mut Cursor<'_>) -> Result<ClusterLightTarget, CompileError> {
    let (target, at) = target(c)?;
    match target {
        Target::Lamp => lamp_ref(c).map(ClusterLightTarget::Lamp),
        Target::Channel => channel_ref(c).map(ClusterLightTarget::Channel),
        Target::Scene | Target::Input => Err(at.err("only cluster.lamp(…) and cluster.channel(…) are on or off")),
    }
}

pub fn action(c: &mut Cursor<'_>) -> Result<Action, CompileError> {
    let (target, at) = target(c)?;
    let light = match target {
        Target::Lamp => ClusterLightTarget::Lamp(lamp_ref(c)?),
        Target::Channel => ClusterLightTarget::Channel(channel_ref(c)?),
        Target::Scene => return scene_action(c),
        Target::Input => {
            return Err(at.err(
                "cluster.input(…) has no actions: feedback, cancel_hold and catch_movement \
                 address the device on its own node's wire",
            ))
        }
    };
    let (op, hold_hcl) = light_call(c, matches!(light, ClusterLightTarget::Lamp(_)))?;
    Ok(Action::ClusterLight(ClusterLightAction { op, target: light, hold_hcl }))
}

fn scene_action(c: &mut Cursor<'_>) -> Result<Action, CompileError> {
    let scene = scene_ref(c)?;
    c.expect(&TokenKind::Dot, "`.recall`")?;
    let (verb, pos) = c.expect_ident("recall")?;
    if verb != "recall" {
        return Err(pos.err(format!(
            "a cluster scene is recalled, never \"{verb}\": write cluster.scene(n).recall() or .recall(cluster.channel(c))"
        )));
    }
    c.expect(&TokenKind::LParen, "`(`")?;
    let channel = if c.accept(&TokenKind::RParen) {
        None
    } else {
        Some(recall_scope(c)?)
    };
    Ok(Action::ClusterScene(ClusterSceneAction::Recall { scene, channel }))
}

fn recall_scope(c: &mut Cursor<'_>) -> Result<ClusterChannelRef, CompileError> {
    let pos = c.here();
    let scoped = c.accept_kw("cluster") && matches!(target(c)?.0, Target::Channel);
    if !scoped {
        return Err(pos.err("a cluster scene is recalled on its whole node set or on one channel: write .recall() or .recall(cluster.channel(c))"));
    }
    let channel = channel_ref(c)?;
    c.expect(&TokenKind::RParen, "`)`")?;
    Ok(channel)
}
