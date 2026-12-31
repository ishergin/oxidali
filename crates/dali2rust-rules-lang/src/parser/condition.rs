use crate::cursor::Cursor;
use crate::lexer::TokenKind;
use crate::parser::expr;
use crate::parser::refs;
use crate::parser::timeval;
use crate::parser::trigger::{group_aggregate, quoted_ref};
use dali2rust_rules_model::limits::MAX_VAR_TEXT_BYTES;
use dali2rust_rules_model::{
    AskedTarget, Cmp, CompileError, Condition, ConditionKind, DurationMs, HclState, ValueExpr, VarOperand,
};

pub const PARSED_CONDITION_KINDS: &[ConditionKind] = &[
    ConditionKind::TimeInRange,
    ConditionKind::DayIn,
    ConditionKind::SunIs,
    ConditionKind::LampIs,
    ConditionKind::LampLevel,
    ConditionKind::LampCct,
    ConditionKind::GroupState,
    ConditionKind::BroadcastState,
    ConditionKind::InputOccupancy,
    ConditionKind::InputLight,
    ConditionKind::HclState,
    ConditionKind::DeviceOnline,
    ConditionKind::RuleEnabled,
    ConditionKind::LastFiredOlderThan,
    ConditionKind::TimerRunning,
    ConditionKind::ControllerActive,
    ConditionKind::VarCompare,
    ConditionKind::FirstKnownIs,
    ConditionKind::NightIs,
];

pub fn condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let (word, pos) = c.expect_ident("a condition")?;
    match word.as_str() {
        "time" => time_condition(c),
        "day" => day_condition(c),
        "sun" => sun_condition(c),
        "lamp" => lamp_condition(c),
        "group" => group_condition(c),
        "broadcast" => broadcast_condition(c),
        "input" => input_condition(c),
        "hcl" => hcl_condition(c),
        "device" => device_condition(c),
        "rule" => rule_condition(c),
        "last_fired" => last_fired_condition(c),
        "timer" => timer_condition(c),
        "controller" => controller_condition(c),
        "var" => var_condition(c),
        "first_known" => first_known_condition(c),
        "night" => night_condition(c),
        "cluster" => crate::parser::cluster::condition(c),
        _ => Err(pos.err(format!("unknown condition \"{word}\""))),
    }
}

fn time_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    c.expect_kw("in")?;
    let start = timeval::time_bound(c)?;
    c.expect(&TokenKind::DotDot, "`..` between time bounds")?;
    let end = timeval::time_bound(c)?;
    Ok(Condition::TimeInRange { start, end })
}

fn day_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    c.expect_kw("in")?;
    Ok(Condition::DayIn { days: timeval::day_set(c)? })
}

fn sun_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    c.expect_kw("is")?;
    let (word, pos) = c.expect_ident("up or down")?;
    match word.as_str() {
        "up" => Ok(Condition::SunIs { up: true }),
        "down" => Ok(Condition::SunIs { up: false }),
        _ => Err(pos.err(format!("expected up or down, got \"{word}\""))),
    }
}

fn night_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    c.expect_kw("is")?;
    let on = on_or_off(c)?;
    Ok(Condition::NightIs { on, room: refs::in_a_room(c)? })
}

fn on_or_off(c: &mut Cursor<'_>) -> Result<bool, CompileError> {
    let (word, pos) = c.expect_ident("on or off")?;
    match word.as_str() {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(pos.err(format!("expected on or off, got \"{word}\""))),
    }
}

fn lamp_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let lamp = refs::lamp_ref(c)?;
    Ok(match lamp_condition_tail(c)? {
        LampConditionTail::Is(on) => Condition::LampIs { lamp, on },
        LampConditionTail::Level(cmp, value) => Condition::LampLevel { lamp, cmp, value },
        LampConditionTail::Cct(cmp, value) => Condition::LampCct { lamp, cmp, value },
    })
}

pub(crate) enum LampConditionTail {
    Is(bool),
    Level(Cmp, ValueExpr),
    Cct(Cmp, ValueExpr),
}

pub(crate) fn lamp_condition_tail(c: &mut Cursor<'_>) -> Result<LampConditionTail, CompileError> {
    if c.accept_kw("is") {
        return on_or_off(c).map(LampConditionTail::Is);
    }
    c.expect(&TokenKind::Dot, "`is` or a lamp property")?;
    let (prop, pos) = c.expect_ident("level or cct")?;
    let cmp = comparison(c)?;
    let value = expr::value_expr(c)?;
    match prop.as_str() {
        "level" => Ok(LampConditionTail::Level(cmp, value)),
        "cct" => Ok(LampConditionTail::Cct(cmp, value)),
        _ => Err(pos.err(format!("unknown lamp property \"{prop}\" in a condition"))),
    }
}

fn first_known_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    c.expect(&TokenKind::LParen, "`(` and the targets to ask in turn")?;
    let mut targets = vec![asked_target(c)?];
    while c.accept(&TokenKind::Comma) {
        targets.push(asked_target(c)?);
    }
    c.expect(&TokenKind::RParen, "`)` after the targets")?;
    let at = c.here();
    match lamp_condition_tail(c)? {
        LampConditionTail::Is(on) => Ok(Condition::FirstKnownIs { targets, on }),
        _ => Err(at.err("first_known(…) is on or off: it has no level and no cct")),
    }
}

