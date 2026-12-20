use servo::{Code, InputEvent, Key, KeyState, KeyboardEvent, Location, Modifiers, NamedKey};
use winit::{
    event::{ElementState, KeyEvent},
    keyboard::{Key as WKey, KeyLocation, ModifiersState, PhysicalKey},
};

pub fn modifiers(m: ModifiersState) -> Modifiers {
    let mut out = Modifiers::empty();
    out.set(Modifiers::CONTROL, m.control_key());
    out.set(Modifiers::SHIFT, m.shift_key());
    out.set(Modifiers::ALT, m.alt_key());
    out.set(Modifiers::META, m.super_key());
    out
}

pub fn key(event: &KeyEvent, mods: Modifiers) -> InputEvent {
    let key = match &event.logical_key {
        WKey::Character(c) => Key::Character(c.to_string()),
        WKey::Named(winit::keyboard::NamedKey::Space) => Key::Character(" ".into()),
        WKey::Named(n) => Key::Named(format!("{n:?}").parse().unwrap_or(NamedKey::Unidentified)),
        _ => Key::Named(NamedKey::Unidentified),
    };
    let code = match event.physical_key {
        PhysicalKey::Code(c) => format!("{c:?}").parse().unwrap_or(Code::Unidentified),
        _ => Code::Unidentified,
    };
    let location = match event.location {
        KeyLocation::Left => Location::Left,
        KeyLocation::Right => Location::Right,
        KeyLocation::Numpad => Location::Numpad,
        _ => Location::Standard,
    };
    let state = if event.state == ElementState::Pressed {
        KeyState::Down
    } else {
        KeyState::Up
    };
    InputEvent::Keyboard(KeyboardEvent::new_without_event(
        state,
        key,
        code,
        location,
        mods,
        event.repeat,
        false,
    ))
}
