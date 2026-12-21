use std::path::Path;
use std::process::{Command, Stdio};

use settings::Setting;
use warp_core::channel::ChannelState;
use warpui::AppContext;
use warpui::notification::UserNotification;
use warpui::windowing::winit::linux::is_gnome_session;

use super::session_settings::SessionSettings;
use crate::ai::agent_management::notifications::NotificationCategory;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NotificationSound<'a> {
    pub(crate) name: &'static str,
    pub(crate) file: &'a str,
}

impl SessionSettings {
    pub(crate) fn notification_sound(
        &self,
        category: Option<NotificationCategory>,
    ) -> NotificationSound<'_> {
        match category {
            None | Some(NotificationCategory::Complete) => NotificationSound {
                name: UserNotification::DEFAULT_SOUND_NAME,
                file: self.notification_sound_file.value(),
            },
            Some(NotificationCategory::Error) => NotificationSound {
                name: "dialog-error",
                file: self.notification_error_sound_file.value(),
            },
            // The freedesktop theme aliases window-question and dialog-error to the same sound.
            Some(NotificationCategory::Request) => NotificationSound {
                name: "bell",
                file: self.notification_question_sound_file.value(),
            },
        }
    }
}

impl NotificationSound<'_> {
    /// GNOME plays notification sounds only when a banner is shown. Take ownership of the sound
    /// even when muted, so the shell cannot play a second or delayed sound on unlock.
    pub(crate) fn play_on_gnome(&self, ctx: &AppContext) -> bool {
        if !is_gnome_session() {
            return false;
        }
        let name = self.name;
        let path = self.file.to_owned();
        ctx.background_executor()
            .spawn(blocking::unblock(move || {
                if sound_allowed(&ChannelState::app_id().to_string(), setting_enabled) {
                    play(name, &path);
                }
            }))
            .detach();
        true
    }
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

fn play(name: &str, path: &str) {
    let fallback;
    let (theme, file) = if Path::new(path).is_absolute() && Path::new(path).is_file() {
        (["-f", path], path)
    } else {
        fallback = format!("/usr/share/sounds/freedesktop/stereo/{name}.oga");
        (["-i", name], fallback.as_str())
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
