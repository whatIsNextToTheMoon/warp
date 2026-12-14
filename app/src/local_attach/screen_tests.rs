use warp_terminal::model::cell::{Cell, Flags};

use super::{Frame, Modes, Screen, Snapshot, render_line};
use crate::local_attach::{MAX_RESPONSE, Size, decode, encode};

#[test]
fn local_attach_screen_sends_only_changed_rows() {
    let size = Size { cols: 20, rows: 2 };
    let mut screen = Screen::default();
    let first = screen.update(
        size,
        Snapshot {
            rows: vec![Vec::new(), Vec::new()],
            cursor: None,
            modes: Modes::default(),
        },
    );
    assert_eq!(first.changes.len(), 2);
    let second = screen.update(
        size,
        Snapshot {
            rows: vec![Vec::new(), Vec::new()],
            cursor: None,
            modes: Modes::default(),
        },
    );
    assert!(second.changes.is_empty());
}

#[test]
fn local_attach_screen_resets_diff_after_resize() {
    let mut screen = Screen::default();
    let snapshot = || Snapshot {
        rows: vec![Vec::new()],
        cursor: None,
        modes: Modes::default(),
    };
    screen.update(Size { cols: 20, rows: 1 }, snapshot());
    let resized = screen.update(Size { cols: 21, rows: 1 }, snapshot());
    assert_eq!(resized.changes.len(), 1);
}

#[test]
fn local_attach_frame_is_serializable() {
    let frame = Frame {
        changes: vec![(0, "text".into())],
        cursor: Some((1, 0)),
        modes: Modes::default(),
    };
    let packet = encode(&frame, MAX_RESPONSE).unwrap();
    let decoded: Frame = decode(&packet[4..]).unwrap();
    assert_eq!(decoded.changes, frame.changes);
    assert_eq!(decoded.cursor, frame.cursor);
}

fn cell(c: char, flags: Flags) -> Cell {
    let mut cell = Cell::default();
    cell.c = c;
    cell.flags = flags;
    cell
}

#[test]
fn local_attach_wide_char_uses_only_its_leading_cell() {
    let row = [
        cell('宽', Flags::WIDE_CHAR),
        cell(' ', Flags::WIDE_CHAR_SPACER),
        cell('x', Flags::empty()),
    ];
    assert_eq!(render_line(&row), "宽x");
}

#[test]
fn local_attach_cell_text_never_emits_control_sequences() {
    let row = [
        cell('\x1b', Flags::empty()),
        cell(']', Flags::empty()),
        cell('\x07', Flags::empty()),
        cell('x', Flags::empty()),
    ];
    assert_eq!(render_line(&row), " ] x");
}
