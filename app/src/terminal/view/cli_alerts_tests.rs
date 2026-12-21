use super::{CLIAgent, CliAlerts, Instant, failure_text};

#[test]
fn claude_status_error_prefers_the_message_then_the_error_type() {
    let (title, body) = failure_text(CLIAgent::Claude, Some("API\nerror"), Some("rate_limit"));
    assert!(title.contains("Claude Code"));
    assert_eq!(body, "API error");
    assert_eq!(
        failure_text(CLIAgent::Claude, Some(" "), Some("rate_limit")).1,
        "rate_limit"
    );
    assert!(!failure_text(CLIAgent::Claude, None, None).1.is_empty());
}

#[test]
fn codex_status_question_and_blocked_signal_share_one_alert_in_either_order() {
    for (first, second) in [("Deploy?", ""), ("", "Deploy?")] {
        let mut alerts = CliAlerts::default();
        assert!(alerts.new_request(first));
        assert!(!alerts.new_request(second));
        alerts.reset();
        assert!(alerts.new_request(first));
    }
}

#[test]
fn codex_status_different_questions_and_new_turn_are_independent() {
    let mut alerts = CliAlerts::default();
    assert!(alerts.new_request("Where?"));
    assert!(alerts.new_request("When?"));
    alerts.preview = Some((Instant::now(), "First turn".into()));
    assert_eq!(alerts.take_preview().as_deref(), Some("First turn"));
    assert_eq!(alerts.take_preview(), None);
    alerts.preview = Some((Instant::now(), "Stale turn".into()));
    alerts.reset();
    assert_eq!(alerts.take_preview(), None);
}
