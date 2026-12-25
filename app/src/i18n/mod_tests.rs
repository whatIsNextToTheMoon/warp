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
fn assignment_error_preserves_command_output_and_markdown() {
    assert_eq!(
        translate_status_message(
            "Assignment commands failed: Failed to run assignment command: ./setup {detail}\nCommand output:\n/tmp/中文: denied. Check your assignment commands."
        ).as_deref(),
        Some("任务分配命令执行失败：./setup {detail}\n命令输出：\n/tmp/中文: denied\n请检查任务分配命令。"),
    );
    assert_eq!(
        translate_status_message(
            "Failed to run assignment command ``echo `x``:\n\n    {detail}\n\nCheck your assignment commands."
        ).as_deref(),
        Some("任务分配命令执行失败：``echo `x``:\n\n    {detail}\n\n请检查任务分配命令。"),
    );
}

#[test]
fn timeout_translation_preserves_command_and_harness_names() {
    assert_eq!(
        translate_status_message(
            "Assignment commands failed: Assignment command #3 timed out after 60s while waiting for command to complete: `echo {index} {seconds} {phase}`"
        ).as_deref(),
        Some("任务分配命令 #3 在等待命令完成时超时（60 秒）：`echo {index} {seconds} {phase}`"),
    );
    assert_eq!(
        translate_status_message(
            "Claude Code did not make progress for 15 minutes. Check that the sandbox can reach your model provider, then retry."
        ).as_deref(),
        Some("Claude Code 已有 15 分钟没有进展。请确认沙箱能连接到模型提供商，然后重试。"),
    );
}

#[test]
fn status_translation_requires_complete_known_messages() {
    for text in [
        "Assignment commands failed: user text",
        "Assignment commands failed: Assignment command #3 timed out after 60s while editing: `echo ok`",
        "Codex did not make progress for many minutes. Check that the sandbox can reach your model provider, then retry.",
        "Someone did not make progress for 10 minutes. Check that the sandbox can reach your model provider, then retry.",
        "Please log in again with `warp login` to continue. More user text.",
        "User wrote: Authentication failed: denied",
        "The 'codex' agent is part of this user's prose.",
        "",
    ] {
        assert!(translate_status_message(text).is_none(), "{text}");
    }
}
