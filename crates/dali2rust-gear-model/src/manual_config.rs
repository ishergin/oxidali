#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManualConfigSpec {
    pub device: u8,
    pub instance_103: u8,
    pub instance_3xx: u8,
    pub feature: u8,
}

const PART_103: usize = 0;
const PART_3XX: usize = 1;
const FEATURE: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManualScope {
    Device,
    Instance,
}

// IEC 62386-333 §9.4.2
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ManualConfigState {
    scope: ManualScope,
    capability: [u8; 3],
    held: [u8; 3],
}

impl ManualConfigState {
    pub(crate) const fn of_device(spec: ManualConfigSpec) -> Self {
        let capability = [spec.device, 0, spec.feature];
        Self { scope: ManualScope::Device, capability, held: capability }
    }

    pub(crate) const fn of_instance(spec: ManualConfigSpec) -> Self {
        let capability = [spec.instance_103, spec.instance_3xx, spec.feature];
        Self { scope: ManualScope::Instance, capability, held: capability }
    }

    pub(crate) const fn part_103(&self) -> u8 {
        self.held[PART_103]
    }

    // IEC 62386-333 Table 9
    pub(crate) fn command(&mut self, opcode: u8, dtr0: u8, twice_armed: bool) -> Option<u8> {
        let of_instance = self.scope == ManualScope::Instance;
        match opcode {
            0x00 if twice_armed => self.take(PART_103, dtr0),
            0x01 if twice_armed && of_instance => self.take(PART_3XX, dtr0),
            0x02 if twice_armed => self.take(FEATURE, dtr0),
            0x09 => Some(self.capability[FEATURE]),
            0x0A => Some(self.held[FEATURE]),
            0x0C => Some(self.capability[PART_103]),
            0x0D if of_instance => Some(self.capability[PART_3XX]),
            0x0E => Some(self.held[PART_103]),
            0x0F if of_instance => Some(self.held[PART_3XX]),
            _ => None,
        }
    }

    // IEC 62386-333 §11.11
    fn take(&mut self, part: usize, dtr0: u8) -> Option<u8> {
        self.held[part] = dtr0 & self.capability[part];
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: ManualConfigSpec =
        ManualConfigSpec { device: 0x1F, instance_103: 0x78, instance_3xx: 0x0F, feature: 0x01 };

    #[test]
    fn a_variable_starts_under_local_control_wherever_the_device_can_hold_it() {
        let mut instance = ManualConfigState::of_instance(SPEC);
        assert_eq!(instance.command(0x0C, 0, false), Some(0x78));
        assert_eq!(instance.command(0x0E, 0, false), Some(0x78));
        assert_eq!(instance.command(0x0F, 0, false), Some(0x0F));
        assert_eq!(instance.command(0x0A, 0, false), Some(0x01));
    }

    #[test]
    fn a_write_keeps_dtr0_and_the_capability_and_needs_the_second_frame() {
        let mut instance = ManualConfigState::of_instance(SPEC);
        assert_eq!(instance.command(0x00, 0x00, false), None);
        assert_eq!(instance.command(0x0E, 0, false), Some(0x78), "one frame of the pair changes nothing");
        instance.command(0x00, 0x0F, true);
        assert_eq!(instance.command(0x0E, 0, false), Some(0x08), "bits the device cannot hold are dropped");
    }

    #[test]
    fn a_device_holds_no_3xx_part() {
        let mut device = ManualConfigState::of_device(SPEC);
        assert_eq!(device.command(0x0D, 0, false), None);
        assert_eq!(device.command(0x0F, 0, false), None);
        device.command(0x01, 0x00, true);
        assert_eq!(device.command(0x0E, 0, false), Some(0x1F));
    }
}
