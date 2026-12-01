#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClusterFace {
    #[default]
    Off,
    Pending,
    Publishing,
    Elsewhere { node: u8 },
    FellSilent { node: u8 },
}

impl ClusterFace {
    #[must_use]
    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::Off | Self::FellSilent { .. } => "off",
            Self::Pending => "pending",
            Self::Publishing => "publishing",
            Self::Elsewhere { .. } => "another_node_publishes",
        }
    }

    #[must_use]
    pub const fn node(self) -> Option<u8> {
        match self {
            Self::Elsewhere { node } => Some(node),
            Self::Off | Self::Pending | Self::Publishing | Self::FellSilent { .. } => None,
        }
    }

    #[must_use]
    pub const fn publishes(self) -> bool {
        matches!(self, Self::Publishing)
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
        (Some(node), _) => ClusterFace::Elsewhere { node },
        (None, _) if tally.unknown => ClusterFace::Pending,
        (None, Some(node)) => ClusterFace::FellSilent { node },
        (None, None) => ClusterFace::Off,
    }
}

const FNV_OFFSET_BASIS: u32 = 0x811c_9dc5;
const FNV_PRIME: u32 = 0x0100_0193;

pub(crate) fn fnv1a(seed: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(seed, |hash, byte| (hash ^ u32::from(*byte)).wrapping_mul(FNV_PRIME))
}

#[must_use]
pub fn cluster_tag(cluster_name: &str) -> u32 {
    fnv1a(FNV_OFFSET_BASIS, cluster_name.as_bytes())
}

#[must_use]
pub fn ha_delivery_identity(controller_id: &str, discovery_prefix: &str, broker_host: &str, broker_port: u16) -> u32 {
    [controller_id.as_bytes(), discovery_prefix.as_bytes(), broker_host.as_bytes(), &broker_port.to_le_bytes()]
        .iter()
        .fold(FNV_OFFSET_BASIS, |hash, field| fnv1a(fnv1a(hash, field), &[0]))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ClusterIdentity {
    pub tag: u32,
    pub name: String,
}

impl ClusterIdentity {
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self { tag: cluster_tag(name), name: name.to_owned() }
    }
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

    #[test]
    fn the_cluster_tag_is_fnv_1a_32_over_the_name_bytes() {
        assert_eq!(cluster_tag(""), 0x811c_9dc5);
        assert_eq!(cluster_tag("a"), 0xe40c_292c);
        assert_eq!(cluster_tag("foobar"), 0xbf9c_f968);
    }

    #[test]
    fn the_cluster_tag_takes_the_name_as_it_is_written() {
        assert_ne!(cluster_tag("Home"), cluster_tag("home"));
        assert_ne!(cluster_tag("home "), cluster_tag("home"));
    }

    const fn own(node: u8, wanted: bool) -> OwnFace {
        OwnFace { node, wanted, hearing: FaceHearing::Running }
    }

    const fn heard(node: u8, live: bool, face: Option<bool>) -> HeardFace {
        HeardFace { node, live, face }
    }

    #[test]
    fn the_lowest_live_number_with_the_setting_on_is_the_face_in_force() {
        assert_eq!(cluster_face(own(2, true), [heard(5, true, Some(true))]), ClusterFace::Publishing);
        assert_eq!(cluster_face(own(2, true), [heard(1, true, Some(true))]), ClusterFace::Elsewhere { node: 1 }, "a lower face wins over this node's setting");
        assert_eq!(cluster_face(own(2, false), [heard(5, true, Some(true))]), ClusterFace::Elsewhere { node: 5 });
        let two = [heard(6, true, Some(true)), heard(3, true, Some(true))];
        assert_eq!(cluster_face(own(2, false), two), ClusterFace::Elsewhere { node: 3 });
    }

    #[test]
    fn a_silent_face_leaves_nobody_publishing_until_a_live_node_with_the_setting_takes_over() {
        assert_eq!(cluster_face(own(2, false), [heard(1, false, Some(true))]), ClusterFace::FellSilent { node: 1 });
        assert_eq!(ClusterFace::FellSilent { node: 1 }.rest_name(), "off");
        assert_eq!(ClusterFace::FellSilent { node: 1 }.node(), None);
        assert_eq!(cluster_face(own(2, true), [heard(1, false, Some(true))]), ClusterFace::Publishing);
        let both = [heard(1, false, Some(true)), heard(4, true, Some(true))];
        assert_eq!(cluster_face(own(2, false), both), ClusterFace::Elsewhere { node: 4 });
    }

    #[test]
    fn a_face_that_turned_its_setting_off_did_not_fall_silent() {
        assert_eq!(cluster_face(own(2, false), [heard(1, true, Some(false))]), ClusterFace::Off);
        assert_eq!(cluster_face(own(2, false), [heard(1, false, Some(false))]), ClusterFace::Off);
    }

    #[test]
    fn a_live_node_whose_setting_is_not_yet_heard_holds_a_silent_face_pending() {
        let silent_and_unknown = [heard(1, false, Some(true)), heard(4, true, None)];
        assert_eq!(cluster_face(own(2, false), silent_and_unknown), ClusterFace::Pending);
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
    fn nobody_with_the_setting_on_leaves_the_face_off() {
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
