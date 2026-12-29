//! Notification area for a live session without a GUI. Reuse the departing
//! socket thread and its message queue. No polling, second broker or GPUI.
use crate::{
    mobile::Rpc,
    relay::{Hub, Shared},
    shared,
};
use serde_json::json;
use std::{
    io,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    process::{Command, Stdio},
    ptr::{null, null_mut},
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                ExtractIconExW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
                NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const ICON: u32 = 0xCEB;
const CALLBACK: u32 = WM_APP + 220;
const RESTORE_ICON: u32 = WM_APP + 221;
const PICK: u32 = WM_APP + 222;
const OPEN: usize = 1;
const WORK: usize = 2;
const PHONE: usize = 3;
const UPDATE: usize = 4;
const QUIT: usize = 5;

#[derive(Default)]
pub(crate) struct Presence {
    // Only actual desktop connections count. An idle release check or a
    // phone-status RPC uses the same socket, without a desktop client name.
    gui: Vec<usize>,
    owner: Option<usize>,
    window: isize,
}

impl Presence {
    pub fn attach(&mut self, id: usize, name: Option<&str>) {
        if name != Some("codex-gpui") {
            return;
        }
        self.gui.push(id);
        self.owner = None;
        if self.window != 0 {
            // No window procedure runs inline under the broker lock.
            unsafe {
                PostMessageW(self.window as HWND, WM_CLOSE, 0, 0);
            }
            self.window = 0;
        }
    }
    pub fn detach(&mut self, id: usize) -> bool {
        let Some(index) = self.gui.iter().position(|p| *p == id) else {
            return false;
        };
        self.gui.swap_remove(index);
        if !self.gui.is_empty() {
            return false;
        }
        self.owner = Some(id);
        true
    }
    fn owns(&self, id: usize) -> bool {
        self.owner == Some(id)
    }
    pub fn visible(&self) -> bool {
        self.window != 0
    }
    pub fn take_window(&mut self) -> isize {
        self.owner = None;
        std::mem::take(&mut self.window)
    }
}

fn quit_if_idle(hub: &mut Hub, id: usize) -> bool {
    if hub.ending || !hub.tray.owns(id) || hub.busy() {
        return false;
    }
    hub.control("quit", &json!({}))["ok"] == true
}

fn phone_text(status: &str) -> &'static str {
    match status {
        "disabled" => "オフ",
        "connected" => "接続中",
        "connecting" => "接続処理中",
        "errored" => "接続エラー",
        _ => "確認できません",
    }
}

