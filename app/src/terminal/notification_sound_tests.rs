use super::sound_allowed;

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
