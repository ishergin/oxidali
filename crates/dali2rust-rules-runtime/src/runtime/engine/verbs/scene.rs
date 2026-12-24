use dali2rust_rules_model::limits::MAX_SCENE;
use dali2rust_rules_model::{SceneAction, ValueExpr};

use super::{in_range, Acted};
use crate::runtime::engine::eval::Unevaluable;
use crate::runtime::engine::exec::{ExecEnv, Job};
use crate::runtime::engine::outcome::Effect;

pub(super) fn act(env: &mut ExecEnv<'_>, job: &Job, action: &SceneAction) -> Acted {
    let hold_hcl = job.hold_hcl;
    Ok(Some(match action {
        SceneAction::Recall { scene, target } => {
            Effect::SceneRecall { scene: number(env, job, scene)?, target: *target, hold_hcl }
        }
        SceneAction::Apply { scene } => Effect::SceneApply { scene: number(env, job, scene)?, hold_hcl },
        SceneAction::Cycle { scenes, target } => {
            Effect::SceneRecall { scene: next_of(env, job, scenes)?, target: *target, hold_hcl }
        }
    }))
}

fn number(env: &ExecEnv<'_>, job: &Job, scene: &ValueExpr) -> Result<u8, Unevaluable> {
    in_range(env.value(job, scene)?, MAX_SCENE)
}

fn next_of(env: &mut ExecEnv<'_>, job: &Job, scenes: &[u8]) -> Result<u8, Unevaluable> {
    let held = env.vol.cycle_pos.get(&job.rule).copied().unwrap_or(0);
    let at = held.checked_rem(scenes.len()).ok_or(Unevaluable)?;
    if !job.cause.is_dry() {
        env.vol.cycle_pos.insert(job.rule.clone(), (at + 1) % scenes.len());
    }
    Ok(scenes[at])
}
