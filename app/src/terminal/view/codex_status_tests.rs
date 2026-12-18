use super::{CodexAlerts, Instant};

#[test]
fn codex_status_question_and_blocked_signal_share_one_alert_in_either_order() {
    for (first, second) in [("Deploy?", ""), ("", "Deploy?")] {
        let mut alerts = CodexAlerts::default();
        assert!(alerts.new_request(first));
        assert!(!alerts.new_request(second));
        alerts.reset();
        assert!(alerts.new_request(first));
    }
}

#[test]
fn codex_status_different_questions_and_new_turn_are_independent() {
    let mut alerts = CodexAlerts::default();
    assert!(alerts.new_request("Where?"));
    assert!(alerts.new_request("When?"));
    alerts.preview = Some((Instant::now(), "First turn".into()));
    assert_eq!(alerts.take_preview().as_deref(), Some("First turn"));
    assert_eq!(alerts.take_preview(), None);
    alerts.preview = Some((Instant::now(), "Stale turn".into()));
    alerts.reset();
    assert_eq!(alerts.take_preview(), None);
}
