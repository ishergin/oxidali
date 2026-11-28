use dali2rust_contracts::msg::{ClusterBirthMark, ClusterPartLink, ClusterRecordKind, ClusterRecordRef, FixedText64};

pub const RELAY_PATH_BYTES: usize = 64;

pub const RELAY_BODY_BYTES: usize = 512;

pub const RELAY_LAMPS_CHANNELS: usize = 2;

pub const RELAYED_QUERY: &str = "relayed=1";

pub const RELAYED_PARAM: &str = "relayed";

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayMethod {
    Post,
    Put,
    Patch,
    Delete,
}

impl RelayMethod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelayExpect {
    Part { kind: ClusterRecordKind, adapter: u8, local: u8, link: Option<ClusterPartLink> },
    Created { kind: ClusterRecordKind, number: u8, nonce: u32 },
    Renamed { kind: ClusterRecordKind, number: u8, name: FixedText64 },
    Deleted { kind: ClusterRecordKind, number: u8, mark: Option<ClusterBirthMark> },
    Lamps { channels: [Option<RelayLamps>; RELAY_LAMPS_CHANNELS] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayLamps {
    pub record: ClusterRecordRef,
    pub lamps: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayTarget {
    Part { kind: ClusterRecordKind, adapter: u8, local: u8 },
    Record { kind: ClusterRecordKind, number: u8 },
    Lamps,
}

impl RelayExpect {
    #[must_use]
    pub const fn target(&self) -> RelayTarget {
        match *self {
            Self::Part { kind, adapter, local, .. } => RelayTarget::Part { kind, adapter, local },
            Self::Created { kind, number, .. } | Self::Renamed { kind, number, .. } | Self::Deleted { kind, number, .. } => {
                RelayTarget::Record { kind, number }
            }
            Self::Lamps { .. } => RelayTarget::Lamps,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayBytes<const N: usize> {
    len: u16,
    bytes: [u8; N],
}

impl<const N: usize> RelayBytes<N> {
    #[must_use]
    pub fn copied(from: &[u8]) -> Option<Self> {
        let len = u16::try_from(from.len()).ok().filter(|_| from.len() <= N)?;
        let mut bytes = [0_u8; N];
        bytes.get_mut(..from.len())?.copy_from_slice(from);
        Some(Self { len, bytes })
    }

    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        self.bytes.get(..usize::from(self.len)).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayJob {
    pub workflow: u64,
    pub key: u64,
    pub node: u8,
    pub method: RelayMethod,
    pub path: RelayBytes<RELAY_PATH_BYTES>,
    pub body: RelayBytes<RELAY_BODY_BYTES>,
    pub expect: RelayExpect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayAdmission {
    Queued,
    AlreadyOpen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayRefusal {
    Standby,
    Silent,
    Busy,
    IngressFull,
    Unstarted,
    Pending { key: u64 },
}

impl RelayRefusal {
    #[must_use]
    pub const fn cause(self) -> &'static str {
        match self {
            Self::Standby => "controller_passive",
            Self::Silent => "cluster_node_silent",
            Self::Busy => "cluster_relay_busy",
            Self::IngressFull => "commands_ingress_overload",
            Self::Unstarted => "cluster_relay_unstarted",
            Self::Pending { .. } => "cluster_relay_pending",
        }
    }
}

pub trait ClusterRelayPort: Send + Sync {
    fn admit(&self, job: RelayJob, begin: &mut dyn FnMut() -> bool) -> Result<RelayAdmission, RelayRefusal>;
}

#[must_use]
pub fn relay_key(node: u8, method: RelayMethod, path: &[u8], body: &[u8]) -> u64 {
    let fields: [&[u8]; 4] = [&[node], method.as_str().as_bytes(), path, body];
    fields.iter().fold(FNV_OFFSET, |hash, field| {
        let hash = field.iter().fold(hash, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME));
        (hash ^ u64::from(u8::MAX)).wrapping_mul(FNV_PRIME)
    })
}

#[must_use]
pub fn relay_operation_key(key: u64) -> String {
    format!("relay-{key:016x}")
}

#[must_use]
pub const fn relay_nonce(key: u64) -> u32 {
    let [low, high] = [key as u32, (key >> u32::BITS) as u32];
    low ^ high
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELAY_JOB_CEILING_BYTES: usize = 704;

    #[test]
    fn a_body_past_its_room_is_refused_and_one_that_fits_reads_back_whole() {
        assert_eq!(RelayBytes::<4>::copied(b"abcd").map(|bytes| bytes.as_slice().to_vec()), Some(b"abcd".to_vec()));
        assert_eq!(RelayBytes::<4>::copied(b"abcde"), None);
        assert_eq!(RelayBytes::<4>::copied(b"").map(|bytes| bytes.as_slice().len()), Some(0));
    }

    #[test]
    fn the_key_follows_every_field_and_the_boundary_between_them() {
        let base = relay_key(1, RelayMethod::Put, b"/a", b"{}");
        assert_eq!(base, relay_key(1, RelayMethod::Put, b"/a", b"{}"));
        assert_ne!(base, relay_key(2, RelayMethod::Put, b"/a", b"{}"));
        assert_ne!(base, relay_key(1, RelayMethod::Delete, b"/a", b"{}"));
        assert_ne!(base, relay_key(1, RelayMethod::Put, b"/b", b"{}"));
        assert_ne!(base, relay_key(1, RelayMethod::Put, b"/a", b"{ }"));
        assert_ne!(relay_key(1, RelayMethod::Put, b"/a{", b"}"), relay_key(1, RelayMethod::Put, b"/a", b"{}"));
    }

    #[test]
    fn a_relay_job_stays_within_its_ceiling() {
        assert!(core::mem::size_of::<RelayJob>() <= RELAY_JOB_CEILING_BYTES, "{}", core::mem::size_of::<RelayJob>());
    }

    #[test]
    fn the_operation_key_fits_its_bus_field() {
        assert_eq!(relay_operation_key(u64::MAX).len(), 22);
        assert_eq!(relay_operation_key(0x0a), "relay-000000000000000a");
    }
}
