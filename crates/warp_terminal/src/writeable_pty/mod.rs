mod message;

#[cfg(target_os = "linux")]
pub use message::LocalInputTarget;
pub use message::Message;