fn asked_target(c: &mut Cursor<'_>) -> Result<AskedTarget, CompileError> {
    if c.accept_kw("cluster") {
        return crate::parser::cluster::light_target(c).map(AskedTarget::Cluster);
    }
    refs::light_target(c).map(AskedTarget::Local)
}

fn group_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let (group, reads) = refs::group_read(c)?;
    let state = group_aggregate(c)?;
    Ok(Condition::GroupState { group, state, reads })
}

fn broadcast_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let adapter_id = c.resolver.primary_adapter();
    Ok(Condition::BroadcastState { adapter_id, state: group_aggregate(c)? })
}

fn input_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let input = refs::input_ref(c)?;
    Ok(match input_condition_tail(c)? {
        InputConditionTail::Occupied(occupied) => Condition::InputOccupancy { input, occupied },
        InputConditionTail::Light(above, threshold) => Condition::InputLight { input, above, threshold },
    })
}

pub(crate) enum InputConditionTail {
    Occupied(bool),
    Light(bool, ValueExpr),
}

pub(crate) fn input_condition_tail(c: &mut Cursor<'_>) -> Result<InputConditionTail, CompileError> {
    if c.accept_kw("is") {
        let (word, pos) = c.expect_ident("occupied or vacant")?;
        return match word.as_str() {
            "occupied" => Ok(InputConditionTail::Occupied(true)),
            "vacant" => Ok(InputConditionTail::Occupied(false)),
            _ => Err(pos.err(format!("expected occupied or vacant, got \"{word}\""))),
        };
    }
    c.expect(&TokenKind::Dot, "`is` or `.light`")?;
    c.expect_kw("light")?;
    let (word, pos) = c.expect_ident("above or below")?;
    let above = match word.as_str() {
        "above" => true,
        "below" => false,
        _ => return Err(pos.err(format!("expected above or below, got \"{word}\""))),
    };
    let threshold = expr::value_expr(c)?;
    Ok(InputConditionTail::Light(above, threshold))
}

fn hcl_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    c.expect_kw("is")?;
    let (word, pos) = c.expect_ident("enabled or overridden")?;
    let state = match word.as_str() {
        "enabled" => HclState::Enabled,
        "overridden" => HclState::Overridden,
        _ => return Err(pos.err(format!("expected enabled or overridden, got \"{word}\""))),
    };
    c.expect_kw("for")?;
    let target = refs::light_target(c)?;
    Ok(Condition::HclState { target, state })
}

fn device_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let device = refs::device_ref(c)?;
    c.expect_kw("is")?;
    c.expect_kw("online")?;
    Ok(Condition::DeviceOnline { device })
}

fn rule_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let rule = quoted_ref(c, "rule name")?;
    c.expect_kw("is")?;
    c.expect_kw("enabled")?;
    Ok(Condition::RuleEnabled { rule })
}

fn last_fired_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let rule = quoted_ref(c, "rule name")?;
    c.expect_kw("older")?;
    c.expect_kw("than")?;
    let (ms, _) = c.expect_duration("age")?;
    Ok(Condition::LastFiredOlderThan { rule, than_ms: DurationMs(ms) })
}

fn timer_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let timer = quoted_ref(c, "timer name")?;
    c.expect_kw("is")?;
    c.expect_kw("running")?;
    Ok(Condition::TimerRunning { timer })
}

fn controller_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    c.expect_kw("is")?;
    c.expect_kw("active")?;
    Ok(Condition::ControllerActive)
}

fn var_condition(c: &mut Cursor<'_>) -> Result<Condition, CompileError> {
    let name = quoted_ref(c, "var name")?;
    let cmp = comparison(c)?;
    let value = var_operand(c)?;
    Ok(Condition::VarCompare { name, cmp, value })
}

fn var_operand(c: &mut Cursor<'_>) -> Result<VarOperand, CompileError> {
    if let Some(TokenKind::Str(_)) = c.peek().map(|t| &t.kind) {
        let (text, pos) = c.expect_string("var value")?;
        if text.len() > MAX_VAR_TEXT_BYTES {
            return Err(pos.err(format!("var text exceeds {MAX_VAR_TEXT_BYTES} bytes")));
        }
        return Ok(VarOperand::Text(text));
    }
    Ok(VarOperand::Value(expr::value_expr(c)?))
}

pub(crate) fn comparison(c: &mut Cursor<'_>) -> Result<Cmp, CompileError> {
    let pos = c.here();
    let cmp = match c.peek().map(|t| &t.kind) {
        Some(TokenKind::EqEq) => Cmp::Eq,
        Some(TokenKind::Ne) => Cmp::Ne,
        Some(TokenKind::Ge) => Cmp::Ge,
        Some(TokenKind::Le) => Cmp::Le,
        Some(TokenKind::Gt) => Cmp::Gt,
        Some(TokenKind::Lt) => Cmp::Lt,
        _ => return Err(pos.err("expected a comparison (==, !=, >=, <=, >, <)")),
    };
    c.advance();
    Ok(cmp)
}
