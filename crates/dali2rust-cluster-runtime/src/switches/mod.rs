#[cfg(test)]
mod tests;

use core::hash::{Hash, Hasher};
use core::mem::MaybeUninit;
use core::ptr;
use std::sync::{Mutex, MutexGuard, PoisonError};

use dali2rust_bsp::psram::PsramBox;
use dali2rust_contracts::msg::{fixed_text_64, FixedText64};
use dali2rust_domain::registry::{cluster_block, cluster_node_of, ClusterSwitchReadPort, ClusterSwitchView};

use crate::frame::{BirthMark, RecordRef, SwitchEntry, SwitchPage, RECORD_NUMBER_COUNT};

const SLOTS: usize = RECORD_NUMBER_COUNT as usize;

const CLOCK_STEP_MS: u64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Held {
    mark: BirthMark,
    on: bool,
    at_ms: u64,
    by: u8,
}

impl Held {
    const fn untouched(mark: BirthMark) -> Self {
        Self { mark, on: false, at_ms: 0, by: 0 }
    }

    const fn is_touched(&self) -> bool {
        self.at_ms > 0
    }

    const fn turn(&self) -> (u64, u8, bool) {
        (self.at_ms, self.by, self.on)
    }

    const fn birth(&self) -> (u32, u32) {
        (self.mark.generation, self.mark.nonce)
    }
}

impl From<&SwitchEntry> for Held {
    fn from(entry: &SwitchEntry) -> Self {
        let SwitchEntry { mark, on, at_ms, by, .. } = *entry;
        Self { mark, on, at_ms, by }
    }
}

struct Table {
    held: [Option<Held>; SLOTS],
    cluster: Option<FixedText64>,
    ahead_ms: u64,
    own_node: u8,
    settled: bool,
    deaf: bool,
}

pub struct SwitchBoard {
    table: Mutex<PsramBox<Table>>,
}

impl Default for SwitchBoard {
    fn default() -> Self {
        Self::new()
    }
}

impl SwitchBoard {
    #[must_use]
    pub fn new() -> Self {
        Self { table: Mutex::new(placed_table()) }
    }

    fn lock(&self) -> MutexGuard<'_, PsramBox<Table>> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn keep_own(&self, node: u8, live: impl Fn(u8) -> Option<BirthMark>) {
        for number in cluster_block(node) {
            let mark = live(number);
            let mut table = self.lock();
            table.own_node = node;
            if let Some(slot) = table.held.get_mut(usize::from(number)) {
                *slot = mark.map(|mark| slot.filter(|held| held.mark == mark).unwrap_or(Held::untouched(mark)));
            }
        }
    }

    pub(crate) fn drop_gone(&self, is_gone: impl Fn(RecordRef) -> bool) {
        for record in self.others() {
            if is_gone(record) {
                self.lock().drop_record(record);
            }
        }
    }

    fn others(&self) -> Vec<RecordRef> {
        let table = self.lock();
        let others = table.records().filter(|(record, _)| cluster_node_of(record.number) != table.own_node);
        others.map(|(record, _)| record).collect()
    }

    pub(crate) fn belong_to(&self, cluster: &str) {
        let cluster = fixed_text_64(cluster);
        let before = self.lock().cluster.replace(cluster.clone());
        if before.is_some_and(|before| before != cluster) {
            self.drop_gone(|_| true);
        }
    }

    pub(crate) fn settle(&self) {
        self.lock().settled = true;
    }

    pub(crate) fn note_deaf(&self, deaf: bool) {
        self.lock().deaf = deaf;
    }

    pub(crate) fn holds(&self, record: RecordRef) -> bool {
        self.lock().find(record).is_some()
    }

    pub(crate) fn turn(&self, record: RecordRef, on: bool, now_ms: u64) -> bool {
        let mut table = self.lock();
        let (clock_ms, by) = (table.clock(now_ms), table.own_node);
        let Some(held) = table.find_mut(record) else {
            return false;
        };
        let at_ms = clock_ms.max(held.at_ms.saturating_add(1));
        *held = Held { mark: held.mark, on, at_ms, by };
        true
    }

    pub(crate) fn hear(&self, page: &SwitchPage<'_>, now_ms: u64, is_gone: impl Fn(RecordRef) -> bool) {
        self.lock().follow_clock(page.clock_ms, now_ms);
        for entry in page.entries() {
            if !is_gone(RecordRef { number: entry.number, mark: entry.mark }) {
                self.lock().hear(&entry);
            }
        }
    }

    pub(crate) fn entries(&self, now_ms: u64) -> (u64, Vec<SwitchEntry>) {
        let table = self.lock();
        let entry = |(RecordRef { number, mark }, held): (RecordRef, Held)| {
            let Held { on, at_ms, by, .. } = held;
            SwitchEntry { number, mark, on, at_ms, by }
        };
        (table.clock(now_ms), table.records().map(entry).collect())
    }

    pub(crate) fn hash_kinds(&self, hasher: &mut impl Hasher) {
        for (record, _) in self.lock().records() {
            (record.number, record.mark.generation, record.mark.nonce).hash(hasher);
        }
    }

    pub(crate) fn hash_states(&self, hasher: &mut impl Hasher) {
        let table = self.lock();
        for (record, held) in table.records() {
            (record.number, table.reading(&held)).hash(hasher);
        }
    }
}

