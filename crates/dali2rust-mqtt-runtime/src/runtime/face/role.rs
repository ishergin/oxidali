use dali2rust_domain::registry::{ClusterFace, ClusterFaceReadPort, ClusterIdentity, ClusterSettingsReadPort};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Role {
    #[default]
    Own,
    Withdrawn { shares_inputs: bool },
    Face { identity: ClusterIdentity, shares_inputs: bool },
}

impl Role {
    pub(crate) fn read(face: &dyn ClusterFaceReadPort, settings: &dyn ClusterSettingsReadPort, held: Option<&Self>) -> Option<Self> {
        let shares = || settings.cluster_settings_view().share_input_events;
        match face.cluster_face() {
            ClusterFace::Off => Some(Self::Own),
            ClusterFace::Publishing => {
                Some(face.cluster_identity().map_or(Self::Own, |identity| Self::Face { identity, shares_inputs: shares() }))
            }
            ClusterFace::Pending => held.cloned(),
            ClusterFace::Elsewhere { .. } | ClusterFace::Conflict { .. } | ClusterFace::Silent { .. } => {
                Some(Self::Withdrawn { shares_inputs: shares() })
            }
        }
    }

    pub(crate) const fn publishes_own(&self) -> bool {
        matches!(self, Self::Own)
    }

    pub(crate) const fn leaves_own_inputs_to_the_face(&self) -> bool {
        match self {
            Self::Own => false,
            Self::Withdrawn { shares_inputs } | Self::Face { shares_inputs, .. } => *shares_inputs,
        }
    }

    pub(crate) const fn identity(&self) -> Option<&ClusterIdentity> {
        match self {
            Self::Face { identity, .. } => Some(identity),
            Self::Own | Self::Withdrawn { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_domain::registry::ClusterSettingsView;

    struct Standing(ClusterFace);

    struct Sharing(bool);

    impl ClusterSettingsReadPort for Sharing {
        fn cluster_settings_view(&self) -> ClusterSettingsView {
            ClusterSettingsView { share_input_events: self.0, ..ClusterSettingsView::default() }
        }
    }

    const SHARES: Sharing = Sharing(true);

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
        let withdrawn = Role::Withdrawn { shares_inputs: true };
        assert_eq!(Role::read(&Standing(ClusterFace::Pending), &SHARES, None), None);
        assert_eq!(Role::read(&Standing(ClusterFace::Pending), &Sharing(false), Some(&withdrawn)), Some(withdrawn));
    }

    #[test]
    fn any_face_live_or_silent_withdraws_the_node_s_own_discovery() {
        for face in [ClusterFace::Elsewhere { node: 1 }, ClusterFace::Conflict { node: 1 }, ClusterFace::Silent { node: 1 }] {
            assert_eq!(Role::read(&Standing(face), &SHARES, Some(&Role::Own)), Some(Role::Withdrawn { shares_inputs: true }), "{face:?}");
        }
        assert_eq!(Role::read(&Standing(ClusterFace::Off), &SHARES, Some(&Role::Withdrawn { shares_inputs: true })), Some(Role::Own));
        let face = Role::read(&Standing(ClusterFace::Publishing), &SHARES, None).unwrap();
        assert_eq!(face.identity().map(|identity| identity.tag), Some(7));
    }

    #[test]
    fn a_node_leaves_its_input_devices_to_the_face_only_while_a_face_stands_and_it_shares() {
        let elsewhere = Standing(ClusterFace::Elsewhere { node: 1 });
        let read = |face: &Standing, sharing: bool| Role::read(face, &Sharing(sharing), None).unwrap().leaves_own_inputs_to_the_face();
        assert!(read(&elsewhere, true));
        assert!(!read(&elsewhere, false), "a node that does not share keeps its own input devices");
        assert!(read(&Standing(ClusterFace::Publishing), true));
        assert!(!read(&Standing(ClusterFace::Publishing), false), "a face that does not share keeps its own input devices on its own device");
        assert!(!read(&Standing(ClusterFace::Off), true), "without a face sharing hands nothing over");
    }
}
