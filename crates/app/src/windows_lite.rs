//! Windows session and shell integration. The tray belongs to the GUI, never to the daemon.
#[path = "../../../windows-lite/shared.rs"]
mod shared;
#[path = "../../../windows-lite/firebase_request.rs"]
mod firebase_request;
#[path = "../../../windows-lite/plugin_modes.rs"]
pub(crate) mod plugin_modes;

pub(crate) fn requested_plugins(text: &str, cx: &App) -> Vec<String> {
    let Some(settings) = cx.try_global::<crate::host_settings::Settings>() else {
        return Vec::new();
    };
    let guard = settings.read_all();
    let Some(modes) = guard.get(plugin_modes::KEY) else { return Vec::new() };
    firebase_request::requested(text, plugin_modes::entries(modes))
}
use bridge::{Bridge, Event};
use gpui::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    io::{self, Write},
    net::Shutdown,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    time::Duration,
};
use uds_windows::UnixStream;
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{Shell::*, WindowsAndMessaging::*},
};
static QUITTING: AtomicBool = AtomicBool::new(false);
static HIDDEN: AtomicBool = AtomicBool::new(false);
pub fn hidden() -> bool { HIDDEN.load(Ordering::Relaxed) }

/// Return unused startup allocations once. No periodic GC or working-set trim.
pub(crate) fn release_startup_cache() {
    use windows_sys::Win32::System::{
        Memory::{GetProcessHeap, HeapOptimizeResources, HeapSetInformation},
        SystemServices::{HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION},
    };
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var_os("CODEX_LITE_KEEP_HEAP_CACHE").is_some() {
            return;
        }
        let info = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
            Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
            Flags: 0,
        };
        // SAFETY: only this process's default heap. The OS owns the handle,
        // and the versioned input is valid for the duration of the call.
        unsafe {
            let heap = GetProcessHeap();
            if !heap.is_null() {
                HeapSetInformation(heap, HeapOptimizeResources,
                    std::ptr::from_ref(&info).cast(), std::mem::size_of_val(&info));
            }
        }
    });
}

