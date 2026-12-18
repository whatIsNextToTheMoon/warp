use std::io::{self, IsTerminal, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use crossterm::cursor::{Hide, Show};
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    self, DisableLineWrap, EnableLineWrap, EnterAlternateScreen, LeaveAlternateScreen,
};
use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::unistd::geteuid;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::keys::{key_bytes, mouse_bytes, paste};
use super::screen::{Frame, Modes};
use super::{
    MAX_REQUEST, MAX_RESPONSE, Reply, Request, Session, Size, TIMEOUT, decode, encode, label,
    socket_path,
};

struct Connection(UnixStream);

struct ListUpdate {
    started: Instant,
    sessions: Result<Vec<Session>>,
}

impl Connection {
    fn connect() -> Result<Self> {
        let stream = UnixStream::connect(socket_path(false)?)?;
        let peer = getsockopt(stream.as_raw_fd(), PeerCredentials)?;
        ensure!(peer.uid() == geteuid().as_raw(), "Warp 用户不匹配");
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        Ok(Self(stream))
    }

    fn send(&mut self, request: Request) -> Result<Reply> {
        self.0.write_all(&encode(&request, MAX_REQUEST)?)?;
        let mut header = [0; 4];
        self.0.read_exact(&mut header).context("Warp 接入已断开")?;
        let len = u32::from_be_bytes(header) as usize;
        ensure!(len <= MAX_RESPONSE, "Warp 接入响应过大");
        let mut data = vec![0; len];
        self.0.read_exact(&mut data)?;
        decode(&data)
    }

    fn list() -> Result<Vec<Session>> {
        let mut connection = Self::connect()?;
        let Reply::Sessions(sessions) = connection.send(Request::List)? else {
            bail!("无法读取会话列表")
        };
        Ok(sessions)
    }

    fn list_updates() -> io::Result<Receiver<ListUpdate>> {
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("attach-list".into())
            .spawn(move || {
                loop {
                    thread::sleep(Duration::from_secs(1));
                    let update = ListUpdate {
                        started: Instant::now(),
                        sessions: Self::list(),
                    };
                    if tx.send(update).is_err() {
                        break;
                    }
                }
            })?;
        Ok(rx)
    }
}

struct Terminal;

impl Terminal {
    fn enter() -> Result<Self> {
        terminal::enable_raw_mode()?;
        let guard = Self;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            DisableLineWrap,
            Hide,
            EnableMouseCapture,
            EnableBracketedPaste
        )?;
        Ok(guard)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            crossterm::style::ResetColor,
            DisableBracketedPaste,
            DisableMouseCapture,
            EnableLineWrap,
            Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

pub(crate) fn run(list: bool, session: Option<u64>) -> Result<()> {
    let sessions = Connection::list()
        .context("请保持 Warp 打开，并在「第三方 CLI」设置中允许本机 SSH 接入")?;
    if list {
        for s in sessions {
            println!(
                "{}\t{}\t{}\t{}\t{}\t{}",
                s.id, s.location, s.agent, s.status, s.title, s.directory
            );
        }
        return Ok(());
    }
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "交互接入需要终端，请使用 ssh -t"
    );
    if let Some(id) = session {
        ensure!(
            sessions.iter().any(|s| s.id == id),
            "会话 #{id} 不存在，请运行 warp-oss attach --list"
        );
    }
    let mut connection = Connection::connect()
        .context("请保持 Warp 打开，并在「第三方 CLI」设置中允许本机 SSH 接入")?;
    ensure!(
        matches!(connection.send(Request::Open)?, Reply::Ready),
        "已有一个终端正在接入"
    );
    let stopped = Arc::new(AtomicBool::new(false));
    for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
        signal_hook::flag::register(signal, stopped.clone())?;
    }
    let (cols, rows) = terminal::size()?;
    let mut ui = Ui::new(sessions, Size::viewport(cols, rows)?);
    let _terminal = Terminal::enter()?;
    ui.select(session, &mut connection)?;
    let list_updates = Connection::list_updates()?;
    let mut last_keepalive = Instant::now();
    let mut refresh = Refresh::default();
    let mut pending = None;
    let mut sync_now = true;
    while !stopped.load(Ordering::Relaxed) {
        if !sync_now && pending.is_none() {
            match list_updates.try_recv() {
                Ok(update) => ui.apply_list_update(update)?,
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => bail!("无法读取会话列表"),
            }
        }
        if ui.active.is_none() && last_keepalive.elapsed() >= Duration::from_secs(3) {
            ensure!(
                matches!(connection.send(Request::KeepAlive)?, Reply::Ready),
                "Warp 接入已断开"
            );
            last_keepalive = Instant::now();
        }
        let start = Instant::now();
        let sync = ui.active.is_some() && (sync_now || refresh.wait(start).is_zero());
        if sync || ui.redraw {
            let changed = ui.paint(&mut connection, sync)?;
            if sync {
                refresh.record(start, sync_now, changed);
            }
        }
        sync_now = false;
        let wait = if ui.active.is_some() {
            refresh.wait(Instant::now())
        } else {
            Duration::from_millis(250)
        };
        let next = if let Some(next) = pending.take() {
            next
        } else if let Some(next) = read_event(wait)? {
            next
        } else {
            continue;
        };
        if ui.active.is_some()
            && !ui.prefix
            && let Some(c) = text_key(&next)
        {
            pending = ui.batch_text(c, || read_event(Duration::ZERO))?;
            sync_now = true;
            continue;
        }
        let size = ui.size;
        match ui.event(next)? {
            Action::Detach => break,
            Action::Select(id) => {
                ui.select(id, &mut connection)?;
                sync_now = true;
            }
            Action::Input(input) => {
                ui.input = input;
                sync_now = true;
            }
            Action::None => sync_now = ui.size != size,
        }
    }
    connection.send(Request::Close)?;
    Ok(())
}

