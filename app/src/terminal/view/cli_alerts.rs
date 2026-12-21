use warp_terminal::model::ansi::{ProgramState, ProgramStatus, StatusProgram};
use warpui::notification::UserNotification;

use super::*;
use crate::ai::agent_management::AgentNotificationsModel;
use crate::i18n::ui_str;
use crate::terminal::cli_agent_sessions::{
    BlockedSource, listener::codex_request_text, notification_preview, notification_title,
};

// Native status, optional plugin context and Codex's OSC 9 text arrive in separate writes.
const TEXT_WAIT: Duration = Duration::from_millis(200);
const PAIR_WINDOW: Duration = Duration::from_millis(750);

#[derive(Default)]
pub(super) struct CliAlerts {
    generation: u64,
    preview: Option<(Instant, String)>,
    request: Option<(Instant, String)>,
}

impl CliAlerts {
    pub(super) fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.preview = None;
        self.request = None;
    }

    fn take_preview(&mut self) -> Option<String> {
        self.preview
            .take()
            .filter(|(time, _)| time.elapsed() <= PAIR_WINDOW)
            .map(|(_, text)| text)
    }

    fn new_request(&mut self, text: &str) -> bool {
        if let Some((at, previous)) = &self.request
            && at.elapsed() <= PAIR_WINDOW
            && (text.is_empty() || previous.is_empty() || previous == text)
        {
            return false;
        }
        self.request = Some((Instant::now(), text.to_owned()));
        true
    }
}

impl TerminalView {
    fn cli_notification_project(&self) -> Option<String> {
        let path = self.pwd()?;
        let name = std::path::Path::new(&path).file_name()?.to_str()?;
        Some(name.chars().filter(|c| !c.is_control()).take(48).collect())
    }

    pub(super) fn handle_codex_notification_text(
        &mut self,
        body: &str,
        ctx: &mut ViewContext<Self>,
    ) {
        let text = body.trim();
        if let Some(request) = codex_request_text(text) {
            let source = if text.starts_with("Question:") || text.starts_with("Plan mode prompt:") {
                BlockedSource::QuestionAsked
            } else {
                BlockedSource::PermissionRequest
            };
            self.cli_request(CLIAgent::Codex, source, request, ctx);
        } else if !text.is_empty() && text != "Agent turn complete" {
            self.cli_alerts.preview = Some((
                Instant::now(),
                text.chars()
                    .take(UserNotification::MAX_BODY_LENGTH + 1)
                    .collect(),
            ));
        }
    }

    pub(super) fn handle_cli_alert(
        &mut self,
        agent: CLIAgent,
        status: &CLIAgentSessionStatus,
        ctx: &mut ViewContext<Self>,
    ) {
        match status {
            CLIAgentSessionStatus::InProgress => {
                self.cli_failed_block = None;
                self.cli_alerts.reset();
            }
            CLIAgentSessionStatus::Cancelled => self.cli_alerts.reset(),
            CLIAgentSessionStatus::Failed { .. }
            | CLIAgentSessionStatus::Success
            | CLIAgentSessionStatus::Blocked { .. } => {
                self.cli_alerts.generation = self.cli_alerts.generation.wrapping_add(1);
                let generation = self.cli_alerts.generation;
                ctx.spawn(Timer::after(TEXT_WAIT), move |me, _, ctx| {
                    if me.cli_alerts.generation != generation {
                        return;
                    }
                    let Some(session) = CLIAgentSessionsModel::as_ref(ctx)
                        .session(me.view_id)
                        .filter(|session| session.agent == agent)
                    else {
                        return;
                    };
                    match &session.status {
                        CLIAgentSessionStatus::Success => {
                            let mut context = session.session_context.clone();
                            if agent == CLIAgent::Codex
                                && context
                                    .response
                                    .as_deref()
                                    .is_none_or(|s| s.trim().is_empty())
                            {
                                context.response = me.cli_alerts.take_preview();
                            }
                            let (title, body) = context.completion_notification(
                                agent,
                                me.cli_notification_project().as_deref(),
                            );
                            me.deliver_cli_alert(
                                agent,
                                NotificationCategory::Complete,
                                title,
                                body,
                                ctx,
                            );
                        }
                        CLIAgentSessionStatus::Blocked { source, message } => {
                            let source = *source;
                            let message = message.clone().unwrap_or_default();
                            me.cli_request(agent, source, &message, ctx);
                        }
                        CLIAgentSessionStatus::Failed {
                            error_type,
                            message,
                        } => {
                            let id = me.model.lock().active_block_id().clone();
                            if me.cli_failed_block.as_ref() != Some(&id) {
                                me.cli_failed_block = Some(id);
                                let (title, body) =
                                    failure_text(agent, message.as_deref(), error_type.as_deref());
                                me.deliver_cli_error(agent, title, body, ctx);
                            }
                        }
                        CLIAgentSessionStatus::InProgress | CLIAgentSessionStatus::Cancelled => {}
                    }
                });
            }
        }
    }

