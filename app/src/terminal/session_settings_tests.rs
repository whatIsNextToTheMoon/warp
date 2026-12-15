use super::{NotificationsMode, NotificationsSettings};

#[test]
fn desktop_notification_sound_requires_enabled_desktop_notifications() {
    let mut settings = NotificationsSettings::default();
    assert!(!settings.should_play_sound());

    settings.mode = NotificationsMode::Enabled;
    assert!(settings.should_play_sound());

    settings.mode = NotificationsMode::Disabled;
    assert!(!settings.should_play_sound());
}

#[test]
fn desktop_notification_sound_honors_a_saved_mute_with_desktop_notifications_enabled() {
    let settings: NotificationsSettings =
        serde_json::from_str(r#"{"mode":"Enabled","play_notification_sound":false}"#).unwrap();
    assert_eq!(settings.mode, NotificationsMode::Enabled);
    assert!(!settings.should_play_sound());
}
