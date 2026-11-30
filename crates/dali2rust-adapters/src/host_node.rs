use std::path::PathBuf;
use std::sync::Arc;

use dali2rust_bsp::slice_store_files::FileSliceStore;
use dali2rust_cluster_runtime::relay::{HeardAddress, RelayComposition};
use dali2rust_platform::cluster_link::{ClusterLinkBinder, LoopbackPairBinder, UdpClusterBinder};
use dali2rust_platform::net::{node_name, LinkStats, LinkStatus, NetworkLink};

use crate::runtime::{ClusterComposition, StackOptions};

pub const NODE_MAC_ENV: &str = "DALI2RUST_DEV_NODE_MAC";
pub const CLUSTER_PEER_PORT_ENV: &str = "DALI2RUST_DEV_CLUSTER_PEER_PORT";
pub const NODE_ADDRESS_ENV: &str = "DALI2RUST_DEV_NODE_ADDRESS";
pub const NEIGHBOUR_HTTP_PORT_ENV: &str = "DALI2RUST_DEV_NEIGHBOUR_HTTP_PORT";
pub const DATA_DIR_ENV: &str = "DALI2RUST_DEV_DATA_DIR";

pub const HOST_NODE_ADDRESS: [u8; 4] = [127, 0, 0, 1];

const DERIVED_MAC_PREFIX: [u8; 5] = [0x02, 0xda, 0x11, 0x00, 0x00];
const MAC_BYTES: usize = 6;
const MULTICAST_BIT: u8 = 0x01;
const OCTET_DIGITS: usize = 2;
const HOST_LINK_SPEED_MBPS: u16 = 1000;
const IPV4_BYTES: usize = 4;
const FIRST_MULTICAST_OCTET: u8 = 224;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostSegment {
    LoopbackPair { peer_port: u16 },
    Broadcast { address: [u8; 4] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostNode {
    pub mac: [u8; 6],
    pub segment: HostSegment,
    pub neighbour_http_port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostOptions {
    pub node: Option<HostNode>,
    pub data_dir: Option<PathBuf>,
}

impl HostOptions {
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let set = |key: &str| lookup(key).filter(|value| !value.is_empty());
        let data_dir = set(DATA_DIR_ENV).map(PathBuf::from);
        let (peer, address, http) = (set(CLUSTER_PEER_PORT_ENV), set(NODE_ADDRESS_ENV), set(NEIGHBOUR_HTTP_PORT_ENV));
        let Some(mac) = set(NODE_MAC_ENV) else {
            return match peer.or(address).or(http) {
                Some(_) => Err(format!("{CLUSTER_PEER_PORT_ENV}, {NODE_ADDRESS_ENV} and {NEIGHBOUR_HTTP_PORT_ENV} need {NODE_MAC_ENV}")),
                None => Ok(Self { node: None, data_dir }),
            };
        };
        let http = http.ok_or_else(|| format!("{NODE_MAC_ENV} needs {NEIGHBOUR_HTTP_PORT_ENV}"))?;
        let node = HostNode {
            mac: parse_mac(&mac)?,
            segment: parse_segment(peer, address)?,
            neighbour_http_port: parse_port(&http, NEIGHBOUR_HTTP_PORT_ENV)?,
        };
        Ok(Self { node: Some(node), data_dir })
    }

    pub fn apply(&self, options: StackOptions) -> StackOptions {
        let persistence_slices = match &self.data_dir {
            Some(dir) => Some(Arc::new(FileSliceStore::new(dir.clone())) as _),
            None => options.persistence_slices.clone(),
        };
        let with_store = StackOptions { persistence_slices, ..options };
        match self.node {
            Some(node) => node.apply(with_store),
            None => with_store,
        }
    }
}

impl HostNode {
    fn apply(self, options: StackOptions) -> StackOptions {
        let relay = RelayComposition {
            address: Arc::new(HeardAddress::on_port(self.neighbour_http_port)),
            ..RelayComposition::default()
        };
        let cluster = ClusterComposition { binder: self.segment.binder(), relay, ..ClusterComposition::default() };
        let link = HostNodeLink { mac: self.mac, address: self.segment.address() };
        StackOptions { network_link: Some(Arc::new(link)), cluster, ..options }
    }
}

impl HostSegment {
    #[must_use]
    pub fn address(self) -> [u8; 4] {
        match self {
            Self::LoopbackPair { .. } => HOST_NODE_ADDRESS,
            Self::Broadcast { address } => address,
        }
    }

    fn binder(self) -> Arc<dyn ClusterLinkBinder> {
        match self {
            Self::LoopbackPair { peer_port } => Arc::new(LoopbackPairBinder::new(peer_port)),
            Self::Broadcast { .. } => Arc::new(UdpClusterBinder),
        }
    }
}

fn parse_segment(peer: Option<String>, address: Option<String>) -> Result<HostSegment, String> {
    match (peer, address) {
        (Some(peer), None) => Ok(HostSegment::LoopbackPair { peer_port: parse_port(&peer, CLUSTER_PEER_PORT_ENV)? }),
        (None, Some(address)) => Ok(HostSegment::Broadcast { address: parse_address(&address)? }),
        (Some(_), Some(_)) => Err(format!("{CLUSTER_PEER_PORT_ENV} and {NODE_ADDRESS_ENV} name two different segments: set one")),
        (None, None) => Err(format!("{NODE_MAC_ENV} needs {CLUSTER_PEER_PORT_ENV} or {NODE_ADDRESS_ENV}")),
    }
}

fn parse_address(raw: &str) -> Result<[u8; 4], String> {
    let refused = || format!("{NODE_ADDRESS_ENV}: {raw:?} is not a unicast IPv4 address a.b.c.d");
    let octets = raw.split('.').map(|part| decimal(part).and_then(|digits| digits.parse::<u8>().ok()).ok_or_else(refused));
    let octets: Vec<u8> = octets.collect::<Result<_, _>>()?;
    let address = <[u8; IPV4_BYTES]>::try_from(octets).map_err(|_| refused())?;
    let unicast = address != [0; IPV4_BYTES] && address != [u8::MAX; IPV4_BYTES] && address[0] < FIRST_MULTICAST_OCTET;
    unicast.then_some(address).ok_or_else(refused)
}

pub fn parse_mac(raw: &str) -> Result<[u8; 6], String> {
    let mac = match decimal(raw).and_then(|digits| digits.parse::<u8>().ok()) {
        Some(index) => derived_mac(index),
        None => colon_mac(raw)?,
    };
    if mac == [0; MAC_BYTES] || mac[0] & MULTICAST_BIT != 0 {
        return Err(format!("{NODE_MAC_ENV}: {raw:?} is not a unicast hardware address"));
    }
    Ok(mac)
}

fn decimal(raw: &str) -> Option<&str> {
    (!raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit())).then_some(raw)
}

fn octet(part: &str) -> Option<u8> {
    let hex = part.len() == OCTET_DIGITS && part.bytes().all(|byte| byte.is_ascii_hexdigit());
    hex.then(|| u8::from_str_radix(part, 16).ok()).flatten()
}

fn derived_mac(index: u8) -> [u8; 6] {
    let [a, b, c, d, e] = DERIVED_MAC_PREFIX;
    [a, b, c, d, e, index]
}

fn colon_mac(raw: &str) -> Result<[u8; 6], String> {
    let refused = || format!("{NODE_MAC_ENV}: {raw:?} is neither a node index 0-255 nor aa:bb:cc:dd:ee:ff");
    let octets = raw.split(':').map(|part| octet(part).ok_or_else(refused));
    let octets: Vec<u8> = octets.collect::<Result<_, _>>()?;
    <[u8; MAC_BYTES]>::try_from(octets).map_err(|_| refused())
}

fn parse_port(raw: &str, name: &str) -> Result<u16, String> {
    decimal(raw).and_then(|digits| digits.parse::<u16>().ok()).filter(|port| *port != 0).ok_or_else(|| format!("{name}: {raw:?} is not a port 1-65535"))
}

pub struct HostNodeLink {
    mac: [u8; 6],
    address: [u8; 4],
}

impl NetworkLink for HostNodeLink {
    fn kind(&self) -> &'static str {
        "host"
    }

    fn status(&self) -> LinkStatus {
        LinkStatus { up: true, speed_mbps: HOST_LINK_SPEED_MBPS, full_duplex: true, ipv4: Some(self.address) }
    }

    fn stats(&self) -> LinkStats {
        LinkStats::default()
    }

    fn hardware_address(&self) -> Option<[u8; 6]> {
        Some(self.mac)
    }

    fn hostname(&self) -> Option<String> {
        Some(node_name(self.mac))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn options(pairs: &[(&str, &str)]) -> Result<HostOptions, String> {
        let env: HashMap<String, String> = pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        HostOptions::from_lookup(|key| env.get(key).cloned())
    }

    #[test]
    fn no_options_leave_the_host_without_a_node_or_a_store() {
        assert_eq!(options(&[]), Ok(HostOptions::default()));
    }

    #[test]
    fn a_node_index_derives_a_locally_administered_mac_with_the_index_in_its_last_octet() {
        let parsed = options(&[(NODE_MAC_ENV, "10"), (CLUSTER_PEER_PORT_ENV, "47811"), (NEIGHBOUR_HTTP_PORT_ENV, "8081")]);
        let node = HostNode { mac: [0x02, 0xda, 0x11, 0, 0, 0x0a], segment: HostSegment::LoopbackPair { peer_port: 47_811 }, neighbour_http_port: 8081 };
        assert_eq!(parsed.expect("parsed").node, Some(node));
    }

    #[test]
    fn an_empty_value_is_an_unset_option() {
        let empty = options(&[(NODE_MAC_ENV, ""), (CLUSTER_PEER_PORT_ENV, ""), (NODE_ADDRESS_ENV, ""), (NEIGHBOUR_HTTP_PORT_ENV, ""), (DATA_DIR_ENV, "")]);
        assert_eq!(empty, Ok(HostOptions::default()));
    }

    #[test]
    fn a_given_mac_ports_and_data_directory_are_taken_as_written() {
        let parsed = options(&[
            (NODE_MAC_ENV, "02:00:00:0a:0b:0c"),
            (CLUSTER_PEER_PORT_ENV, "47810"),
            (NEIGHBOUR_HTTP_PORT_ENV, "8080"),
            (DATA_DIR_ENV, "/tmp/node-1"),
        ])
        .expect("parsed");
        let node = HostNode { mac: [2, 0, 0, 0x0a, 0x0b, 0x0c], segment: HostSegment::LoopbackPair { peer_port: 47_810 }, neighbour_http_port: 8080 };
        assert_eq!(parsed, HostOptions { node: Some(node), data_dir: Some(PathBuf::from("/tmp/node-1")) });
    }

    #[test]
    fn a_node_without_its_peer_or_its_neighbours_port_or_a_peer_without_a_node_is_refused() {
        assert!(options(&[(NODE_MAC_ENV, "1"), (NEIGHBOUR_HTTP_PORT_ENV, "8081")]).is_err());
        assert!(options(&[(NODE_MAC_ENV, "1"), (CLUSTER_PEER_PORT_ENV, "47811")]).is_err());
        assert!(options(&[(CLUSTER_PEER_PORT_ENV, "47810")]).is_err());
        assert!(options(&[(NEIGHBOUR_HTTP_PORT_ENV, "8081")]).is_err());
    }

    #[test]
    fn a_mac_that_is_not_one_unicast_address_is_refused() {
        for raw in ["00:00:00:00:00:00", "01:00:5e:00:00:01", "02:00:00:0a:0b", "02:00:00:0a:0b:0c:0d", "zz", "256", "+1", "2:0:0:a:b:c", "02:00:00:0a:0b:+c"] {
            assert!(parse_mac(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn a_port_of_zero_or_past_the_range_is_refused() {
        for raw in ["0", "65536", "port", "+80"] {
            assert!(options(&[(NODE_MAC_ENV, "1"), (CLUSTER_PEER_PORT_ENV, raw), (NEIGHBOUR_HTTP_PORT_ENV, "8081")]).is_err(), "{raw}");
        }
    }

    #[test]
    fn the_host_link_reports_the_nodes_mac_on_its_segments_address() {
        let mac = [2, 0, 0, 0x0a, 0x0b, 0x0c];
        for segment in [HostSegment::LoopbackPair { peer_port: 47_811 }, HostSegment::Broadcast { address: [10, 77, 0, 12] }] {
            let link = HostNodeLink { mac, address: segment.address() };
            assert_eq!((link.hardware_address(), link.status().ipv4), (Some(mac), Some(segment.address())));
        }
        assert_eq!(HostSegment::LoopbackPair { peer_port: 1 }.address(), HOST_NODE_ADDRESS);
    }

    #[test]
    fn a_node_address_puts_the_node_on_a_broadcast_segment_at_that_address() {
        let parsed = options(&[(NODE_MAC_ENV, "3"), (NODE_ADDRESS_ENV, "10.77.0.13"), (NEIGHBOUR_HTTP_PORT_ENV, "8080")]);
        let node = HostNode { mac: [0x02, 0xda, 0x11, 0, 0, 3], segment: HostSegment::Broadcast { address: [10, 77, 0, 13] }, neighbour_http_port: 8080 };
        assert_eq!(parsed.expect("parsed").node, Some(node));
    }

    #[test]
    fn a_node_on_both_segments_or_on_none_or_an_address_without_a_node_is_refused() {
        let http = (NEIGHBOUR_HTTP_PORT_ENV, "8080");
        assert!(options(&[(NODE_MAC_ENV, "1"), (CLUSTER_PEER_PORT_ENV, "47811"), (NODE_ADDRESS_ENV, "10.77.0.11"), http]).is_err());
        assert!(options(&[(NODE_MAC_ENV, "1"), http]).is_err());
        assert!(options(&[(NODE_ADDRESS_ENV, "10.77.0.11")]).is_err());
    }

    #[test]
    fn an_address_that_is_not_one_unicast_ipv4_address_is_refused() {
        for raw in ["0.0.0.0", "255.255.255.255", "224.0.0.1", "10.77.0", "10.77.0.1.2", "10.77.0.256", "host", "10.77.0.+1"] {
            let refused = options(&[(NODE_MAC_ENV, "1"), (NODE_ADDRESS_ENV, raw), (NEIGHBOUR_HTTP_PORT_ENV, "8080")]);
            assert!(refused.is_err(), "{raw}");
        }
    }
}
