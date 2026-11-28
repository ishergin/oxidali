#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClusterFace {
    #[default]
    Off,
    Pending,
    Publishing,
    Elsewhere { node: u8 },
    Conflict { node: u8 },
    Silent { node: u8 },
}

impl ClusterFace {
    #[must_use]
    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Pending => "pending",
            Self::Publishing => "publishing",
            Self::Elsewhere { .. } => "another_node_publishes",
            Self::Conflict { .. } => "conflict",
            Self::Silent { .. } => "face_silent",
        }
    }

    #[must_use]
    pub const fn node(self) -> Option<u8> {
        match self {
            Self::Elsewhere { node } | Self::Conflict { node } | Self::Silent { node } => Some(node),
            Self::Off | Self::Pending | Self::Publishing => None,
        }
    }

    #[must_use]
    pub const fn publishes(self) -> bool {
        matches!(self, Self::Publishing)
    }

    #[must_use]
    pub const fn keeps_own_discovery(self) -> bool {
        matches!(self, Self::Off)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceHearing {
    Off,
    Settling,
    Running,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnFace {
    pub node: u8,
    pub wanted: bool,
    pub hearing: FaceHearing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeardFace {
    pub node: u8,
    pub live: bool,
    pub face: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default)]
struct FaceTally {
    live: Option<u8>,
    silent: Option<u8>,
    unknown: bool,
}

impl FaceTally {
    fn count(mut self, heard: HeardFace) -> Self {
        match (heard.live, heard.face) {
            (true, Some(true)) => self.live = lowest(self.live, heard.node),
            (true, None) => self.unknown = true,
            (false, Some(true)) => self.silent = lowest(self.silent, heard.node),
            _ => {}
        }
        self
    }
}

fn lowest(held: Option<u8>, node: u8) -> Option<u8> {
    Some(held.map_or(node, |held| held.min(node)))
}

#[must_use]
pub fn cluster_face(own: OwnFace, heard: impl IntoIterator<Item = HeardFace>) -> ClusterFace {
    match own.hearing {
        FaceHearing::Off => return ClusterFace::Off,
        FaceHearing::Settling => return ClusterFace::Pending,
        FaceHearing::Running => {}
    }
    let seed = FaceTally { live: own.wanted.then_some(own.node), ..FaceTally::default() };
    let tally = heard.into_iter().filter(|heard| heard.node != own.node).fold(seed, FaceTally::count);
    match (tally.live, tally.silent) {
        (Some(node), _) if node == own.node => ClusterFace::Publishing,
        (Some(node), _) if own.wanted => ClusterFace::Conflict { node },
        (Some(node), _) => ClusterFace::Elsewhere { node },
        (None, Some(node)) => ClusterFace::Silent { node },
        (None, None) if tally.unknown => ClusterFace::Pending,
        (None, None) => ClusterFace::Off,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ClusterIdentity {
    pub tag: u32,
    pub name: String,
}

pub trait ClusterFaceReadPort: Send + Sync {
    fn cluster_face(&self) -> ClusterFace;

    fn cluster_identity(&self) -> Option<ClusterIdentity>;
}

pub struct NoClusterFace;

impl ClusterFaceReadPort for NoClusterFace {
    fn cluster_face(&self) -> ClusterFace {
        ClusterFace::Off
    }

    fn cluster_identity(&self) -> Option<ClusterIdentity> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn own(node: u8, wanted: bool) -> OwnFace {
        OwnFace { node, wanted, hearing: FaceHearing::Running }
    }

    const fn heard(node: u8, live: bool, face: Option<bool>) -> HeardFace {
        HeardFace { node, live, face }
    }

    #[test]
    fn the_lowest_live_number_with_the_setting_on_is_the_face_in_force() {
        assert_eq!(cluster_face(own(2, true), [heard(5, true, Some(true))]), ClusterFace::Publishing);
        assert_eq!(cluster_face(own(2, true), [heard(1, true, Some(true))]), ClusterFace::Conflict { node: 1 });
        assert_eq!(cluster_face(own(2, false), [heard(5, true, Some(true))]), ClusterFace::Elsewhere { node: 5 });
        let two = [heard(6, true, Some(true)), heard(3, true, Some(true))];
        assert_eq!(cluster_face(own(2, false), two), ClusterFace::Elsewhere { node: 3 });
    }

    #[test]
    fn a_silent_face_keeps_the_others_withdrawn_until_a_live_one_takes_over() {
        assert_eq!(cluster_face(own(2, false), [heard(1, false, Some(true))]), ClusterFace::Silent { node: 1 });
        assert_eq!(cluster_face(own(2, true), [heard(1, false, Some(true))]), ClusterFace::Publishing);
        let both = [heard(1, false, Some(true)), heard(4, true, Some(true))];
        assert_eq!(cluster_face(own(2, false), both), ClusterFace::Elsewhere { node: 4 });
    }

    #[test]
    fn an_unknown_flag_holds_a_node_without_a_face_but_never_unseats_the_face() {
        assert_eq!(cluster_face(own(2, false), [heard(1, true, None)]), ClusterFace::Pending);
        assert_eq!(cluster_face(own(2, true), [heard(1, true, None)]), ClusterFace::Publishing);
        let known = [heard(1, true, None), heard(4, true, Some(true))];
        assert_eq!(cluster_face(own(2, false), known), ClusterFace::Elsewhere { node: 4 });
        assert_eq!(cluster_face(own(2, false), [heard(1, false, None)]), ClusterFace::Off, "a silent unknown is nobody");
    }

    #[test]
    fn nobody_with_the_setting_on_leaves_every_node_its_own_discovery() {
        assert_eq!(cluster_face(own(2, false), [heard(1, true, Some(false))]), ClusterFace::Off);
        assert_eq!(cluster_face(own(2, false), []), ClusterFace::Off);
    }

    #[test]
    fn a_cluster_switched_off_is_no_face_and_one_still_settling_holds() {
        let off = OwnFace { hearing: FaceHearing::Off, ..own(2, true) };
        assert_eq!(cluster_face(off, [heard(1, true, Some(true))]), ClusterFace::Off);
        let settling = OwnFace { hearing: FaceHearing::Settling, ..own(2, false) };
        assert_eq!(cluster_face(settling, []), ClusterFace::Pending);
    }

    #[test]
    fn a_frame_that_names_this_node_is_not_counted_as_another_face() {
        assert_eq!(cluster_face(own(2, false), [heard(2, true, Some(true))]), ClusterFace::Off);
    }
}
