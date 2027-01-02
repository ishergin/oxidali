use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dali2rust_views::ws::{
    error_frame, hello_frame, parse_client_request, subscription_ack_frame, Channel, ClientRequest,
    DropNotice, RequestError, SubscriptionAck, V1_CHANNELS,
};
use dali2rust_bsp::esp_thread::StackHome;
use dali2rust_bsp::log_ring::{LogRing, ARMED_LEVEL, LOG_REPLAY_LINES};
use dali2rust_bsp::stack_runner::{RunError, RunnerPool};
use dali2rust_bsp::std_thread_stack::EVENT_WORKER_STACK;
use dali2rust_contracts::msg::ErrorCode;
use dali2rust_platform::dali::SnifferTap;
use dali2rust_platform::logs::LogLevel;

use crate::counters::WsCounters;
use crate::runtime::reader::ClientFrames;
use crate::runtime::sink::WsSink;

pub const MAX_WS_CLIENTS: usize = 4;
const SENDERS_PER_CLIENT_SLOT: usize = 2;

const READER_SLOT_HEADROOM: usize = 1;

const CLIENT_QUEUE_DEPTH: usize = 32;

pub const SENDER_BATCH_FRAMES: usize = CLIENT_QUEUE_DEPTH + 1;

pub(crate) const STATES_IN_A_SENDING: usize = CLIENT_QUEUE_DEPTH / 2 / dali2rust_views::ws::RUNTIME_STATE_CHANNELS.len();

const MAX_CLIENT_QUEUE_BYTES: usize = 16 * 1024;

const _: () = assert!(dali2rust_views::ws::CLUSTER_STATUS_FRAME_CEILING_BYTES <= MAX_CLIENT_QUEUE_BYTES);

const DEFAULT_LOG_LEVEL: LogLevel = LogLevel::Info;

const CHANNEL_COUNT: usize = V1_CHANNELS.len();

pub type ClientId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterRejected {
    CapacityExhausted,
    OriginRejected,
}

pub const CLOSE_POLICY_VIOLATION: u16 = 1008;

pub const CLOSE_TRY_AGAIN_LATER: u16 = 1013;

