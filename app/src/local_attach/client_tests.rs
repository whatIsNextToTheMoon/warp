use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use super::{Action, Session, Size, Ui, button, fit, fit_tail};

fn session(id: u64, title: &str) -> Session {
    Session {
        id,
        title: title.into(),
        location: "1.1.1".into(),
        agent: "Codex".into(),
        status: "运行中".into(),
        directory: "~/work".into(),
    }
}

fn list() -> Ui {
    Ui::new(
        vec![session(8, "前端"), session(15, "后台"), session(9, "前台")],
        Size::viewport(32, 7).unwrap(),
    )
}

fn mouse(kind: MouseEventKind, column: u16, row: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn local_attach_bottom_buttons_follow_terminal_width() {
    assert_eq!(button(1, 30), 0);
    assert_eq!(button(10, 30), 1);
    assert_eq!(button(20, 30), 2);
}

#[test]
fn local_attach_list_text_fits_by_display_width() {
    assert_eq!(fit("会话", 4), "会话");
    assert_eq!(fit("会话A", 4), "会话");
    assert_eq!(fit_tail("目录/项目", 4), "项目");
}

#[test]
fn local_attach_cycle_uses_pane_order_not_session_number() {
    let mut ui = list();
    ui.active = Some(8);
    assert_eq!(ui.step(false), Action::Select(Some(9)));
    assert_eq!(ui.step(true), Action::Select(Some(15)));
    ui.active = Some(9);
    assert_eq!(ui.step(true), Action::Select(Some(8)));
}

#[test]
fn local_attach_prefix_is_consumed_once() {
    let mut ui = list();
    ui.active = Some(8);
    let prefix = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL);
    assert_eq!(ui.key(prefix), Action::None);
    assert_eq!(ui.key(key(KeyCode::Char('n'))), Action::Select(Some(15)));
    assert_eq!(ui.key(key(KeyCode::Char('n'))), Action::Input(vec![b'n']));
    assert_eq!(ui.key(prefix), Action::None);
    assert_eq!(ui.key(prefix), Action::Input(vec![2]));
}

#[test]
fn local_attach_filter_keeps_highlight_when_other_panes_close() {
    let mut ui = list();
    ui.key(key(KeyCode::Char('前')));
    ui.key(key(KeyCode::Down));
    ui.refresh(vec![session(15, "后台"), session(9, "前台")]);
    assert_eq!(ui.key(key(KeyCode::Enter)), Action::Select(Some(9)));
}

#[test]
fn local_attach_escape_can_leave_when_previous_session_closed() {
    let mut ui = list();
    ui.last = Some(8);
    ui.refresh(vec![]);
    assert_eq!(ui.key(key(KeyCode::Esc)), Action::Detach);
}

#[test]
fn local_attach_touch_can_reach_panes_on_another_page() {
    let mut ui = list();
    let tap = MouseEventKind::Down(MouseButton::Left);
    assert_eq!(ui.event(mouse(tap, 31, 5)).unwrap(), Action::None);
    assert_eq!(ui.event(mouse(tap, 3, 2)).unwrap(), Action::Select(Some(9)));
    assert_eq!(ui.event(mouse(tap, 32, 6)).unwrap(), Action::None);
    assert_eq!(ui.event(mouse(tap, 12, 5)).unwrap(), Action::Detach);
}

#[test]
fn local_attach_navigation_does_not_send_the_rest_of_the_gesture_to_the_cli() {
    let mut ui = list();
    let left = MouseButton::Left;
    let down = MouseEventKind::Down(left);
    let drag = MouseEventKind::Drag(left);
    let up = MouseEventKind::Up(left);
    assert_eq!(
        ui.event(mouse(down, 0, 1)).unwrap(),
        Action::Select(Some(8))
    );
    ui.active = Some(8);
    ui.modes.mouse_drag = true;
    ui.modes.sgr_mouse = true;
    assert_eq!(ui.event(mouse(drag, 0, 1)).unwrap(), Action::None);
    assert_eq!(ui.event(mouse(up, 0, 1)).unwrap(), Action::None);
    assert_eq!(
        ui.event(mouse(down, 0, 1)).unwrap(),
        Action::Input(b"\x1b[<0;1;2M".to_vec())
    );
    assert_eq!(
        ui.event(mouse(up, 0, 1)).unwrap(),
        Action::Input(b"\x1b[<0;1;2m".to_vec())
    );
    assert_eq!(
        ui.event(mouse(down, 28, 6)).unwrap(),
        Action::Select(Some(15))
    );
    assert_eq!(ui.event(mouse(up, 28, 5)).unwrap(), Action::None);
}

#[test]
fn local_attach_duplicate_resize_keeps_incremental_frame() {
    let mut ui = list();
    ui.redraw = false;
    ui.event(Event::Resize(32, 7)).unwrap();
    assert!(!ui.redraw);
}
