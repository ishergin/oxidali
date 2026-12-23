use crate::time::Micros;
use crate::wire::{Application, Board, TxState};

pub const STORE_FRESH_US: Micros = 20_000;
pub const STORE_TX_STOP_MV: u16 = 4_950;
pub const STORE_TX_START_MV: u16 = 6_000;
pub const STORE_TX_RETRY_MV: u16 = 7_200;
pub const STORE_RECHARGE_US: Micros = 250_000;
pub const STORE_TX_OV_STOP_MV: u16 = 21_500;
pub const STORE_TX_OV_START_MV: u16 = 21_000;

const ADC_FULL: u32 = 4_095;
const VREF_FACTORY_VDDA_MV: u32 = 3_000;
const DIVIDER_FACTOR: u32 = 11;
const VDDA_MIN_MV: u32 = 2_800;
const VDDA_MAX_MV: u32 = 3_550;
const STORE_MAX_MV: u32 = 33_000;

#[must_use]
pub fn millivolts(sense: u32, reference: u32, factory: u32) -> u16 {
    if reference == 0 || reference >= ADC_FULL || factory == 0 || factory >= ADC_FULL || sense >= ADC_FULL {
        return 0;
    }
    let vdda = (VREF_FACTORY_VDDA_MV * factory + reference / 2) / reference;
    if !(VDDA_MIN_MV..=VDDA_MAX_MV).contains(&vdda) {
        return 0;
    }
    let mv = (sense * DIVIDER_FACTOR * vdda + ADC_FULL / 2) / ADC_FULL;
    if mv <= STORE_MAX_MV { mv as u16 } else { 0 }
}

#[must_use]
pub fn is_ready(state: TxState, mv: u16, age: Micros) -> bool {
    let (minimum, maximum) = match state {
        TxState::Bits | TxState::Stop | TxState::Break | TxState::Release | TxState::Verify => {
            (STORE_TX_STOP_MV, STORE_TX_OV_STOP_MV)
        }
        TxState::Recovery => (STORE_TX_RETRY_MV, STORE_TX_OV_START_MV),
        _ => (STORE_TX_START_MV, STORE_TX_OV_START_MV),
    };
    age < STORE_FRESH_US && (minimum..maximum).contains(&mv)
}

pub fn apply<A: Application>(board: &mut Board<A>, clock_ok: bool, mv: u16, age: Micros, now: Micros) -> bool {
    let mut ready = is_ready(board.tx.state, mv, age);
    let can_wait = clock_ok && is_ready(TxState::Bits, mv, age) && mv < STORE_TX_OV_START_MV;
    if can_wait && board.tx.state == TxState::Recovery && !ready {
        board.defer_retry(now.wrapping_add(STORE_RECHARGE_US));
    }
    if board.tx.state == TxState::Recharge {
        let elapsed = now.wrapping_sub(board.tx.due.wrapping_sub(STORE_RECHARGE_US));
        if can_wait && elapsed < STORE_RECHARGE_US && (!ready || age >= elapsed) {
            return false;
        }
        ready &= elapsed < STORE_RECHARGE_US;
        board.tx.state = TxState::Idle;
    }
    board.supply(clock_ok, ready);
    ready
}