fn phone() -> io::Result<String> {
    let mut rpc = Rpc::connect(&shared::socket()?, Duration::from_millis(1500))?;
    let result = rpc.call("remoteControl/status/read", json!({}))?;
    Ok(result["status"].as_str().unwrap_or("unknown").to_owned())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn report(hwnd: HWND, text: &str) {
    unsafe {
        MessageBoxW(
            hwnd,
            wide(text).as_ptr(),
            w!("Codex Lite"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

fn start(update: bool) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let program = if update {
        exe.with_file_name("LiteMaintenance.exe")
    } else {
        // Open the GUI beside this backend even when an upgrade is staged.
        // The next full launch via CodexLite.exe selects the new version.
        exe.with_file_name("codex-lite-gui.exe")
    };
    let mut command = Command::new(program);
    if update {
        command.arg("--tray-update");
    }
    command
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

fn workload(hub: &Hub) -> String {
    let count = format!(
        "実行中 {}件　確認待ち {}件",
        hub.active.len(),
        hub.waiting.len()
    );
    if hub.busy() && hub.active.is_empty() && hub.waiting.is_empty() {
        format!("{count}　処理中")
    } else {
        count
    }
}

fn work_details(hub: &Hub) -> String {
    let mut rows = vec![workload(hub)];
    // Keep conversation text, tool parameters and other secrets off the tray.
    for key in hub.active.keys().take(8) {
        let suffix = key
            .chars()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<String>();
        rows.push(format!("実行中　会話 …{suffix}"));
    }
    if hub.active.len() > 8 {
        rows.push(format!("ほか {} 件", hub.active.len() - 8));
    }
    rows.push(
        if !hub.waiting.is_empty() {
            "「Lite を開く」で内容を確認してください。"
        } else if hub.busy() {
            "画面を閉じても作業は続きます。"
        } else {
            "現在は待機中です。"
        }
        .to_owned(),
    );
    rows.join("\n")
}

fn action(state: &Shared, id: usize, hwnd: HWND, choice: usize) {
    {
        let h = state.lock().unwrap();
        if h.ending || !h.tray.owns(id) {
            return;
        }
    }
    match choice {
        OPEN | UPDATE => {
            if let Err(e) = start(choice == UPDATE) {
                let reason = if choice == UPDATE {
                    "更新画面を開けません。インストール版またはポータブル版でご利用ください。"
                } else {
                    "Lite を開けません。"
                };
                report(hwnd, &format!("{reason}\n{e}"));
            }
        }
        WORK => {
            let message = work_details(&state.lock().unwrap());
            report(hwnd, &message);
        }
        PHONE => {
            let status = phone().unwrap_or_default();
            let access = state.lock().unwrap().mobile.is_some();
            let legacy = if access {
                "\n一時モバイル共有も有効です。"
            } else {
                ""
            };
            report(
                hwnd,
                &format!(
                    "ChatGPT からのリモート操作　{}\nPC 側の接続状態です。スマホでの操作中を示すものではありません。{legacy}",
                    phone_text(&status)
                ),
            );
        }
        QUIT => {
            if state.lock().unwrap().busy() {
                report(
                    hwnd,
                    "処理中または確認待ちです。Lite を開いて作業を完了してから終了してください。",
                );
                return;
            }
            let status = phone().unwrap_or_default();
            let mobile = state.lock().unwrap().mobile.is_some();
            if status != "disabled" || mobile {
                let text = format!(
                    "リモート操作　{}\n完全終了するとスマートフォンから操作できなくなります。終了しますか？",
                    phone_text(&status)
                );
                if unsafe {
                    MessageBoxW(
                        hwnd,
                        wide(&text).as_ptr(),
                        w!("Codex Lite"),
                        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                    )
                } != IDYES
                {
                    return;
                }
            }
            // Recheck ownership, pending approvals and new work after the dialog.
            let mut hub = state.lock().unwrap();
            if !quit_if_idle(&mut hub, id) && hub.tray.owns(id) && !hub.ending {
                drop(hub);
                report(
                    hwnd,
                    "状態が変わったため終了しませんでした。Lite を開いて確認してください。",
                );
            }
        }
        _ => {}
    }
}

fn menu(hwnd: HWND, state: &Shared) -> usize {
    let status = workload(&state.lock().unwrap());
    let can_update =
        std::env::current_exe().is_ok_and(|p| p.with_file_name("LiteMaintenance.exe").is_file());
    unsafe {
        let mut point = POINT::default();
        if GetCursorPos(&mut point) == 0 {
            return 0;
        }
        let m = CreatePopupMenu();
        if m.is_null() {
            return 0;
        }
        AppendMenuW(m, MF_STRING, OPEN, w!("Lite を開く (&O)"));
        SetMenuDefaultItem(m, OPEN as u32, 0);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(
            m,
            MF_STRING,
            WORK,
            wide(&format!("{status} (&T)…")).as_ptr(),
        );
        AppendMenuW(m, MF_STRING, PHONE, w!("スマートフォンの接続状況 (&P)…"));
        if can_update {
            AppendMenuW(m, MF_STRING, UPDATE, w!("更新を確認 (&U)…"));
        }
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, MF_STRING, QUIT, w!("完全終了 (&Q)"));
        SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(m);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        picked as usize
    }
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON,
        ..Default::default()
    }
}

fn add(hwnd: HWND) -> bool {
    let mut n = data(hwnd);
    n.uCallbackMessage = CALLBACK;
    n.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
    for (to, from) in n
        .szTip
        .iter_mut()
        .zip("Codex Lite • バックエンドのみ　右クリックで操作".encode_utf16())
    {
        *to = from;
    }
    let mut small = null_mut();
    unsafe {
        if let Ok(exe) = std::env::current_exe() {
            let path: Vec<u16> = exe
                .with_file_name("LiteMaintenance.exe")
                .as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect();
            ExtractIconExW(path.as_ptr(), 0, null_mut(), &mut small, 1);
        }
        n.hIcon = if small.is_null() {
            LoadIconW(null_mut(), IDI_APPLICATION)
        } else {
            small
        };
        let added = Shell_NotifyIconW(NIM_ADD, &n) != 0;
        if !small.is_null() {
            DestroyIcon(small);
        }
        added
    }
}

pub(crate) fn remove(window: isize) {
    if window != 0 {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &data(window as HWND));
        }
    }
}

fn taskbar_created() -> u32 {
    static MSG: OnceLock<u32> = OnceLock::new();
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg != 0 && msg == taskbar_created() {
            PostMessageW(hwnd, RESTORE_ICON, 0, 0);
            return 0;
        }
        if msg == CALLBACK && wparam == ICON as usize {
            // A shell callback can arrive by SendMessage. Always handle it
            // outside the window procedure and never during another popup.
            PostMessageW(hwnd, PICK, 0, lparam);
            return 0;
        }
        if msg == WM_DESTROY {
            remove(hwnd as isize);
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

fn window() -> HWND {
    let class = w!("CodexLite.Session.Tray");
    unsafe {
        let instance = GetModuleHandleW(null());
        static CLASS: OnceLock<u16> = OnceLock::new();
        if *CLASS.get_or_init(|| {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            })
        }) == 0
        {
            return null_mut();
        }
        // A non-visible top-level window receives Explorer's TaskbarCreated.
        // A message-only HWND would not receive the broadcast.
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            w!("Codex Lite"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    }
}

pub(crate) fn run(state: &Shared, id: usize) {
    let hwnd = window();
    if hwnd.is_null() {
        return;
    }
    {
        let mut h = state.lock().unwrap();
        if h.ending || !h.tray.owns(id) {
            drop(h);
            unsafe {
                DestroyWindow(hwnd);
            }
            return;
        }
        h.tray.window = hwnd as isize;
    }
    let mut last_open = None::<Instant>;
    unsafe {
        // No timer in the normal path. Retry briefly if Explorer is starting.
        let mut retries = 0;
        if !add(hwnd) {
            SetTimer(hwnd, 1, 1500, None);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.hwnd == hwnd && (msg.message == RESTORE_ICON || msg.message == WM_TIMER) {
                if msg.message == RESTORE_ICON {
                    retries = 0;
                    remove(hwnd as isize);
                }
                retries += 1;
                if add(hwnd) || retries >= 3 {
                    KillTimer(hwnd, 1);
                } else {
                    SetTimer(hwnd, 1, 1500, None);
                }
            } else if msg.hwnd == hwnd && msg.message == PICK {
                let choice = match msg.lParam as u32 {
                    WM_LBUTTONUP => OPEN,
                    WM_RBUTTONUP | WM_CONTEXTMENU => menu(hwnd, state),
                    _ => 0,
                };
                if choice == OPEN {
                    if last_open.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
                        continue;
                    }
                    last_open = Some(Instant::now());
                }
                if choice != 0 {
                    action(state, id, hwnd, choice);
                }
            } else {
                DispatchMessageW(&msg);
            }
        }
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
    }
    let mut h = state.lock().unwrap();
    if h.tray.owns(id) {
        h.tray.take_window();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::Hub;
    use serde_json::json;
    use std::sync::mpsc::sync_channel;

    #[test]
    fn only_last_gui_owns_the_icon_and_reopen_invalidates_stale_actions() {
        let mut s = Presence::default();
        s.attach(1, None); // Internal status probe
        assert!(!s.detach(1));
        s.attach(2, Some("codex-gpui"));
        s.attach(3, Some("codex-gpui"));
        assert!(!s.detach(2));
        assert!(s.detach(3));
        s.attach(4, None);
        assert!(!s.detach(4));
        assert!(s.owns(3));
        s.attach(5, Some("codex-gpui"));
        assert!(!s.owns(3));
        assert!(s.detach(5));
        assert!(!s.detach(5));
        assert!(s.owns(5));
    }

    #[test]
    fn busy_sessions_and_stale_menu_actions_cannot_stop_work() {
        let (tx, _rx) = sync_channel(8);
        let mut hub = Hub::new(tx);
        hub.tray.attach(1, Some("codex-gpui"));
        assert!(hub.tray.detach(1));
        assert!(!quit_if_idle(&mut hub, 99));
        hub.active.insert("thread".into(), "turn".into());
        assert!(!quit_if_idle(&mut hub, 1));
        hub.active.clear();
        hub.waiting.insert("request".into(), json!({}));
        assert!(!quit_if_idle(&mut hub, 1));
        hub.waiting.clear();
        assert!(!hub.ending);
        assert!(quit_if_idle(&mut hub, 1));
        assert!(hub.ending);
    }

    #[test]
    fn phone_status_does_not_confuse_unknown_with_disabled() {
        assert_eq!(phone_text("connected"), "接続中");
        assert_eq!(phone_text("disabled"), "オフ");
        assert_eq!(phone_text("connecting"), "接続処理中");
        assert_ne!(phone_text("unavailable"), phone_text("disabled"));
    }
}
