mod cluster;
mod dim;
mod light;
mod scene;
mod state;

use dali2rust_rules_model::limits::MAX_INSTANCE_GROUP;
use dali2rust_rules_model::{Action, HclAction, InputAction, InputRef, RoomAction};

use super::eval::Unevaluable;
use super::exec::{ExecEnv, Job};
use super::outcome::{Effect, PartialReason};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    Unevaluable,
    Refused(PartialReason),
}

impl From<Unevaluable> for Stop {
    fn from(_: Unevaluable) -> Stop {
        Stop::Unevaluable
    }
}

impl From<PartialReason> for Stop {
    fn from(cause: PartialReason) -> Stop {
        Stop::Refused(cause)
    }
}

type Acted = Result<Option<Effect>, Stop>;

pub(crate) fn act(env: &mut ExecEnv<'_>, job: &mut Job, action: &Action) -> Acted {
    match action {
        Action::Light(light) => light::act(env, job, light),
        Action::ClusterLight(light) => cluster::light(env, job, light),
        Action::Scene(scene) => scene::act(env, job, scene),
        Action::ClusterScene(scene) => cluster::scene(env, job, scene),
        Action::Hcl(hcl) => Ok(Some(hcl_effect(hcl))),
        Action::Room(room) => Ok(Some(room_effect(room))),
        Action::Input(input) => input_effect(env, job, input),
        Action::Flow(flow) => state::timer(env, job, flow),
        Action::State(state) => state::act(env, job, state),
    }
}

fn room_effect(room: &RoomAction) -> Effect {
    match room {
        RoomAction::Light { room, verb } => Effect::RoomLight { room: room.clone(), verb: *verb },
        RoomAction::Night { verb, room } => Effect::NightTurn { verb: *verb, room: room.clone() },
        RoomAction::Master { master, verb } => Effect::MasterSwitch { master: master.clone(), verb: *verb },
    }
}

fn hcl_effect(hcl: &HclAction) -> Effect {
    match hcl {
        HclAction::Resume { target } => Effect::HclResume { target: *target },
        HclAction::Hold { target } => Effect::HclHold { target: *target },
        HclAction::Enable { schedule } => Effect::HclSchedule { schedule: schedule.clone(), enabled: true },
        HclAction::Disable { schedule } => Effect::HclSchedule { schedule: schedule.clone(), enabled: false },
    }
}

fn input_effect(env: &ExecEnv<'_>, job: &Job, input: &InputAction) -> Acted {
    let feedback = |input: &InputRef, on| Effect::InputFeedback { input: *input, on };
    Ok(Some(match input {
        InputAction::FeedbackOn { input } => feedback(input, true),
        InputAction::FeedbackOff { input } => feedback(input, false),
        InputAction::PanelSelect { adapter_id, group, selected } => {
            let selected = in_range(env.value(job, selected)?, MAX_INSTANCE_GROUP)?;
            Effect::PanelSelect { adapter_id: *adapter_id, group: *group, selected }
        }
        InputAction::CancelHold { input } => Effect::CancelHold { input: *input },
        InputAction::CatchMovement { input } => Effect::CatchMovement { input: *input },
    }))
}

fn in_range(value: i64, max: u8) -> Result<u8, Unevaluable> {
    u8::try_from(value).ok().filter(|value| *value <= max).ok_or(Unevaluable)
}
