use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use super::screen::Modes;
use super::{Size, paste_text};

pub(super) fn paste(text: &str, modes: Modes) -> Vec<u8> {
    let text = paste_text(text);
    if modes.bracketed_paste {
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.into_bytes()
    }
}

pub(super) fn mouse_bytes(event: MouseEvent, modes: Modes, size: Size) -> Option<Vec<u8>> {
    if !(modes.mouse_click || modes.mouse_drag || modes.mouse_motion)
        || event.column >= size.cols
        || event.row >= size.rows
    {
        return None;
    }

    let release = matches!(event.kind, MouseEventKind::Up(_));
    let button = match event.kind {
        MouseEventKind::Up(_) if !modes.sgr_mouse => 3,
        MouseEventKind::Down(button) | MouseEventKind::Up(button) => button_code(button),
        MouseEventKind::Drag(button) if modes.mouse_drag || modes.mouse_motion => {
            32 + button_code(button)
        }
        MouseEventKind::Moved if modes.mouse_motion => 35,
        MouseEventKind::ScrollUp => 64,
        MouseEventKind::ScrollDown => 65,
        MouseEventKind::ScrollLeft => 66,
        MouseEventKind::ScrollRight => 67,
        MouseEventKind::Moved | MouseEventKind::Drag(_) => return None,
    };
    let modifiers = event.modifiers;
    let modifier_code = 4 * modifiers.contains(KeyModifiers::SHIFT) as u16
        + 8 * modifiers.contains(KeyModifiers::ALT) as u16
        + 16 * modifiers.contains(KeyModifiers::CONTROL) as u16;
    let code = button + modifier_code;
    let column = event.column + 1;
    let row = event.row + 1;

    if modes.sgr_mouse {
        return Some(
            format!(
                "\x1b[<{code};{column};{row}{}",
                if release { 'm' } else { 'M' }
            )
            .into_bytes(),
        );
    }

    let mut bytes = b"\x1b[M".to_vec();
    for value in [code, column, row] {
        let value = value.checked_add(32)?;
        if modes.utf8_mouse {
            bytes.extend_from_slice(
                char::from_u32(value.into())?
                    .encode_utf8(&mut [0; 4])
                    .as_bytes(),
            );
        } else {
            bytes.push(value.try_into().ok()?);
        }
    }
    Some(bytes)
}

fn button_code(button: MouseButton) -> u16 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    }
}

pub(super) fn key_bytes(key: KeyEvent, modes: Modes) -> Vec<u8> {
    use KeyCode::*;
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let modifier = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
    let special = |n: u8| match modifier {
        1 => format!("\x1b[{n}~"),
        _ => format!("\x1b[{n};{modifier}~"),
    };
    let letter = |c: char| match modifier {
        1 if modes.app_cursor || matches!(c, 'P'..='S') => format!("\x1bO{c}"),
        1 => format!("\x1b[{c}"),
        _ => format!("\x1b[1;{modifier}{c}"),
    };
    let meta = if alt { "\x1b" } else { "" };
    let control = |n: u8| {
        if modes.disambiguate && (modifier > 1 || n == 27) {
            format!("\x1b[{n};{modifier}u")
        } else {
            format!("{meta}{}", n as char)
        }
    };
    match key.code {
        Char(c) if (ctrl || alt) && modes.disambiguate => {
            format!("\x1b[{};{modifier}u", c.to_ascii_lowercase() as u32)
        }
        Char(c) if ctrl && c.is_ascii() => match c.to_ascii_uppercase() {
            ' ' | '@' => format!("{meta}\0"),
            '?' => format!("{meta}\x7f"),
            c @ 'A'..='_' => format!("{meta}{}", (c as u8 & 31) as char),
            _ => String::new(),
        },
        Char(c) => format!("{meta}{c}"),
        Enter => control(13),
        Esc => control(27),
        Backspace => control(127),
        Tab => control(9),
        BackTab => "\x1b[Z".into(),
        Up => letter('A'),
        Down => letter('B'),
        Right => letter('C'),
        Left => letter('D'),
        Home => letter('H'),
        End => letter('F'),
        Insert => special(2),
        Delete => special(3),
        PageUp => special(5),
        PageDown => special(6),
        F(n @ 1..=4) => letter((b'P' + n - 1) as char),
        F(n @ 5..=12) => special([15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)]),
        Null => "\0".into(),
        _ => String::new(),
    }
    .into_bytes()
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
