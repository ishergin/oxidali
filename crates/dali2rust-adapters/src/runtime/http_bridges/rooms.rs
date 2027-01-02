use std::sync::Arc;

use dali2rust_contracts::msg::ClusterRecordRef;
use dali2rust_domain::dali::dev103::instance_type;
use dali2rust_domain::dali::types::DaliAddress;
use dali2rust_domain::registry::{HomeAssistantSettingsReadPort, RegistryReadPort};
use dali2rust_domain::rooms::{
    LampSet, LampsInRoomsReadPort, ReachedGear, RoomLamp, RoomLampsReadPort, RoomSightReadPort, RoomsReadPort,
    SchedulesSayReadPort, Sight, SwitchOn, TableLight, TableLightReadPort, ToldLight,
};
use dali2rust_domain::rooms::night::NightReadPort;
use dali2rust_domain::rooms::presence::ToldLast;
use dali2rust_domain::rooms::sensors::{DaliSensor, SunReadPort};
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_rooms_runtime::RoomsStore;
use dali2rust_rules_model::ReadScope;
use dali2rust_views::http::cluster_info_state::{ClusterInfoHttpState, ClusterView};
use dali2rust_views::http::rooms_state::RoomSensorsHttpState;

use super::cluster_rules::channel_reading;

pub(crate) struct TableLightBridge {
    pub rooms: Arc<dyn RoomsReadPort>,
    pub registry: Arc<RegistryStore>,
    pub night: Arc<dyn NightReadPort>,
    pub says: Arc<dyn SchedulesSayReadPort>,
}

impl TableLightReadPort for TableLightBridge {
    fn light_of(&self, switch_on: SwitchOn, just_told: &[ToldLight]) -> TableLight {
        let table = self.rooms.rooms_table();
        if table.rooms.held().is_empty() {
            return TableLight::AsTold;
        }
        let reached = self.registry.gear_reached_by((switch_on.adapter_id, switch_on.address), just_told);
        let says = if table.rooms.asks_the_schedules() { self.says.schedules_say(0) } else { Vec::new() };
        table.rooms.light_of((&self.registry.room_lamps(), self.night.night().rooms, &says), switch_on, &reached)
    }

    fn outside_the_rooms(&self, adapter_id: u8, address: DaliAddress) -> Option<Vec<ReachedGear>> {
        let table = self.rooms.rooms_table();
        if table.rooms.held().is_empty() {
            return None;
        }
        let reached = self.registry.gear_reached_by((adapter_id, address), &[]);
        table.rooms.left_outside(&self.registry.room_lamps(), adapter_id, &reached)
    }

    fn is_left_at(&self, level: u8, gear: (u8, DaliAddress), just_told: &[ToldLight]) -> bool {
        self.registry.is_left_at(level, gear, just_told)
    }
}

pub(crate) struct LampsInRoomsBridge {
    pub rooms: Arc<dyn RoomsReadPort>,
    pub lamps: Arc<dyn RoomLampsReadPort>,
}

impl LampsInRoomsReadPort for LampsInRoomsBridge {
    fn lamps_in_rooms(&self) -> LampSet {
        let table = self.rooms.rooms_table();
        if table.rooms.held().is_empty() {
            return LampSet::default();
        }
        table.rooms.lamps_in_rooms(&self.lamps.room_lamps())
    }
}

pub(crate) struct RoomSightBridge {
    pub store: Arc<RegistryStore>,
    pub info: Arc<dyn ClusterInfoHttpState>,
}

impl RoomSightReadPort for RoomSightBridge {
    fn sight(&self, channels: &[u8]) -> Sight {
        let mut sight = self.store.room_sight();
        if channels.is_empty() {
            return sight;
        }
        let view = ClusterView::read(self.info.as_ref());
        for number in channels {
            match channel_reading(&view, *number, ReadScope::Reachable).ok().and_then(|reading| reading.on) {
                Some(true) => sight.lit_channels.push(*number),
                Some(false) => {}
                None => sight.unknown_channels.push(*number),
            }
        }
        sight
    }

    fn slowest_fade_ms(&self, lamps: &LampSet) -> u32 {
        self.store.slowest_fade_ms(lamps)
    }

    fn levels(&self, lamps: &LampSet) -> Vec<(RoomLamp, u8)> {
        self.store.lit_levels(lamps)
    }

    fn channel(&self, number: u8) -> Option<ClusterRecordRef> {
        let view = ClusterView::read(self.info.as_ref());
        channel_reading(&view, number, ReadScope::Reachable).ok().map(|reading| reading.record)
    }

    fn is_the_wire_ours(&self) -> bool {
        self.store.application_controller_active() && !self.store.controller_quiescent()
    }
}

pub(crate) struct HomeSun {
    pub schedules: Arc<RegistryStore>,
    pub wall: Arc<dyn dali2rust_platform::wall_clock::WallClock>,
}

impl SunReadPort for HomeSun {
    fn is_down(&self) -> Option<bool> {
        let local = self.wall.local()?;
        Some(dali2rust_hcl_runtime::sun_over_home(self.schedules.as_ref(), local)?.is_down_at(local.minutes_since_midnight))
    }
}

pub(crate) struct RoomSensorsBridge {
    pub rooms: Arc<RoomsStore>,
    pub registry: Arc<RegistryStore>,
}

impl RoomSensorsHttpState for RoomSensorsBridge {
    fn told_last(&self, room: u8) -> Vec<ToldLast> {
        self.rooms.told_last(room)
    }

    fn is_a_topic_of_the_bridge(&self, topic: &str) -> bool {
        dali2rust_mqtt_runtime::is_a_topic_of_the_bridge(&self.registry.home_assistant_settings_view(), topic)
    }

    fn tells_occupancy(&self, sensor: &DaliSensor) -> bool {
        self.registry.input_instance_type(sensor.adapter_id, sensor.short_address, sensor.instance) == Some(instance_type::OCCUPANCY)
    }

    fn knows_where_home_is(&self) -> bool {
        dali2rust_hcl_runtime::knows_where_home_is(self.registry.as_ref())
    }
}
