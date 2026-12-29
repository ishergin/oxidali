pub trait BitbangHal {
    fn bus_is_high(&mut self) -> bool;
    fn bus_set_low(&mut self);
    fn bus_set_high(&mut self);
    fn forget_dominant_edge(&mut self) {}
    fn dominant_edge_seen(&mut self) -> bool {
        false
    }
}
