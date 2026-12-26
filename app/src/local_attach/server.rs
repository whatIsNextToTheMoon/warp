use std::collections::HashMap;
use std::fs::{self, File, Permissions};
use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use nix::unistd::geteuid;
use parking_lot::FairMutex;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{UnixListener, UnixStream};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{Semaphore, oneshot};
use tokio::time::timeout;
use warp_core::SessionId;
use warp_terminal::local_tty::event_loop::ActiveTerminal as _;
use warp_terminal::model::BlockId;
use warp_terminal::model::ansi::ProgramState;
use warp_terminal::writeable_pty::LocalInputTarget;
use warpui::{
    AppContext, Entity, EntityId, ModelContext, ModelSpawner, SingletonEntity, WeakModelHandle,
    WeakViewHandle,
};

use super::screen::{Screen, Snapshot};
use super::{
    MAX_REQUEST, MAX_RESPONSE, Reply, Request, Session, Size, TIMEOUT, decode, encode, label,
    socket_path,
};
use crate::settings::AISettings;
use crate::terminal::cli_agent_sessions::{
    BlockedSource, CLIAgentSessionStatus, CLIAgentSessionsModel,
};
use crate::terminal::local_tty::{self, local_agent_foreground};
use crate::terminal::{CLIAgent, TerminalManager, TerminalModel, TerminalView};
use crate::workspace::Workspace;

type LocalManager = local_tty::TerminalManager<TerminalView>;

const ECHO_WAIT: Duration = Duration::from_millis(16);
const REVALIDATE_AFTER: Duration = Duration::from_millis(500);

struct Listener {
    path: PathBuf,
    _lock: File,
    _runtime: Runtime,
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Listener {
    fn start(epoch: u64, spawner: ModelSpawner<Server>) -> Result<Self> {
        let path = socket_path(true)?;
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock()
            .context("Cannot lock the local attach socket")?;
        if let Ok(meta) = fs::symlink_metadata(&path) {
            ensure!(
                meta.file_type().is_socket(),
                "unexpected file in place of Warp attach socket"
            );
            fs::remove_file(&path)?;
        }
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        let listener = {
            let _guard = runtime.enter();
            UnixListener::bind(&path)?
        };
        fs::set_permissions(&path, Permissions::from_mode(0o600))?;
        runtime.spawn(async move {
            let slots = Arc::new(Semaphore::new(12));
            static NEXT_CLIENT: AtomicU64 = AtomicU64::new(1);
            while let Ok((stream, _)) = listener.accept().await {
                if !stream
                    .peer_cred()
                    .is_ok_and(|peer| peer.uid() == geteuid().as_raw())
                {
                    continue;
                }
                let Ok(slot) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                let client = NEXT_CLIENT.fetch_add(1, Ordering::Relaxed);
                let spawner = spawner.clone();
                tokio::spawn(async move {
                    let _slot = slot;
                    let _ = serve(stream, epoch, client, &spawner).await;
                    let _ = spawner
                        .spawn(move |server, ctx| server.disconnect(client, ctx))
                        .await;
                });
            }
        });
        Ok(Self {
            path,
            _lock: lock,
            _runtime: runtime,
        })
    }
}

async fn read_request(stream: &mut UnixStream) -> Result<Request> {
    let len = stream.read_u32().await? as usize;
    ensure!(len <= MAX_REQUEST, "oversized attach request");
    let mut data = vec![0; len];
    stream.read_exact(&mut data).await?;
    decode(&data)
}

async fn serve(
    mut stream: UnixStream,
    epoch: u64,
    client: u64,
    spawner: &ModelSpawner<Server>,
) -> Result<()> {
    let mut screen = Screen::default();
    let mut cached: Option<FrameReader> = None;
    loop {
        let request = timeout(TIMEOUT, read_request(&mut stream)).await??;
        let close = matches!(request, Request::Close);
        let list = matches!(request, Request::List);
        if matches!(request, Request::Select(_)) {
            screen = Screen::default();
        }
        let response = match cached.take() {
            Some(reader) if reader.can_refresh(&request, Instant::now()) => Response::Capture {
                reader,
                output: None,
            },
            _ => {
                spawner
                    .spawn(move |server, ctx| {
                        ensure!(
                            server.epoch == epoch
                                && *AISettings::as_ref(ctx).allow_local_cli_attach,
                            "attach disabled"
                        );
                        server.handle(client, request, ctx)
                    })
                    .await??
            }
        };
        let reply = match response {
            Response::Message(message) => message,
            Response::Capture { reader, output } => {
                // PTY writes are queued. Give the application one frame to echo before sampling.
                if let Some(output) = output {
                    let _ = timeout(ECHO_WAIT, output).await;
                }
                match reader.capture(&screen) {
                    Some(snapshot) => {
                        cached = Some(reader);
                        Reply::Frame(screen.update(snapshot))
                    }
                    None => {
                        spawner
                            .spawn(move |server, ctx| server.release_for(client, ctx))
                            .await?;
                        Reply::Gone
                    }
                }
            }
        };
        let bytes = encode(&reply, MAX_RESPONSE)?;
        timeout(TIMEOUT, stream.write_all(&bytes)).await??;
        if close || list || matches!(reply, Reply::Busy) {
            return Ok(());
        }
    }
}

enum Response {
    Message(Reply),
    Capture {
        reader: FrameReader,
        output: Option<oneshot::Receiver<()>>,
    },
}

// Bound to one connection and selection. Waiting behind a GUI paint for each read-only poll
// would also stall keyboard input on the client's synchronous request loop.
struct FrameReader {
    id: u64,
    session: SessionId,
    size: Size,
    model: Weak<FairMutex<TerminalModel>>,
    manager: Weak<()>,
    target: LocalInputTarget,
    validated: Instant,
}

impl FrameReader {
    fn is_live(&self) -> bool {
        self.target.live.load(Ordering::Acquire) && self.manager.upgrade().is_some()
    }

