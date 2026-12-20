//! A point-in-time read of captions on a small subset of HWND-backed controls.
//! No text boxes, screenshots, input, session mutations or saved UI state.
use serde_json::{Value, json};
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    System::{RemoteDesktop::*, StationsAndDesktops::*, Threading::GetCurrentThreadId},
    UI::WindowsAndMessaging::*,
};

fn desktop_is_default(h: HDESK) -> bool {
    if h.is_null() {
        return false;
    }
    let mut name = [0u16; 64];
    let mut bytes = 0;
    // SAFETY: fixed output buffer, size is in bytes. Borrow h for this call.
    unsafe {
        if GetUserObjectInformationW(
            h,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            std::mem::size_of_val(&name) as u32,
            &mut bytes,
        ) == 0
        {
            return false;
        }
    }
    let len = name.iter().position(|x| *x == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..len]).eq_ignore_ascii_case("Default")
}

fn interactive(pid: u32) -> bool {
    // SAFETY: all outputs are owned locals. Free the WTS allocation and close
    // the borrowed-input desktop handle we opened, never the thread desktop.
    unsafe {
        let (mut here, mut there) = (0, 0);
        if ProcessIdToSessionId(std::process::id(), &mut here) == 0
            || here == 0
            || ProcessIdToSessionId(pid, &mut there) == 0
            || there != here
        {
            return false;
        }
        let mut state = null_mut();
        let mut bytes = 0;
        if WTSQuerySessionInformationW(null_mut(), here, WTSConnectState, &mut state, &mut bytes)
            == 0
            || state.is_null()
        {
            return false;
        }
        let active = bytes >= 4 && state.cast::<i32>().read_unaligned() == WTSActive;
        WTSFreeMemory(state.cast());
        if !active || !desktop_is_default(GetThreadDesktop(GetCurrentThreadId())) {
            return false;
        }
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desktop.is_null() {
            return false;
        }
        let open = desktop_is_default(desktop);
        CloseDesktop(desktop);
        open
    }
}

fn owns(h: HWND, expected: u32) -> bool {
    let mut pid = 0;
    // SAFETY: user32 checks HWND validity. No untrusted pointer is dereferenced.
    unsafe {
        GetWindowThreadProcessId(h, &mut pid) != 0 && pid == expected && IsWindowVisible(h) != 0
    }
}
fn caption_class(name: &str, style: i32) -> bool {
    let name = name.to_ascii_lowercase();
    (name == "button" || name.starts_with("windowsforms10.button.app."))
        && matches!(
            style & BS_TYPEMASK,
            BS_PUSHBUTTON
                | BS_DEFPUSHBUTTON
                | BS_OWNERDRAW
                | BS_CHECKBOX
                | BS_AUTOCHECKBOX
                | BS_3STATE
                | BS_AUTO3STATE
                | BS_RADIOBUTTON
                | BS_AUTORADIOBUTTON
        )
}
struct Scan {
    pid: u32,
    root: HWND,
    seen: u32,
    incomplete: bool,
    labels: Vec<String>,
}
impl Scan {
    fn valid(&self) -> bool {
        owns(self.root, self.pid)
            && unsafe { GetAncestor(self.root, GA_ROOT) == self.root && IsIconic(self.root) == 0 }
    }
    fn button(&self, h: HWND) -> bool {
        // SAFETY: user32 validates handles and bounds the class name to the
        // supplied UTF-16 buffer. Only direct native buttons are eligible.
        unsafe {
            if !owns(h, self.pid) || GetParent(h) != self.root {
                return false;
            }
            let mut class = [0u16; 128];
            let len = GetClassNameW(h, class.as_mut_ptr(), class.len() as i32);
            len > 0
                && len < 127
                && caption_class(
                    &String::from_utf16_lossy(&class[..len as usize]),
                    GetWindowLongW(h, GWL_STYLE),
                )
        }
    }
}
unsafe extern "system" fn visit(h: HWND, context: LPARAM) -> i32 {
    // SAFETY: EnumChildWindows calls synchronously on the invoking thread.
    let scan = unsafe { &mut *(context as *mut Scan) };
    scan.seen += 1;
    if scan.seen > 2048 || scan.labels.len() >= 64 {
        scan.incomplete = true;
        return 0;
    }
    if !scan.button(h) {
        return 1;
    }
    let mut text = [0u16; 129];
    // Only the foreign window's system-managed caption. Never ask an app to
    // service WM_GETTEXT, activate the control or export accessibility values.
    let count = unsafe { GetWindowTextW(h, text.as_mut_ptr(), text.len() as i32) };
    if count <= 0 || count >= 128 || !scan.button(h) {
        scan.incomplete = true;
        return 1;
    }
    let Ok(label) = String::from_utf16(&text[..count as usize]) else {
        scan.incomplete = true;
        return 1;
    };
    scan.labels.push(label);
    1
}
fn id(value: &Value) -> Option<u32> {
    u32::try_from(value.as_u64()?).ok().filter(|id| *id > 0)
}

fn read(args: &Value) -> Option<Value> {
    if args.as_object()?.len() != 2 {
        return None;
    }
    let pid = id(&args["pid"])?;
    let root = id(&args["window_id"])? as usize as HWND;
    if pid == std::process::id() {
        return None;
    }
    let mut scan = Scan {
        pid,
        root,
        seen: 0,
        incomplete: false,
        labels: Vec::new(),
    };
    if !scan.valid() || !interactive(pid) {
        return None;
    }
    // SAFETY: scan lives until the complete synchronous enumeration returns.
    unsafe {
        EnumChildWindows(root, Some(visit), (&mut scan as *mut Scan) as LPARAM);
    }
    if !scan.valid() || !interactive(pid) {
        return None;
    }
    Some(
        json!({"buttonClassCaptions":scan.labels,"incomplete":scan.incomplete,"scope":"direct, includes toggles"}),
    )
}
pub fn call(args: &Value) -> String {
    if let Some(result) = read(args) {
        json!({"content":[{"type":"text","text":result.to_string()}],"isError":false}).to_string()
    } else {
        json!({"content":[{"type":"text","text":"Invalid target or unavailable interactive desktop. Stop and verify access."}],"isError":true}).to_string()
    }
}

#[test]
fn no_edit_fields_or_generic_classes() {
    assert!(caption_class("Button", 0));
    assert!(caption_class("WindowsForms10.BUTTON.app.0.1", 1));
    assert!(caption_class("Button", BS_CHECKBOX));
    assert!(caption_class("WindowsForms10.BUTTON.app.0.1", BS_OWNERDRAW));
    assert!(!caption_class("Button", BS_GROUPBOX));
    for name in [
        "Edit",
        "WindowsForms10.EDIT.app.0.x",
        "ButtonCustom",
        "ComboBox",
        "Static",
    ] {
        assert!(!caption_class(name, 0))
    }
    for bad in [
        json!({}),
        json!({"pid":1,"window_id":0}),
        json!({"pid":1,"window_id":3,"text":"x"}),
        json!({"pid":-1,"window_id":3}),
        json!({"pid":1,"window_id":4294967296u64}),
    ] {
        assert!(read(&bad).is_none())
    }
}