fn read_event(wait: Duration) -> io::Result<Option<Event>> {
    event::poll(wait)?.then(event::read).transpose()
}

fn text_key(event: &Event) -> Option<char> {
    if let Event::Key(KeyEvent {
        code: KeyCode::Char(c),
        modifiers,
        kind,
        ..
    }) = event
        && *kind != KeyEventKind::Release
        && KeyModifiers::SHIFT.contains(*modifiers)
        && !c.is_control()
    {
        Some(*c)
    } else {
        None
    }
}

const MAX_BATCH_KEYS: usize = 256;

#[derive(Default)]
struct Refresh {
    next: Option<Instant>,
    active_until: Option<Instant>,
}

impl Refresh {
    fn record(&mut self, start: Instant, interactive: bool, changed: bool) {
        if interactive || changed {
            self.active_until = Some(start + Duration::from_millis(160));
        }
        let interval = if interactive {
            6
        } else if self.active_until.is_some_and(|end| start < end) {
            16
        } else {
            60
        };
        // Include the round trip in the frame budget, even when the GUI thread is busy.
        self.next = Some(start + Duration::from_millis(interval));
    }

    fn wait(&self, now: Instant) -> Duration {
        self.next
            .map_or(Duration::ZERO, |next| next.saturating_duration_since(now))
    }
}

#[derive(PartialEq, Debug)]
enum Action {
    Select(Option<u64>),
    Input(Vec<u8>),
    Detach,
    None,
}

struct Ui {
    sessions: Vec<Session>,
    last_list: Instant,
    active: Option<u64>,
    last: Option<u64>,
    query: String,
    highlight: usize,
    prefix: bool,
    pressed: Option<MouseButton>,
    size: Size,
    modes: Modes,
    input: Vec<u8>,
    cursor: Option<(u16, u16)>,
    redraw: bool,
}

