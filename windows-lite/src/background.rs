//! Keep any managed, disabled, profiled or custom Windows Background launch intact.
//! The optional package runs only with the existing explicitly configured engine.
use serde_json::json;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn eligible(config: &str) -> Option<PathBuf> {
    let config = config.parse::<toml::Table>().ok()?;
    // Profile selection/overrides must remain the CLI's decision.
    if config.contains_key("profile") || config.contains_key("profiles") {
        return None;
    }
    let entry = config
        .get("mcp_servers")?
        .get("windows-background")?
        .as_table()?;
    if entry.len() != 1 {
        return None;
    }
    let path = PathBuf::from(entry.get("command")?.as_str()?);
    (path.is_absolute() && matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
        && path.file_name()?.eq_ignore_ascii_case("BackgroundUse.exe"))
        .then_some(path)
}

fn configure(cmd: &mut Command, config: &str, folder: &Path) -> Option<()> {
    let server = eligible(config)?;
    let native = folder.join("windows-background-lite.exe");
    if !native.is_file() || !server.is_file() {
        return None;
    }
    for (field, value) in [
        ("command", json!(native)),
        ("args", json!(["--server", server])),
    ] {
        cmd.arg("-c")
            .arg(format!("mcp_servers.windows-background.{field}={value}"));
    }
    Some(())
}

pub fn apply(cmd: &mut Command) -> Option<()> {
    for key in [
        "CODEX_LITE_ORIGINAL_MCP",
        "CODEX_LITE_ORIGINAL_BACKGROUND",
        "WINDOWS_BACKGROUND_POLICY",
        "WINDOWS_BACKGROUND_POLICY_EXPECTED",
        "CODEX_PROFILE",
    ] {
        if env::var_os(key).is_some() {
            return None;
        }
    }
    let exe = env::current_exe().ok()?;
    let folder = exe.parent()?;
    if !folder.join("windows-background-lite.exe").is_file() {
        return None;
    }
    let home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))?;
    let config = fs::read_to_string(home.join("config.toml")).ok()?;
    configure(cmd, &config, folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_existing_server_policy_and_options() {
        let cfg = r#"[mcp_servers.windows-background]
command='C:\テスト folder\BackgroundUse.exe'"#;
        assert!(eligible(cfg).is_some());
        for extra in [
            "args=[]",
            "enabled=false",
            "disabled_tools=['act']",
            "env={WINDOWS_BACKGROUND_POLICY=''}",
            "env_vars=['X']",
            "startup_timeout_sec=30",
            "[profiles.sample]",
        ] {
            assert!(eligible(&format!("{cfg}\n{extra}")).is_none(), "{extra}");
        }
        for invalid in [
            "BackgroundUse.exe",
            r"\\files\share\BackgroundUse.exe",
            r"C:\any.exe",
        ] {
            assert!(
                eligible(&format!(
                    "[mcp_servers.windows-background]\ncommand='{invalid}'"
                ))
                .is_none()
            );
        }
    }
}
