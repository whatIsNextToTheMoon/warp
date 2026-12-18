use warp_terminal::model::ansi::CodexStatus;

use warpui::notification::UserNotification;

use super::*;
use crate::ai::agent_management::AgentNotificationsModel;
use crate::ai::agent_management::notifications::NotificationCategory;
use crate::i18n::ui_str;
use crate::terminal::cli_agent_sessions::{BlockedSource, listener::codex_request_text};

// Codex emits the turn status and the optional notification text in separate writes.
const TEXT_WAIT: Duration = Duration::from_millis(200);
const PAIR_WINDOW: Duration = Duration::from_millis(750);

#[derive(Default)]
pub(super) struct CodexAlerts {
    generation: u64,
    preview: Option<(Instant, String)>,
    request: Option<(Instant, String)>,
}

impl CodexAlerts {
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
    fn codex_notification_project(&self) -> Option<String> {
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
            let question = text.starts_with("Question:") || text.starts_with("Plan mode prompt:");
            self.codex_request(question, request, ctx);
        } else if !text.is_empty() && text != "Agent turn complete" {
            self.codex_alerts.preview = Some((
                Instant::now(),
                text.chars()
                    .take(UserNotification::MAX_BODY_LENGTH + 1)
                    .collect(),
            ));
        }
    }

    pub(super) fn handle_codex_alert(
        &mut self,
        status: &CLIAgentSessionStatus,
        ctx: &mut ViewContext<Self>,
    ) {
        match status {
            CLIAgentSessionStatus::InProgress => {
                self.codex_failed_block = None;
                self.codex_alerts.reset();
            }
            CLIAgentSessionStatus::Cancelled => self.codex_alerts.reset(),
            CLIAgentSessionStatus::Failed { .. } => {
                if self.codex_failed_block.is_none() {
                    let id = self.model.lock().active_block_id().clone();
                    self.notify_codex_failure(&id, None, ctx);
                }
            }
            CLIAgentSessionStatus::Success | CLIAgentSessionStatus::Blocked { .. } => {
                self.codex_alerts.generation = self.codex_alerts.generation.wrapping_add(1);
                let generation = self.codex_alerts.generation;
                ctx.spawn(Timer::after(TEXT_WAIT), move |me, _, ctx| {
                    if me.codex_alerts.generation != generation {
                        return;
                    }
                    let Some(session) = CLIAgentSessionsModel::as_ref(ctx).session(me.view_id)
                    else {
                        return;
                    };
                    match &session.status {
                        CLIAgentSessionStatus::Success => {
                            let mut context = session.session_context.clone();
                            if context
                                .response
                                .as_deref()
                                .is_none_or(|s| s.trim().is_empty())
                            {
                                context.response = me.codex_alerts.take_preview();
                            }
                            let (title, body) = context
                                .codex_completion(me.codex_notification_project().as_deref());
                            me.deliver_codex_alert(
                                NotificationCategory::Complete,
                                title,
                                body,
                                ctx,
                            );
                        }
                        CLIAgentSessionStatus::Blocked { source, message } => {
                            let question = *source == BlockedSource::QuestionAsked;
                            let message = message.clone().unwrap_or_default();
                            me.codex_request(question, &message, ctx);
                        }
                        _ => {}
                    }
                });
            }
        }
    }

    fn codex_request(&mut self, question: bool, text: &str, ctx: &mut ViewContext<Self>) {
        if !self.codex_alerts.new_request(text) {
            return;
        }
        let mut title = if question {
            ui_str("Codex has a question")
        } else {
            ui_str("Codex needs attention")
        };
        if let Some(project) = self.codex_notification_project() {
            title.push_str(" · ");
            title.push_str(&project);
        }
        let body = if text.trim().is_empty() {
            ui_str("Open the terminal to respond.")
        } else {
            text.chars()
                .take(UserNotification::MAX_BODY_LENGTH)
                .collect()
        };
        self.deliver_codex_alert(NotificationCategory::Request, title, body, ctx);
    }

    fn deliver_codex_alert(
        &self,
        category: NotificationCategory,
        title: String,
        body: String,
        ctx: &mut ViewContext<Self>,
    ) {
        let settings = &SessionSettings::as_ref(ctx).notifications;
        let foreground = ctx.windows().active_window().is_some();
        let enabled = match category {
            NotificationCategory::Complete => settings.is_agent_task_completed_enabled,
            NotificationCategory::Error | NotificationCategory::Request => {
                settings.is_needs_attention_enabled
            }
        };
        if foreground {
            if AgentNotificationsModel::codex_is_focused(self.view_id, ctx)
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
                crate::terminal::notification_sound::play_on_gnome(ctx);
            }
        } else if settings.mode == NotificationsMode::Enabled && enabled {
            ctx.emit(Event::SendNotification(BlockNotification {
                title: title.clone(),
                body: body.clone(),
            }));
        }
        if FeatureFlag::HOANotifications.is_enabled() {
            AgentNotificationsModel::handle(ctx).update(ctx, |model, ctx| {
                model.add_codex_notification(self, title, body, category, ctx);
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

    pub(super) fn handle_codex_status(
        &mut self,
        id: &BlockId,
        status: CodexStatus,
        ctx: &mut ViewContext<Self>,
    ) {
        if self.should_treat_manual_codex_as_plain_terminal(ctx) {
            return;
        }
        let command = {
            let model = self.model.lock();
            let Some(block) = model.block_list().block_with_id(id) else {
                return;
            };
            block.command_with_secrets_obfuscated(false)
        };
        if self.command_agent(&command, ctx) != Some(CLIAgent::Codex) {
            return;
        }
        self.register_cli_agent_listener_without_session_start_event(CLIAgent::Codex, ctx);
        if status == CodexStatus::Working {
            self.codex_failed_block = None;
        }
        if status == CodexStatus::Error {
            self.notify_codex_failure(id, None, ctx);
        }
        CLIAgentSessionsModel::handle(ctx).update(ctx, |model, ctx| {
            model.update_codex_status(self.view_id, status, ctx);
        });
    }

    pub(super) fn check_codex_exit(
        &mut self,
        block: &UserBlockCompleted,
        id: &BlockId,
        ctx: &mut ViewContext<Self>,
    ) {
        if block.was_part_of_agent_interaction
            || self.should_treat_manual_codex_as_plain_terminal(ctx)
        {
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
        if self.command_agent(command, ctx) == Some(CLIAgent::Codex) {
            self.notify_codex_failure(id, Some(code.value()), ctx);
        }
    }

    pub(super) fn notify_codex_failure(
        &mut self,
        id: &BlockId,
        exit: Option<i32>,
        ctx: &mut ViewContext<Self>,
    ) {
        if self.codex_failed_block.as_ref() == Some(id) {
            return;
        }
        self.codex_failed_block = Some(id.clone());
        self.codex_alerts.reset();
        let (mut title, body) = match exit {
            Some(code) => (
                ui_str("Codex exited unexpectedly"),
                format!("{} {code}", ui_str("Process exit code")),
            ),
            None => (
                ui_str("Codex task failed"),
                ui_str("Codex stopped this turn due to an error."),
            ),
        };
        if let Some(project) = self.codex_notification_project() {
            title.push_str(" · ");
            title.push_str(&project);
        }
        self.deliver_codex_alert(NotificationCategory::Error, title, body, ctx);
    }
}

#[cfg(test)]
#[path = "codex_status_tests.rs"]
mod tests;
