//! Exercise the real open-in handler. A disposable editor records only the
//! arguments of the test launch. Never change OS file associations or run a user app.
#![cfg(windows)]

use app::host::{Host, LocalHost, Request, json_body};
use app::host_settings::Settings;
use serde_json::json;
use std::process::Command;
use std::time::Duration;
use std::{env, fs};

#[test]
fn saved_editor_receives_the_actual_file() -> anyhow::Result<()> {
    // Scope Windows app discovery to a child process rather than changing the
    // environment of concurrently running tests.
    if env::var_os("LITE_FILE_TARGET_TEST_WORKER").is_none() {
        let dir = tempfile::tempdir()?;
        let editor = dir.path().join("Programs/Kiro/Kiro.exe");
        fs::create_dir_all(editor.parent().unwrap())?;
        let source = dir.path().join("editor.rs");
        fs::write(
            &source,
            r#"fn main() {
            let args = std::env::args().skip(1).collect::<Vec<_>>();
            std::fs::write(std::env::var_os("LITE_FILE_TARGET_TEST_WORKER").unwrap(),args.join("\n")).unwrap();
        }"#,
        )?;
        assert!(
            Command::new("rustc")
                .arg(&source)
                .arg("-o")
                .arg(&editor)
                .status()?
                .success()
        );
        assert!(
            Command::new(env::current_exe()?)
                .args(["--exact", "saved_editor_receives_the_actual_file"])
                .env("LITE_FILE_TARGET_TEST_WORKER", dir.path().join("arguments"))
                .env("LOCALAPPDATA", dir.path())
                .current_dir(dir.path())
                .status()?
                .success()
        );
        assert!(dir.path().join("arguments").is_file());
        return Ok(());
    }
    let dir = env::current_dir()?;
    let output = dir.join("arguments");
    assert_eq!(
        env::var_os("LITE_FILE_TARGET_TEST_WORKER").as_deref(),
        Some(output.as_os_str())
    );
    assert_eq!(
        env::var_os("LOCALAPPDATA").as_deref(),
        Some(dir.as_os_str())
    );
    assert!(dir.join("Programs/Kiro/Kiro.exe").is_file());
    let file = dir.join("日本語 & sample.txt");
    fs::write(&file, "offline")?;
    let mut settings = Settings::load(dir.join("host-settings.json"))?;
    settings.write("open-in-target-preferences", json!({"global":"kiro"}))?;
    let host =
        LocalHost::new(&dir).with_settings(Some(Settings::load(dir.join("host-settings.json"))?));
    let reply = json_body(&host.fetch(&Request::post(
        "open-in",
        Some(json!({
            "path":file,"cwd":dir,"line":4,"column":2
        })),
    ))?)?;
    assert_eq!(reply["success"], true);
    for _ in 0..100 {
        if fs::read_to_string(&output).is_ok_and(|args| args.ends_with(":4:2")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // The shell may resolve the actual case of a Windows parent directory.
    // Check the complete option, line and column and the identity of the file.
    let args = fs::read_to_string(output)?;
    let target = args
        .strip_prefix("--goto\n")
        .and_then(|arg| arg.strip_suffix(":4:2"))
        .expect("expected one --goto path with line and column");
    let target = std::path::Path::new(target);
    assert!(target.is_absolute());
    assert_eq!(target.file_name(), file.file_name());
    assert_eq!(target.canonicalize()?, file.canonicalize()?);
    Ok(())
}
