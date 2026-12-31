use dali2rust_rules_model::LightTarget;

use super::ask::touches;
use super::chain::CHAIN_WINDOW_MS;
use super::outcome::Effect;
use super::world::WorldSnapshot;

const MAX_OWN_COMMANDS: usize = 32;

#[derive(Debug)]
enum Reach {
    Target(LightTarget),
    Unnamed,
}

#[derive(Debug)]
struct Commanded {
    rule: String,
    reach: Reach,
    at_ms: u64,
}

#[derive(Debug, Default)]
pub(crate) struct OwnLight(Vec<Commanded>);

impl OwnLight {
    pub fn note(&mut self, rule: &str, effect: &Effect, now_ms: u64) {
        let Some(reach) = reach_of(effect) else {
            return;
        };
        self.0.retain(|known| now_ms.saturating_sub(known.at_ms) <= CHAIN_WINDOW_MS);
        if self.0.len() >= MAX_OWN_COMMANDS {
            self.0.remove(0);
        }
        self.0.push(Commanded { rule: rule.to_owned(), reach, at_ms: now_ms });
    }

    pub fn commanded(&self, world: &WorldSnapshot, rule: &str, (adapter_id, lamp_id): (u8, u8)) -> bool {
        self.0.iter().any(|known| {
            let reaches = match &known.reach {
                Reach::Target(target) => touches(world, target, adapter_id, lamp_id),
                Reach::Unnamed => true,
            };
            known.rule == rule && reaches && world.now_ms.saturating_sub(known.at_ms) <= CHAIN_WINDOW_MS
        })
    }
}

fn reach_of(effect: &Effect) -> Option<Reach> {
    match effect {
        Effect::Light { target, .. } | Effect::SceneRecall { target: Some(target), .. } => Some(Reach::Target(*target)),
        Effect::SceneRecall { target: None, .. }
        | Effect::SceneApply { .. }
        | Effect::ClusterLight { .. }
        | Effect::ClusterScene { .. }
        | Effect::RoomLight { .. }
        | Effect::MasterSwitch { .. } => Some(Reach::Unnamed),
        _ => None,
    }
}
