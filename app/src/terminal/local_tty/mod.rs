pub mod docker_sandbox;
pub mod terminal_manager;
mod terminal_view_adaptor;

pub use terminal_manager::{TerminalManager, get_shell_starter};
#[cfg(feature = "tui")]
pub use terminal_manager::{TerminalManagerInit, TerminalSurfaceInit, TerminalSurfaceResult};
#[cfg(windows)]
pub use terminal_view_adaptor::shutdown_all_pty_event_loops;
#[cfg(all(feature = "local_tty", not(feature = "remote_tty")))]
pub(crate) use terminal_view_adaptor::{
    TerminalViewSurfaceConfig, create_terminal_view_surface, terminal_view_restored_blocks,
};

#[cfg(unix)]
pub fn run_terminal_server(args: &warp_cli::TerminalServerArgs) {
    warp_terminal::local_tty::server::run_terminal_server(
        args,
        crate::features::init_feature_flags,
        crate::terminal::platform::init,
    );
}

impl warp_terminal::local_tty::event_loop::ActiveTerminal for crate::terminal::TerminalModel {
    #[cfg(target_os = "linux")]
    fn accepts_local_input(&self, target: &warp_terminal::writeable_pty::LocalInputTarget) -> bool {
        self.active_block_id() == &target.block
            && local_agent_foreground(self) == Some(target.foreground)
    }

    fn exit(&mut self, reason: warp_terminal::event::ExitReason) {
        crate::terminal::TerminalModel::exit(self, reason);
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn local_agent_foreground(model: &crate::terminal::TerminalModel) -> Option<i32> {
    let block = model.block_list().active_block();
    if model.is_read_only()
        || model.shared_session_status().is_sharer_or_viewer()
        || !block.is_executing()
        || block.is_agent_in_control()
        || block.agent_interaction_metadata().is_some()
    {
        return None;
    }
    let shell = model.shell_process_info()?;
    let group = nix::unistd::tcgetpgrp(shell.pty_leader_fd?).ok()?.as_raw();
    (group > 0 && group as u32 != shell.pid).then_some(group)
}

#[cfg(test)]
#[path = "event_loop_tests.rs"]
mod event_loop_tests;
