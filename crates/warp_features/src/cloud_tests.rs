use super::*;

#[test]
fn local_only_recognizes_warp_and_firebase_hosts() {
    assert!(is_warp_host("warp.dev"));
    assert!(is_warp_host("APP.WARP.DEV."));
    assert!(is_warp_host("rtc.staging.warp.dev"));
    assert!(is_warp_host("releases.warp.dev"));
    assert!(is_warp_host("api.warpdotdev.com"));
    assert!(is_warp_host("identitytoolkit.googleapis.com"));
    assert!(is_warp_host("securetoken.googleapis.com"));
}

#[test]
fn local_only_keeps_unrelated_hosts_available() {
    assert!(!is_warp_host("localhost"));
    assert!(!is_warp_host("127.0.0.1"));
    assert!(!is_warp_host("api.openai.com"));
    assert!(!is_warp_host("api.anthropic.com"));
    assert!(!is_warp_host("warp.dev.example.com"));
    assert!(!is_warp_host("notwarp.dev"));
}

#[cfg(not(feature = "test-util"))]
#[test]
fn local_only_production_cloud_is_disabled() {
    assert!(!is_enabled());
}

#[cfg(feature = "test-util")]
#[test]
fn local_only_cannot_override_cloud_flags_but_keeps_terminal_features() {
    use crate::FeatureFlag;

    let _cloud = disable_for_test();
    let _login = FeatureFlag::ForceLogin.override_enabled(true);
    let _sync = FeatureFlag::CloudObjects.override_enabled(true);
    let _ai = FeatureFlag::ChatGPTSubscription.override_enabled(true);
    let _images = FeatureFlag::KittyImages.override_enabled(true);
    let _cli = FeatureFlag::AgentMode.override_enabled(true);

    assert!(!FeatureFlag::ForceLogin.is_enabled());
    assert!(!FeatureFlag::CloudObjects.is_enabled());
    assert!(!FeatureFlag::ChatGPTSubscription.is_enabled());
    for flag in [
        FeatureFlag::CwdScopedCloudSkills,
        FeatureFlag::SessionAgentMessages,
        FeatureFlag::SessionLifecycleEvents,
        FeatureFlag::ComputerUseNarration,
    ] {
        let _enabled = flag.override_enabled(true);
        assert!(!flag.is_enabled(), "{flag:?}");
    }
    assert!(FeatureFlag::KittyImages.is_enabled());
    assert!(FeatureFlag::AgentMode.is_enabled());
}
