use super::translate_status_message;

#[test]
fn status_translation_preserves_commands_and_error_payloads() {
    assert_eq!(
        translate_status_message("Please log in again with `warp login` to continue.").as_deref(),
        Some("请使用 `warp login` 重新登录以继续。"),
    );
    assert_eq!(
        translate_status_message("Authentication failed: /tmp/中文/{detail}: denied").as_deref(),
        Some("认证失败：/tmp/中文/{detail}: denied"),
    );
}

#[test]
fn status_translation_preserves_nested_save_error_details() {
    assert_eq!(
        translate_status_message("The 'codex' agent finished its work successfully, but its conversation could not be saved. Follow-ups may be unavailable. Details: {harness}\nPermission denied").as_deref(),
        Some("“codex”代理已成功完成工作，但无法保存会话，可能无法继续对话。详情：{harness}\nPermission denied"),
    );
}

#[test]
fn status_translation_preserves_hook_reason() {
    assert_eq!(
        translate_status_message("An agent hook asked for confirmation before launching this child agent, which is not available for child agents, so it was not launched. (policy says (ask))").as_deref(),
        Some("代理钩子要求在启动此子代理前确认，但子代理不支持此操作，因此未启动。（policy says (ask)）"),
    );
}

#[test]
fn status_translation_requires_complete_known_messages() {
    for text in [
        "Please log in again with `warp login` to continue. More user text.",
        "User wrote: Authentication failed: denied",
        "The 'codex' agent is part of this user's prose.",
        "",
    ] {
        assert!(translate_status_message(text).is_none(), "{text}");
    }
}
