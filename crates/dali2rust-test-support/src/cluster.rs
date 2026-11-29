use std::io::ErrorKind;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use dali2rust_platform::cluster_link::{
    ClusterLink, ClusterLinkBinder, ClusterLinkError, ClusterReceiveBuffer, Received,
    MAX_CLUSTER_DATAGRAM_BYTES,
};

const HUB_SUBNET: [u8; 3] = [10, 0, 0];
const FIRST_HUB_HOST: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubDatagram {
    pub source: [u8; 4],
    pub bytes: Vec<u8>,
    pub at: Instant,
}

struct EndQueue {
    source: [u8; 4],
    inbox: Sender<HubDatagram>,
}

type Loss = Box<dyn FnMut(&HubDatagram) -> bool + Send>;

type Stall = Box<dyn FnMut(&[u8]) -> Option<Duration> + Send>;

type Matching = Box<dyn FnMut(&HubDatagram) -> bool + Send>;

#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    held_at: Option<Instant>,
    released: bool,
}

impl Gate {
    fn hold_the_sender(&self, at: Instant) {
        let mut state = lock(&self.state);
        state.held_at = Some(at);
        self.changed.notify_all();
        while !state.released {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn release(&self) {
        lock(&self.state).released = true;
        self.changed.notify_all();
    }

    fn wait_held(&self, timeout: Duration) -> Option<Instant> {
        let state = lock(&self.state);
        let (state, _) = self
            .changed
            .wait_timeout_while(state, timeout, |state| state.held_at.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        state.held_at
    }
}

#[must_use = "dropping the handle releases the send"]
pub struct HeldSend {
    gate: Arc<Gate>,
    hub: Weak<Mutex<HubState>>,
}

impl HeldSend {
    pub fn wait_held(&self, timeout: Duration) -> Option<Instant> {
        self.gate.wait_held(timeout)
    }

    pub fn release(&self) {
        self.gate.release();
    }
}

impl Drop for HeldSend {
    fn drop(&mut self) {
        if let Some(hub) = self.hub.upgrade() {
            let mut state = lock(&hub);
            if state.hold.as_ref().is_some_and(|(_, gate)| Arc::ptr_eq(gate, &self.gate)) {
                state.hold = None;
            }
        }
        self.gate.release();
    }
}

struct HubState {
    ends: Vec<EndQueue>,
    sent: Sender<HubDatagram>,
    next_host: u8,
    refusing: bool,
    loss: Option<Loss>,
    stall: Option<Stall>,
    hold: Option<(Matching, Arc<Gate>)>,
}

impl HubState {
    fn take_hold(&mut self, datagram: &HubDatagram) -> Option<Arc<Gate>> {
        let (matching, _) = self.hold.as_mut()?;
        if !matching(datagram) {
            return None;
        }
        self.hold.take().map(|(_, gate)| gate)
    }

    fn deliver(&mut self, datagram: &HubDatagram) {
        self.ends.retain(|end| {
            end.source == datagram.source || end.inbox.send(datagram.clone()).is_ok()
        });
    }
}

pub struct ClusterHub {
    state: Arc<Mutex<HubState>>,
    sent: Mutex<Receiver<HubDatagram>>,
}

impl Default for ClusterHub {
    fn default() -> Self {
        Self::new()
    }
}

impl ClusterHub {
    pub fn new() -> Self {
        let (sent_tx, sent_rx) = mpsc::channel();
        let state = HubState { ends: Vec::new(), sent: sent_tx, next_host: FIRST_HUB_HOST, refusing: false, loss: None, stall: None, hold: None };
        Self { state: Arc::new(Mutex::new(state)), sent: Mutex::new(sent_rx) }
    }

    pub fn attach(&self) -> HubEnd {
        let source = {
            let mut state = lock(&self.state);
            let [a, b, c] = HUB_SUBNET;
            let source = [a, b, c, state.next_host];
            state.next_host = state.next_host.checked_add(1).expect("a hub holds at most 254 ends");
            source
        };
        self.attach_at(source)
    }

    pub fn attach_at(&self, source: [u8; 4]) -> HubEnd {
        let (inbox_tx, inbox_rx) = mpsc::channel();
        lock(&self.state).ends.push(EndQueue { source, inbox: inbox_tx });
        HubEnd { source, inbox: Mutex::new(inbox_rx), state: Arc::clone(&self.state) }
    }

    pub fn inject(&self, source: [u8; 4], bytes: &[u8]) {
        lock(&self.state).deliver(&HubDatagram { source, bytes: bytes.to_vec(), at: Instant::now() });
    }

    pub fn refuse_sends(&self, refusing: bool) {
        lock(&self.state).refusing = refusing;
    }

    pub fn lose_sends(&self, lose: impl FnMut(&HubDatagram) -> bool + Send + 'static) {
        lock(&self.state).loss = Some(Box::new(lose));
    }

    pub fn stall_sends(&self, stall: impl FnMut(&[u8]) -> Option<Duration> + Send + 'static) {
        lock(&self.state).stall = Some(Box::new(stall));
    }

    pub fn hold_next_send(&self, matching: impl FnMut(&HubDatagram) -> bool + Send + 'static) -> HeldSend {
        let gate = Arc::new(Gate::default());
        let mut state = lock(&self.state);
        assert!(state.hold.is_none(), "one send is held at a time");
        state.hold = Some((Box::new(matching), Arc::clone(&gate)));
        HeldSend { gate, hub: Arc::downgrade(&self.state) }
    }

    pub fn next_sent(&self, timeout: Duration) -> Option<HubDatagram> {
        lock(&self.sent).recv_timeout(timeout).ok()
    }
}

pub struct HubEnd {
    source: [u8; 4],
    inbox: Mutex<Receiver<HubDatagram>>,
    state: Arc<Mutex<HubState>>,
}

impl HubEnd {
    pub fn source(&self) -> [u8; 4] {
        self.source
    }
}

impl ClusterLink for HubEnd {
    fn send(&self, datagram: &[u8]) -> Result<(), ClusterLinkError> {
        if datagram.len() > MAX_CLUSTER_DATAGRAM_BYTES {
            return Err(ClusterLinkError::TooLarge);
        }
        let stalled = lock(&self.state).stall.as_mut().and_then(|stall| stall(datagram));
        if let Some(pause) = stalled {
            // sleep-ok: the stall a test asks for, before the hub stamps the send
            std::thread::sleep(pause);
        }
        let probe = HubDatagram { source: self.source, bytes: datagram.to_vec(), at: Instant::now() };
        let held = lock(&self.state).take_hold(&probe);
        if let Some(gate) = held {
            gate.hold_the_sender(probe.at);
        }
        let datagram = HubDatagram { source: self.source, bytes: datagram.to_vec(), at: Instant::now() };
        let mut state = lock(&self.state);
        if state.refusing {
            return Err(ClusterLinkError::Io(ErrorKind::ConnectionRefused));
        }
        let lost = state.loss.as_mut().is_some_and(|lose| lose(&datagram));
        if !lost {
            state.deliver(&datagram);
        }
        let _ = state.sent.send(datagram);
        Ok(())
    }

    fn receive(
        &self,
        buffer: &mut ClusterReceiveBuffer,
        timeout: Duration,
    ) -> Result<Received, ClusterLinkError> {
        let Ok(datagram) = lock(&self.inbox).recv_timeout(timeout) else {
            return Ok(Received::TimedOut);
        };
        let kept = datagram.bytes.len().min(buffer.len());
        buffer[..kept].copy_from_slice(&datagram.bytes[..kept]);
        Ok(Received::of(datagram.bytes.len(), datagram.source))
    }
}

pub struct ClusterHubBinder {
    hub: Arc<ClusterHub>,
    source: [u8; 4],
}

impl ClusterHubBinder {
    pub fn new(hub: Arc<ClusterHub>, source: [u8; 4]) -> Self {
        Self { hub, source }
    }
}

impl ClusterLinkBinder for ClusterHubBinder {
    fn bind(&self, _port: u16) -> Result<Arc<dyn ClusterLink>, ClusterLinkError> {
        Ok(Arc::new(self.hub.attach_at(self.source)))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use dali2rust_platform::cluster_link::CLUSTER_RECEIVE_BUFFER_BYTES;

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(5);
    const BRIEF_WAIT: Duration = Duration::from_millis(20);
    const NEIGHBOUR: [u8; 4] = [192, 168, 1, 50];
    const PULSE: &[u8] = b"pulse";
    const HELLO: &[u8] = b"hello";

    fn receive(end: &HubEnd) -> (Received, Vec<u8>) {
        let mut buffer = [0; CLUSTER_RECEIVE_BUFFER_BYTES];
        let got = end.receive(&mut buffer, PATIENCE).expect("receive");
        let len = match got {
            Received::Datagram { len, .. } => len,
            _ => 0,
        };
        (got, buffer[..len].to_vec())
    }

    fn assert_silent(end: &HubEnd) {
        let mut buffer = [0; CLUSTER_RECEIVE_BUFFER_BYTES];
        assert_eq!(end.receive(&mut buffer, BRIEF_WAIT), Ok(Received::TimedOut));
    }

    #[test]
    fn a_datagram_reaches_every_other_end_and_not_its_sender() {
        let hub = ClusterHub::new();
        let (a, b, c) = (hub.attach(), hub.attach(), hub.attach());
        a.send(PULSE).expect("send");
        for end in [&b, &c] {
            let (got, bytes) = receive(end);
            assert_eq!(got, Received::Datagram { len: PULSE.len(), source: a.source() });
            assert_eq!(bytes, PULSE);
        }
        assert_silent(&a);
    }

    #[test]
    fn a_lost_datagram_reaches_nobody_and_is_still_seen_as_sent() {
        let hub = ClusterHub::new();
        let (a, b) = (hub.attach(), hub.attach());
        hub.lose_sends(|datagram| datagram.bytes == PULSE);
        a.send(PULSE).expect("a lost datagram still leaves its sender");
        a.send(HELLO).expect("send");
        let (_, bytes) = receive(&b);
        assert_eq!(bytes, HELLO, "the lost datagram never arrived");
        assert_eq!(hub.next_sent(PATIENCE).map(|sent| sent.bytes), Some(PULSE.to_vec()));
    }

    #[test]
    fn a_held_send_waits_for_its_release_and_only_the_first_matching_one_is_held() {
        let hub = Arc::new(ClusterHub::new());
        let (a, b) = (Arc::new(hub.attach()), hub.attach());
        let held = hub.hold_next_send(|datagram| datagram.bytes == PULSE);
        let before = Instant::now();
        let sender = std::thread::spawn({
            let a = Arc::clone(&a);
            move || a.send(PULSE).expect("send")
        });
        let held_at = held.wait_held(PATIENCE).expect("the first pulse is held");
        assert!(held_at >= before, "the hold is stamped when the send reached the hub");
        let unheld_source = b.source();
        let unheld = std::thread::spawn(move || b.send(PULSE).expect("send"));
        let next = hub.next_sent(PATIENCE).expect("a second matching send is not held");
        assert_eq!((next.source, next.bytes), (unheld_source, PULSE.to_vec()), "only the first matching send waits");
        unheld.join().expect("the unheld sender returns");
        assert_eq!(hub.next_sent(BRIEF_WAIT), None, "the held pulse has not left");
        drop(held);
        sender.join().expect("the sender returns once the handle is dropped");
        let left = hub.next_sent(PATIENCE).expect("the held pulse leaves");
        assert_eq!((left.source, left.bytes), (a.source(), PULSE.to_vec()));
        assert!(left.at >= held_at, "a held send is stamped when it leaves");
    }

    #[test]
    fn a_hold_dropped_before_its_match_holds_nothing_and_frees_its_place() {
        let hub = ClusterHub::new();
        let a = Arc::new(hub.attach());
        drop(hub.hold_next_send(|datagram| datagram.bytes == PULSE));
        let again = hub.hold_next_send(|datagram| datagram.bytes == PULSE);
        let sender = std::thread::spawn({
            let a = Arc::clone(&a);
            move || a.send(PULSE).expect("send")
        });
        assert!(again.wait_held(PATIENCE).is_some(), "the new hold takes the next match");
        assert_eq!(hub.next_sent(BRIEF_WAIT), None, "the held pulse has not left");
        again.release();
        sender.join().expect("the sender returns once released");
        assert_eq!(hub.next_sent(PATIENCE).map(|sent| sent.bytes), Some(PULSE.to_vec()));
    }

    #[test]
    fn every_end_has_its_own_address() {
        let hub = ClusterHub::new();
        let (a, b) = (hub.attach(), hub.attach());
        assert_ne!(a.source(), b.source());
    }

    #[test]
    fn an_injected_datagram_reaches_every_end_from_the_address_the_test_names() {
        let hub = ClusterHub::new();
        let (a, b) = (hub.attach(), hub.attach());
        hub.inject(NEIGHBOUR, HELLO);
        for end in [&a, &b] {
            let (got, bytes) = receive(end);
            assert_eq!(got, Received::Datagram { len: HELLO.len(), source: NEIGHBOUR });
            assert_eq!(bytes, HELLO);
        }
        assert_eq!(hub.next_sent(BRIEF_WAIT), None);
    }

    #[test]
    fn the_test_sees_what_each_end_sent_in_order() {
        let hub = ClusterHub::new();
        let (a, b) = (hub.attach(), hub.attach());
        a.send(b"first").expect("send");
        b.send(b"second").expect("send");
        let first = hub.next_sent(PATIENCE).expect("first");
        let second = hub.next_sent(PATIENCE).expect("second");
        assert_eq!((first.source, first.bytes), (a.source(), b"first".to_vec()));
        assert_eq!((second.source, second.bytes), (b.source(), b"second".to_vec()));
    }

    #[test]
    fn a_datagram_past_the_ceiling_is_refused_like_the_socket_refuses_it() {
        let hub = ClusterHub::new();
        let (a, b) = (hub.attach(), hub.attach());
        assert_eq!(a.send(&[0; MAX_CLUSTER_DATAGRAM_BYTES + 1]), Err(ClusterLinkError::TooLarge));
        assert_silent(&b);
        assert_eq!(hub.next_sent(BRIEF_WAIT), None);
    }

    #[test]
    fn an_injected_datagram_past_the_ceiling_arrives_as_oversize() {
        let hub = ClusterHub::new();
        let a = hub.attach();
        hub.inject(NEIGHBOUR, &[0; MAX_CLUSTER_DATAGRAM_BYTES * 2]);
        assert_eq!(receive(&a).0, Received::Oversize { source: NEIGHBOUR });
    }

    #[test]
    fn a_binder_attaches_every_bind_at_the_address_it_was_given() {
        let hub = Arc::new(ClusterHub::new());
        let watcher = hub.attach();
        let binder = ClusterHubBinder::new(Arc::clone(&hub), NEIGHBOUR);
        let first = binder.bind(1).expect("bind");
        drop(first);
        let second = binder.bind(2).expect("bind");
        second.send(PULSE).expect("send");
        assert_eq!(receive(&watcher).0, Received::Datagram { len: PULSE.len(), source: NEIGHBOUR });
    }

    #[test]
    fn a_dropped_end_leaves_the_others_connected() {
        let hub = ClusterHub::new();
        let (a, b, c) = (hub.attach(), hub.attach(), hub.attach());
        drop(b);
        a.send(b"still").expect("send");
        assert_eq!(receive(&c).1, b"still");
    }
}