impl ClusterSwitchReadPort for SwitchBoard {
    fn cluster_switch(&self, number: u8) -> Option<ClusterSwitchView> {
        let table = self.lock();
        let held = table.held.get(usize::from(number)).copied().flatten()?;
        Some(ClusterSwitchView { record: RecordRef { number, mark: held.mark }, on: table.reading(&held) })
    }
}

impl Table {
    fn records(&self) -> impl Iterator<Item = (RecordRef, Held)> + '_ {
        let numbered = (0..RECORD_NUMBER_COUNT).zip(self.held.iter());
        numbered.filter_map(|(number, slot)| slot.map(|held| (RecordRef { number, mark: held.mark }, held)))
    }

    fn find(&self, record: RecordRef) -> Option<&Held> {
        self.held.get(usize::from(record.number))?.as_ref().filter(|held| held.mark == record.mark)
    }

    fn find_mut(&mut self, record: RecordRef) -> Option<&mut Held> {
        self.held.get_mut(usize::from(record.number))?.as_mut().filter(|held| held.mark == record.mark)
    }

    fn drop_record(&mut self, record: RecordRef) {
        if let Some(slot) = self.held.get_mut(usize::from(record.number)) {
            slot.take_if(|held| held.mark == record.mark);
        }
    }

    fn reading(&self, held: &Held) -> Option<bool> {
        (held.is_touched() || self.settled || self.deaf).then_some(held.on)
    }

    const fn clock(&self, now_ms: u64) -> u64 {
        now_ms.saturating_add(self.ahead_ms)
    }

    fn follow_clock(&mut self, heard_ms: u64, now_ms: u64) {
        let jump_ms = heard_ms.saturating_sub(self.clock(now_ms));
        self.ahead_ms = self.ahead_ms.saturating_add(jump_ms);
        if jump_ms > CLOCK_STEP_MS {
            for held in self.held.iter_mut().flatten().filter(|held| held.is_touched()) {
                held.at_ms = held.at_ms.saturating_add(jump_ms);
            }
        }
    }

    fn hear(&mut self, entry: &SwitchEntry) {
        let is_own = cluster_node_of(entry.number) == self.own_node;
        let heard = Held::from(entry);
        let Some(slot) = self.held.get_mut(usize::from(entry.number)) else {
            return;
        };
        let is_newer = match slot {
            Some(held) if held.mark == heard.mark => held.turn() < heard.turn(),
            Some(held) => !is_own && held.birth() < heard.birth(),
            None => !is_own,
        };
        if is_newer {
            *slot = Some(heard);
        }
    }
}

fn placed_table() -> PsramBox<Table> {
    // SAFETY: every field is written once below and none is read.
    unsafe {
        PsramBox::new_with(|place: &mut MaybeUninit<Table>| {
            let table = place.as_mut_ptr();
            let slots = ptr::addr_of_mut!((*table).held).cast::<Option<Held>>();
            for index in 0..SLOTS {
                slots.add(index).write(None);
            }
            ptr::addr_of_mut!((*table).cluster).write(None);
            ptr::addr_of_mut!((*table).ahead_ms).write(0);
            ptr::addr_of_mut!((*table).own_node).write(0);
            ptr::addr_of_mut!((*table).settled).write(false);
            ptr::addr_of_mut!((*table).deaf).write(false);
        })
    }
}
