use notify_rust::Hint;
use virtual_fs::{Stub, VirtualFS};

use super::build_notification;
use crate::notification::UserNotification;

#[test]
fn desktop_notification_sound_uses_the_system_message_theme_by_default() {
    let content = UserNotification::new("Codex".into(), "Done".into(), None);
    let notification = build_notification(&content);

    assert!(
        notification
            .hints
            .contains(&Hint::SoundName("message-new-instant".into()))
    );
}

#[test]
fn desktop_notification_sound_mute_preserves_the_click_action_and_skips_custom_audio() {
    let content = UserNotification::new_with_sound("Codex".into(), "Done".into(), None, false)
        .with_default_action_label("Open")
        .with_sound_name("bell")
        .with_sound_file("/tmp/custom.oga");
    let notification = build_notification(&content);

    assert!(notification.hints.contains(&Hint::SuppressSound(true)));
    assert!(
        !notification
            .hints
            .iter()
            .any(|hint| matches!(hint, Hint::SoundFile(_) | Hint::SoundName(_)))
    );
    assert_eq!(notification.actions, ["default", "Open"]);
}

#[test]
fn desktop_notification_sound_uses_a_local_file_instead_of_the_theme() {
    VirtualFS::test("custom_sound", |dirs, mut files| {
        files.with_files(vec![Stub::EmptyFile("my sound.oga")]);
        let path = dirs.tests.join("my sound.oga");
        let content = UserNotification::new_with_sound("Codex".into(), "Done".into(), None, true)
            .with_sound_name("dialog-error")
            .with_sound_file(path.to_str().unwrap());
        let notification = build_notification(&content);

        assert!(
            notification
                .hints
                .contains(&Hint::SoundFile(path.to_str().unwrap().into()))
        );
        assert!(
            !notification
                .hints
                .iter()
                .any(|hint| matches!(hint, Hint::SoundName(_)))
        );
    });
}

#[test]
fn desktop_notification_sound_missing_file_falls_back_to_the_selected_theme_event() {
    VirtualFS::test("missing_sound", |dirs, _files| {
        let path = dirs.tests.join("missing.oga");
        let content = UserNotification::new("Claude Code".into(), "Failed".into(), None)
            .with_sound_name("dialog-error")
            .with_sound_file(path.to_str().unwrap());
        let notification = build_notification(&content);

        assert!(
            notification
                .hints
                .contains(&Hint::SoundName("dialog-error".into()))
        );
    });
}
