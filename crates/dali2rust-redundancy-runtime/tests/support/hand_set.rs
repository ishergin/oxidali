use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use dali2rust_contracts::msg::{BusCommandPayload, HclAlgorithm, HclOverrideTarget};
use dali2rust_domain::registry::{HclHoldsPort, HclHoldsRow, HclHoldsView, HclScheduleReadPort, HclScheduleView};
use dali2rust_domain::rooms::night::NightReadPort;
use dali2rust_platform::wall_clock::{LocalCivilTime, TimeError, TimeSource, WallClock};
use dali2rust_redundancy_runtime::HandSetPorts;
use dali2rust_views::http::hcl_state::hcl_holds_dto;

#[derive(Default)]
pub struct Scheduler {
    pub today: Mutex<Option<u16>>,
    pub schedules: Mutex<Vec<&'static str>>,
    held: Mutex<HclHoldsView>,
    waits: AtomicBool,
}

impl Scheduler {
    pub fn ports(self: &Arc<Self>, night: Arc<dyn NightReadPort>) -> HandSetPorts {
        HandSetPorts { clock: Arc::clone(self) as _, schedules: Arc::clone(self) as _, holds: Arc::clone(self) as _, night }
    }

    pub fn runs(&self, today: u16, schedules: &[&'static str]) {
        *self.today.lock().expect("today") = Some(today);
        *self.schedules.lock().expect("schedules") = schedules.to_vec();
    }

    pub fn waits(&self) {
        self.waits.store(true, Ordering::Relaxed);
    }

    pub fn holds(&self, schedule: &str, target: HclOverrideTarget) {
        let mut held = self.held();
        self.roll_over(&mut held);
        hold(&mut held.rows, schedule, 0, target);
    }

    pub fn lets_go(&self, schedule: &str) {
        self.held().rows.retain(|row| row.schedule_id != schedule);
    }

    pub fn held(&self) -> MutexGuard<'_, HclHoldsView> {
        self.held.lock().expect("held")
    }

    pub fn told(&self) -> Vec<u8> {
        let view = if self.waits_for_the_peer() { HclHoldsView::default() } else { self.held().clone() };
        serde_json::to_vec(&hcl_holds_dto(view)).expect("holds")
    }

    pub fn does(&self, command: &BusCommandPayload) {
        match command {
            BusCommandPayload::HclOverrideHoldCommand(body) => {
                let mut held = self.held();
                self.roll_over(&mut held);
                for schedule in self.schedules.lock().expect("schedules").iter() {
                    hold(&mut held.rows, schedule, body.registry_adapter_id, body.target);
                }
            }
            BusCommandPayload::HclOverrideClearCommand(body) => self.lets_go(body.schedule_id.as_str()),
            other => panic!("not for the scheduler: {other:?}"),
        }
    }

    fn roll_over(&self, held: &mut HclHoldsView) {
        let today = *self.today.lock().expect("today");
        if held.year_day != today {
            *held = HclHoldsView { year_day: today, rows: Vec::new() };
        }
    }
}

fn hold(rows: &mut Vec<HclHoldsRow>, schedule: &str, adapter_id: u8, target: HclOverrideTarget) {
    let is_it = |row: &HclHoldsRow| (row.schedule_id.as_str(), row.adapter_id) == (schedule, adapter_id);
    let at = rows.iter().position(is_it).unwrap_or_else(|| {
        rows.push(HclHoldsRow { schedule_id: schedule.to_owned(), adapter_id, ..HclHoldsRow::default() });
        rows.len() - 1
    });
    match target {
        HclOverrideTarget::Broadcast => rows[at].broadcast = true,
        HclOverrideTarget::Group { group_id } => once(&mut rows[at].group_ids, group_id),
        HclOverrideTarget::VirtualLamp { virtual_lamp_id } => once(&mut rows[at].virtual_lamp_ids, virtual_lamp_id),
    }
    rows.sort_by(|a, b| a.schedule_id.cmp(&b.schedule_id));
}

fn once(ids: &mut Vec<u8>, id: u8) {
    if !ids.contains(&id) {
        ids.push(id);
        ids.sort_unstable();
    }
}

impl HclHoldsPort for Scheduler {
    fn hcl_holds(&self) -> HclHoldsView {
        self.held().clone()
    }

    fn waits_for_the_peer(&self) -> bool {
        self.waits.load(Ordering::Relaxed)
    }

    fn peer_was_asked(&self) {
        self.waits.store(false, Ordering::Relaxed);
    }
}

impl HclScheduleReadPort for Scheduler {
    fn hcl_schedule_view(&self, schedule_id: &str) -> Option<HclScheduleView> {
        self.list_hcl_schedule_views().into_iter().find(|view| view.schedule_id == schedule_id)
    }

    fn list_hcl_schedule_views(&self) -> Vec<HclScheduleView> {
        let view = |id: &&str| HclScheduleView {
            schedule_id: (*id).to_owned(),
            enabled: true,
            algorithm: HclAlgorithm::Stepped,
            active_days_mask: 0x7F,
            latitude_microdeg: None,
            longitude_microdeg: None,
            targets: Vec::new(),
            points: Vec::new(),
        };
        self.schedules.lock().expect("schedules").iter().map(view).collect()
    }
}

impl WallClock for Scheduler {
    fn now_ms(&self) -> Option<u64> {
        None
    }

    fn source(&self) -> TimeSource {
        TimeSource::Unset
    }

    fn set_manual_ms(&self, _unix_ms: u64) -> Result<(), TimeError> {
        Err(TimeError::NotPlausible)
    }

    fn timezone(&self) -> String {
        "UTC0".to_owned()
    }

    fn set_timezone(&self, _posix_tz: &str) -> Result<(), TimeError> {
        Ok(())
    }

    fn local(&self) -> Option<LocalCivilTime> {
        let year_day = (*self.today.lock().expect("today"))?;
        Some(LocalCivilTime { minutes_since_midnight: 600, weekday: 0, year_day, utc_offset_minutes: 0 })
    }
}
