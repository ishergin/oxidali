use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dali2rust_adapters::{HttpTestPorts, PollerConfig};
use dali2rust_mqtt_runtime::MockMqttClient;
use dali2rust_platform::net::{node_name, NetworkLink};
use dali2rust_platform::slice_store::SliceStore;
use dali2rust_test_support::{MockNetworkLink, SkippingClock, UnreadableSlices};

use crate::button_wire::{ButtonWire, ControllerSeat};
use crate::network_time::NetworkTime;
use crate::served_stack::ServedStack;
use crate::steps::cluster_steps::ClusterRig;
use crate::DaliWorld;

#[derive(Debug, Clone)]
pub(crate) struct Face {
    pub(crate) port: u16,
    pub(crate) mqtt: Arc<MockMqttClient>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Board {
    pub(crate) mac: [u8; 6],
    pub(crate) address: [u8; 4],
}

#[derive(Debug)]
pub struct OtherController {
    line: Arc<Mutex<ButtonWire>>,
    seat: usize,
    board: Option<Board>,
    clock: Arc<SkippingClock>,
    network_time: Arc<NetworkTime>,
    slices: Arc<UnreadableSlices>,
    face: Option<Face>,
    stack: Option<ServedStack>,
}

impl OtherController {
    pub(crate) fn new(line: Arc<Mutex<ButtonWire>>, seat: usize, board: Option<Board>, (clock, network_time): (Arc<SkippingClock>, Arc<NetworkTime>)) -> Self {
        Self { line, seat, board, clock, network_time, slices: Arc::default(), face: None, stack: None }
    }

    pub(crate) fn line(&self) -> MutexGuard<'_, ButtonWire> {
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) const fn seat(&self) -> usize {
        self.seat
    }

    pub(crate) fn face(&self) -> Face {
        self.face.clone().expect("this controller has been switched on")
    }

    pub(crate) fn stack(&mut self) -> &mut ServedStack {
        self.stack.as_mut().expect("this controller runs")
    }

    fn ports(&self, cluster: Option<&ClusterRig>) -> (Arc<MockMqttClient>, HttpTestPorts) {
        let (mqtt, bundle) = MockMqttClient::bundle();
        let link = |board: Board| {
            let name = node_name(board.mac);
            Arc::new(MockNetworkLink::new(board.mac, Some(board.address), &name)) as Arc<dyn NetworkLink>
        };
        let ports = HttpTestPorts {
            mqtt_client: Some(bundle),
            network_link: self.board.map(link),
            poller_config: PollerConfig::default(),
            clock: Some(Arc::clone(&self.clock) as _),
            wall_clock: Some(self.network_time.read_by(&self.clock)),
            cluster: self.board.zip(cluster).map(|(board, rig)| rig.next_boot_at(board.address)),
            ..HttpTestPorts::default()
        };
        (mqtt, ports)
    }

    pub(crate) fn switch_on(&mut self, cluster: Option<&ClusterRig>) {
        self.line().meet_new_controller_at(self.seat);
        self.line().join_again(self.seat);
        let (mqtt, ports) = self.ports(cluster);
        let seat = ControllerSeat::at(Arc::clone(&self.line), self.seat);
        let slices = Arc::clone(&self.slices) as Arc<dyn SliceStore>;
        let stack = ServedStack::launch(self.face.as_ref().map(|face| face.port), seat, Some(slices), ports);
        self.face = Some(Face { port: stack.port(), mqtt });
        self.stack = Some(stack);
    }

    pub(crate) fn hang(&mut self) {
        self.stack = None;
    }

    pub(crate) fn lose_power(&mut self) {
        self.line().cut_off(self.seat);
        self.hang();
    }
}

impl DaliWorld {
    pub(crate) fn turn_to(&mut self, face: Face) {
        let own = Face { port: self.server_port, mqtt: Arc::clone(&self.mqtt_mock) };
        self.turned_away.get_or_insert(own);
        self.wear(face);
    }

    pub(crate) fn turn_back(&mut self) {
        if let Some(own) = self.turned_away.take() {
            self.wear(own);
        }
    }

    fn wear(&mut self, face: Face) {
        self.server_port = face.port;
        self.mqtt_mock = face.mqtt;
    }
}
