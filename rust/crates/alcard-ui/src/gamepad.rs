// SPDX-License-Identifier: GPL-3.0-or-later
//! Controller input for foreground Wayland clients. The window handles focus and editing.
pub use alcard_input::PadButton;
use gilrs::{Button, EventType, Gilrs};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    Soft(PadButton),
    Up,
    Down,
    Left,
    Right,
}

fn map(button: Button) -> Option<Input> {
    Some(match button {
        Button::South => Input::Soft(PadButton::A),
        Button::West => Input::Soft(PadButton::X),
        Button::Select => Input::Soft(PadButton::Share),
        Button::North => Input::Soft(PadButton::Y),
        Button::East => Input::Soft(PadButton::B),
        Button::DPadUp => Input::Up,
        Button::DPadDown => Input::Down,
        Button::DPadLeft => Input::Left,
        Button::DPadRight => Input::Right,
        _ => return None,
    })
}

pub struct Gamepads(Gilrs);

impl Gamepads {
    pub fn new() -> Option<Self> {
        Gilrs::new().ok().map(Self)
    }

    pub fn connected(&self) -> bool {
        self.0.gamepads().next().is_some()
    }

    pub fn poll(&mut self) -> impl Iterator<Item = Input> + '_ {
        std::iter::from_fn(|| self.0.next_event()).filter_map(|ev| match ev.event {
            EventType::ButtonPressed(button, _) => map(button),
            _ => None,
        })
    }
}

#[cfg(test)]
#[path = "unit_tests/gamepad.rs"]
mod tests;
