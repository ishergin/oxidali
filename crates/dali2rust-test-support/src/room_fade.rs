use dali2rust_domain::rooms::{RoomFade, RoomFadeReadPort};

#[derive(Default)]
pub struct HeldRoomFade(pub Option<RoomFade>);

impl RoomFadeReadPort for HeldRoomFade {
    fn room_fade(&self, _room_id: u8) -> Option<RoomFade> {
        self.0.clone()
    }
}
