mod app;
pub mod clipboard;
mod cursor_theme;
mod window_manager;
mod zbus;

pub use app::{maybe_register_xlib_error_hook, take_encountered_bad_match_from_dri3_fence_from_fd};
pub use clipboard::*;
pub use cursor_theme::*;
pub(crate) use window_manager::*;
pub use zbus::*;

/// GNOME may be one component of a desktop name such as ubuntu:GNOME.
pub fn is_gnome_session() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("gnome"))
    })
}
