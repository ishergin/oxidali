use dali2rust_bus::{publish_or_drop, BusChannel};
use dali2rust_contracts::msg::{
    BusCommandPayload, ClusterLightVerb, DaliDimCommand, DaliStepCommand, KeyAddress, RoomVerb, StepKind,
};
use dali2rust_domain::dali::dev103::ButtonEvent;

use super::{scope_of, Executor, Seen, READ_LATER_MS};
use crate::runtime::holds::{Dim, DimStep, Repeat};
use crate::runtime::passes::Way;

impl Executor {
    pub(super) fn hold(&mut self, key: KeyAddress, verb: RoomVerb, made: ButtonEvent, seen: &Seen) {
        let repeat = if made == ButtonEvent::LongPressRepeat { self.holds.repeat(&key, seen.now_ms) } else { Repeat::NotHeld };
        match (made, repeat) {
            (ButtonEvent::LongPressStop, _) => self.holds.let_go(&key),
            (_, Repeat::PutAside) => {}
            (_, Repeat::Held) => self.keep_dimming(&key, seen),
            (_, Repeat::NotHeld) => self.start_dimming(key, verb, seen),
        }
    }

    fn start_dimming(&mut self, key: KeyAddress, verb: RoomVerb, seen: &Seen) {
        self.holds.begin((key, seen.room), verb, seen.is_lit(), seen.now_ms);
        if verb == RoomVerb::DimAlternate && !seen.is_lit() {
            self.passes.begin(seen.room, (Way::On, None), self.lit_up(verb, seen), seen.now_ms);
        }
        if self.passes.running(seen.room) == Some(Way::On) {
            self.passes.hurry(seen.room);
            return;
        }
        self.passes.stop(seen.room);
        if verb == RoomVerb::DimUp && !seen.is_lit() {
            let column = self.column(&seen.light, seen.room, verb);
            self.holds.tell(&key, DimStep::OutOfTheDark, &seen.light.targets_of(column), seen.now_ms);
            return;
        }
        self.keep_dimming(&key, seen);
    }

    fn keep_dimming(&mut self, key: &KeyAddress, seen: &Seen) {
        self.holds.dim(key, &seen.light.lit_targets(&seen.sight), seen.now_ms);
    }

    pub(super) fn send_dim(&mut self, dim: &Dim, now_ms: u64) {
        let Some(command) = self.dimmed(dim) else { return };
        if matches!(dim.step, DimStep::By(_)) {
            publish_or_drop(&self.publisher, BusChannel::Commands, self.frame(None, command), "rooms-dim");
        } else if self.require(command) {
            let (lights, fade_ms) = self.lights_of(dim.target);
            self.asked.note(lights, true, now_ms + u64::from(fade_ms) + READ_LATER_MS);
        }
    }

    fn dimmed(&self, dim: &Dim) -> Option<BusCommandPayload> {
        let Some((registry_adapter_id, scope, virtual_lamp_id, group_id)) = scope_of(dim.target) else {
            let transition = match dim.step {
                DimStep::By(direction) => direction.transition(),
                DimStep::OutOfTheDark => StepKind::OnAndUp.transition(),
            };
            return self.told_to_a_channel(dim.target, ClusterLightVerb::Transition(transition), None);
        };
        let (short_address, hold_hcl) = (0, true);
        Some(match dim.step {
            DimStep::By(direction) => {
                DaliDimCommand { registry_adapter_id, scope, virtual_lamp_id, short_address, group_id, direction, hold_hcl }.into()
            }
            DimStep::OutOfTheDark => {
                let step = StepKind::OnAndUp;
                DaliStepCommand { registry_adapter_id, scope, virtual_lamp_id, short_address, group_id, step, hold_hcl }.into()
            }
        })
    }
}