    fn can_refresh(&self, request: &Request, now: Instant) -> bool {
        matches!(request, Request::Sync { id, size, input }
            if *id == self.id && *size == self.size && input.is_empty())
            && now.duration_since(self.validated) < REVALIDATE_AFTER
            && self.is_live()
    }

    fn capture(&self, screen: &Screen) -> Option<Snapshot> {
        let model = self.model.upgrade()?;
        let model = model.lock();
        (self.is_live()
            && model.block_list().active_block().session_id() == Some(self.session)
            && model.accepts_local_input(&self.target))
        .then(|| screen.capture(&model, self.size))
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    view: EntityId,
    session: SessionId,
    block: BlockId,
    foreground: i32,
}

struct Pane {
    info: Session,
    key: Key,
    view: WeakViewHandle<TerminalView>,
    manager: WeakModelHandle<Box<dyn TerminalManager>>,
}

struct Selection {
    pane: Pane,
    target: LocalInputTarget,
    size: Option<Size>,
}

impl Selection {
    fn new(pane: Pane) -> Self {
        let target = LocalInputTarget {
            block: pane.key.block.clone(),
            foreground: pane.key.foreground,
            live: Arc::new(AtomicBool::new(true)),
        };
        Self {
            pane,
            target,
            size: None,
        }
    }

