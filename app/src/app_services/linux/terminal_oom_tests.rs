use settings::{Setting as _, SyncToCloud};
use warpui::{App, SingletonEntity as _};
use warpui_extras::user_preferences::toml_backed::TomlBackedUserPreferences;

use super::{TerminalOomStatus, in_app_scope, init};
use crate::settings::{LinuxAppConfiguration, TerminalOomProtection};

#[test]
fn terminal_oom_default_does_not_require_a_terminal_server_or_systemd() {
    App::test((), |mut app| async move {
        app.add_singleton_model(LinuxAppConfiguration::new_with_defaults);
        app.update(|ctx| {
            init(true, ctx);
            assert_eq!(*TerminalOomStatus::as_ref(ctx), TerminalOomStatus::Off);
        });
    });
}

#[test]
fn terminal_oom_opt_in_skips_inherited_terminal_sessions() {
    App::test((), |mut app| async move {
        app.add_singleton_model(|ctx| {
            let mut settings = LinuxAppConfiguration::new_with_defaults(ctx);
            settings.terminal_oom_protection = TerminalOomProtection::new(Some(true));
            settings
        });
        app.update(|ctx| {
            init(false, ctx);
            assert_eq!(
                *TerminalOomStatus::as_ref(ctx),
                TerminalOomStatus::Unavailable
            );
        });
    });
}

#[test]
fn terminal_oom_opt_in_is_local_and_reversible() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, "[system]\nterminal_oom_protection = true\n").unwrap();
    let (prefs, error) = TomlBackedUserPreferences::new(path.clone());
    assert!(error.is_none());
    assert_eq!(TerminalOomProtection::sync_to_cloud(), SyncToCloud::Never);
    assert_eq!(
        TerminalOomProtection::read_from_preferences(&prefs),
        Some(true)
    );

    TerminalOomProtection::write_to_preferences(&false, &prefs).unwrap();
    let (reloaded, error) = TomlBackedUserPreferences::new(path);
    assert!(error.is_none());
    assert_eq!(
        TerminalOomProtection::read_from_preferences(&reloaded),
        Some(false)
    );
}

#[test]
fn terminal_oom_requires_the_exact_desktop_scope_in_the_app_slice() {
    let scope = "app-gnome-dev.warp.WarpOss-42.scope";
    let path = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/";
    assert!(in_app_scope(&format!("{path}{scope}\n"), scope));
    assert!(!in_app_scope(&format!("{path}{scope}/nested"), scope));
    assert!(!in_app_scope(
        &format!("{path}app-gnome-dev.warp.WarpOss-43.scope"),
        scope
    ));
    assert!(!in_app_scope(&format!("{path}other-terminal.scope"), scope));
    assert!(!in_app_scope(&format!("0::/custom.slice/{scope}"), scope));
    assert!(!in_app_scope(
        &format!("1:name=systemd:/app.slice/{scope}"),
        scope
    ));
}
