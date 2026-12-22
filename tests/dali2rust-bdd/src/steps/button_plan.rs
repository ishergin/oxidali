use dali2rust_button_record::{Condition, Gesture, NewAction, PortMode, SettingsWriter, Source, Step, Target};

#[derive(Debug, Clone)]
pub(super) struct Mapping {
    instance: u8,
    source: Source,
    repeats: bool,
    condition: Condition,
    lit: Vec<Step>,
    dark: Vec<Step>,
}

impl Mapping {
    pub(super) fn new(instance: u8, source: Source, condition: Condition, lit: &[Step], dark: &[Step]) -> Self {
        Self { instance, source, repeats: false, condition, lit: lit.to_vec(), dark: dark.to_vec() }
    }

    pub(super) fn repeating(self) -> Self {
        Self { repeats: true, ..self }
    }

    pub(super) fn toggle(instance: u8, lamps: Target) -> Self {
        let source = Source::Key(Gesture::Short);
        Self::new(instance, source, Condition::Lamp(lamps), &[Step::Off(lamps)], &[Step::Max(lamps)])
    }
}

#[derive(Debug, Clone)]
pub(super) struct Plan {
    pub(super) mode: PortMode,
    pub(super) indicators: bool,
    pub(super) group: Option<u8>,
    mappings: Vec<Mapping>,
}

impl Default for Plan {
    fn default() -> Self {
        Self { mode: PortMode::FourKeys, indicators: false, group: None, mappings: Vec::new() }
    }
}

impl Plan {
    pub(super) fn map(&mut self, mapping: Mapping) {
        self.mappings.push(mapping);
    }

    pub(super) fn record(&self) -> Vec<u8> {
        let mut writer = SettingsWriter::new(self.mode).indicators(self.indicators).controllers_group(self.group);
        for Mapping { instance, source, repeats, condition, lit, dark } in &self.mappings {
            let (instance, source, repeats, condition) = (*instance, *source, *repeats, *condition);
            writer.action(&NewAction { instance, source, repeats, condition, lit, dark }).expect("the record has room");
        }
        let mut bytes = writer.finish().expect("a valid record").bytes().to_vec();
        bytes.truncate(bytes.iter().rposition(|&byte| byte != 0).map_or(0, |last| last + 1));
        bytes
    }
}
