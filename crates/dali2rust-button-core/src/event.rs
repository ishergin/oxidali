use crate::variables::{Instance, InstanceKind, Variables, MASK};

const FROM_INSTANCE_TYPE: u32 = 0x80_8000;
const FROM_DEVICE_INSTANCE: u32 = 0x00_8000;
const FROM_DEVICE_GROUP: u32 = 0x80_0000;
const FROM_INSTANCE_GROUP: u32 = 0xC0_0000;
const UPPER_FIELD: u32 = 17;
const LOWER_FIELD: u32 = 10;
const INFORMATION: u16 = 0x3FF;

const POWER_NOTIFICATION: u32 = 0xFE_E000;
const HAS_DEVICE_GROUP: u32 = 1 << 12;
const HAS_SHORT_ADDRESS: u32 = 1 << 6;

// IEC 62386-103 Table 3
#[must_use]
pub fn event_frame(variables: &Variables, kind: InstanceKind, index: usize, information: u16) -> u32 {
    let own = |instance: &Instance| (instance.scheme, instance.groups[0]);
    let (scheme, group) = variables.instances.get(index).map_or((0, MASK), own);
    let upper = |value: u8| u32::from(value) << UPPER_FIELD;
    let kind_field = u32::from(kind.type_number()) << LOWER_FIELD;
    let number_field = (index as u32) << LOWER_FIELD;
    let source = match scheme {
        1 => upper(variables.address) | kind_field,
        2 => upper(variables.address) | FROM_DEVICE_INSTANCE | number_field,
        3 => FROM_DEVICE_GROUP | upper(lowest_group(variables.groups)) | kind_field,
        4 => FROM_INSTANCE_GROUP | upper(group) | kind_field,
        _ => FROM_INSTANCE_TYPE | upper(kind.type_number()) | number_field,
    };
    source | u32::from(information & INFORMATION)
}

// IEC 62386-103 Table 7
#[must_use]
pub fn power_notification_frame(variables: &Variables) -> u32 {
    let group = if variables.groups == 0 {
        0
    } else {
        HAS_DEVICE_GROUP | u32::from(lowest_group(variables.groups)) << 7
    };
    let address = if variables.address == MASK {
        0
    } else {
        HAS_SHORT_ADDRESS | u32::from(variables.address)
    };
    POWER_NOTIFICATION | group | address
}

fn lowest_group(groups: u32) -> u8 {
    if groups == 0 { 0 } else { groups.trailing_zeros() as u8 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::PortMode;

    #[test]
    fn every_scheme_names_its_source() {
        let mut variables = Variables::factory(PortMode::FourKeys);
        variables.address = 5;
        variables.groups = 0b100;
        variables.instances[1].groups[0] = 9;
        for (scheme, frame) in [(0, 0x82_8402), (1, 0x0A_0402), (2, 0x0A_8402), (3, 0x84_0402), (4, 0xD2_0402)] {
            variables.instances[1].scheme = scheme;
            assert_eq!(event_frame(&variables, InstanceKind::Button, 1, 2), frame, "scheme {scheme}");
        }
    }

    #[test]
    fn a_power_notification_carries_only_what_the_device_has() {
        let mut variables = Variables::factory(PortMode::FourKeys);
        assert_eq!(power_notification_frame(&variables), 0xFE_E000);
        variables.address = 5;
        assert_eq!(power_notification_frame(&variables), 0xFE_E045);
        variables.groups = 1 << 3;
        assert_eq!(power_notification_frame(&variables), 0xFE_F1C5);
    }
}