impl Ui {
    // Leave the first non-text event untouched until this pane has received its input.
    fn batch_text(
        &mut self,
        first: char,
        mut ready: impl FnMut() -> io::Result<Option<Event>>,
    ) -> io::Result<Option<Event>> {
        self.input
            .extend_from_slice(first.encode_utf8(&mut [0; 4]).as_bytes());
        for _ in 1..MAX_BATCH_KEYS {
            let Some(event) = ready()? else { break };
            let Some(c) = text_key(&event) else {
                return Ok(Some(event));
            };
            self.input
                .extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
        Ok(None)
    }

    fn new(sessions: Vec<Session>, size: Size) -> Self {
        Self {
            sessions,
            last_list: Instant::now(),
            size,
            active: None,
            last: None,
            query: String::new(),
            highlight: 0,
            prefix: false,
            pressed: None,
            modes: Modes::default(),
            input: Vec::new(),
            cursor: None,
            redraw: true,
        }
    }

    fn apply_list_update(&mut self, update: ListUpdate) -> Result<()> {
        // Opening the picker may have fetched a newer list while this request was in flight.
        if update.started >= self.last_list {
            self.refresh(update.sessions?);
        }
        Ok(())
    }

    fn refresh(&mut self, sessions: Vec<Session>) {
        self.last_list = Instant::now();
        self.last = self.last.filter(|id| sessions.iter().any(|s| s.id == *id));
        if sessions == self.sessions {
            return;
        }
        let highlighted = self.filtered().get(self.highlight).map(|s| s.id);
        self.sessions = sessions;
        self.highlight = self
            .filtered()
            .iter()
            .position(|s| Some(s.id) == highlighted)
            .unwrap_or(0);
        self.redraw = true;
    }

    fn select(&mut self, id: Option<u64>, connection: &mut Connection) -> Result<()> {
        if let Some(active) = self.active.take() {
            self.last = Some(active);
        }
        self.active = match connection.send(Request::Select(id))? {
            Reply::Ready => id,
            Reply::Gone => None,
            _ => bail!("无法切换会话"),
        };
        self.prefix = false;
        self.pressed = None;
        self.cursor = None;
        self.modes = Modes::default();
        self.input.clear();
        self.query.clear();
        self.redraw = true;
        if self.active.is_none() {
            self.refresh(Connection::list()?);
            self.highlight = self
                .sessions
                .iter()
                .position(|s| Some(s.id) == self.last)
                .unwrap_or(0);
        }
        write!(io::stdout(), "\x1b[?25l\x1b[0m\x1b[2J")?;
        Ok(())
    }

    fn filtered(&self) -> Vec<&Session> {
        let query = self.query.to_lowercase();
        self.sessions
            .iter()
            .filter(|s| {
                query.is_empty()
                    || format!(
                        "{} {} {} {} {} {}",
                        s.id, s.agent, s.title, s.directory, s.location, s.status
                    )
                    .to_lowercase()
                    .contains(&query)
            })
            .collect()
    }

    fn step(&self, next: bool) -> Action {
        let len = self.sessions.len();
        if len == 0 {
            return Action::None;
        }
        let from = self.active.or(self.last);
        let index = match self.sessions.iter().position(|s| Some(s.id) == from) {
            Some(i) if next => (i + 1) % len,
            Some(i) => (i + len - 1) % len,
            None if next => 0,
            None => len - 1,
        };
        self.jump(self.sessions[index].id)
    }

    fn jump(&self, id: u64) -> Action {
        if Some(id) != self.active && self.sessions.iter().any(|s| s.id == id) {
            Action::Select(Some(id))
        } else {
            Action::None
        }
    }

    fn move_highlight(&mut self, by: isize) -> Action {
        self.highlight = self
            .highlight
            .saturating_add_signed(by)
            .min(self.filtered().len().saturating_sub(1));
        self.redraw = true;
        Action::None
    }

    fn page_size(&self) -> usize {
        (self.size.rows as usize - 2) / 2
    }
    fn first(&self) -> usize {
        self.highlight / self.page_size() * self.page_size()
    }

    fn event(&mut self, event: Event) -> Result<Action> {
        Ok(match event {
            Event::Resize(cols, rows) => {
                let size = Size::viewport(cols, rows)?;
                if self.size != size {
                    self.size = size;
                    self.redraw = true;
                    write!(io::stdout(), "\x1b[2J")?;
                }
                Action::None
            }
            Event::Mouse(mouse) if mouse.column >= self.size.cols || mouse.row > self.size.rows => {
                Action::None
            }
            Event::Mouse(mouse) => match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) if mouse.row == self.size.rows => {
                    self.pressed = None;
                    self.prefix = false;
                    self.redraw = true;
                    match button(mouse.column, self.size.cols) {
                        0 => self.step(false),
                        1 => Action::Select(None),
                        _ => self.step(true),
                    }
                }
                MouseEventKind::Down(MouseButton::Left)
                    if self.active.is_none() && mouse.row == self.size.rows - 1 =>
                {
                    match button(mouse.column, self.size.cols) {
                        0 => self.move_highlight(-(self.page_size() as isize)),
                        1 => Action::Detach,
                        _ => self.move_highlight(self.page_size() as isize),
                    }
                }
                MouseEventKind::Down(MouseButton::Left)
                    if self.active.is_none() && mouse.row > 0 =>
                {
                    let row = usize::from(mouse.row - 1) / 2;
                    if row < self.page_size()
                        && let Some(s) = self.filtered().get(self.first() + row)
                    {
                        Action::Select(Some(s.id))
                    } else {
                        Action::None
                    }
                }
                MouseEventKind::ScrollDown if self.active.is_none() => self.move_highlight(1),
                MouseEventKind::ScrollUp if self.active.is_none() => self.move_highlight(-1),
                // Only deliver drags and releases to the pane that received the press.
                MouseEventKind::Up(b) | MouseEventKind::Drag(b) if self.pressed != Some(b) => {
                    Action::None
                }
                _ if self.active.is_some() => {
                    let bytes = mouse_bytes(mouse, self.modes, self.size);
                    match mouse.kind {
                        MouseEventKind::Down(b) => self.pressed = bytes.as_ref().map(|_| b),
                        MouseEventKind::Up(_) => self.pressed = None,
                        _ => {}
                    }
                    bytes.map_or(Action::None, Action::Input)
                }
                _ => Action::None,
            },
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key),
            Event::Paste(text) if self.active.is_some() => {
                ensure!(text.len() <= MAX_REQUEST - 128, "单次粘贴过长，请分段粘贴");
                Action::Input(paste(&text, self.modes))
            }
            Event::Paste(text) => {
                self.query = label(&text);
                self.highlight = 0;
                self.redraw = true;
                Action::None
            }
            _ => Action::None,
        })
    }

    fn key(&mut self, key: KeyEvent) -> Action {
        use KeyCode::*;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.prefix {
            self.prefix = false;
            self.redraw = true;
            return match key.code {
                Char('p') => self.step(false),
                Char('n') => self.step(true),
                Char('w') => Action::Select(None),
                Char('l') => self.last.map_or(Action::None, |id| self.jump(id)),
                Char('d') => Action::Detach,
                Char('0') => self.jump(10),
                Char(c @ '1'..='9') => self.jump(u64::from(c as u8 - b'0')),
                Char('b') if ctrl && self.active.is_some() => Action::Input(vec![2]),
                _ => Action::None,
            };
        }
        if ctrl && key.code == Char('b') {
            self.prefix = true;
            self.redraw = true;
            return Action::None;
        }
        if self.active.is_some() {
            return Action::Input(key_bytes(key, self.modes));
        }
        self.redraw = true;
        match key.code {
            Char('c' | 'd') if ctrl => Action::Detach,
            Esc if !self.query.is_empty() => {
                self.query.clear();
                self.highlight = 0;
                Action::None
            }
            Esc => self.last.map_or(Action::Detach, |id| self.jump(id)),
            Enter => self
                .filtered()
                .get(self.highlight)
                .map_or(Action::None, |s| Action::Select(Some(s.id))),
            Up => self.move_highlight(-1),
            Down => self.move_highlight(1),
            PageUp => self.move_highlight(-(self.page_size() as isize)),
            PageDown => self.move_highlight(self.page_size() as isize),
            Backspace => {
                self.query.pop();
                self.highlight = 0;
                Action::None
            }
            Char(c) if !ctrl && !c.is_control() && self.query.len() < 256 => {
                self.query.push(c);
                self.highlight = 0;
                Action::None
            }
            _ => Action::None,
        }
    }

    fn paint(&mut self, connection: &mut Connection, sync: bool) -> Result<bool> {
        let mut out = Vec::new();
        if sync && let Some(id) = self.active {
            let request = Request::Sync {
                id,
                size: self.size,
                input: std::mem::take(&mut self.input),
            };
            match connection.send(request)? {
                Reply::Frame(Frame {
                    changes,
                    cursor,
                    modes,
                }) => {
                    self.modes = modes;
                    if cursor != self.cursor || !changes.is_empty() {
                        out.extend_from_slice(b"\x1b[?25l");
                    }
                    self.cursor = cursor;
                    for (row, line) in changes {
                        write!(out, "\x1b[{};1H\x1b[0m\x1b[2K{line}\x1b[0m", row + 1)?;
                    }
                }
                Reply::Gone => self.select(None, connection)?,
                _ => bail!("无法读取会话画面"),
            }
        }
        let changed = !out.is_empty();
        if self.redraw {
            if self.active.is_none() {
                self.paint_list(&mut out)?;
            }
            let center = if self.prefix {
                "^B".to_string()
            } else if let Some(id) = self.active {
                format!("#{id} 列表")
            } else {
                "列表".into()
            };
            let cols = self.size.cols;
            let names = if cols < 18 {
                ["上", "列表", "下"]
            } else {
                ["上一个", center.as_str(), "下一个"]
            };
            draw_buttons(&mut out, self.size.rows + 1, cols, names, true)?;
            self.redraw = false;
        }
        if !out.is_empty() {
            if let Some((col, row)) = self.cursor {
                write!(out, "\x1b[{};{}H\x1b[?25h", row + 1, col + 1)?;
            }
            let mut stdout = io::stdout().lock();
            stdout.write_all(&out)?;
            stdout.flush()?;
        }
        Ok(changed)
    }

    fn paint_list(&self, out: &mut Vec<u8>) -> Result<()> {
        let cols = self.size.cols.into();
        let entries = self.filtered();
        let heading = format!(
            "会话 {}/{}  搜索 {}",
            entries.len(),
            self.sessions.len(),
            self.query
        );
        write!(
            out,
            "\x1b[?25l\x1b[0m\x1b[2J\x1b[H\x1b[1;36m{}\x1b[0m",
            fit(&heading, cols)
        )?;
        if entries.is_empty() {
            write!(out, "\x1b[3;1H{}", fit("没有匹配的本机会话", cols))?;
        }
        for (row, s) in entries
            .iter()
            .skip(self.first())
            .take(self.page_size())
            .enumerate()
        {
            let style = if self.first() + row == self.highlight {
                "\x1b[7m"
            } else {
                ""
            };
            let top = format!(
                "#{} {} · {}  {}  {}",
                s.id, s.agent, s.status, s.location, s.title
            );
            let bottom = format!("  {}", s.directory);
            write!(
                out,
                "\x1b[{};1H{style}{}\x1b[0m\x1b[{};1H\x1b[2m{}\x1b[0m",
                row * 2 + 2,
                fit(&top, cols),
                row * 2 + 3,
                fit_tail(&bottom, cols)
            )?;
        }
        let names = if cols < 18 {
            ["←", "离开", "→"]
        } else {
            ["上一页", "离开", "下一页"]
        };
        draw_buttons(out, self.size.rows, self.size.cols, names, false)
    }
}

