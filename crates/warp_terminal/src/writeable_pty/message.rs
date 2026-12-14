use std::borrow::Cow;

use crate::SizeInfo;

/// Messages that may be sent to the `EventLoop`.
#[derive(Debug)]
pub enum Message {
    /// Data that should be written to the PTY.
    Input(Cow<'static, [u8]>),

    #[cfg(target_os = "linux")]
    LocalInput {
        bytes: Vec<u8>,
        target: LocalInputTarget,
    },

    /// Indicates that the `EventLoop` should be shut down.
    Shutdown,

    /// Stops the old shell without terminating the terminal that will host its replacement.
    ShutdownForReplacement,

    /// Indicates that the child process has exited.
    ///
    /// Only used on Windows, as we need to pass this information to the
    /// event loop via the channel (and cannot use the child event token).
    #[cfg_attr(not(windows), allow(dead_code))]
    ChildExited,

    /// Instruction to resize the PTY.
    Resize(SizeInfo),
}

/// Each attachment owns a separate lease, even if it returns to the same pane.
#[cfg(target_os = "linux")]
#[derive(Clone, Debug)]
pub struct LocalInputTarget {
    pub block: crate::model::BlockId,
    pub foreground: i32,
    pub live: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
