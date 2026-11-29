use dali2rust_domain::registry::{ClusterFace, ClusterFaceReadPort, ClusterIdentity};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Role {
    #[default]
    Own,
    Withdrawn,
    Face(ClusterIdentity),
}

impl Role {
    pub(crate) fn read(face: &dyn ClusterFaceReadPort, held: Option<&Self>) -> Option<Self> {
        match face.cluster_face() {
            ClusterFace::Off => Some(Self::Own),
            ClusterFace::Publishing => Some(face.cluster_identity().map_or(Self::Own, Self::Face)),
            ClusterFace::Pending => held.cloned(),
            ClusterFace::Elsewhere { .. } | ClusterFace::Conflict { .. } | ClusterFace::Silent { .. } => Some(Self::Withdrawn),
        }
    }

    pub(crate) const fn publishes_own(&self) -> bool {
        matches!(self, Self::Own)
    }

    pub(crate) const fn identity(&self) -> Option<&ClusterIdentity> {
        match self {
            Self::Face(identity) => Some(identity),
            Self::Own | Self::Withdrawn => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_pending_standing_keeps_the_role_held_and_dials_nothing_before_one_is_known() {
        assert_eq!(Role::read(&Standing(ClusterFace::Pending), None), None);
        assert_eq!(Role::read(&Standing(ClusterFace::Pending), Some(&Role::Withdrawn)), Some(Role::Withdrawn));
    }

    #[test]
    fn any_face_live_or_silent_withdraws_the_node_s_own_discovery() {
        for face in [ClusterFace::Elsewhere { node: 1 }, ClusterFace::Conflict { node: 1 }, ClusterFace::Silent { node: 1 }] {
            assert_eq!(Role::read(&Standing(face), Some(&Role::Own)), Some(Role::Withdrawn), "{face:?}");
        }
        assert_eq!(Role::read(&Standing(ClusterFace::Off), Some(&Role::Withdrawn)), Some(Role::Own));
        let face = Role::read(&Standing(ClusterFace::Publishing), None).unwrap();
        assert_eq!(face.identity().map(|identity| identity.tag), Some(7));
    }
}