    fn sync(
        &mut self,
        size: Size,
        input: Vec<u8>,
        ctx: &mut ModelContext<Server>,
    ) -> Option<Response> {
        let handle = self.pane.view.upgrade(ctx)?;
        let manager = self.pane.manager.upgrade(ctx)?;
        let view = handle.as_ref(ctx);
        let session = self.pane.key.session;
        if view.active_block_session_id() != Some(session) || !view.session_is_local(session, ctx) {
            return None;
        }
        let model = view.model.clone();
        let manager = manager
            .as_ref(ctx)
            .as_any()
            .downcast_ref::<LocalManager>()?;
        if !Arc::ptr_eq(&manager.model(), &model) {
            return None;
        }
        let lifetime = manager.local_attach_lifetime();
        let sent = !input.is_empty();
        let resize = self.size != Some(size);
        let mut output = None;
        if sent || resize {
            {
                let mut model = model.lock();
                if model.block_list().active_block().session_id() != Some(session)
                    || !model.accepts_local_input(&self.target)
                {
                    return None;
                }
                if sent {
                    output = Some(model.next_local_attach_output());
                }
            }
            let ctrl_c = input == [3] || input == b"\x1b[99;5u";
            if sent && !manager.write_local_input(self.target.clone(), input) {
                return None;
            }
            handle.update(ctx, |view, ctx| {
                if resize {
                    view.set_local_attach_size(Some((size.rows.into(), size.cols.into())), ctx);
                }
                if sent {
                    view.local_attach_input_sent(ctrl_c, ctx);
                }
            });
            self.size = Some(size);
        }
        Some(Response::Capture {
            reader: FrameReader {
                id: self.pane.info.id,
                session,
                size,
                model: Arc::downgrade(&model),
                manager: lifetime,
                target: self.target.clone(),
                validated: Instant::now(),
            },
            output,
        })
    }
}

impl Drop for Selection {
    fn drop(&mut self) {
        self.target.live.store(false, Ordering::Release);
    }
}

#[derive(Default)]
pub(crate) struct Server {
    listener: Option<Listener>,
    epoch: u64,
    owner: Option<u64>,
    selected: Option<Selection>,
    numbers: HashMap<Key, u64>,
    last_number: u64,
}

impl Entity for Server {
    type Event = ();
}
impl SingletonEntity for Server {}

impl Server {
    pub(crate) fn new(ctx: &mut ModelContext<Self>) -> Self {
        let mut server = Self::default();
        server.refresh(ctx);
        ctx.subscribe_to_model(&AISettings::handle(ctx), |server, _, _, ctx| {
            server.refresh(ctx)
        });
        server
    }

    fn refresh(&mut self, ctx: &mut ModelContext<Self>) {
        if !*AISettings::as_ref(ctx).allow_local_cli_attach {
            self.epoch += 1;
            self.owner = None;
            self.release(ctx);
            self.listener = None;
            self.numbers.clear();
        } else if self.listener.is_none() {
            self.epoch += 1;
            match Listener::start(self.epoch, ctx.spawner()) {
                Ok(listener) => self.listener = Some(listener),
                Err(error) => log::warn!("Cannot start local CLI attach: {error:#}"),
            }
        }
    }

    fn release(&mut self, ctx: &mut ModelContext<Self>) {
        if let Some(selection) = self.selected.take() {
            let handle = selection.pane.view.upgrade(ctx);
            drop(selection);
            if let Some(handle) = handle {
                handle.update(ctx, |view, ctx| view.set_local_attach_size(None, ctx));
            }
        }
    }

    fn release_for(&mut self, client: u64, ctx: &mut ModelContext<Self>) {
        if self.owner == Some(client) {
            self.release(ctx);
        }
    }

    fn disconnect(&mut self, client: u64, ctx: &mut ModelContext<Self>) {
        if self.owner == Some(client) {
            self.owner = None;
            self.release(ctx);
        }
    }

    fn handle(
        &mut self,
        client: u64,
        request: Request,
        ctx: &mut ModelContext<Self>,
    ) -> Result<Response> {
        let reply = match request {
            Request::List => {
                let panes = self.discover(ctx);
                if let Some(selected) = &self.selected
                    && !panes.iter().any(|p| p.key == selected.pane.key)
                {
                    self.release(ctx);
                }
                Reply::Sessions(panes.into_iter().map(|p| p.info).collect())
            }
            Request::Open => {
                if self.owner.is_some() {
                    Reply::Busy
                } else {
                    self.owner = Some(client);
                    Reply::Ready
                }
            }
            Request::KeepAlive => {
                ensure!(self.owner == Some(client), "not attached");
                Reply::Ready
            }
            Request::Close => {
                self.disconnect(client, ctx);
                Reply::Ready
            }
            Request::Select(id) => {
                ensure!(self.owner == Some(client), "not attached");
                self.release(ctx);
                if let Some(id) = id {
                    let Some(pane) = self.discover(ctx).into_iter().find(|p| p.info.id == id)
                    else {
                        return Ok(Response::Message(Reply::Gone));
                    };
                    self.selected = Some(Selection::new(pane));
                }
                Reply::Ready
            }
            Request::Sync { id, size, input } => {
                ensure!(
                    self.owner == Some(client) && size.valid(),
                    "invalid attach request"
                );
                if let Some(selection) = &mut self.selected
                    && selection.pane.info.id == id
                {
                    if let Some(response) = selection.sync(size, input, ctx) {
                        return Ok(response);
                    }
                    self.release(ctx);
                }
                Reply::Gone
            }
        };
        Ok(Response::Message(reply))
    }

