use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use warp_terminal::model::ansi::Color;
use warp_terminal::model::cell::{Cell, Flags};
use warp_terminal::model::char_or_str::CharOrStr;
use warp_terminal::model::grid::Dimensions;
use warp_terminal::model::{Point, TermMode};

use super::Size;
use crate::terminal::TerminalModel;

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
pub(super) struct Modes {
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub disambiguate: bool,
    pub mouse_click: bool,
    pub mouse_drag: bool,
    pub mouse_motion: bool,
    pub sgr_mouse: bool,
    pub utf8_mouse: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Frame {
    pub changes: Vec<(u16, String)>,
    pub cursor: Option<(u16, u16)>,
    pub modes: Modes,
}

#[derive(Default)]
pub(super) struct Screen {
    size: Option<Size>,
    rows: Vec<Vec<Cell>>,
}

pub(super) struct Snapshot {
    size: Size,
    rows: Vec<(usize, Vec<Cell>)>,
    cursor: Option<(u16, u16)>,
    modes: Modes,
}

impl Screen {
    pub fn capture(&self, model: &TerminalModel, size: Size) -> Snapshot {
        let grid = if model.is_alt_screen_active() {
            model.alt_screen().grid_handler()
        } else {
            model
                .block_list()
                .active_block()
                .output_grid()
                .grid_handler()
        };
        let start = grid.history_size();
        let point = grid.cursor_point();
        let cursor = (model.is_term_mode_set(TermMode::SHOW_CURSOR)
            && (start..start + size.rows as usize).contains(&point.row)
            && point.col < size.cols as usize)
            .then(|| (point.col as u16, (point.row - start) as u16));
        let has_secrets = grid.num_secrets_obfuscated() > 0;
        let previous = if self.size == Some(size) {
            self.rows.as_slice()
        } else {
            &[]
        };
        let mut rows = Vec::new();
        for i in 0..size.rows as usize {
            let old = previous.get(i).map(Vec::as_slice);
            let mut cells = Vec::new();
            if i < grid.visible_rows()
                && let Some(row) = grid.row(start + i)
            {
                let len = row.len().min(size.cols as usize);
                // Secret ranges can change without any edits to the underlying cells. Cached rows
                // never contain HIDDEN cells, so those cannot match on this fast path either.
                if !has_secrets && old == Some(&row[..len]) {
                    continue;
                }
                cells.extend_from_slice(&row[..len]);
                for (col, cell) in cells.iter_mut().enumerate() {
                    if cell.flags.contains(Flags::HIDDEN)
                        || (has_secrets
                            && grid
                                .secret_at_original_point(Point::new(start + i, col))
                                .is_some())
                    {
                        *cell = Cell::default();
                    }
                }
            }
            if old != Some(cells.as_slice()) {
                rows.push((i, cells));
            }
        }
        Snapshot {
            size,
            rows,
            cursor,
            modes: Modes {
                app_cursor: model.is_term_mode_set(TermMode::APP_CURSOR),
                bracketed_paste: model.is_term_mode_set(TermMode::BRACKETED_PASTE),
                disambiguate: model.is_term_mode_set(TermMode::KEYBOARD_DISAMBIGUATE_ESCAPE),
                mouse_click: model.is_term_mode_set(TermMode::MOUSE_REPORT_CLICK),
                mouse_drag: model.is_term_mode_set(TermMode::MOUSE_DRAG),
                mouse_motion: model.is_term_mode_set(TermMode::MOUSE_MOTION),
                sgr_mouse: model.is_term_mode_set(TermMode::SGR_MOUSE),
                utf8_mouse: model.is_term_mode_set(TermMode::UTF8_MOUSE),
            },
        }
    }

    pub fn update(&mut self, snapshot: Snapshot) -> Frame {
        if self.size != Some(snapshot.size) {
            self.size = Some(snapshot.size);
            self.rows.resize_with(snapshot.size.rows.into(), Vec::new);
        }
        let mut changes = Vec::with_capacity(snapshot.rows.len());
        for (index, cells) in snapshot.rows {
            changes.push((index as u16, render_line(&cells)));
            self.rows[index] = cells;
        }
        Frame {
            changes,
            cursor: snapshot.cursor,
            modes: snapshot.modes,
        }
    }
}

fn color(out: &mut String, code: u8, value: Color) {
    match value {
        Color::Spec(rgb) => {
            let _ = write!(out, ";{code};2;{};{};{}", rgb.r, rgb.g, rgb.b);
        }
        Color::Indexed(index) => {
            let _ = write!(out, ";{code};5;{index}");
        }
        Color::Named(name) => {
            let index = name.into_color_index();
            if index < 16 {
                let _ = write!(out, ";{code};5;{index}");
            }
        }
    }
}

fn printable(c: char) -> char {
    if c.is_control() || c == '\u{10eeee}' {
        ' '
    } else {
        c
    }
}

// Reconstruct SGR from the visible cells. Never relay terminal output, titles or OSC payloads.
fn render_line(cells: &[Cell]) -> String {
    let mut out = String::new();
    let default = Cell::default();
    let mut style = (default.fg, default.bg, Flags::empty());
    for cell in cells {
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let flags = cell.flags
            & (Flags::BOLD | Flags::DIM | Flags::ITALIC | Flags::CELL_DECORATIONS | Flags::INVERSE);
        let next = (cell.fg, cell.bg, flags);
        if style != next {
            style = next;
            out.push_str("\x1b[0");
            for (mask, param) in [
                (Flags::BOLD, ";1"),
                (Flags::DIM, ";2"),
                (Flags::ITALIC, ";3"),
                (Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE, ";4"),
                (Flags::INVERSE, ";7"),
                (Flags::STRIKEOUT, ";9"),
            ] {
                if flags.intersects(mask) {
                    out.push_str(param);
                }
            }
            color(&mut out, 38, cell.fg);
            color(&mut out, 48, cell.bg);
            out.push('m');
        }
        match cell.content_for_display() {
            CharOrStr::Char(c) => out.push(printable(c)),
            CharOrStr::Str(s) => out.extend(s.chars().take(5).map(printable)),
        }
    }
    if style.1 == default.bg && style.2.is_empty() {
        out.truncate(out.trim_end_matches(' ').len());
    }
    out
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