struct Writer(UnixStream);
impl Write for Writer {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

pub fn connect(cwd: &std::path::Path) -> anyhow::Result<(Bridge, async_channel::Receiver<Event>)> {
    let path=shared::socket()?;
    if let Ok(socket)=UnixStream::connect(&path) {
        // Reattach to existing work (including an active phone) immediately.
        return Ok(Bridge::from_live_io(socket.try_clone()?,Writer(socket)));
    }
    let dir=cwd.to_owned();
    Bridge::deferred(cwd.to_owned(),move||open(&dir),||shared::control(json!({"lite":"sleep"})).is_ok_and(|v|v["ok"]==true))
}
fn open(cwd:&std::path::Path)->anyhow::Result<(UnixStream,Writer)>{
    let path = shared::socket()?;
    let socket = match UnixStream::connect(&path) {
        Ok(s) => s,
        Err(_) => {
            let exe = std::env::current_exe()?.with_file_name("codex-session.exe");
            // The broker resolves both standalone and desktop-only installations.
            // Preserve explicit CODEX_BIN overrides without requiring a PATH shim.
            let mut child = Command::new(exe)
                .arg("--serve")
                .current_dir(cwd)
                .creation_flags(0x08000000)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            let start = std::time::Instant::now();
            loop {
                if let Ok(s) = UnixStream::connect(&path) {
                    break s;
                }
                if start.elapsed() > Duration::from_secs(6) {
                    anyhow::bail!("Codex session unavailable: {:?}", child.try_wait()?)
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    Ok((socket.try_clone()?, Writer(socket)))
}
const ICON: u32 = 0xCEA;
const CALLBACK: u32 = WM_APP + 219;
pub(crate) fn hwnd(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
        _ => None,
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn icon(h: HWND, operation: u32) -> bool {
    unsafe {
        let mut n = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: h,
            uID: ICON,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: CALLBACK,
            hIcon: LoadIconW(std::ptr::null_mut(), IDI_APPLICATION),
            ..Default::default()
        };
        let tip = wide("Codex Lite GUI • クリックで再表示");
        n.szTip[..tip.len()].copy_from_slice(&tip);
        Shell_NotifyIconW(operation, &n) != 0
    }
}
unsafe extern "system" fn tray(
    h: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _id: usize,
    _data: usize,
) -> isize {
    unsafe {
        static RECREATED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        let restored = *RECREATED.get_or_init(|| RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
        if restored != 0 && msg == restored && hidden() {
            if !icon(h, NIM_ADD) {
                ShowWindowAsync(h, SW_RESTORE);
            }
            return 0;
        }
        if msg == CALLBACK && w == ICON as usize && matches!(l as u32, WM_LBUTTONUP | WM_RBUTTONUP)
        {
            let mut choice = 1;
            if l as u32 == WM_RBUTTONUP {
                let mut pos = std::mem::zeroed();
                GetCursorPos(&mut pos);
                let menu = CreatePopupMenu();
                AppendMenuW(menu, MF_STRING, 1, wide("再表示").as_ptr());
                AppendMenuW(menu, MF_STRING, 2, wide("完全終了").as_ptr());
                SetForegroundWindow(h);
                choice = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_RIGHTBUTTON,
                    pos.x,
                    pos.y,
                    0,
                    h,
                    std::ptr::null(),
                );
                DestroyMenu(menu);
            }
            if choice != 0 {
                ShowWindowAsync(h, SW_RESTORE);
                SetForegroundWindow(h);
                if choice == 2 {
                    QUITTING.store(true, Ordering::SeqCst);
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
            }
            return 0;
        }
        if msg == WM_NCDESTROY || (msg == WM_SHOWWINDOW && w != 0) {
            HIDDEN.store(false, Ordering::Relaxed);
            icon(h, NIM_DELETE);
            RemoveWindowSubclass(h, Some(tray), ICON as usize);
        }
        DefSubclassProc(h, msg, w, l)
    }
}
pub fn show(window: &Window) {
    if let Some(h) = hwnd(window) {
        unsafe {
            if IsWindowVisible(h) == 0 {
                ShowWindowAsync(h, SW_RESTORE);
            }
        }
    }
}
pub fn close(window: &Window, cx: &App) -> bool {
    // ACP owns its stdio child. It must never quit the separate Codex broker.
    if std::env::var_os("CODEX_GPUI_ACP").is_some() {
        return true;
    }
    let mode = cx
        .try_global::<crate::host_settings::Settings>()
        .and_then(|s| s.read_all().get("lite-close").cloned())
        .unwrap_or(json!("backend"));
    if !QUITTING.swap(false, Ordering::SeqCst) {
        if mode == "tray" {
            if let Some(h) = hwnd(window) {
                unsafe {
                    if SetWindowSubclass(h, Some(tray), ICON as usize, 0) != 0 && icon(h, NIM_ADD) {
                        HIDDEN.store(true, Ordering::Relaxed);
                        ShowWindowAsync(h, SW_HIDE);
                        return false;
                    }
                }
            }
            // Do not strand a hidden window if Explorer is unavailable.
            return false;
        }
        if mode != "quit" {
            return true;
        }
    }
    let result = shared::control(json!({"lite":"quit"}));
    match result {
        Ok(v) if v["ok"] == true => true,
        Ok(v) if v["busy"] == true => {
            let yes = unsafe {
                MessageBoxW(
                    hwnd(window).unwrap_or_default(),
                    wide("進行中の作業や承認待ちがあります。中断して完全に終了しますか？").as_ptr(),
                    wide("Codex Lite GUI").as_ptr(),
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                ) == IDYES
            };
            yes && shared::control(json!({"lite":"quit","force":true}))
                .is_ok_and(|r| r["ok"] == true)
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            true
        }
        _ => false,
    }
}

/// TrackPopupMenu owns this temporary menu only until it returns. Never use WM_COMMAND:
/// the chosen action is dispatched back into the original focused GPUI window.
pub(crate) fn choose_menu(h: HWND, items: &[&str]) -> Option<usize> {
    unsafe {
        let mut pos = std::mem::zeroed();
        if GetCursorPos(&mut pos) == 0 { return None; }
        let menu = CreatePopupMenu();
        if menu.is_null() { return None; }
        for (i, label) in items.iter().enumerate() {
            AppendMenuW(menu, MF_STRING, i + 1, wide(label).as_ptr());
        }
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, pos.x, pos.y, 0, h, std::ptr::null());
        DestroyMenu(menu);
        (id as usize).checked_sub(1)
    }
}

/// User-selected folders only. Never find an executable via the project's working directory.
pub(crate) fn open_antigravity(dir: &std::path::Path) -> anyhow::Result<()> {
    anyhow::ensure!(
        dir.is_absolute() && dir.is_dir(),
        "作業フォルダーが見つかりません。"
    );
    let agy = std::env::var_os("LOCALAPPDATA")
        .map(|root| std::path::PathBuf::from(root).join("agy").join("bin").join("agy.exe"))
        .filter(|path| path.is_absolute() && path.is_file())
        .ok_or_else(|| anyhow::anyhow!("Antigravity CLI が標準の場所にありません。別の場所の場合は Agent.ps1 -Executable で指定してください。"))?;
    let args = serde_json::to_string(&(agy, "acp"))?;
    Command::new(std::env::current_exe()?)
        .current_dir(dir)
        .env("CODEX_GPUI_CWD", dir)
        .env("CODEX_GPUI_ACP", args)
        .env("CODEX_LITE_AGENT", "antigravity")
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}
