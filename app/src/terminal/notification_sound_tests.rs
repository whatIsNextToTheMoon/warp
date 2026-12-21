use settings::Setting;
use warpui::App;

use super::{NotificationSound, SessionSettings, sound_allowed};
use crate::ai::agent_management::notifications::NotificationCategory::{Complete, Error, Request};
use crate::terminal::session_settings::{
    NotificationErrorSoundFile, NotificationQuestionSoundFile, NotificationSoundFile,
};

#[test]
fn desktop_notification_sound_separates_cli_requests_and_errors_from_completion() {
    App::test((), |mut app| async move {
        let settings = app.add_singleton_model(SessionSettings::new_with_defaults);
        settings.update(&mut app, |settings, _| {
            settings.notification_sound_file = NotificationSoundFile::new(Some("/done.oga".into()));
            let completion = settings.notification_sound(Some(Complete));
            assert_eq!(completion, settings.notification_sound(None));
            assert_eq!(completion.name, "message-new-instant");
            assert_eq!(completion.file, "/done.oga");
            assert_eq!(
                settings.notification_sound(Some(Error)),
                NotificationSound {
                    name: "dialog-error",
                    file: "",
                }
            );
            assert_eq!(
                settings.notification_sound(Some(Request)),
                NotificationSound {
                    name: "bell",
                    file: "",
                }
            );
        });
    });
}

#[test]
fn desktop_notification_sound_custom_files_are_independent_per_category() {
    App::test((), |mut app| async move {
        let settings = app.add_singleton_model(SessionSettings::new_with_defaults);
        settings.update(&mut app, |settings, _| {
            settings.notification_error_sound_file =
                NotificationErrorSoundFile::new(Some("/error.oga".into()));
            settings.notification_question_sound_file =
                NotificationQuestionSoundFile::new(Some("/question.oga".into()));
            assert_eq!(settings.notification_sound(Some(Error)).file, "/error.oga");
            assert_eq!(
                settings.notification_sound(Some(Request)).file,
                "/question.oga"
            );
            assert_eq!(settings.notification_sound(Some(Complete)).file, "");
        });
    });
}

#[test]
fn desktop_notification_sound_honors_gnome_dnd_and_per_app_mutes() {
    let mut checks = Vec::new();
    assert!(sound_allowed("dev.warp.WarpOss", |schema, key| {
        checks.push((schema.to_owned(), key.to_owned()));
        true
    }));
    assert_eq!(checks.len(), 5);
    assert!(checks[2].0.ends_with("/dev-warp-warposs/"));
    for (blocked_schema, blocked_key) in checks {
        assert!(!sound_allowed("dev.warp.WarpOss", |schema, key| {
            blocked_schema != schema || blocked_key != key
        }));
    }
}
