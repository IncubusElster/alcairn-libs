use super::*;
#[test]
fn controller_buttons_match_the_handheld_actions() {
    for (button, action) in [
        (Button::South, Input::Soft(PadButton::A)),
        (Button::West, Input::Soft(PadButton::X)),
        (Button::Select, Input::Soft(PadButton::Share)),
        (Button::North, Input::Soft(PadButton::Y)),
        (Button::East, Input::Soft(PadButton::B)),
        (Button::DPadUp, Input::Up),
        (Button::DPadDown, Input::Down),
        (Button::DPadLeft, Input::Left),
        (Button::DPadRight, Input::Right),
    ] {
        assert_eq!(map(button), Some(action));
    }
    assert_eq!(map(Button::Start), None);
}
