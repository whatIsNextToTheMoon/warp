use std::fs;
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use warp_terminal::local_tty::spawner::PtySpawner;
use warpui::r#async::{FutureExt as _, Timer, block_on};
use warpui::{AppContext, Entity, SingletonEntity};
use zbus::zvariant::{OwnedObjectPath, Value};

use crate::settings::LinuxAppConfiguration;

const SYSTEMD: &str = "org.freedesktop.systemd1";
const SCOPE_PREFIX: &str = "app-gnome-dev.warp.WarpOss-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalOomStatus {
    Off,
    Active,
    Unavailable,
}

impl Entity for TerminalOomStatus {
    type Event = ();
}

impl SingletonEntity for TerminalOomStatus {}

pub(crate) fn init(desktop_launch: bool, ctx: &mut AppContext) {
    let status = if !*LinuxAppConfiguration::as_ref(ctx).terminal_oom_protection {
        TerminalOomStatus::Off
    } else if !desktop_launch {
        TerminalOomStatus::Unavailable
    } else {
        match protect_terminal_server(ctx) {
            Ok(()) => TerminalOomStatus::Active,
            Err(err) => {
                log::warn!("Terminal OOM protection unavailable: {err:#}");
                TerminalOomStatus::Unavailable
            }
        }
    };
    ctx.add_singleton_model(|_| status);
}

fn in_app_scope(cgroup: &str, scope: &str) -> bool {
    let suffix = format!("/app.slice/{scope}");
    cgroup
        .lines()
        .any(|line| line.starts_with("0::/") && line.ends_with(&suffix))
}

fn protect_terminal_server(ctx: &AppContext) -> Result<()> {
    let pid = PtySpawner::as_ref(ctx)
        .terminal_server_pid()
        .context("no local terminal server")?;
    let original = fs::read_to_string("/proc/self/cgroup")?;
    let desktop_scope = format!("{SCOPE_PREFIX}{}.scope", std::process::id());
    let server_cgroup = format!("/proc/{pid}/cgroup");
    ensure!(
        in_app_scope(&original, &desktop_scope) && fs::read_to_string(&server_cgroup)? == original,
        "not in this Warp instance's GNOME scope"
    );

    // OOMPolicy is a creation-time property. Move only our PTY server before it spawns shells;
    // the existing desktop scope and the user's systemd configuration stay untouched.
    let scope = format!("{SCOPE_PREFIX}pty-{pid}.scope");
    block_on(start_scope(pid, &scope, &server_cgroup).with_timeout(Duration::from_secs(1)))??;
    Ok(())
}

async fn start_scope(pid: u32, scope: &str, server_cgroup: &str) -> Result<()> {
    let connection = zbus::Connection::session().await?;
    let manager = zbus::Proxy::new(
        &connection,
        SYSTEMD,
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .await?;
    let properties = vec![
        ("PIDs", Value::from(vec![pid])),
        ("Slice", Value::from("app.slice")),
        ("OOMPolicy", Value::from("continue")),
    ];
    let auxiliary = Vec::<(&str, Vec<(&str, Value<'_>)>)>::new();
    let _: OwnedObjectPath = manager
        .call(
            "StartTransientUnit",
            &(scope, "fail", properties, auxiliary),
        )
        .await?;

    // The returned job may still be queued. A shell forked too early would inherit the GUI scope.
    while !in_app_scope(&fs::read_to_string(server_cgroup)?, scope) {
        Timer::after(Duration::from_millis(10)).await;
    }
    let path: OwnedObjectPath = manager.call("GetUnit", &(scope,)).await?;
    let unit =
        zbus::Proxy::new(&connection, SYSTEMD, path, "org.freedesktop.systemd1.Scope").await?;
    ensure!(
        unit.get_property::<String>("OOMPolicy").await? == "continue",
        "systemd did not apply OOMPolicy=continue"
    );
    Ok(())
}

#[cfg(test)]
#[path = "terminal_oom_tests.rs"]
mod tests;