fn draw_buttons(
    out: &mut Vec<u8>,
    row: u16,
    cols: u16,
    names: [&str; 3],
    footer: bool,
) -> Result<()> {
    write!(out, "\x1b[{row};1H")?;
    for (i, name) in names.into_iter().enumerate() {
        let width = usize::from(cols) * (i + 1) / 3 - usize::from(cols) * i / 3;
        let title = if name.width() > width { "列表" } else { name };
        let gap = width - title.width();
        let style = if !footer {
            "\x1b[0;2m"
        } else if i == 1 {
            "\x1b[0;1;36m"
        } else {
            "\x1b[0;7m"
        };
        write!(
            out,
            "{style}{}{title}{}",
            " ".repeat(gap / 2),
            " ".repeat(gap - gap / 2)
        )?;
    }
    out.extend_from_slice(b"\x1b[0m");
    Ok(())
}

fn button(col: u16, cols: u16) -> usize {
    if col < cols / 3 {
        0
    } else if col < cols * 2 / 3 {
        1
    } else {
        2
    }
}

fn fit(text: &str, cols: usize) -> &str {
    let mut width = 0;
    for (index, c) in text.char_indices() {
        width += c.width().unwrap_or(0);
        if width > cols {
            return &text[..index];
        }
    }
    text
}

fn fit_tail(text: &str, cols: usize) -> &str {
    let mut width = 0;
    for (index, c) in text.char_indices().rev() {
        width += c.width().unwrap_or(0);
        if width > cols {
            return &text[index + c.len_utf8()..];
        }
    }
    text
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