pub const fn close_code(reason: RegisterRejected) -> u16 {
    match reason {
        RegisterRejected::CapacityExhausted => CLOSE_TRY_AGAIN_LATER,
        RegisterRejected::OriginRejected => CLOSE_POLICY_VIOLATION,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WsHubConfig {
    pub max_clients: usize,
    pub queue_depth: usize,
}

impl Default for WsHubConfig {
    fn default() -> Self {
        Self {
            max_clients: MAX_WS_CLIENTS,
            queue_depth: CLIENT_QUEUE_DEPTH,
        }
    }
}

fn most_verbose_log_level(clients: &[Client]) -> LogLevel {
    clients
        .iter()
        .filter_map(|client| client.log_level)
        .max()
        .unwrap_or(ARMED_LEVEL)
        .max(ARMED_LEVEL)
}

#[cfg(test)]
pub(crate) fn leaked_test_ring() -> &'static LogRing {
    // SAFETY: test-only leak; the ring must outlive the hub that borrows it.
    Box::leak(Box::new(LogRing::new()))
}

struct Client {
    id: ClientId,
    tx: std::sync::mpsc::SyncSender<Arc<str>>,
    closed: Arc<std::sync::atomic::AtomicBool>,
    queued_bytes: Arc<std::sync::atomic::AtomicUsize>,
    subscriptions: u16,
    dropped: [u32; CHANNEL_COUNT],
    dropped_global: u32,
    log_level: Option<LogLevel>,
    behind_since: Option<Instant>,
}

impl Client {
    fn is_subscribed(&self, channel: Channel) -> bool {
        self.subscriptions & channel.bit() != 0
    }

    fn channels(&self) -> Vec<Channel> {
        V1_CHANNELS
            .iter()
            .copied()
            .filter(|c| self.is_subscribed(*c))
            .collect()
    }

    fn behind_for(&mut self, now: Instant) -> Option<Duration> {
        if self.queued_bytes.load(Ordering::Relaxed) == 0 {
            self.behind_since = None;
            return None;
        }
        Some(now.saturating_duration_since(*self.behind_since.get_or_insert(now)))
    }

    fn enqueue(&self, payload: Arc<str>) -> Result<(), std::sync::mpsc::TrySendError<Arc<str>>> {
        let len = payload.len();
        if self.queued_bytes.load(Ordering::Relaxed).saturating_add(len) > MAX_CLIENT_QUEUE_BYTES {
            return Err(std::sync::mpsc::TrySendError::Full(payload));
        }
        self.queued_bytes.fetch_add(len, Ordering::Relaxed);
        match self.tx.try_send(payload) {
            Ok(()) => Ok(()),
            Err(e) => {
                self.queued_bytes.fetch_sub(len, Ordering::Relaxed);
                Err(e)
            }
        }
    }
}

pub struct WsHub {
    config: WsHubConfig,
    senders: RunnerPool,
    readers: RunnerPool,
    clients: Mutex<Vec<Client>>,
    arrived: std::sync::Condvar,
    next_id: AtomicU32,
    subscriptions: AtomicU16,
    counters: Arc<WsCounters>,
    tap: Arc<SnifferTap>,
    log_ring: &'static LogRing,
}

impl WsHub {
    pub fn new(
        config: WsHubConfig,
        counters: Arc<WsCounters>,
        tap: Arc<SnifferTap>,
        log_ring: &'static LogRing,
    ) -> Arc<Self> {
        log_ring.set_min_level(ARMED_LEVEL);
        Arc::new(Self {
            config,
            senders: sender_pool(config.max_clients),
            readers: reader_pool(config.max_clients),
            clients: Mutex::new(Vec::new()),
            arrived: std::sync::Condvar::new(),
            next_id: AtomicU32::new(1),
            subscriptions: AtomicU16::new(0),
            counters,
            tap,
            log_ring,
        })
    }

    pub fn start_reader<F>(&self, job: F) -> Result<(), RunError>
    where
        F: FnOnce() + Send + 'static,
    {
        self.readers.start(job)
    }

    pub fn sender_slots(&self) -> usize {
        self.config.max_clients * SENDERS_PER_CLIENT_SLOT
    }

    pub fn log_ring(&self) -> &'static LogRing {
        self.log_ring
    }

    pub fn counters(&self) -> &Arc<WsCounters> {
        &self.counters
    }

    pub fn note_rejected_upgrade(&self) {
        WsCounters::bump(&self.counters.upgrades_rejected_total, 1);
    }

    pub fn register(&self, sink: Box<dyn WsSink>) -> Result<ClientId, RegisterRejected> {
        let mut clients = self.lock();
        if clients.len() >= self.config.max_clients {
            self.note_rejected_upgrade();
            return Err(RegisterRejected::CapacityExhausted);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = std::sync::mpsc::sync_channel(self.config.queue_depth);
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let queued_bytes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        clients.push(Client {
            id,
            tx,
            closed: Arc::clone(&closed),
            queued_bytes: Arc::clone(&queued_bytes),
            subscriptions: 0,
            dropped: [0; CHANNEL_COUNT],
            dropped_global: 0,
            log_level: None,
            behind_since: None,
        });
        self.counters.client_connected();
        self.arrived.notify_all();
        drop(clients);
        let counters = Arc::clone(&self.counters);
        let ends = Box::new(SenderEnds { id, sink, rx, closed, queued_bytes, counters });
        if start_sender(&self.senders, ends).is_err() {
            self.unregister(id);
            self.note_rejected_upgrade();
            return Err(RegisterRejected::CapacityExhausted);
        }
        self.send_direct(id, hello_frame());
        Ok(id)
    }

    pub fn unregister(&self, id: ClientId) {
        let mut clients = self.lock();
        let before = clients.len();
        clients.retain(|c| c.id != id);
        if before != clients.len() {
            self.counters.client_disconnected();
            self.refresh_gates(&clients);
        }
    }

    pub fn client_count(&self) -> usize {
        self.lock().len()
    }

    pub fn knows(&self, id: ClientId) -> bool {
        self.lock().iter().any(|c| c.id == id)
    }

    pub fn handle_client_text(&self, id: ClientId, text: &str) {
        self.answer_request(id, parse_client_request(text));
    }

    #[inline(never)]
    fn answer_request(&self, id: ClientId, parsed: Result<ClientRequest, RequestError>) {
        let reply = match parsed {
            Ok(request) => self.apply_request(id, request),
            Err(err) => error_frame(err.code, &err.message),
        };
        self.send_direct(id, reply);
    }

    pub fn rejection_frame(reason: RegisterRejected) -> String {
        match reason {
            RegisterRejected::CapacityExhausted => error_frame(
                ErrorCode::WsClientsExhausted,
                "websocket client limit reached",
            ),
            RegisterRejected::OriginRejected => {
                error_frame(ErrorCode::WsOriginRejected, "origin not allowed")
            }
        }
    }

    fn apply_request(&self, id: ClientId, request: ClientRequest) -> String {
        let mut clients = self.lock();
        let Some(client) = clients.iter_mut().find(|c| c.id == id) else {
            return error_frame(ErrorCode::NotFound, "client is gone");
        };
        let mut replay = false;
        let (ack, channels) = match request {
            ClientRequest::Subscribe { channels, log_level } => {
                let wants_logs = channels.contains(&Channel::Logs);
                let first_logs_subscribe = wants_logs && client.log_level.is_none();
                for channel in channels {
                    client.subscriptions |= channel.bit();
                }
                if wants_logs {
                    client.log_level = Some(log_level.unwrap_or(DEFAULT_LOG_LEVEL));
                }
                replay = first_logs_subscribe;
                (SubscriptionAck::Subscribed, client.channels())
            }
            ClientRequest::Unsubscribe(list) => {
                for channel in list {
                    client.subscriptions &= !channel.bit();
                    client.dropped[channel.slot()] = 0;
                    if channel == Channel::Logs {
                        client.log_level = None;
                    }
                }
                (SubscriptionAck::Unsubscribed, client.channels())
            }
        };
        self.refresh_gates(&clients);
        drop(clients);
        if replay {
            self.log_ring.request_replay(LOG_REPLAY_LINES);
        }
        subscription_ack_frame(ack, &channels)
    }

    fn refresh_gates(&self, clients: &[Client]) {
        let mask = clients.iter().fold(0u16, |mask, c| mask | c.subscriptions);
        self.subscriptions.store(mask, Ordering::Relaxed);
        self.tap.set_enabled(mask & Channel::Sniffer.bit() != 0);
        self.log_ring.set_min_level(most_verbose_log_level(clients));
    }

    fn send_direct(&self, id: ClientId, text: String) {
        let clients = self.lock();
        if let Some(client) = clients.iter().find(|c| c.id == id) {
            let _ = client.enqueue(Arc::from(text));
        }
    }

    pub fn announce_owed_losses(&self) {
        let mut clients = self.lock();
        for client in clients.iter_mut() {
            if notify_inbox_loss(client) {
                let _ = V1_CHANNELS.iter().all(|channel| notify_channel_loss(client, *channel));
            }
        }
    }

    pub fn broadcast(&self, channel: Channel, frame: &str) {
        self.broadcast_counting(channel, frame, 1);
    }

    pub fn log_level_cohorts(&self) -> Vec<LogLevel> {
        let clients = self.lock();
        let mut levels: Vec<LogLevel> = clients
            .iter()
            .filter(|client| client.is_subscribed(Channel::Logs))
            .filter_map(|client| client.log_level)
            .collect();
        levels.sort_unstable();
        levels.dedup();
        levels
    }

    pub fn broadcast_to_log_level(&self, level: LogLevel, frame: &str, loss_weight: u32) {
        let mut clients = self.lock();
        let payload: Arc<str> = Arc::from(frame);
        let mut sent = 0u32;
        let mut dropped = 0u32;
        for client in clients
            .iter_mut()
            .filter(|c| c.is_subscribed(Channel::Logs) && c.log_level == Some(level))
        {
            match deliver(client, Channel::Logs, &payload, loss_weight) {
                Delivery::Sent => sent += 1,
                Delivery::Dropped => dropped += 1,
                Delivery::Gone => {}
            }
        }
        drop(clients);
        WsCounters::bump(&self.counters.events_sent_total, sent);
        WsCounters::bump(&self.counters.events_dropped_total, dropped);
    }

    pub fn broadcast_counting(&self, channel: Channel, frame: &str, loss_weight: u32) {
        if !self.any_subscriber(channel) {
            return;
        }
        let mut clients = self.lock();
        let payload: Arc<str> = Arc::from(frame);
        let mut sent = 0u32;
        let mut dropped = 0u32;
        for client in clients.iter_mut().filter(|c| c.is_subscribed(channel)) {
            match deliver(client, channel, &payload, loss_weight) {
                Delivery::Sent => sent += 1,
                Delivery::Dropped => dropped += 1,
                Delivery::Gone => {}
            }
        }
        drop(clients);
        WsCounters::bump(&self.counters.events_sent_total, sent);
        WsCounters::bump(&self.counters.events_dropped_total, dropped);
    }

    pub fn note_inbox_overflow(&self, count: u32) {
        if count == 0 {
            return;
        }
        WsCounters::bump(&self.counters.inbox_overflow_total, count);
        let mut clients = self.lock();
        for client in clients.iter_mut() {
            client.dropped_global = client.dropped_global.saturating_add(count);
            let _ = notify_inbox_loss(client);
        }
    }

    pub fn reap_closed(&self) {
        let mut clients = self.lock();
        let before = clients.len();
        clients.retain(|c| !c.closed.load(Ordering::Relaxed));
        let removed = before - clients.len();
        for _ in 0..removed {
            self.counters.client_disconnected();
        }
        if removed > 0 {
            self.refresh_gates(&clients);
        }
    }

    pub fn any_subscriber(&self, channel: Channel) -> bool {
        self.subscriptions.load(Ordering::Relaxed) & channel.bit() != 0
    }

    pub fn behind_for(&self, channels: &[Channel], now: Instant) -> Option<Duration> {
        let mut clients = self.lock();
        let readers = clients.iter_mut().filter(|client| channels.iter().any(|channel| client.is_subscribed(*channel)));
        readers.filter_map(|client| client.behind_for(now)).min()
    }

    pub fn has_clients(&self) -> bool {
        WsCounters::load(&self.counters.clients) > 0
    }

    pub fn wait_for_clients(&self, timeout: Duration) {
        let guard = self.lock();
        if !guard.is_empty() {
            return;
        }
        let _ = self.arrived.wait_timeout(guard, timeout);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Client>> {
        self.clients
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

enum Delivery {
    Sent,
    Dropped,
    Gone,
}

fn deliver(
    client: &mut Client,
    channel: Channel,
    payload: &Arc<str>,
    loss_weight: u32,
) -> Delivery {
    if !notify_inbox_loss(client) || !notify_channel_loss(client, channel) {
        return count_drop(client, channel, loss_weight);
    }
    match client.enqueue(Arc::clone(payload)) {
        Ok(()) => Delivery::Sent,
        Err(std::sync::mpsc::TrySendError::Full(_)) => count_drop(client, channel, loss_weight),
        Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
            client.closed.store(true, Ordering::Relaxed);
            Delivery::Gone
        }
    }
}

fn count_drop(client: &mut Client, channel: Channel, lost: u32) -> Delivery {
    client.dropped[channel.slot()] = client.dropped[channel.slot()].saturating_add(lost);
    Delivery::Dropped
}

fn push_notice(client: &mut Client, notice: &DropNotice) -> bool {
    match client.enqueue(Arc::from(notice.to_frame())) {
        Ok(()) => true,
        Err(std::sync::mpsc::TrySendError::Full(_)) => false,
        Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
            client.closed.store(true, Ordering::Relaxed);
            true
        }
    }
}

fn notify_inbox_loss(client: &mut Client) -> bool {
    let owed = client.dropped_global;
    if owed == 0 {
        return true;
    }
    let notice = DropNotice {
        channel: None,
        dropped_count: owed,
    };
    if !push_notice(client, &notice) {
        return false;
    }
    client.dropped_global = 0;
    true
}

fn notify_channel_loss(client: &mut Client, channel: Channel) -> bool {
    let owed = client.dropped[channel.slot()];
    if owed == 0 {
        return true;
    }
    let notice = DropNotice {
        channel: Some(channel),
        dropped_count: owed,
    };
    if !push_notice(client, &notice) {
        return false;
    }
    client.dropped[channel.slot()] = 0;
    true
}

impl ClientFrames for WsHub {
    fn text(&self, id: ClientId, text: &str) {
        self.handle_client_text(id, text);
    }

    fn serves(&self, id: ClientId) -> bool {
        self.knows(id)
    }

    fn forget(&self, id: ClientId) {
        self.unregister(id);
    }
}

fn fill_batch(
    rx: &std::sync::mpsc::Receiver<Arc<str>>,
    first: Arc<str>,
    batch: &mut Vec<Arc<str>>,
) {
    batch.clear();
    batch.push(first);
    batch.extend(rx.try_iter().take(SENDER_BATCH_FRAMES - 1));
}

fn reader_pool(max_clients: usize) -> RunnerPool {
    RunnerPool::new(
        c"ws-reader",
        EVENT_WORKER_STACK,
        StackHome::ExternalOnXip,
        max_clients.saturating_add(READER_SLOT_HEADROOM),
    )
}

fn sender_pool(max_clients: usize) -> RunnerPool {
    RunnerPool::new(
        c"ws-client",
        EVENT_WORKER_STACK,
        StackHome::ExternalOnXip,
        max_clients.saturating_mul(SENDERS_PER_CLIENT_SLOT),
    )
}

fn start_sender(senders: &RunnerPool, client: Box<SenderEnds>) -> Result<(), RunError> {
    let id = client.id;
    senders
        .start(move || client.serve())
        .inspect_err(|err| log::warn!("ws: no sender for client {id} ({err}); refusing it"))
}

struct SenderEnds {
    id: ClientId,
    sink: Box<dyn WsSink>,
    rx: std::sync::mpsc::Receiver<Arc<str>>,
    closed: Arc<std::sync::atomic::AtomicBool>,
    queued_bytes: Arc<std::sync::atomic::AtomicUsize>,
    counters: Arc<WsCounters>,
}

impl SenderEnds {
    fn serve(self: Box<Self>) {
        self.pump();
        self.shut();
    }

    fn pump(&self) {
        let mut batch: Vec<Arc<str>> = Vec::with_capacity(SENDER_BATCH_FRAMES);
        while let Ok(first) = self.rx.recv() {
            fill_batch(&self.rx, first, &mut batch);
            let sent = self.sink.send_batch(&batch);
            self.release_bytes(&batch);
            if sent.is_err() {
                WsCounters::bump(&self.counters.send_failures_total, 1);
                return;
            }
            batch.clear();
        }
    }

    fn release_bytes(&self, batch: &[Arc<str>]) {
        let bytes: usize = batch.iter().map(|frame| frame.len()).sum();
        self.queued_bytes.fetch_sub(bytes, Ordering::Relaxed);
    }

    #[allow(
        clippy::boxed_local,
        reason = "boxed, the ends stay off the ws-client stack: its frame holds a pointer"
    )]
    fn shut(self: Box<Self>) {
        for text in self.rx.try_iter() {
            self.queued_bytes.fetch_sub(text.len(), Ordering::Relaxed);
        }
        let Self { sink, rx, closed, .. } = *self;
        drop(rx);
        closed.store(true, Ordering::Relaxed);
        sink.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::sink::WsSinkError;
    use dali2rust_test_support::wait_until;
    use std::sync::mpsc::{Receiver, Sender};
    use std::sync::Condvar;
    use std::time::Duration;

    const OVERFILL_BROADCASTS: usize = 8;

    struct RecordingSink {
        tx: Mutex<Sender<String>>,
        gate: Arc<Mutex<bool>>,
    }

    impl WsSink for RecordingSink {
        fn send_batch(&self, frames: &[Arc<str>]) -> Result<(), WsSinkError> {
            if *self.gate.lock().unwrap() {
                return Err(WsSinkError::Closed);
            }
            let tx = self.tx.lock().unwrap();
            for frame in frames {
                tx.send(frame.to_string()).map_err(|_| WsSinkError::Closed)?;
            }
            Ok(())
        }
        fn close(&self) {}
    }

    fn hub() -> (Arc<WsHub>, Arc<SnifferTap>) {
        let (tap, _rx) = SnifferTap::new(8);
        let hub = WsHub::new(
            WsHubConfig::default(),
            Arc::new(WsCounters::default()),
            Arc::clone(&tap),
            leaked_test_ring(),
        );
        (hub, tap)
    }

    fn connect(hub: &WsHub) -> (ClientId, Receiver<String>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let sink = RecordingSink {
            tx: Mutex::new(tx),
            gate: Arc::new(Mutex::new(false)),
        };
        let id = hub.register(Box::new(sink)).expect("register");
        (id, rx)
    }

    struct ThreadSink {
        senders: Arc<Mutex<std::collections::HashSet<std::thread::ThreadId>>>,
        closes: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl WsSink for ThreadSink {
        fn send_batch(&self, _frames: &[Arc<str>]) -> Result<(), WsSinkError> {
            self.senders.lock().unwrap().insert(std::thread::current().id());
            Ok(())
        }
        fn close(&self) {
            self.closes.fetch_add(1, Ordering::Relaxed);
        }
    }

    const SENDER_POOL: usize = MAX_WS_CLIENTS * SENDERS_PER_CLIENT_SLOT;

    #[test]
    fn clients_that_come_and_go_reuse_the_sender_threads() {
        const CLIENTS_IN_TURN: usize = 3 * SENDER_POOL;
        let (hub, _tap) = hub();
        let senders = Arc::new(Mutex::new(std::collections::HashSet::new()));
        let closes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        for turn in 1..=CLIENTS_IN_TURN {
            let sink = ThreadSink { senders: Arc::clone(&senders), closes: Arc::clone(&closes) };
            let id = hub.register(Box::new(sink)).expect("register");
            hub.unregister(id);
            wait_until(|| closes.load(Ordering::Relaxed) == turn, Duration::from_secs(2));
        }
        let threads = senders.lock().unwrap().len();
        assert!(
            threads <= SENDER_POOL,
            "{CLIENTS_IN_TURN} clients in turn were served by {threads} sender threads"
        );
    }

    fn connect_held(hub: &WsHub, gate: &Arc<Mutex<bool>>) -> ClientId {
        let (tx, _rx) = std::sync::mpsc::channel();
        let sink = RecordingSink { tx: Mutex::new(tx), gate: Arc::clone(gate) };
        hub.register(Box::new(sink)).expect("register")
    }

    #[test]
    fn every_client_that_reconnects_while_its_old_sender_still_flushes_is_served() {
        let (hub, _tap) = hub();
        let gate = Arc::new(Mutex::new(false));
        let held = gate.lock().unwrap();
        let leaving: Vec<ClientId> = (0..MAX_WS_CLIENTS).map(|_| connect_held(&hub, &gate)).collect();
        for id in leaving {
            hub.unregister(id);
        }
        for _ in 0..MAX_WS_CLIENTS {
            let (_id, rx) = connect(&hub);
            assert!(next(&rx).contains("hello"), "a returning client got no hello");
        }
        drop(held);
    }

    #[test]
    fn a_client_finds_no_sender_once_every_sender_is_stuck_on_a_dead_socket() {
        let (hub, _tap) = hub();
        let gate = Arc::new(Mutex::new(false));
        let held = gate.lock().unwrap();
        for _ in 0..SENDER_POOL {
            let id = connect_held(&hub, &gate);
            hub.unregister(id);
        }
        let (tx, _rx) = std::sync::mpsc::channel();
        let sink = RecordingSink { tx: Mutex::new(tx), gate: Arc::new(Mutex::new(false)) };
        assert!(matches!(hub.register(Box::new(sink)), Err(RegisterRejected::CapacityExhausted)));
        assert_eq!(hub.client_count(), 0, "a refused client left a slot behind");
        assert_eq!(WsCounters::load(&hub.counters().upgrades_rejected_total), 1);
        drop(held);
    }

    #[test]
    fn a_frame_the_socket_refuses_is_counted_and_a_served_client_counts_nothing() {
        let (hub, _tap) = hub();
        let (_served, rx) = connect(&hub);
        assert!(next(&rx).contains("hello"));
        assert_eq!(WsCounters::load(&hub.counters().send_failures_total), 0);
        let refusing = Arc::new(Mutex::new(true));
        let _dead = connect_held(&hub, &refusing);
        wait_until(
            || WsCounters::load(&hub.counters().send_failures_total) == 1,
            Duration::from_secs(2),
        );
        wait_until(
            || {
                hub.reap_closed();
                hub.client_count() == 1
            },
            Duration::from_secs(2),
        );
        assert_eq!(WsCounters::load(&hub.counters().send_failures_total), 1, "counted once per client");
    }

    fn next(rx: &Receiver<String>) -> String {
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .expect("frame")
    }

    #[test]
    fn the_subscription_mask_matches_the_clients_after_every_mutation() {
        let (hub, _tap) = hub();
        let expected = |hub: &WsHub| {
            hub.lock()
                .iter()
                .fold(0u16, |mask, c| mask | c.subscriptions)
        };
        let check = |hub: &WsHub, label: &str| {
            assert_eq!(
                hub.subscriptions.load(Ordering::Relaxed),
                expected(hub),
                "{label}"
            );
        };

        check(&hub, "empty hub");

        let (a, rx_a) = connect(&hub);
        let _hello = next(&rx_a);
        check(&hub, "after register, before any subscribe");

        hub.handle_client_text(a, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);
        let _ack = next(&rx_a);
        check(&hub, "after subscribe");
        assert!(hub.any_subscriber(Channel::VirtualLamps));

        let (b, rx_b) = connect(&hub);
        let _hello_b = next(&rx_b);
        hub.handle_client_text(b, r#"{"op":"subscribe","channels":["groups"]}"#);
        let _ack_b = next(&rx_b);
        check(&hub, "two clients, disjoint channels");
        assert!(hub.any_subscriber(Channel::Groups));

        hub.handle_client_text(a, r#"{"op":"unsubscribe","channels":["virtual_lamps"]}"#);
        let _ack = next(&rx_a);
        check(&hub, "after unsubscribe");
        assert!(!hub.any_subscriber(Channel::VirtualLamps));

        hub.unregister(b);
        check(&hub, "after unregister");
        assert!(
            !hub.any_subscriber(Channel::Groups),
            "the only groups subscriber left"
        );

        let (doomed_tx, _doomed_rx) = std::sync::mpsc::channel();
        let doomed = hub
            .register(Box::new(RecordingSink {
                tx: Mutex::new(doomed_tx),
                gate: Arc::new(Mutex::new(true)),
            }))
            .expect("register");
        hub.handle_client_text(doomed, r#"{"op":"subscribe","channels":["sniffer"]}"#);
        assert!(hub.any_subscriber(Channel::Sniffer));
        wait_until(
            || {
                hub.reap_closed();
                hub.client_count() == 1
            },
            Duration::from_secs(2),
        );
        check(&hub, "after reap");
        assert!(
            !hub.any_subscriber(Channel::Sniffer),
            "a reaped client must not keep its channel alive"
        );
    }

    #[test]
    fn an_upgraded_client_is_greeted_before_anything_else() {
        let (hub, _tap) = hub();
        let (_id, rx) = connect(&hub);
        assert!(next(&rx).contains("\"op\":\"hello\""));
    }

    #[test]
    fn the_ring_stays_armed_until_somebody_asks_for_more() {
        let (hub, _tap) = hub();
        let (id, rx) = connect(&hub);
        let _hello = next(&rx);
        assert_eq!(hub.log_ring().min_level(), ARMED_LEVEL as u8);

        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);
        let _ack = next(&rx);
        assert_eq!(
            hub.log_ring().min_level(),
            ARMED_LEVEL as u8,
            "a subscription to another channel must not open the log level"
        );
    }

    #[test]
    fn the_loudest_subscriber_sets_the_level_and_the_last_to_leave_restores_it() {
        let (hub, _tap) = hub();
        let (quiet, quiet_rx) = connect(&hub);
        let (loud, loud_rx) = connect(&hub);
        let _hello = (next(&quiet_rx), next(&loud_rx));

        hub.handle_client_text(quiet, r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":"warn"}}"#);
        let _ack = next(&quiet_rx);
        assert_eq!(hub.log_ring().min_level(), LogLevel::Warn as u8);

        hub.handle_client_text(loud, r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":"debug"}}"#);
        let _ack = next(&loud_rx);
        assert_eq!(hub.log_ring().min_level(), LogLevel::Debug as u8);

        hub.handle_client_text(loud, r#"{"op":"unsubscribe","channels":["logs"]}"#);
        let _ack = next(&loud_rx);
        assert_eq!(
            hub.log_ring().min_level(),
            LogLevel::Warn as u8,
            "the quiet subscriber is still watching"
        );

        hub.handle_client_text(quiet, r#"{"op":"unsubscribe","channels":["logs"]}"#);
        let _ack = next(&quiet_rx);
        assert_eq!(hub.log_ring().min_level(), ARMED_LEVEL as u8);
    }

    #[test]
    fn a_logs_subscription_without_a_level_opens_the_ring_to_info() {
        let (hub, _tap) = hub();
        let (id, rx) = connect(&hub);
        let _hello = next(&rx);

        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["logs"]}"#);
        let _ack = next(&rx);
        assert_eq!(hub.log_ring().min_level(), LogLevel::Info as u8);
    }

    #[test]
    fn subscribing_to_logs_asks_the_ring_to_rewind() {
        let (hub, _tap) = hub();
        let (id, rx) = connect(&hub);
        let _hello = next(&rx);
        assert_eq!(hub.log_ring().take_replay(), None);

        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["logs"]}"#);
        let _ack = next(&rx);
        assert!(
            hub.log_ring().take_replay().is_some(),
            "a subscribe must leave a rewind for the worker"
        );
    }

    #[test]
    fn subscribe_merges_and_acks_the_full_acting_set() {
        let (hub, _tap) = hub();
        let (id, rx) = connect(&hub);
        let _hello = next(&rx);
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);
        assert!(next(&rx).contains("virtual_lamps"));
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["groups"]}"#);
        let ack = next(&rx);
        assert!(ack.contains("virtual_lamps"), "{ack}");
        assert!(ack.contains("groups"), "{ack}");
    }

    #[test]
    fn a_rejected_subscribe_leaves_the_acting_set_untouched() {
        let (hub, _tap) = hub();
        let (id, rx) = connect(&hub);
        let _hello = next(&rx);
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);
        let _ack = next(&rx);
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["groups","nope"]}"#);
        assert!(next(&rx).contains("invalid_channel"));
        assert!(hub.any_subscriber(Channel::VirtualLamps));
        assert!(!hub.any_subscriber(Channel::Groups));
    }

    #[test]
    fn duplicate_subscribe_delivers_each_event_once() {
        let (hub, _tap) = hub();
        let (id, rx) = connect(&hub);
        let _hello = next(&rx);
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);
        let _ = next(&rx);
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);
        let _ = next(&rx);
        hub.broadcast(Channel::VirtualLamps, "EVENT");
        assert_eq!(next(&rx), "EVENT");
        assert!(rx
            .recv_timeout(std::time::Duration::from_millis(150))
            .is_err());
    }

    #[test]
    fn events_only_reach_subscribers_of_that_channel() {
        let (hub, _tap) = hub();
        let (id, rx) = connect(&hub);
        let _hello = next(&rx);
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["groups"]}"#);
        let _ = next(&rx);
        hub.broadcast(Channel::Scenes, "SCENE");
        hub.broadcast(Channel::Groups, "GROUP");
        assert_eq!(next(&rx), "GROUP");
    }

    #[test]
    fn the_client_cap_is_enforced_and_counted() {
        let (hub, _tap) = hub();
        let mut keep = Vec::new();
        for _ in 0..MAX_WS_CLIENTS {
            keep.push(connect(&hub));
        }
        let (tx, _rx) = std::sync::mpsc::channel();
        let over = hub.register(Box::new(RecordingSink {
            tx: Mutex::new(tx),
            gate: Arc::new(Mutex::new(false)),
        }));
        assert_eq!(over, Err(RegisterRejected::CapacityExhausted));
        assert_eq!(
            WsCounters::load(&hub.counters().upgrades_rejected_total),
            1
        );
        assert!(WsHub::rejection_frame(RegisterRejected::CapacityExhausted)
            .contains("ws_clients_exhausted"));
    }

    #[test]
    fn the_sniffer_tap_runs_only_while_somebody_is_watching() {
        let (hub, tap) = hub();
        let (id, rx) = connect(&hub);
        let _hello = next(&rx);
        assert!(!tap.is_enabled());
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["sniffer"]}"#);
        let _ = next(&rx);
        assert!(tap.is_enabled());
        hub.handle_client_text(id, r#"{"op":"unsubscribe","channels":["sniffer"]}"#);
        let _ = next(&rx);
        assert!(!tap.is_enabled());
    }

    #[test]
    fn a_new_hub_arms_a_ring_another_hub_left_at_a_subscriber_s_level() {
        let ring = leaked_test_ring();
        ring.set_min_level(LogLevel::Info);
        let (tap, _sniffer_rx) = SnifferTap::new(4);
        let _hub = WsHub::new(WsHubConfig::default(), Arc::new(WsCounters::default()), tap, ring);
        assert_eq!(ring.min_level(), ARMED_LEVEL as u8, "a hub with no client keeps no line below the armed level");
    }

    #[test]
    fn disconnecting_the_last_watcher_switches_the_tap_off() {
        let (hub, tap) = hub();
        let (id, rx) = connect(&hub);
        let _hello = next(&rx);
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["sniffer"]}"#);
        let _ = next(&rx);
        assert!(tap.is_enabled());
        hub.unregister(id);
        assert!(!tap.is_enabled());
        assert_eq!(hub.client_count(), 0);
    }

    #[test]
    fn a_reaped_watcher_never_switches_the_tap_off_under_a_live_one() {
        let (hub, tap) = hub();
        let (doomed_tx, _doomed_rx) = std::sync::mpsc::channel();
        let doomed = hub
            .register(Box::new(RecordingSink {
                tx: Mutex::new(doomed_tx),
                gate: Arc::new(Mutex::new(true)),
            }))
            .expect("register");
        hub.handle_client_text(doomed, r#"{"op":"subscribe","channels":["sniffer"]}"#);
        let (fresh, rx_fresh) = connect(&hub);
        let _hello = next(&rx_fresh);
        hub.handle_client_text(fresh, r#"{"op":"subscribe","channels":["sniffer"]}"#);
        let _ = next(&rx_fresh);
        assert!(tap.is_enabled());
        wait_until(
            || {
                hub.reap_closed();
                hub.client_count() == 1
            },
            Duration::from_secs(2),
        );
        assert!(
            tap.is_enabled(),
            "the reap ran after the subscribe and must not undo it"
        );
        hub.unregister(fresh);
        assert!(!tap.is_enabled());
    }

    fn blocking_hub() -> Arc<WsHub> {
        let (tap, _rx) = SnifferTap::new(8);
        WsHub::new(
            WsHubConfig {
                max_clients: 2,
                queue_depth: 2,
            },
            Arc::new(WsCounters::default()),
            tap,
            leaked_test_ring(),
        )
    }

    #[test]
    fn a_full_client_queue_drops_and_then_reports_what_it_lost() {
        let hub = blocking_hub();
        let (blocked_tx, _blocked_rx) = std::sync::mpsc::channel::<String>();
        let gate = Arc::new(Mutex::new(false));
        let held = gate.lock().unwrap();
        let id = hub
            .register(Box::new(RecordingSink {
                tx: Mutex::new(blocked_tx),
                gate: Arc::clone(&gate),
            }))
            .expect("register");
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);
        for _ in 0..64 {
            hub.broadcast(Channel::VirtualLamps, "EVENT");
        }
        assert!(
            WsCounters::load(&hub.counters().events_dropped_total) > 0,
            "a full queue must count its losses"
        );
        hub.reap_closed();
        assert_eq!(hub.client_count(), 1, "a slow client is not a gone client");
        drop(held);
    }

    #[test]
    fn a_client_is_shed_on_bytes_long_before_it_reaches_the_frame_cap() {
        let (tap, _rx) = SnifferTap::new(8);
        let hub = WsHub::new(
            WsHubConfig {
                max_clients: 2,
                queue_depth: 32,
            },
            Arc::new(WsCounters::default()),
            tap,
            leaked_test_ring(),
        );
        let (blocked_tx, _blocked_rx) = std::sync::mpsc::channel::<String>();
        let gate = Arc::new(Mutex::new(false));
        let held = gate.lock().unwrap();
        let id = hub
            .register(Box::new(RecordingSink {
                tx: Mutex::new(blocked_tx),
                gate: Arc::clone(&gate),
            }))
            .expect("register");
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);

        let fat = "x".repeat(4096);
        for _ in 0..32 {
            hub.broadcast(Channel::VirtualLamps, &fat);
        }
        let sent = WsCounters::load(&hub.counters().events_sent_total);
        let dropped = WsCounters::load(&hub.counters().events_dropped_total);

        assert!(dropped > 0, "a 128 KiB burst must be shed somewhere");
        assert!(
            sent <= 8,
            "bytes must bind before the frame cap: {sent} accepted of 32"
        );
        assert_eq!(
            sent + dropped,
            32,
            "every frame is either sent or counted, never neither"
        );
        drop(held);
    }

    #[test]
    fn a_client_whose_thread_has_gone_is_not_counted_as_a_drop() {
        let hub = blocking_hub();
        let (blocked_tx, blocked_rx) = std::sync::mpsc::channel::<String>();
        let id = hub
            .register(Box::new(RecordingSink {
                tx: Mutex::new(blocked_tx),
                gate: Arc::new(Mutex::new(true)),
            }))
            .expect("register");
        drop(blocked_rx);
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);
        wait_until(
            || {
                hub.broadcast(Channel::VirtualLamps, "EVENT");
                hub.reap_closed();
                hub.client_count() == 0
            },
            Duration::from_secs(2),
        );
        assert_eq!(hub.client_count(), 0, "the dead client must be reaped");
        let after_reap = WsCounters::load(&hub.counters().events_dropped_total);
        for _ in 0..64 {
            hub.broadcast(Channel::VirtualLamps, "EVENT");
        }
        assert_eq!(
            WsCounters::load(&hub.counters().events_dropped_total),
            after_reap,
            "a socket nobody holds cannot fall behind"
        );
    }

    #[test]
    fn each_refusal_closes_with_its_own_code() {
        assert_eq!(close_code(RegisterRejected::CapacityExhausted), 1013);
        assert_eq!(close_code(RegisterRejected::OriginRejected), 1008);
    }

    #[test]
    fn a_refused_origin_says_so_on_the_protocol() {
        let frame = WsHub::rejection_frame(RegisterRejected::OriginRejected);
        assert!(frame.contains("ws_origin_rejected"), "{frame}");
    }

    #[test]
    fn inbox_overflow_tells_every_client_its_whole_view_is_stale() {
        let (hub, _tap) = hub();
        let (id_a, rx_a) = connect(&hub);
        let (id_b, rx_b) = connect(&hub);
        let _ = (next(&rx_a), next(&rx_b));
        hub.handle_client_text(id_a, r#"{"op":"subscribe","channels":["groups"]}"#);
        hub.handle_client_text(id_b, r#"{"op":"subscribe","channels":["scenes"]}"#);
        let _ = (next(&rx_a), next(&rx_b));
        hub.note_inbox_overflow(5);
        for rx in [&rx_a, &rx_b] {
            let frame = next(rx);
            assert!(frame.contains("DropNotice"), "{frame}");
            assert!(frame.contains("\"channel\":\"*\""), "{frame}");
            assert!(frame.contains("\"dropped_count\":5"), "{frame}");
        }
        assert_eq!(WsCounters::load(&hub.counters().inbox_overflow_total), 5);
    }

    struct PausedSink {
        frames: Arc<Mutex<Vec<String>>>,
        hold: Arc<(Mutex<bool>, Condvar)>,
    }

    impl WsSink for PausedSink {
        fn send_batch(&self, frames: &[Arc<str>]) -> Result<(), WsSinkError> {
            let (lock, released) = &*self.hold;
            let mut held = lock.lock().unwrap();
            while *held {
                held = released.wait(held).unwrap();
            }
            drop(held);
            let mut seen = self.frames.lock().unwrap();
            seen.extend(frames.iter().map(|frame| frame.to_string()));
            Ok(())
        }
        fn close(&self) {}
    }

    fn find(frames: &Arc<Mutex<Vec<String>>>, needle: &str) -> Option<String> {
        frames
            .lock()
            .unwrap()
            .iter()
            .find(|f| f.contains(needle))
            .cloned()
    }

    #[test]
    fn an_inbox_notice_that_did_not_fit_is_retried_on_the_next_delivery() {
        let (tap, _tap_rx) = SnifferTap::new(8);
        let hub = WsHub::new(
            WsHubConfig {
                max_clients: 1,
                queue_depth: 2,
            },
            Arc::new(WsCounters::default()),
            tap,
            leaked_test_ring(),
        );
        let frames = Arc::new(Mutex::new(Vec::new()));
        let hold = Arc::new((Mutex::new(true), Condvar::new()));
        let id = hub
            .register(Box::new(PausedSink {
                frames: Arc::clone(&frames),
                hold: Arc::clone(&hold),
            }))
            .expect("register");
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["groups"]}"#);
        for _ in 0..OVERFILL_BROADCASTS {
            hub.broadcast(Channel::Groups, "EVENT");
        }
        assert!(
            WsCounters::load(&hub.counters().events_dropped_total) > 0,
            "precondition: the queue must be full, or the notice would have fit"
        );
        hub.note_inbox_overflow(3);
        assert!(
            find(&frames, "\"channel\":\"*\"").is_none(),
            "precondition: nothing can have been written while the sink is held"
        );

        *hold.0.lock().unwrap() = false;
        hold.1.notify_all();
        wait_until(
            || {
                hub.broadcast(Channel::Groups, "EVENT");
                find(&frames, "\"channel\":\"*\"").is_some()
            },
            Duration::from_secs(2),
        );
        let notice = find(&frames, "\"channel\":\"*\"").expect("wait_until returned");
        assert!(
            notice.contains("\"dropped_count\":3"),
            "the retried notice must still carry the whole debt: {notice}"
        );
    }


    #[test]
    fn a_loss_on_a_channel_that_falls_quiet_is_still_announced() {
        let (tap, _tap_rx) = SnifferTap::new(8);
        let hub = WsHub::new(
            WsHubConfig {
                max_clients: 1,
                queue_depth: 2,
            },
            Arc::new(WsCounters::default()),
            tap,
            leaked_test_ring(),
        );
        let frames = Arc::new(Mutex::new(Vec::new()));
        let hold = Arc::new((Mutex::new(true), Condvar::new()));
        let id = hub
            .register(Box::new(PausedSink {
                frames: Arc::clone(&frames),
                hold: Arc::clone(&hold),
            }))
            .expect("register");
        hub.handle_client_text(id, r#"{"op":"subscribe","channels":["groups"]}"#);
        for _ in 0..OVERFILL_BROADCASTS {
            hub.broadcast(Channel::Groups, "EVENT");
        }
        assert!(WsCounters::load(&hub.counters().events_dropped_total) > 0, "precondition: a frame was lost");

        *hold.0.lock().unwrap() = false;
        hold.1.notify_all();
        wait_until(
            || {
                hub.announce_owed_losses();
                find(&frames, "\"channel\":\"groups\"").is_some()
            },
            Duration::from_secs(2),
        );
        assert!(
            find(&frames, "DropNotice").is_some(),
            "the last frame of a quiet channel was lost; the client must hear of it without another frame"
        );
    }

    #[test]
    fn a_batch_never_outgrows_its_own_bound_however_much_is_queued() {
        const QUEUED: usize = SENDER_BATCH_FRAMES * 6;
        let (tx, rx) = std::sync::mpsc::sync_channel::<Arc<str>>(QUEUED);
        for index in 0..QUEUED {
            tx.send(Arc::from(format!("frame {index}").as_str()))
                .expect("room for the frame");
        }
        let first = rx.recv().expect("the first frame");
        let mut batch: Vec<Arc<str>> = Vec::with_capacity(SENDER_BATCH_FRAMES);
        fill_batch(&rx, first, &mut batch);
        assert_eq!(
            batch.len(),
            SENDER_BATCH_FRAMES,
            "one work item must not grow past the bound the deadline is derived from"
        );
        assert_eq!(&*batch[0], "frame 0", "the batch must start where the sender left off");
        assert_eq!(
            rx.try_iter().count(),
            QUEUED - SENDER_BATCH_FRAMES,
            "the rest stays queued for the next turn rather than being dropped"
        );
    }
}
