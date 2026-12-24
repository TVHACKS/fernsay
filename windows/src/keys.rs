//! What the dictation key does. Times are in milliseconds from any steady clock.

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Action {
    None,
    /// Start recording.
    Start,
    /// Recording goes on without holding the key.
    HandsFree,
    /// Stop recording and insert the text.
    Finish,
    /// Stop recording and throw it away.
    Cancel,
}

#[derive(PartialEq, Clone, Copy)]
enum State {
    Idle,
    Held(u64),
    Tapped(u64),
    HandsFree,
}

pub struct Keys {
    state: State,
    /// Windows repeats key-down while a key is held, so only the first one counts.
    down: bool,
    /// A shorter press counts as a tap.
    pub tap: u64,
    /// A second tap within this time turns on hands-free.
    pub double: u64,
}

impl Keys {
    pub fn new(tap: u64, double: u64) -> Keys {
        Keys { state: State::Idle, down: false, tap, double }
    }

    pub fn press(&mut self, now: u64) -> Action {
        if std::mem::replace(&mut self.down, true) {
            return Action::None;
        }
        match self.state {
            State::Idle => {
                self.state = State::Held(now);
                Action::Start
            }
            // Recording began at the first tap, so no words are lost here.
            State::Tapped(at) if now.saturating_sub(at) <= self.double => {
                self.state = State::HandsFree;
                Action::HandsFree
            }
            // The tick has not run yet. Keep the recording and treat this as a new hold.
            State::Tapped(_) => {
                self.state = State::Held(now);
                Action::None
            }
            State::HandsFree => {
                self.state = State::Idle;
                Action::Finish
            }
            State::Held(_) => Action::None,
        }
    }

    pub fn release(&mut self, now: u64) -> Action {
        self.down = false;
        match self.state {
            State::Held(at) if now.saturating_sub(at) < self.tap => {
                self.state = State::Tapped(now);
                Action::None
            }
            State::Held(_) => {
                self.state = State::Idle;
                Action::Finish
            }
            _ => Action::None,
        }
    }

    /// Call about every 50 ms while recording. A single tap on its own does nothing.
    pub fn tick(&mut self, now: u64) -> Action {
        match self.state {
            State::Tapped(at) if now.saturating_sub(at) > self.double => {
                self.state = State::Idle;
                Action::Cancel
            }
            _ => Action::None,
        }
    }

    /// The stop button on the pill.
    pub fn finish(&mut self) -> Action {
        if std::mem::replace(&mut self.state, State::Idle) == State::Idle { Action::None } else { Action::Finish }
    }

    /// Escape, or the microphone failed.
    pub fn cancel(&mut self) -> Action {
        if std::mem::replace(&mut self.state, State::Idle) == State::Idle {
            Action::None
        } else {
            Action::Cancel
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_and_release_inserts() {
        let mut k = Keys::new(250, 350);
        assert_eq!(k.press(0), Action::Start);
        assert_eq!(k.press(500), Action::None); // key repeat
        assert_eq!(k.release(2000), Action::Finish);
        assert_eq!(k.press(2100), Action::Start);
    }

    #[test]
    fn double_tap_is_hands_free_until_the_next_press() {
        let mut k = Keys::new(250, 350);
        assert_eq!(k.press(0), Action::Start);
        assert_eq!(k.release(100), Action::None);
        assert_eq!(k.press(300), Action::HandsFree);
        assert_eq!(k.press(900), Action::None); // second tap held down
        assert_eq!(k.release(1000), Action::None);
        assert_eq!(k.tick(60_000), Action::None);
        assert_eq!(k.press(61_000), Action::Finish);
        assert_eq!(k.release(61_100), Action::None);
        assert_eq!(k.press(62_000), Action::Start);
        assert_eq!((k.finish(), k.finish()), (Action::Finish, Action::None));
    }

    #[test]
    fn single_tap_does_nothing() {
        let mut k = Keys::new(250, 350);
        k.press(0);
        k.release(100);
        assert_eq!(k.tick(400), Action::None);
        assert_eq!(k.tick(451), Action::Cancel);
        assert_eq!(k.tick(500), Action::None);
    }

    #[test]
    fn late_second_press_before_the_tick_becomes_a_hold() {
        let mut k = Keys::new(250, 350);
        k.press(0);
        k.release(100);
        assert_eq!(k.press(600), Action::None);
        assert_eq!(k.release(1500), Action::Finish);
    }

    #[test]
    fn cancel_discards_and_ignores_the_release() {
        let mut k = Keys::new(250, 350);
        assert_eq!(k.cancel(), Action::None);
        k.press(0);
        assert_eq!(k.cancel(), Action::Cancel);
        assert_eq!(k.release(900), Action::None);
        assert_eq!(k.press(1000), Action::Start);
    }
}