    fn cli_request(
        &mut self,
        agent: CLIAgent,
        source: BlockedSource,
        text: &str,
        ctx: &mut ViewContext<Self>,
    ) {
        if agent == CLIAgent::Codex && !self.cli_alerts.new_request(text) {
            return;
        }
        let title = match (agent, source) {
            (CLIAgent::Claude, BlockedSource::QuestionAsked) => "Claude Code has a question",
            (CLIAgent::Claude, BlockedSource::PermissionRequest) => "Claude Code needs approval",
            (CLIAgent::Claude, BlockedSource::NeedsInput) => "Claude Code needs attention",
            (_, BlockedSource::QuestionAsked) => "Codex has a question",
            (_, BlockedSource::PermissionRequest | BlockedSource::NeedsInput) => {
                "Codex needs attention"
            }
        };
        let title = notification_title(title, self.cli_notification_project().as_deref());
        let body = if text.trim().is_empty() {
            ui_str("Open the terminal to respond.")
        } else {
            notification_preview(text, UserNotification::MAX_BODY_LENGTH)
        };
        self.deliver_cli_alert(agent, NotificationCategory::Request, title, body, ctx);
    }

    fn deliver_cli_alert(
        &self,
        agent: CLIAgent,
        category: NotificationCategory,
        title: String,
        body: String,
        ctx: &mut ViewContext<Self>,
    ) {
        let session_settings = SessionSettings::as_ref(ctx);
        let settings = &session_settings.notifications;
        let foreground = ctx.windows().active_window().is_some();
        let enabled = match category {
            NotificationCategory::Complete => settings.is_agent_task_completed_enabled,
            NotificationCategory::Error | NotificationCategory::Request => {
                settings.is_needs_attention_enabled
            }
        };
        if foreground {
            if AgentNotificationsModel::terminal_is_focused(self.view_id, ctx)
                || !*AISettings::as_ref(ctx).show_agent_notifications
            {
                return;
            }
            if settings.mode == NotificationsMode::Enabled
                && (!enabled
                    || (category != NotificationCategory::Request
                        && !settings.is_focused_codex_task_completed_enabled))
            {
                return;
            }
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            if settings.should_play_sound() {
                session_settings
                    .notification_sound(Some(category))
                    .play_on_gnome(ctx);
            }
        } else if settings.mode == NotificationsMode::Enabled && enabled {
            ctx.emit(Event::SendNotification(BlockNotification {
                title: title.clone(),
                body: body.clone(),
                cli_category: Some(category),
            }));
        }
        if FeatureFlag::HOANotifications.is_enabled() {
            AgentNotificationsModel::handle(ctx).update(ctx, |model, ctx| {
                model.add_cli_notification(self, agent, title, body, category, ctx);
            });
        } else if foreground {
            ctx.emit(Event::PluggableNotification {
                title: Some(title),
                body,
            });
        }
    }

    pub(crate) fn command_agent(&self, command: &str, ctx: &AppContext) -> Option<CLIAgent> {
        let session = self
            .active_block_session_id()
            .and_then(|id| self.sessions.as_ref(ctx).get(id));
        CLIAgent::detect(
            command,
            session.as_ref().map(|s| s.shell_family().escape_char()),
            session.as_ref().map(|s| s.aliases()),
            ctx,
        )
    }

