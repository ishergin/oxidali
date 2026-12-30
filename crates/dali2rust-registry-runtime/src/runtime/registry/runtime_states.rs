use dali2rust_contracts::msg::IdSet;
use dali2rust_domain::registry::{RuntimeStateGroup, RuntimeStatesReadPort};

use super::physical_devices::{light_setpoint_from_physical_record, runtime_observation_from_runtime_data};
use super::store::{Inner, RegistryStore};

const LIKELY_DISTINCT_STATES: usize = 4;

impl RuntimeStatesReadPort for RegistryStore {
    fn runtime_states(&self, adapter_id: u8, short_addresses: IdSet) -> Vec<RuntimeStateGroup> {
        let g = self.read_inner();
        let mut groups: Vec<RuntimeStateGroup> = Vec::with_capacity(LIKELY_DISTINCT_STATES);
        for state in short_addresses.iter().filter_map(|short| state_of(&g, adapter_id, short)) {
            match groups.iter_mut().find(|group| same_state(group, &state)) {
                Some(group) => group.short_addresses = group.short_addresses.union(state.short_addresses),
                None => groups.push(state),
            }
        }
        name_the_lamps(&g, adapter_id, &mut groups);
        groups
    }
}

fn state_of(g: &Inner, adapter_id: u8, short_address: u8) -> Option<RuntimeStateGroup> {
    let record = g.physical_devices.get(&(adapter_id, short_address))?;
    Some(RuntimeStateGroup {
        virtual_lamps: IdSet::EMPTY,
        short_addresses: IdSet::one(short_address),
        setpoint: light_setpoint_from_physical_record(record),
        observation: runtime_observation_from_runtime_data(&record.runtime),
    })
}

fn same_state(one: &RuntimeStateGroup, other: &RuntimeStateGroup) -> bool {
    one.setpoint == other.setpoint && one.observation == other.observation
}

fn name_the_lamps(g: &Inner, adapter_id: u8, groups: &mut [RuntimeStateGroup]) {
    for ((_, lamp), record) in g.lamps.iter().filter(|((adapter, _), _)| *adapter == adapter_id) {
        let Some(short_address) = record.binding_short else {
            continue;
        };
        if let Some(group) = groups.iter_mut().find(|group| group.short_addresses.contains(short_address)) {
            group.virtual_lamps.insert(*lamp);
        }
    }
}
