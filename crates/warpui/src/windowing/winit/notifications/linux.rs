use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use futures::StreamExt;
use futures::future::{Either, select};
use futures_timer::Delay;
use notify_rust::{Hint, Notification};
use winit::event_loop::EventLoopProxy;
use zbus::zvariant::Value;

use crate::WindowId;
use crate::notification::{NotificationResponse, NotificationSendError, UserNotification};
use crate::windowing::winit::app::CustomEvent;
use crate::windowing::winit::linux::is_gnome_session;
use crate::windowing::winit::notifications::NotificationInfo;

fn build_notification(content: &UserNotification) -> Notification {
    let mut notification = Notification::new();
    notification.summary(content.title()).body(content.body());
    if let Some(label) = content.default_action_label() {
        notification.action("default", label);
    }

    // Let the desktop apply its own per-app mute and Do Not Disturb policy.
    if !content.play_sound() {
        notification.hint(Hint::SuppressSound(true));
    } else if let Some(file) = content.sound_file()
        && Path::new(file).is_absolute()
        && Path::new(file).is_file()
    {
        notification.hint(Hint::SoundFile(file.to_owned()));
    } else {
        notification.sound_name("message-new-instant");
    }
    notification
}

const GNOME_TIMEOUT: Duration = Duration::from_secs(4);

// GNOME ignores expire_timeout and can keep the first banner up indefinitely while idle.
// Its notification proxy only accepts CloseNotification from the original D-Bus connection.
async fn show_gnome(notification: &Notification) -> zbus::Result<bool> {
    const SERVICE: &str = "org.freedesktop.Notifications";
    let connection = zbus::Connection::session().await?;
    let proxy = zbus::Proxy::new(
        &connection,
        SERVICE,
        "/org/freedesktop/Notifications",
        SERVICE,
    )
    .await?;
    let mut signals = proxy.receive_all_signals().await?;
    let hints: HashMap<&str, Value<'_>> = notification.hints.iter().map(Into::into).collect();
    let id: u32 = proxy
        .call(
            "Notify",
            &(
                &notification.appname,
                0u32,
                &notification.icon,
                &notification.summary,
                &notification.body,
                &notification.actions,
                hints,
                GNOME_TIMEOUT.as_millis() as i32,
            ),
        )
        .await?;
    let action = async {
        while let Some(message) = signals.next().await {
            match message.header().member().map(|name| name.as_str()) {
                Some("ActionInvoked") => {
                    if let Ok((target, action)) = message.body().deserialize::<(u32, String)>()
                        && target == id
                        && action == "default"
                    {
                        return true;
                    }
                }
                Some("NotificationClosed") => {
                    if let Ok((target, _)) = message.body().deserialize::<(u32, u32)>()
                        && target == id
                    {
                        return false;
                    }
                }
                _ => {}
            }
        }
        false
    };
    match select(Box::pin(action), Delay::new(GNOME_TIMEOUT)).await {
        Either::Left((clicked, _)) => Ok(clicked),
        Either::Right(_) => {
            if let Err(error) = proxy.call::<_, _, ()>("CloseNotification", &(id,)).await {
                log::debug!("Could not withdraw notification {id}: {error}");
            }
            Ok(false)
        }
    }
}

async fn show(notification: &Notification) -> Result<bool, String> {
    if is_gnome_session() {
        return show_gnome(notification)
            .await
            .map_err(|error| error.to_string());
    }
    let handle = notification
        .show_async()
        .await
        .map_err(|error| error.to_string())?;
    Ok(blocking::unblock(move || {
        let mut clicked = false;
        handle.wait_for_action(|action| clicked = action == "default");
        clicked
    })
    .await)
}

pub(super) async fn send_notification(
    notification_info: NotificationInfo,
    window_id: WindowId,
    proxy: EventLoopProxy<CustomEvent>,
) {
    let NotificationInfo {
        notification_content,
        on_error,
    } = notification_info;

    let notification = build_notification(&notification_content);
    let sent_date = crate::time::get_current_time().naive_utc();
    let notification_data = notification_content.data().map(str::to_owned);
    match show(&notification).await {
        Ok(true) => {
            let response = NotificationResponse::new(sent_date, notification_data);
            if let Err(error) = proxy.send_event(CustomEvent::NotificationClicked {
                window_id,
                response,
            }) {
                log::warn!(
                    "Unable to handle notification click after event loop closed: {error:?}"
                );
            }
        }
        Ok(false) => {}
        Err(error_message) => {
            let _ = proxy.send_event(CustomEvent::UpdateUIApp(Box::new(move |ctx| {
                on_error(NotificationSendError::Other { error_message }, ctx);
            })));
        }
    }
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
