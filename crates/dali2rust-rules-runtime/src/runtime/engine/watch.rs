use dali2rust_rules_model::{ReadScope, RuleSet, Trigger};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClusterWatch {
    pub lamps: Vec<(u8, u8, u8)>,
    pub channels: Vec<(u8, ReadScope)>,
    pub groups: Vec<(u8, u16, ReadScope)>,
}

fn add<T: PartialEq>(list: &mut Vec<T>, key: T) {
    if !list.contains(&key) {
        list.push(key);
    }
}

impl ClusterWatch {
    #[must_use]
    pub fn of(rules: Option<&RuleSet>) -> ClusterWatch {
        let mut watch = ClusterWatch::default();
        let triggers = rules.iter().flat_map(|set| set.rules.iter()).flat_map(|rule| rule.triggers.iter());
        for trigger in triggers {
            watch.note(trigger);
        }
        watch
    }

    fn note(&mut self, trigger: &Trigger) {
        match trigger {
            Trigger::ClusterLampTurns { lamp, .. } | Trigger::ClusterLampLevelCross { lamp, .. } => {
                let at = lamp.lamp();
                add(&mut self.lamps, (lamp.node(), at.adapter_id, u8::try_from(at.id).unwrap_or(u8::MAX)));
            }
            Trigger::ClusterChannelBecomes { channel, reads, .. } => add(&mut self.channels, (channel.number(), *reads)),
            Trigger::GroupBecomes { group, reads, .. } if *reads != ReadScope::Local => {
                add(&mut self.groups, (group.adapter_id, group.id, *reads));
            }
            _ => {}
        }
    }
}