    pub(super) fn handle_program_status(
        &mut self,
        id: &BlockId,
        status: &ProgramStatus,
        ctx: &mut ViewContext<Self>,
    ) {
        let command = {
            let model = self.model.lock();
            if model.active_block_id() != id {
                return;
            }
            model
                .block_list()
                .active_block()
                .command_with_secrets_obfuscated(false)
        };
        let Some(agent) = self.command_agent(&command, ctx) else {
            return;
        };
        if !matches!(
            (agent, status.app),
            (CLIAgent::Claude, Some(StatusProgram::ClaudeCode) | None)
                | (CLIAgent::Codex, Some(StatusProgram::Codex) | None)
        ) || (agent == CLIAgent::Codex && self.should_treat_manual_codex_as_plain_terminal(ctx))
        {
            return;
        }
        if status.state == ProgramState::Clear {
            let sessions = CLIAgentSessionsModel::as_ref(ctx);
            if sessions.program_state(self.view_id).is_none()
                || sessions
                    .session(self.view_id)
                    .is_none_or(|s| s.agent != agent)
            {
                return;
            }
        } else if agent == CLIAgent::Claude {
            // The native protocol works without the optional Warp plugin.
            self.ensure_detected_cli_session(agent, None, ctx);
        } else {
            self.register_cli_agent_listener_without_session_start_event(agent, ctx);
        }
        CLIAgentSessionsModel::handle(ctx).update(ctx, |model, ctx| {
            model.update_program_state(self.view_id, status.state, status.message.as_deref(), ctx);
        });
    }

    pub(super) fn check_cli_exit(
        &mut self,
        block: &UserBlockCompleted,
        id: &BlockId,
        ctx: &mut ViewContext<Self>,
    ) {
        if block.was_part_of_agent_interaction || self.cli_failed_block.as_ref() == Some(id) {
            return;
        }
        let code = {
            let model = self.model.lock();
            let Some(completed) = model.block_list().block_with_id(id) else {
                return;
            };
            completed.exit_code()
        };
        if code.was_successful() {
            return;
        }
        let command = block.command_with_obfuscated_secrets.get_with(|compute| {
            let model = self.model.lock();
            compute(model.block_list())
        });
        let Some(agent) = self.command_agent(command, ctx) else {
            return;
        };
        if !agent.uses_pane_notifications()
            || (agent == CLIAgent::Codex && self.should_treat_manual_codex_as_plain_terminal(ctx))
        {
            return;
        }
        self.cli_failed_block = Some(id.clone());
        self.cli_alerts.reset();
        let (title, body) = match CLIAgentSessionsModel::as_ref(ctx)
            .session(self.view_id)
            .filter(|session| session.agent == agent)
            .map(|session| &session.status)
        {
            Some(CLIAgentSessionStatus::Failed {
                message,
                error_type,
            }) => failure_text(agent, message.as_deref(), error_type.as_deref()),
            _ => (
                if agent == CLIAgent::Claude {
                    "Claude Code exited unexpectedly"
                } else {
                    "Codex exited unexpectedly"
                },
                format!("{} {}", ui_str("Process exit code"), code.value()),
            ),
        };
        // Ended clears the previous session's mailbox item in this same update.
        let id = id.clone();
        ctx.spawn(async {}, move |me, _, ctx| {
            if me.cli_failed_block.as_ref() == Some(&id) {
                me.deliver_cli_error(agent, title, body, ctx);
            }
        });
    }

    fn deliver_cli_error(
        &self,
        agent: CLIAgent,
        title: &'static str,
        body: String,
        ctx: &mut ViewContext<Self>,
    ) {
        let title = notification_title(title, self.cli_notification_project().as_deref());
        self.deliver_cli_alert(agent, NotificationCategory::Error, title, body, ctx);
    }
}

fn failure_text(
    agent: CLIAgent,
    message: Option<&str>,
    error_type: Option<&str>,
) -> (&'static str, String) {
    let (title, fallback) = if agent == CLIAgent::Claude {
        (
            "Claude Code task failed",
            "Claude Code stopped this turn due to an error.",
        )
    } else {
        (
            "Codex task failed",
            "Codex stopped this turn due to an error.",
        )
    };
    let body = [message, error_type]
        .into_iter()
        .flatten()
        .find(|s| !s.trim().is_empty())
        .map(|s| notification_preview(s, UserNotification::MAX_BODY_LENGTH))
        .unwrap_or_else(|| ui_str(fallback));
    (title, body)
}

#[cfg(test)]
#[path = "cli_alerts_tests.rs"]
mod tests;