    fn discover(&mut self, ctx: &AppContext) -> Vec<Pane> {
        let mut windows = ctx.window_ids().collect::<Vec<_>>();
        windows.sort_unstable();
        let mut panes = Vec::new();
        let mut numbers = HashMap::new();
        for (window, id) in windows.into_iter().enumerate() {
            for workspace in ctx.views_of_type::<Workspace>(id).unwrap_or_default() {
                for (tab, group) in workspace.as_ref(ctx).tab_views().enumerate() {
                    let group = group.as_ref(ctx);
                    for (index, pane) in group.visible_pane_ids().into_iter().enumerate() {
                        let Some(handle) = group.terminal_view_from_pane_id(pane, ctx) else {
                            continue;
                        };
                        let Some(manager) = group.terminal_manager(index, ctx) else {
                            continue;
                        };
                        if !manager.as_ref(ctx).as_any().is::<LocalManager>() {
                            continue;
                        }
                        let view = handle.as_ref(ctx);
                        let Some(session) = view.active_block_session_id() else {
                            continue;
                        };
                        if !view.session_is_local(session, ctx) {
                            continue;
                        }
                        let (key, command) = {
                            let model = view.model.lock();
                            let Some(foreground) = local_agent_foreground(&model) else {
                                continue;
                            };
                            let block = model.block_list().active_block();
                            if block.session_id() != Some(session) {
                                continue;
                            }
                            (
                                Key {
                                    view: handle.id(),
                                    session,
                                    block: block.id().clone(),
                                    foreground,
                                },
                                block.command_with_secrets_obfuscated(false),
                            )
                        };
                        let agent = match view.command_agent(&command, ctx) {
                            Some(CLIAgent::Codex) => "Codex",
                            Some(CLIAgent::Claude) => "Claude Code",
                            _ => continue,
                        };
                        let id = self.numbers.get(&key).copied().unwrap_or_else(|| {
                            self.last_number += 1;
                            self.last_number
                        });
                        numbers.insert(key.clone(), id);
                        let title = group
                            .custom_title(ctx)
                            .unwrap_or_else(|| view.terminal_title_text());
                        panes.push(Pane {
                            info: Session {
                                id,
                                location: format!("{}.{}.{}", window + 1, tab + 1, index + 1),
                                agent: agent.into(),
                                status: status(handle.id(), ctx).into(),
                                title: label(&title),
                                directory: label(
                                    &view.display_working_directory(ctx).unwrap_or_default(),
                                ),
                            },
                            key,
                            view: handle.downgrade(),
                            manager: manager.downgrade(),
                        });
                    }
                }
            }
        }
        self.numbers = numbers;
        panes
    }
}

fn status(id: EntityId, ctx: &AppContext) -> &'static str {
    let sessions = CLIAgentSessionsModel::as_ref(ctx);
    session_status(
        sessions.session(id).map(|session| &session.status),
        sessions.program_state(id),
    )
}

fn session_status(
    status: Option<&CLIAgentSessionStatus>,
    program_state: Option<ProgramState>,
) -> &'static str {
    match status {
        Some(CLIAgentSessionStatus::Blocked { source, .. }) => match source {
            BlockedSource::QuestionAsked => "等待回答",
            BlockedSource::PermissionRequest => "等待审批",
            BlockedSource::NeedsInput => "等待输入",
        },
        Some(CLIAgentSessionStatus::Success) => "完成",
        Some(CLIAgentSessionStatus::Failed { .. }) => "出错",
        Some(CLIAgentSessionStatus::Cancelled) => "已取消",
        Some(CLIAgentSessionStatus::InProgress) if program_state == Some(ProgramState::Idle) => {
            "空闲"
        }
        Some(CLIAgentSessionStatus::InProgress) => "执行中",
        None => "运行中",
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
