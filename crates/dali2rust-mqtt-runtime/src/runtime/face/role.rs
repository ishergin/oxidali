use dali2rust_domain::registry::{ClusterFace, ClusterFaceReadPort, ClusterIdentity};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Role {
    #[default]
    Own,
    Beside { tag: Option<u32> },
    Face { identity: ClusterIdentity },
}

impl Role {
    pub(crate) fn read(face: &dyn ClusterFaceReadPort, held: &Self) -> Self {
        match face.cluster_face() {
            ClusterFace::Off | ClusterFace::Silent { .. } => Self::Own,
            ClusterFace::Publishing => face.cluster_identity().map_or(Self::Own, |identity| Self::Face { identity }),
            ClusterFace::Pending => held.clone(),
            ClusterFace::Elsewhere { .. } | ClusterFace::Conflict { .. } => Self::Beside { tag: face.cluster_identity().map(|identity| identity.tag) },
        }
    }

    pub(crate) const fn shown_tag(&self) -> Option<u32> {
        match self {
            Self::Face { identity } => Some(identity.tag),
            Self::Beside { tag } => *tag,
            Self::Own => None,
        }
    }

    pub(crate) const fn identity(&self) -> Option<&ClusterIdentity> {
        match self {
            Self::Face { identity } => Some(identity),
            Self::Own | Self::Beside { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BESIDE: Role = Role::Beside { tag: Some(7) };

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
        for face in [ClusterFace::Elsewhere { node: 1 }, ClusterFace::Conflict { node: 1 }] {
            assert_eq!(Role::read(&Standing(face), &Role::Own), BESIDE, "{face:?}");
        }
        for face in [ClusterFace::Off, ClusterFace::Silent { node: 1 }] {
            assert_eq!(Role::read(&Standing(face), &BESIDE), Role::Own, "{face:?}");
        }
    }

    #[test]
    fn only_this_node_s_own_standing_as_the_face_carries_a_cluster_identity() {
        let face = Role::read(&Standing(ClusterFace::Publishing), &Role::Own);
        assert_eq!(face.identity().map(|identity| identity.tag), Some(7));
        assert_eq!(BESIDE.identity(), None);
    }
}
