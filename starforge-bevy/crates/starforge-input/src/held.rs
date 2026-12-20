//! Multi-source reference-counted held-action tracker adapted from `horizon-client-input/src/held.rs`.
//! Releasing one input source (e.g. keyboard) will not drop an action still held by another (e.g. gamepad/mouse).

use std::collections::HashMap;
use std::hash::Hash;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputSource {
    Keyboard,
    Mouse,
    Gamepad,
    Toggle,
}

#[derive(Clone, Debug, Default)]
pub struct HeldActions<A: Eq + Hash + Copy> {
    active: HashMap<A, u8>,
}

impl<A: Eq + Hash + Copy> HeldActions<A> {
    pub fn new() -> Self {
        Self {
            active: HashMap::new(),
        }
    }

    fn mask(source: InputSource) -> u8 {
        match source {
            InputSource::Keyboard => 1 << 0,
            InputSource::Mouse => 1 << 1,
            InputSource::Gamepad => 1 << 2,
            InputSource::Toggle => 1 << 3,
        }
    }

    pub fn set(&mut self, action: A, source: InputSource, pressed: bool) -> bool {
        let bit = Self::mask(source);
        let entry = self.active.entry(action).or_insert(0);
        let was_held = *entry != 0;
        if pressed {
            *entry |= bit;
        } else {
            *entry &= !bit;
            if *entry == 0 {
                self.active.remove(&action);
            }
        }
        let is_held = self.is_held(action);
        was_held != is_held
    }

    pub fn is_held(&self, action: A) -> bool {
        self.active.get(&action).copied().unwrap_or(0) != 0
    }

    pub fn release_source(&mut self, source: InputSource) {
        let bit = !Self::mask(source);
        self.active.retain(|_, mask| {
            *mask &= bit;
            *mask != 0
        });
    }

    pub fn clear(&mut self) {
        self.active.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Act {
        Jump,
        Sprint,
    }

    #[test]
    fn multi_source_reference_counting() {
        let mut held = HeldActions::new();
        held.set(Act::Sprint, InputSource::Keyboard, true);
        held.set(Act::Sprint, InputSource::Toggle, true);
        assert!(held.is_held(Act::Sprint));
        held.set(Act::Sprint, InputSource::Keyboard, false);
        assert!(held.is_held(Act::Sprint));
        held.set(Act::Sprint, InputSource::Toggle, false);
        assert!(!held.is_held(Act::Sprint));
    }
}
