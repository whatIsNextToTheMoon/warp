use warp_terminal::model::cell::{Cell, Flags};

use super::{Frame, Modes, Screen, render_line};
use crate::local_attach::{MAX_RESPONSE, Size, decode, encode};
use crate::terminal::TerminalModel;

#[test]
fn local_attach_screen_sends_only_changed_rows() {
    let mut model = TerminalModel::mock(None, None);
    model.enter_alt_screen(true);
    let size = Size { cols: 20, rows: 4 };
    let mut screen = Screen::default();
    assert_eq!(screen.update(screen.capture(&model, size)).changes.len(), 4);
    model.process_bytes("\x1b[2;1Habc");
    let changed = screen.update(screen.capture(&model, size));
    assert_eq!(changed.changes, vec![(1, "abc".to_owned())]);
    model.process_bytes("\x1b[?25h\x1b[3;2H\x1b[?2004h");
    let moved = screen.update(screen.capture(&model, size));
    assert!(moved.changes.is_empty());
    assert_eq!(moved.cursor, Some((1, 2)));
    assert!(moved.modes.bracketed_paste);
}

#[test]
fn local_attach_screen_filters_hidden_cells_before_caching() {
    let mut model = TerminalModel::mock(None, None);
    model.enter_alt_screen(true);
    let size = Size { cols: 20, rows: 4 };
    let mut screen = Screen::default();
    model.process_bytes("\x1b[Hx");
    screen.update(screen.capture(&model, size));
    model.process_bytes("\x1b[H\x1b[8mx");
    let hidden = screen.update(screen.capture(&model, size));
    assert_eq!(hidden.changes, vec![(0, String::new())]);
    assert_eq!(screen.rows[0][0], Cell::default());
    model.process_bytes("\x1b[Hy");
    assert!(screen.capture(&model, size).rows.is_empty());
}

#[test]
fn local_attach_output_wakes_only_the_current_request() {
    let mut model = TerminalModel::mock(None, None);
    model.enter_alt_screen(true);
    drop(model.next_local_attach_output());
    model.process_bytes("late");
    let mut output = model.next_local_attach_output();
    assert!(output.try_recv().is_err());
    model.process_bytes("new");
    output.try_recv().unwrap();
}

#[test]
fn local_attach_screen_resets_diff_after_resize() {
    let mut screen = Screen::default();
    let mut model = TerminalModel::mock(None, None);
    model.enter_alt_screen(true);
    screen.update(screen.capture(&model, Size { cols: 20, rows: 4 }));
    let resized = screen.update(screen.capture(&model, Size { cols: 21, rows: 4 }));
    assert_eq!(resized.changes.len(), 4);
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
