use std::path::Path;
use std::process::{Command, Stdio};

use settings::Setting;
use warp_core::channel::ChannelState;
use warpui::windowing::winit::linux::is_gnome_session;
use warpui::{AppContext, SingletonEntity};

use super::session_settings::SessionSettings;

/// GNOME plays notification sounds only when a banner is shown. Take ownership of the sound
/// even when muted, so the shell cannot play a second or delayed sound on unlock.
pub(crate) fn play_on_gnome(ctx: &AppContext) -> bool {
    if !is_gnome_session() {
        return false;
    }
    let path = SessionSettings::as_ref(ctx)
        .notification_sound_file
        .value()
        .clone();
    ctx.background_executor()
        .spawn(blocking::unblock(move || {
            if sound_allowed(&ChannelState::app_id().to_string(), setting_enabled) {
                play(&path);
            }
        }))
        .detach();
    true
}

fn setting_enabled(schema: &str, key: &str) -> bool {
    Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .is_ok_and(|out| out.status.success() && out.stdout.trim_ascii() == b"true")
}

fn sound_allowed(app: &str, mut enabled: impl FnMut(&str, &str) -> bool) -> bool {
    let id = app.to_ascii_lowercase().replace('.', "-");
    let schema = format!(
        "org.gnome.desktop.notifications.application:/org/gnome/desktop/notifications/application/{id}/"
    );
    enabled("org.gnome.desktop.notifications", "show-banners")
        && enabled("org.gnome.desktop.sound", "event-sounds")
        && enabled(&schema, "enable")
        && enabled(&schema, "show-banners")
        && enabled(&schema, "enable-sound-alerts")
}

fn play(path: &str) {
    let custom = Path::new(path).is_absolute() && Path::new(path).is_file();
    let theme = if custom {
        ["-f", path]
    } else {
        ["-i", "message-new-instant"]
    };
    let file = if custom {
        path
    } else {
        "/usr/share/sounds/freedesktop/stereo/message-new-instant.oga"
    };
    for (program, args) in [
        ("canberra-gtk-play", &theme[..]),
        ("paplay", &["--property=media.role=event", file][..]),
        ("pw-play", &["--media-role=Notification", file][..]),
    ] {
        if Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
        {
            return;
        }
    }
    log::debug!("Could not play GNOME notification sound");
}

#[cfg(test)]
#[path = "notification_sound_tests.rs"]
mod tests;
