use dali2rust_platform::hal::BitbangHal;

pub struct RegisterGpio {
    tx_set_reg: *mut u32,
    tx_clr_reg: *mut u32,
    rx_in_reg: *const u32,
    tx_mask: u32,
    rx_mask: u32,
    edge_reg: *const u32,
    edge_clr_reg: *mut u32,
}

impl RegisterGpio {
    /// # Safety
    /// The addresses are live GPIO registers; the masks select a TX output and an RX input that nothing else drives.
    pub const unsafe fn new(
        tx_set_reg: *mut u32,
        tx_clr_reg: *mut u32,
        rx_in_reg: *const u32,
        tx_mask: u32,
        rx_mask: u32,
    ) -> Self {
        Self {
            tx_set_reg,
            tx_clr_reg,
            rx_in_reg,
            tx_mask,
            rx_mask,
            edge_reg: core::ptr::null(),
            edge_clr_reg: core::ptr::null_mut(),
        }
    }

    /// # Safety
    /// The addresses are the live status register that latches the RX input's falling edge and its write-1-to-clear twin.
    #[must_use]
    pub const unsafe fn with_edge_latch(self, edge_reg: *const u32, edge_clr_reg: *mut u32) -> Self {
        Self { edge_reg, edge_clr_reg, ..self }
    }
}

impl BitbangHal for RegisterGpio {
    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn bus_is_high(&mut self) -> bool {
        // SAFETY: a read-only memory-mapped input register whose validity `new`'s caller guarantees.
        unsafe { (core::ptr::read_volatile(self.rx_in_reg) & self.rx_mask) != 0 }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn bus_set_low(&mut self) {
        // SAFETY: write-1-to-set register; only our bit is affected.
        unsafe { core::ptr::write_volatile(self.tx_set_reg, self.tx_mask) }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn bus_set_high(&mut self) {
        // SAFETY: write-1-to-clear register; only our bit is affected.
        unsafe { core::ptr::write_volatile(self.tx_clr_reg, self.tx_mask) }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn forget_dominant_edge(&mut self) {
        if !self.edge_clr_reg.is_null() {
            // SAFETY: write-1-to-clear register of `with_edge_latch`; only our bit is affected.
            unsafe { core::ptr::write_volatile(self.edge_clr_reg, self.rx_mask) }
        }
    }

    #[cfg_attr(target_os = "espidf", link_section = ".iram1.dali_phy")]
    fn dominant_edge_seen(&mut self) -> bool {
        // SAFETY: a status register whose validity `with_edge_latch`'s caller guarantees; null means none is wired.
        !self.edge_reg.is_null() && unsafe { core::ptr::read_volatile(self.edge_reg) } & self.rx_mask != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edge_latch_is_read_and_cleared_through_the_receive_bit_alone() {
        let (mut set, mut clr, input) = (0u32, 0u32, 0u32);
        let (mut latched, mut clear) = (0b1101u32, 0u32);
        let (status, status_clear) = (&raw const latched, &raw mut clear);

        // SAFETY: the "registers" are live locals for the whole test.
        let mut gpio = unsafe {
            RegisterGpio::new(&raw mut set, &raw mut clr, &raw const input, 0b0100, 0b0010)
                .with_edge_latch(status, status_clear)
        };

        assert!(!gpio.dominant_edge_seen(), "another pin's edge is not ours");
        // SAFETY: same local, no reference to it is alive.
        unsafe { core::ptr::write_volatile(&raw mut latched, 0b0010) };
        assert!(gpio.dominant_edge_seen());
        gpio.forget_dominant_edge();
        assert_eq!(clear, 0b0010, "only the receive bit is cleared");
    }

    #[test]
    fn a_pin_without_a_latch_sees_no_edge() {
        let (mut set, mut clr, input) = (0u32, 0u32, 0u32);
        // SAFETY: the "registers" are live locals for the whole test.
        let mut gpio =
            unsafe { RegisterGpio::new(&raw mut set, &raw mut clr, &raw const input, 1, 2) };
        gpio.forget_dominant_edge();
        assert!(!gpio.dominant_edge_seen());
    }

    #[test]
    fn edges_hit_the_right_register_and_only_their_own_bit() {
        let mut set: u32 = 0;
        let mut clr: u32 = 0;
        let input: u32 = 0b1010;

        // SAFETY: the three "registers" are live locals for the whole test.
        let mut gpio = unsafe {
            RegisterGpio::new(&raw mut set, &raw mut clr, &raw const input, 0b0100, 0b0010)
        };

        gpio.bus_set_low();
        assert_eq!(set, 0b0100, "dominant writes the set register");
        assert_eq!(clr, 0, "dominant leaves the clear register alone");

        set = 0;
        gpio.bus_set_high();
        assert_eq!(clr, 0b0100, "recessive writes the clear register");
        assert_eq!(set, 0, "recessive leaves the set register alone");

        assert!(gpio.bus_is_high(), "rx bit set reads recessive");

        let low_input: u32 = 0b1000;
        // SAFETY: same as above.
        let mut gpio_low = unsafe {
            RegisterGpio::new(
                &raw mut set,
                &raw mut clr,
                &raw const low_input,
                0b0100,
                0b0010,
            )
        };
        assert!(!gpio_low.bus_is_high(), "rx bit clear reads dominant");
    }
}
