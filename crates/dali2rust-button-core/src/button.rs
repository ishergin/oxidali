pub use dali2rust_button_record::Gesture;

use crate::time::{reached, Micros, Timer, MILLISECOND, SECOND};
use crate::variables::{DOUBLE_MIN, Instance};

const TIMER_UNIT: Micros = 20 * MILLISECOND;
const STUCK_UNIT: Micros = SECOND;
const DEBOUNCE: Micros = 20 * MILLISECOND;

const T_SHORT: usize = 0;
const T_DOUBLE: usize = 1;
const T_REPEAT: usize = 2;
const T_STUCK: usize = 3;

// IEC 62386-301 Table 2
#[must_use]
pub const fn event_code(gesture: Gesture) -> u16 {
    match gesture {
        Gesture::Released => 0x00,
        Gesture::Pressed => 0x01,
        Gesture::Short => 0x02,
        Gesture::Double => 0x05,
        Gesture::LongStart => 0x09,
        Gesture::LongRepeat => 0x0B,
        Gesture::LongStop => 0x0C,
        Gesture::Free => 0x0E,
        Gesture::Stuck => 0x0F,
    }
}

// IEC 62386-301 Table 4
#[must_use]
pub const fn passes(gesture: Gesture, filter: u8) -> bool {
    let bit = match gesture {
        Gesture::Free | Gesture::Stuck => 7,
        other => other as u8,
    };
    filter >> bit & 1 != 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondPress {
    Awaited,
    Timed,
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub edge: Option<Gesture>,
    pub gesture: Option<Gesture>,
}

impl KeyEvent {
    const fn edge(edge: Gesture, gesture: Option<Gesture>) -> Option<Self> {
        Some(Self { edge: Some(edge), gesture })
    }

    const fn timed(gesture: Gesture) -> Option<Self> {
        Some(Self { edge: None, gesture: Some(gesture) })
    }

    // IEC 62386-301 §9.4.5, §9.5.1
    #[must_use]
    pub fn messages(self, filter: u8) -> [Option<Gesture>; 2] {
        let enabled = |gesture: &Gesture| passes(*gesture, filter);
        let edge = self.edge.filter(enabled);
        let gesture = self.gesture.filter(enabled);
        match (self.edge, self.gesture) {
            (Some(Gesture::Pressed), Some(Gesture::Short)) => [gesture, edge],
            (_, Some(Gesture::Free)) => [gesture.or(Some(Gesture::LongStop).filter(enabled)).or(edge), None],
            _ => [gesture.or(edge), None],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    Idle,
    Pressed,
    Long,
    AfterDouble,
    Turned,
    Stuck,
}

#[derive(Debug, Clone, Copy)]
pub struct Key {
    raw: bool,
    stable: bool,
    sampled: bool,
    armed: bool,
    changed: Micros,
    hold: Hold,
    long_at: Micros,
    repeat_at: Micros,
    stuck_at: Micros,
    second_press: Timer,
}

impl Key {
    pub const NEW: Self = Self {
        raw: false,
        stable: false,
        sampled: false,
        armed: false,
        changed: 0,
        hold: Hold::Idle,
        long_at: 0,
        repeat_at: 0,
        stuck_at: 0,
        second_press: Timer::STOPPED,
    };

    #[must_use]
    pub const fn is_pressed(&self) -> bool {
        self.stable
    }

    #[must_use]
    pub const fn is_stuck(&self) -> bool {
        matches!(self.hold, Hold::Stuck)
    }

    // IEC 62386-301 §9.4.4
    pub fn cancel(&mut self) {
        self.armed = !self.stable && !self.raw;
        self.hold = Hold::Idle;
        self.second_press.stop();
    }

    pub fn turned(&mut self) {
        if matches!(self.hold, Hold::Pressed | Hold::AfterDouble) {
            self.hold = Hold::Turned;
        }
    }

    pub fn sample(
        &mut self, now: Micros, pressed: bool, config: &Instance, second_press: impl FnOnce() -> SecondPress,
    ) -> Option<KeyEvent> {
        if !self.sampled {
            *self = Self {
                raw: pressed, stable: pressed, sampled: true, armed: !pressed, changed: now, ..Self::NEW
            };
            return None;
        }
        if self.raw != pressed {
            self.raw = pressed;
            self.changed = now;
        }
        if self.second_press.take_expired(now) {
            return KeyEvent::timed(Gesture::Short);
        }
        if self.stable != pressed && now.wrapping_sub(self.changed) >= DEBOUNCE {
            self.stable = pressed;
            let second_press = second_press();
            return if pressed { self.press(now, config, second_press) } else { self.release(now, config, second_press) };
        }
        self.held(now, config)
    }

    fn press(&mut self, now: Micros, config: &Instance, second_press: SecondPress) -> Option<KeyEvent> {
        if !self.armed {
            return None;
        }
        self.long_at = now.wrapping_add(units(config, T_SHORT));
        self.stuck_at = now.wrapping_add(Micros::from(config.timers[T_STUCK]) * STUCK_UNIT);
        let second = self.second_press.is_running();
        self.second_press.stop();
        let doubled = second && second_press == SecondPress::Awaited;
        self.hold = if doubled { Hold::AfterDouble } else { Hold::Pressed };
        let completed = if doubled { Gesture::Double } else { Gesture::Short };
        KeyEvent::edge(Gesture::Pressed, second.then_some(completed))
    }

    fn release(&mut self, now: Micros, config: &Instance, second_press: SecondPress) -> Option<KeyEvent> {
        let held = core::mem::replace(&mut self.hold, Hold::Idle);
        self.armed = true;
        let gesture = match held {
            Hold::Idle => return None,
            Hold::Stuck => Some(Gesture::Free),
            Hold::Long => Some(Gesture::LongStop),
            Hold::AfterDouble | Hold::Turned => None,
            Hold::Pressed => match double_window(config, second_press) {
                0 => Some(Gesture::Short),
                window => {
                    self.second_press = Timer::until(now.wrapping_add(window));
                    None
                }
            },
        };
        KeyEvent::edge(Gesture::Released, gesture)
    }

    fn held(&mut self, now: Micros, config: &Instance) -> Option<KeyEvent> {
        if matches!(self.hold, Hold::Idle | Hold::Stuck) {
            return None;
        }
        if reached(now, self.stuck_at) {
            self.hold = Hold::Stuck;
            return KeyEvent::timed(Gesture::Stuck);
        }
        if self.hold == Hold::Pressed && reached(now, self.long_at) {
            self.hold = Hold::Long;
            self.repeat_at = self.long_at.wrapping_add(units(config, T_REPEAT));
            return KeyEvent::timed(Gesture::LongStart);
        }
        if self.hold == Hold::Long && reached(now, self.repeat_at) {
            self.repeat_at = self.repeat_at.wrapping_add(units(config, T_REPEAT));
            return KeyEvent::timed(Gesture::LongRepeat);
        }
        None
    }
}

// IEC 62386-301 §9.5.1
fn double_window(config: &Instance, second_press: SecondPress) -> Micros {
    let multiplier = config.timers[T_DOUBLE];
    let window = match second_press {
        SecondPress::Awaited => multiplier.max(DOUBLE_MIN),
        SecondPress::Timed => multiplier,
        SecondPress::Ignored => 0,
    };
    Micros::from(window) * TIMER_UNIT
}

fn units(config: &Instance, timer: usize) -> Micros {
    Micros::from(config.timers[timer]) * TIMER_UNIT
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::variables::InstanceKind;

    const STEP: Micros = 4 * MILLISECOND;
    const EVERYTHING: u8 = 0xFF;

    struct Bench {
        key: Key,
        config: Instance,
        double: SecondPress,
        now: Micros,
        seen: Vec<Gesture>,
    }

    impl Bench {
        fn new(double: bool) -> Self {
            let mut config = Instance::factory(InstanceKind::Button);
            config.filter = EVERYTHING;
            let double = if double { SecondPress::Awaited } else { SecondPress::Timed };
            let mut bench = Self { key: Key::NEW, config, double, now: u32::MAX - 100_000, seen: Vec::new() };
            bench.hold(false, 40);
            bench
        }

        fn hold(&mut self, pressed: bool, milliseconds: u32) -> &mut Self {
            for _ in 0..milliseconds * MILLISECOND / STEP {
                self.now = self.now.wrapping_add(STEP);
                let event = self.key.sample(self.now, pressed, &self.config, || self.double);
                self.seen.extend(event.into_iter().flat_map(|event| event.messages(self.config.filter)).flatten());
            }
            self
        }
    }

    #[test]
    fn a_short_press_reports_its_gesture_in_place_of_the_release() {
        let mut bench = Bench::new(false);
        bench.hold(true, 200).hold(false, 100);
        assert_eq!(bench.seen, [Gesture::Pressed, Gesture::Short]);
    }

    #[test]
    fn a_disabled_gesture_falls_back_to_its_edge() {
        let mut bench = Bench::new(false);
        bench.config.filter = 0b11;
        bench.hold(true, 200).hold(false, 100);
        assert_eq!(bench.seen, [Gesture::Pressed, Gesture::Released]);
    }

    #[test]
    fn a_long_press_repeats_every_repeat_time_and_stops() {
        let mut bench = Bench::new(false);
        bench.hold(true, 860).hold(false, 100);
        assert_eq!(
            bench.seen,
            [Gesture::Pressed, Gesture::LongStart, Gesture::LongRepeat, Gesture::LongRepeat, Gesture::LongStop]
        );
    }

    #[test]
    fn a_double_press_stays_silent_until_released() {
        let mut bench = Bench::new(true);
        bench.hold(true, 100).hold(false, 100).hold(true, 1_000).hold(false, 400);
        assert_eq!(
            bench.seen,
            [Gesture::Pressed, Gesture::Released, Gesture::Double, Gesture::Released]
        );
    }

    #[test]
    fn a_lone_press_becomes_short_only_after_the_double_window() {
        let mut bench = Bench::new(true);
        bench.hold(true, 100).hold(false, 120);
        assert_eq!(bench.seen, [Gesture::Pressed, Gesture::Released]);
        bench.hold(false, 200);
        assert_eq!(bench.seen.last(), Some(&Gesture::Short));
    }

    #[test]
    fn a_disabled_double_press_delays_but_loses_no_short_press() {
        let mut bench = Bench::new(false);
        bench.config.timers[T_DOUBLE] = 25;
        bench.config.filter = 0b100;
        bench.hold(true, 100).hold(false, 100);
        assert!(bench.seen.is_empty(), "the first press waits for the window");
        bench.hold(true, 100).hold(false, 600);
        assert_eq!(bench.seen, [Gesture::Short, Gesture::Short]);
    }

    #[test]
    fn a_stuck_key_reports_once_and_then_frees() {
        let mut bench = Bench::new(false);
        bench.config.filter = 0x80;
        bench.hold(true, 21_000);
        assert!(bench.key.is_stuck());
        bench.hold(false, 100);
        assert_eq!(bench.seen, [Gesture::Stuck, Gesture::Free]);
    }

    #[test]
    fn a_bounce_and_a_key_held_at_start_report_nothing() {
        let mut bench = Bench::new(false);
        bench.hold(true, 12).hold(false, 100);
        assert!(bench.seen.is_empty(), "a bounce is not a press");
        bench.key = Key::NEW;
        bench.hold(true, 1_000).hold(false, 100);
        assert!(bench.seen.is_empty(), "a key held through start is not a press");
    }

    #[test]
    fn long_start_repeat_and_stuck_fall_on_their_times_after_the_debounced_press() {
        let mut bench = Bench::new(false);
        let pressed_at = bench.now.wrapping_add(STEP);
        let mut first = [None; 3];
        for _ in 0..21_000 * MILLISECOND / STEP {
            bench.now = bench.now.wrapping_add(STEP);
            let event = bench.key.sample(bench.now, true, &bench.config, || SecondPress::Timed);
            let after = bench.now.wrapping_sub(pressed_at);
            for (slot, gesture) in [Gesture::LongStart, Gesture::LongRepeat, Gesture::Stuck].into_iter().enumerate() {
                if first[slot].is_none() && event.is_some_and(|event| event.gesture == Some(gesture)) {
                    first[slot] = Some(after / MILLISECOND);
                }
            }
        }
        assert_eq!(first, [Some(520), Some(680), Some(20_020)]);
    }

    #[test]
    fn a_press_after_a_double_press_starts_a_new_sequence() {
        let mut bench = Bench::new(true);
        bench.hold(true, 100).hold(false, 100).hold(true, 100).hold(false, 100);
        bench.seen.clear();
        bench.hold(true, 100).hold(false, 120);
        assert_eq!(bench.seen, [Gesture::Pressed, Gesture::Released]);
        bench.hold(false, 200);
        assert_eq!(bench.seen.last(), Some(&Gesture::Short));
    }
}
