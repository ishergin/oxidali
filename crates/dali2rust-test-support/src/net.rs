use std::sync::{Mutex, PoisonError};

use dali2rust_platform::net::{LinkStats, LinkStatus, NetworkLink};

pub const MOCK_LINK_SPEED_MBPS: u16 = 100;

#[derive(Debug)]
pub struct MockNetworkLink {
    mac: [u8; 6],
    ipv4: Mutex<Option<[u8; 4]>>,
    hostname: String,
}

impl MockNetworkLink {
    pub fn new(mac: [u8; 6], ipv4: Option<[u8; 4]>, hostname: &str) -> Self {
        Self { mac, ipv4: Mutex::new(ipv4), hostname: hostname.to_string() }
    }

    pub fn lease(&self, ipv4: Option<[u8; 4]>) {
        *self.ipv4.lock().unwrap_or_else(PoisonError::into_inner) = ipv4;
    }
}

impl NetworkLink for MockNetworkLink {
    fn kind(&self) -> &'static str {
        "mock"
    }

    fn status(&self) -> LinkStatus {
        LinkStatus {
            up: true,
            speed_mbps: MOCK_LINK_SPEED_MBPS,
            full_duplex: true,
            ipv4: *self.ipv4.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }

    fn stats(&self) -> LinkStats {
        LinkStats::default()
    }

    fn hardware_address(&self) -> Option<[u8; 6]> {
        Some(self.mac)
    }

    fn hostname(&self) -> Option<String> {
        Some(self.hostname.clone())
    }
}
