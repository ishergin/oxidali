use dali2rust_button_record::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonMode {
    EventsOnly,
    Spare,
    Autonomous,
}

impl ButtonMode {
    pub const ALL: [Self; 3] = [Self::EventsOnly, Self::Spare, Self::Autonomous];

    #[must_use]
    pub fn of(acts: Option<bool>, settings: &Settings) -> Option<Self> {
        Some(match (acts?, settings.asks_nobody()) {
            (false, _) => Self::EventsOnly,
            (true, true) => Self::Autonomous,
            (true, false) => Self::Spare,
        })
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::EventsOnly => "events_only",
            Self::Spare => "spare",
            Self::Autonomous => "autonomous",
        }
    }

    #[must_use]
    pub const fn acts(self) -> bool {
        !matches!(self, Self::EventsOnly)
    }
}

#[must_use]
pub fn has_own_actions(settings: &Settings) -> bool {
    settings.actions().next().is_some()
}

#[must_use]
pub fn may_act_itself(acts: Option<bool>, settings: &Settings) -> bool {
    acts != Some(false) && settings.asks_nobody()
}

#[must_use]
pub fn group_to_write(held: &Settings, asked: Option<ButtonMode>, controllers: Option<u8>) -> Option<u8> {
    match asked {
        Some(ButtonMode::Autonomous) => None,
        Some(ButtonMode::Spare) => controllers,
        Some(ButtonMode::EventsOnly) | None => controllers.filter(|_| !held.asks_nobody()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoMode {
    NoControllersGroup,
    NoOwnAction,
}

pub fn check_mode(
    (acts, held): (Option<bool>, &Settings),
    asked: Option<ButtonMode>,
    wanted: &Settings,
) -> Result<(), NoMode> {
    let kept = may_act_itself(acts, held).then_some(ButtonMode::Autonomous);
    let needs_a_group = match asked.or(kept) {
        Some(ButtonMode::Autonomous) if !has_own_actions(wanted) => return Err(NoMode::NoOwnAction),
        Some(ButtonMode::Autonomous) => false,
        Some(ButtonMode::Spare) => true,
        Some(ButtonMode::EventsOnly) | None => has_own_actions(wanted) && !held.asks_nobody(),
    };
    if needs_a_group && wanted.controllers_group().is_none() { Err(NoMode::NoControllersGroup) } else { Ok(()) }
}

#[cfg(test)]
mod tests;
