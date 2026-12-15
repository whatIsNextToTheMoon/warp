use std::path::Path;

use futures::FutureExt;
use notify_rust::{Hint, Notification};
use winit::event_loop::EventLoopProxy;

use crate::WindowId;
use crate::notification::{NotificationResponse, NotificationSendError, UserNotification};
use crate::windowing::winit::app::CustomEvent;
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
    let action_proxy = proxy.clone();

    notification
        .show_async()
        .then(|handle| async move {
            match handle {
                Ok(handle) => {
                    // Waiting for an action blocks until the notification is clicked or closed,
                    // so use the blocking threadpool rather than the shared background executor.
                    blocking::unblock(move || {
                        // Keeping the handle alive is required for the notification and its
                        // actions to remain available on some desktop environments.
                        handle.wait_for_action(|action| {
                            if action == "default" {
                                let response = NotificationResponse::new(
                                    sent_date,
                                    notification_data,
                                );
                                if let Err(error) = action_proxy.send_event(
                                    CustomEvent::NotificationClicked {
                                        window_id,
                                        response,
                                    },
                                ) {
                                    log::warn!(
                                        "Unable to handle notification click after event loop closed: {error:?}"
                                    );
                                }
                            } else {
                                log::info!("Notification closed via {action:?}");
                            }
                        })
                    })
                    .await;
                }
                Err(err) => {
                    // Always consider the error to be a `NotificationSendError::Other`.
                    // Dbus does not report if a notification couldn't be shown because
                    // the application didn't have permissions, so we can never return a
                    // `NotificationSendError::PermissionDenied` error.
                    let error = NotificationSendError::Other {
                        error_message: err.to_string(),
                    };

                    let _ = proxy.send_event(CustomEvent::UpdateUIApp(Box::new(|ctx| {
                        on_error(error, ctx);
                    })));
                }
            }
        })
        .await
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
