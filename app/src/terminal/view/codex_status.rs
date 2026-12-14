use warp_terminal::model::ansi::CodexStatus;

use super::*;
use crate::i18n::ui_str;

impl TerminalView {
    pub(super) fn command_agent(&self, command: &str, ctx: &AppContext) -> Option<CLIAgent> {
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
        let settings = SessionSettings::as_ref(ctx).notifications.value().clone();
        if !matches!(settings.mode, NotificationsMode::Enabled)
            || !settings.is_needs_attention_enabled
            || (!settings.is_focused_codex_task_completed_enabled
                && !self.is_navigated_away_from_window(ctx))
        {
            return;
        }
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
        if let Some(path) = self.active_session_path_if_local(ctx)
            && let Some(project) = path.file_name()
        {
            title.push_str(" · ");
            title.extend(
                project
                    .to_string_lossy()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(48),
            );
        }
        ctx.emit(Event::SendNotification(BlockNotification { title, body }));
    }
}
