use dali2rust_domain::registry::{ClusterFace, ClusterFaceReadPort, ClusterIdentity};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Role {
    #[default]
    Own,
    Beside { tag: Option<u32>, face: u8 },
    Vacated { tag: u32 },
    Face { identity: ClusterIdentity },
}

impl Role {
    pub(crate) fn read(face: &dyn ClusterFaceReadPort, held: &Self) -> Self {
        match face.cluster_face() {
            ClusterFace::Off => Self::Own,
            ClusterFace::FellSilent { .. } => face.cluster_identity().map_or(Self::Own, |identity| Self::Vacated { tag: identity.tag }),
            ClusterFace::Publishing => face.cluster_identity().map_or(Self::Own, |identity| Self::Face { identity }),
            ClusterFace::Pending => held.clone(),
            ClusterFace::Elsewhere { node } => Self::Beside { tag: face.cluster_identity().map(|identity| identity.tag), face: node },
        }
    }

    pub(crate) const fn shown_tag(&self) -> Option<u32> {
        match self {
            Self::Face { identity } => Some(identity.tag),
            Self::Beside { tag, .. } => *tag,
            Self::Own | Self::Vacated { .. } => None,
        }
    }

    pub(crate) fn restated(&self) -> Self {
        match self {
            Self::Vacated { .. } => Self::Own,
            Self::Own | Self::Beside { .. } | Self::Face { .. } => self.clone(),
        }
    }

    pub(crate) fn entered_vacancy(&self, held: &Self) -> Option<u32> {
        match self {
            Self::Vacated { tag } if held != self && held.identity().is_none() => Some(*tag),
            Self::Own | Self::Beside { .. } | Self::Vacated { .. } | Self::Face { .. } => None,
        }
    }

    pub(crate) const fn face_seen(&self) -> Option<u8> {
        match self {
            Self::Beside { face, .. } => Some(*face),
            Self::Own | Self::Vacated { .. } | Self::Face { .. } => None,
        }
    }

    pub(crate) const fn identity(&self) -> Option<&ClusterIdentity> {
        match self {
            Self::Face { identity } => Some(identity),
            Self::Own | Self::Beside { .. } | Self::Vacated { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BESIDE: Role = Role::Beside { tag: Some(7), face: 1 };

    const VACATED: Role = Role::Vacated { tag: 7 };

    struct Standing(ClusterFace);

    impl ClusterFaceReadPort for Standing {
        fn cluster_face(&self) -> ClusterFace {
            self.0
        }

        fn cluster_identity(&self) -> Option<ClusterIdentity> {
            Some(ClusterIdentity { tag: 7, name: "home".to_owned() })
        }
    }

    #[test]
    fn a_pending_standing_keeps_the_role_held_and_a_node_that_holds_none_is_its_own() {
        assert_eq!(Role::read(&Standing(ClusterFace::Pending), &Role::Own), Role::Own);
        assert_eq!(Role::read(&Standing(ClusterFace::Pending), &BESIDE), BESIDE);
    }

    #[test]
    fn only_a_live_face_elsewhere_puts_the_node_beside_it() {
        assert_eq!(Role::read(&Standing(ClusterFace::Elsewhere { node: 1 }), &Role::Own), BESIDE);
        assert_eq!(Role::read(&Standing(ClusterFace::Off), &BESIDE), Role::Own);
        assert_eq!(Role::read(&Standing(ClusterFace::FellSilent { node: 1 }), &BESIDE), VACATED);
    }

    #[test]
    fn a_node_enters_the_vacancy_once_and_never_from_the_face_it_retires() {
        assert_eq!(VACATED.entered_vacancy(&BESIDE), Some(7));
        assert_eq!(VACATED.entered_vacancy(&Role::Own), Some(7));
        assert_eq!(VACATED.entered_vacancy(&VACATED), None, "a held vacancy is not entered again");
        let face = Role::Face { identity: ClusterIdentity { tag: 7, name: "home".to_owned() } };
        assert_eq!(VACATED.entered_vacancy(&face), None, "the face states its own leave");
        assert_eq!(BESIDE.entered_vacancy(&VACATED), None);
    }

    #[test]
    fn only_this_node_s_own_standing_as_the_face_carries_a_cluster_identity() {
        let face = Role::read(&Standing(ClusterFace::Publishing), &Role::Own);
        assert_eq!(face.identity().map(|identity| identity.tag), Some(7));
        assert_eq!(BESIDE.identity(), None);
    }

    #[test]
    fn a_node_beside_the_face_knows_which_node_the_face_is() {
        assert_eq!(Role::read(&Standing(ClusterFace::Elsewhere { node: 3 }), &Role::Own).face_seen(), Some(3));
        assert_eq!(VACATED.face_seen(), None);
        assert_eq!(Role::Own.face_seen(), None);
    }
}
