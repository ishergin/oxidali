use std::collections::VecDeque;

use dali2rust_rules_model::limits::{MAX_BLOCK_CALL_DEPTH, MAX_REPEAT};
use dali2rust_rules_model::{Action, Condition, DefBlock, DurationMs, FlowAction};

const FLATTEN_STEP_CAP: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FlatStep {
    Prim(Action),
    Wait(u32),
    Branch {
        condition: Condition,
        then_len: usize,
        else_len: usize,
    },
    AfterSched { delay_ms: u32, body: Vec<FlatStep> },
    Fail,
}

#[derive(Clone, Copy, Default)]
struct FlattenCtx {
    call_depth: usize,
    in_repeat: bool,
    in_conditional: bool,
    in_after: bool,
}

pub(crate) fn flatten(actions: &[Action], blocks: &[DefBlock]) -> VecDeque<FlatStep> {
    let mut out = Vec::new();
    flatten_list(actions, blocks, &mut out, FlattenCtx::default());
    out.into()
}

fn flatten_list(actions: &[Action], blocks: &[DefBlock], out: &mut Vec<FlatStep>, ctx: FlattenCtx) {
    for action in actions {
        if out.len() >= FLATTEN_STEP_CAP {
            out.push(FlatStep::Fail);
            return;
        }
        flatten_action(action, blocks, out, ctx);
    }
}

fn flatten_action(action: &Action, blocks: &[DefBlock], out: &mut Vec<FlatStep>, ctx: FlattenCtx) {
    let Action::Flow(flow) = action else {
        out.push(FlatStep::Prim(action.clone()));
        return;
    };
    match flow {
        FlowAction::Wait { duration_ms } => out.push(FlatStep::Wait(duration_ms.0)),
        FlowAction::After { delay_ms, actions } => flatten_after(*delay_ms, actions, blocks, out, ctx),
        FlowAction::Call { block } => flatten_call(block, blocks, out, ctx),
        FlowAction::Repeat { count, actions } => flatten_repeat(*count, actions, blocks, out, ctx),
        FlowAction::Conditional {
            condition,
            then_actions,
            else_actions,
        } => flatten_branch(condition, then_actions, else_actions, blocks, out, ctx),
        _ => out.push(FlatStep::Prim(action.clone())),
    }
}

fn flatten_after(
    delay: DurationMs,
    actions: &[Action],
    blocks: &[DefBlock],
    out: &mut Vec<FlatStep>,
    ctx: FlattenCtx,
) {
    if ctx.in_after {
        out.push(FlatStep::Fail);
        return;
    }
    let mut body = Vec::new();
    flatten_list(actions, blocks, &mut body, FlattenCtx { in_after: true, ..ctx });
    out.push(FlatStep::AfterSched { delay_ms: delay.0, body });
}

fn flatten_call(block: &str, blocks: &[DefBlock], out: &mut Vec<FlatStep>, ctx: FlattenCtx) {
    let next_depth = ctx.call_depth + 1;
    let Some(def) = blocks.iter().find(|b| b.name == block) else {
        out.push(FlatStep::Fail);
        return;
    };
    if next_depth > MAX_BLOCK_CALL_DEPTH {
        out.push(FlatStep::Fail);
        return;
    }
    flatten_list(&def.actions, blocks, out, FlattenCtx { call_depth: next_depth, ..ctx });
}

fn flatten_repeat(
    count: u8,
    actions: &[Action],
    blocks: &[DefBlock],
    out: &mut Vec<FlatStep>,
    ctx: FlattenCtx,
) {
    if ctx.in_repeat || count == 0 || count > MAX_REPEAT {
        out.push(FlatStep::Fail);
        return;
    }
    let mut body = Vec::new();
    flatten_list(actions, blocks, &mut body, FlattenCtx { in_repeat: true, ..ctx });
    for _ in 0..count {
        if out.len() + body.len() > FLATTEN_STEP_CAP {
            out.push(FlatStep::Fail);
            return;
        }
        out.extend(body.iter().cloned());
    }
}

fn flatten_branch(
    condition: &Condition,
    then_actions: &[Action],
    else_actions: &[Action],
    blocks: &[DefBlock],
    out: &mut Vec<FlatStep>,
    ctx: FlattenCtx,
) {
    if ctx.in_conditional {
        out.push(FlatStep::Fail);
        return;
    }
    let node = out.len();
    out.push(FlatStep::Branch {
        condition: condition.clone(),
        then_len: 0,
        else_len: 0,
    });
    let nested = FlattenCtx { in_conditional: true, ..ctx };
    flatten_list(then_actions, blocks, out, nested);
    let then_len = out.len() - node - 1;
    flatten_list(else_actions, blocks, out, nested);
    let else_len = out.len() - node - 1 - then_len;
    if let Some(FlatStep::Branch {
        then_len: t,
        else_len: e,
        ..
    }) = out.get_mut(node)
    {
        *t = then_len;
        *e = else_len;
    }
}
