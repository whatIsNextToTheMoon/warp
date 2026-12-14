use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use super::{key_bytes, mouse_bytes, paste};
use crate::local_attach::Size;
use crate::local_attach::screen::Modes;

#[test]
fn local_attach_key_encodes_basic_and_control_input() {
    assert_eq!(
        key_bytes(
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
            Modes::default()
        ),
        b"x"
    );
    assert_eq!(
        key_bytes(
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
            Modes::default()
        ),
        [3]
    );
    assert_eq!(
        key_bytes(
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            Modes::default()
        ),
        b"\r"
    );
}

#[test]
fn local_attach_modified_keys_follow_the_attached_program() {
    let modes = Modes {
        app_cursor: true,
        disambiguate: true,
        ..Modes::default()
    };
    assert_eq!(
        key_bytes(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE), modes),
        b"\x1bOA"
    );
    assert_eq!(
        key_bytes(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT), modes),
        b"\x1b[13;2u"
    );
    assert_eq!(
        key_bytes(
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
            modes
        ),
        b"\x1b[99;5u"
    );
}

#[test]
fn local_attach_paste_obeys_bracketed_paste_mode() {
    assert_eq!(paste("a\x1b\nb", Modes::default()), b"a\nb");
    assert_eq!(
        paste(
            "a\x1b\nb",
            Modes {
                bracketed_paste: true,
                ..Modes::default()
            }
        ),
        b"\x1b[200~a\nb\x1b[201~"
    );
}

#[test]
fn local_attach_mouse_encodes_sgr_and_rejects_out_of_bounds() {
    let event = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 2,
        row: 3,
        modifiers: KeyModifiers::NONE,
    };
    let modes = Modes {
        mouse_click: true,
        sgr_mouse: true,
        ..Modes::default()
    };
    assert_eq!(
        mouse_bytes(event, modes, Size { cols: 10, rows: 10 }).unwrap(),
        b"\x1b[<0;3;4M"
    );
    assert!(mouse_bytes(event, modes, Size { cols: 2, rows: 10 }).is_none());
}
