use anyhow::{Context as _, Result, ensure};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

pub const ENABLED: bool = option_env!("CODEX_GPUI_QA").is_some();
/// Observe a normal history view without taking the user's keyboard focus.
/// Never suppress or alter the stored turns, including past errors.
pub fn measuring_history() -> bool {
    cfg!(windows)
        && std::env::var("CODEX_LITE_QA_MEASURE").as_deref() == Ok("1")
        && std::env::var_os("CODEX_LITE_QA_THREAD").is_some()
}
pub const REVISION: &str = match option_env!("CODEX_GPUI_REVISION") {
    Some(revision) => revision,
    None => "development",
};

struct Profile {
    root: PathBuf,
    _lock: fs::File,
}

static PROFILE: OnceLock<Profile> = OnceLock::new();

pub fn profile() -> Option<&'static PathBuf> {
    PROFILE.get().map(|profile| &profile.root)
}

fn private_directory(path: &Path) -> Result<()> {
    let parent = path.parent().context("QA directory has no parent")?;
    ensure!(parent.canonicalize()? == parent, "QA parent is redirected");
    if !path.exists() {
        fs::create_dir(path)?;
    }
    ensure!(
        fs::symlink_metadata(path)?.file_type().is_dir(),
        "QA directory is not a real directory"
    );
    crate::private::restrict(path, 0o700)?;
    Ok(())
}

pub fn prepare() -> Result<()> {
    if !ENABLED {
        return Ok(());
    }
    let home = crate::env::home()
        .context("HOME is not set")?
        .canonicalize()?;
    let root = crate::user_data::user_data_dir("codex-gpui-qa").join("profile");
    let smoke = std::env::args()
        .nth(1)
        .is_some_and(|flag| flag == "--qa-smoke-profile");
    let shared_auth = crate::env::codex_home()
        .unwrap_or_else(|| home.join(".codex"))
        .join("auth.json");
    let root = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [flag, path] if flag == "--qa-smoke-profile" => {
            let path = PathBuf::from(path).canonicalize()?;
            ensure!(
                path.parent() == Some(PathBuf::from("/tmp").canonicalize()?.as_path())
                    && path
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with("cgx-qa-smoke-")),
                "smoke profile must be an owned cgx-qa-smoke-* directory directly under /tmp"
            );
            path
        }
        _ => {
            private_directory(root.parent().context("QA profile has no parent")?)?;
            root
        }
    };
    private_directory(&root)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("session.lock"))?;
    lock.try_lock()
        .context("QA profile is already open or updating")?;
    for directory in ["home", "codex", "workspace"] {
        private_directory(&root.join(directory))?;
    }
    if smoke {
        // Link, never copy: a copy would fork the rotating token.
        let link = root.join("codex/auth.json");
        if shared_auth.is_file() && fs::symlink_metadata(&link).is_err() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&shared_auth, &link)?;
            #[cfg(windows)]
            std::os::windows::fs::symlink_file(&shared_auth, &link)?;
        }
    }
    // This runs before GPUI, app-server, or any worker thread starts.
    unsafe {
        std::env::set_var("HOME", root.join("home"));
        std::env::remove_var("XDG_CONFIG_HOME");
        std::env::set_var("CODEX_HOME", root.join("codex"));
        std::env::set_var("CODEX_GPUI_CWD", root.join("workspace"));
        std::env::set_var("TMPDIR", "/tmp");
    }
    PROFILE
        .set(Profile { root, _lock: lock })
        .map_err(|_| anyhow::anyhow!("QA profile already initialized"))?;
    Ok(())
}

pub fn configure_command(command: &mut Command) -> Result<()> {
    let Some(root) = profile() else { return Ok(()) };
    let program = Path::new(command.get_program());
    let executable = if program.is_absolute() {
        program.to_owned()
    } else if program.components().count() > 1 {
        std::env::current_dir()?.join(program)
    } else {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|directory| directory.join(program))
            .find(|path| {
                fs::metadata(path).is_ok_and(|metadata| {
                    metadata.is_file() && crate::private::is_executable(&metadata)
                })
            })
            .context("cannot resolve the QA app-server executable on the original PATH")?
    };
    let mut isolated = Command::new(executable.canonicalize()?);
    isolated
        .args(command.get_args())
        .env_clear()
        .env("HOME", root.join("home"))
        .env("CODEX_HOME", root.join("codex"))
        .env(
            "PATH",
            "/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin:/opt/homebrew/bin:/opt/zerobrew/bin",
        )
        .env("TMPDIR", "/tmp")
        .args(["-c", "cli_auth_credentials_store=\"file\""]);
    *command = isolated;
    Ok(())
}

pub fn build_info() -> serde_json::Value {
    json!({"version": env!("CARGO_PKG_VERSION"), "qa": ENABLED, "revision": REVISION})
}

pub fn monitor(handle: gpui::WindowHandle<crate::Root>, cx: &gpui::App) {
    let Some(profile) = profile() else { return };
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            match handle.update(cx, |root, window, cx| tick(profile, root, window, cx)) {
                Ok(Ok(())) => {}
                Ok(Err(error)) => eprintln!("codex-gpui QA status: {error:#}"),
                Err(_) => break,
            }
        }
    })
    .detach();
}

fn tick(
    profile: &std::path::Path,
    root: &mut crate::Root,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<crate::Root>,
) -> Result<()> {
    let pid = std::process::id();
    let executable = std::env::current_exe()?.canonicalize()?;
    #[cfg(target_os = "macos")]
    let app_active = objc2_app_kit::NSRunningApplication::currentApplication().isActive();
    #[cfg(not(target_os = "macos"))]
    let app_active = false;
    root.qa_work_started |= app_active;
    let ready = root.qa_restart_ready(window, cx);
    let status = json!({
        "pid": pid, "revision": REVISION, "executable": executable,
        "profile": profile, "ready": ready, "active": app_active || window.is_window_active(),
        "signed_out": root.signed_out(), "initialized": root.ready(),
        "time": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs(),
    });
    let temporary = profile.join("runtime.json.tmp");
    fs::write(&temporary, serde_json::to_vec(&status)?)?;
    fs::rename(temporary, profile.join("runtime.json"))?;
    let request = profile.join("restart.json");
    if let Ok(bytes) = fs::read(&request) {
        let request_value: serde_json::Value = serde_json::from_slice(&bytes)?;
        if ready
            && request_value["pid"] == pid
            && request_value["revision"] == REVISION
            && request_value["executable"] == status["executable"]
        {
            root.save(window, cx);
            fs::remove_file(request)?;
            window.remove_window();
        }
    }
    Ok(())
}
