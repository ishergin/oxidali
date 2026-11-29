use dali2rust_domain::registry::{cluster_face, ClusterFace, FaceHearing, HeardFace, OwnFace};

use crate::frame::{Header, Hello, NODE_COUNT};
use crate::presence::{elapsed_ms, HeardBoard, OwnMode, PresenceTiming, Roster};

use super::PresenceState;

pub const FLAG_PATIENCE_LIVENESS_WINDOWS: u32 = 4;

const fn flag_patience_ms(timing: PresenceTiming) -> u32 {
    timing.liveness_ms().saturating_mul(FLAG_PATIENCE_LIVENESS_WINDOWS)
}

impl PresenceState {
    fn face_hearing(&self, roster: &Roster<'_>) -> FaceHearing {
        let running_ms = self.own.running_since_ms.map(|since_ms| elapsed_ms(roster.now_ms, since_ms));
        match (self.mode, running_ms) {
            (OwnMode::Off | OwnMode::NoAddress | OwnMode::BindFailed | OwnMode::Waiting, _) => FaceHearing::Off,
            (OwnMode::Running, Some(running_ms)) if running_ms >= roster.timing.liveness_ms() => FaceHearing::Running,
            _ => FaceHearing::Settling,
        }
    }

    fn patient(roster: &Roster<'_>, board: &HeardBoard) -> bool {
        let holding_ms = board.holding_since_ms.map_or(u32::MAX, |since_ms| elapsed_ms(roster.now_ms, since_ms));
        holding_ms < flag_patience_ms(roster.timing)
    }

    fn heard_face(roster: &Roster<'_>, board: &HeardBoard) -> HeardFace {
        let live = roster.live(board);
        let given_up = live && board.ha_face.is_none() && !Self::patient(roster, board);
        HeardFace { node: board.node_no, live, face: if given_up { Some(false) } else { board.ha_face } }
    }

    fn others<'a>(&'a self, roster: &'a Roster<'a>) -> impl Iterator<Item = &'a HeardBoard> + 'a {
        let own = self.own.node_no;
        (0..NODE_COUNT).filter(move |node| *node != own).filter_map(|node| roster.displayed(node))
    }

    pub(crate) fn face(&self, roster: &Roster<'_>) -> ClusterFace {
        let own = OwnFace { node: self.own.node_no, wanted: self.own.ha_face, hearing: self.face_hearing(roster) };
        let remembered = self.remembered_face.map(|node| HeardFace { node, live: false, face: Some(true) });
        let heard = self.others(roster).map(|board| Self::heard_face(roster, board));
        cluster_face(own, heard.chain(remembered))
    }

    pub(crate) fn face_flag_unheard(&self, roster: &Roster<'_>) -> bool {
        let unheard = |board: &&HeardBoard| roster.live(board) && board.ha_face.is_none() && Self::patient(roster, board);
        self.others(roster).any(|board| unheard(&board))
    }

    pub(crate) fn hello_is_news(&self, header: &Header, hello: &Hello) -> bool {
        let board = self.table.iter().find(|board| board.mac == header.sender_mac);
        board.is_some_and(|board| board.ha_face != Some(hello.ha_face))
    }

    pub(crate) fn starts_run(&self, header: &Header, now_ms: u32, timing: PresenceTiming) -> bool {
        let board = self.table.iter().find(|board| board.mac == header.sender_mac);
        let since_ms = board.and_then(|board| board.holding_since_ms);
        since_ms.is_some_and(|since_ms| elapsed_ms(now_ms, since_ms) <= timing.pulse_period_ms())
    }

    pub(crate) fn remember_face(&mut self, now_ms: u32, timing: PresenceTiming) {
        if self.mode == OwnMode::Off {
            self.remembered_face = None;
            return;
        }
        let roster = Roster::new(&self.table, &self.own, now_ms, timing);
        let live_face = |board: &&HeardBoard| roster.live(board) && board.ha_face == Some(true);
        let face_off = |node: u8| roster.displayed(node).is_some_and(|board| Self::heard_face(&roster, board).face == Some(false));
        let lowest = self.others(&roster).filter(live_face).map(|board| board.node_no).min();
        let remembered = lowest.or(self.remembered_face.filter(|node| !face_off(*node)));
        self.remembered_face = remembered;
    }

    pub(crate) fn forget_face(&mut self, node: u8) {
        if self.remembered_face == Some(node) {
            self.remembered_face = None;
        }
    }
}
