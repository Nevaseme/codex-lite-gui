//! A bounded Windows UI Automation observation. COM objects and live input
//! privileges stay on the worker. A future local captioner can consume the
//! observation, but only an explicitly approved, revalidated action can click.
#![allow(non_upper_case_globals)]
use ::windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        System::Com::*,
        UI::{Accessibility::*, Input::KeyboardAndMouse::IsWindowEnabled, WindowsAndMessaging::*},
    },
    core::BOOL,
};
use anyhow::{Context as _, Result, bail, ensure};

#[derive(Debug, PartialEq, Eq, Clone)]
pub(super) struct Target {
    handle: usize,
    pid: u32,
    pub title: String,
}

fn short(s: &str, n: usize) -> String {
    s.chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take(n)
        .collect()
}

fn visible() -> Result<Vec<Target>> {
    unsafe extern "system" fn visit(h: HWND, arg: LPARAM) -> BOOL {
        // SAFETY: EnumWindows calls synchronously, with a live exclusive Vec.
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != 0
                && pid != std::process::id()
                && IsWindowVisible(h).as_bool()
                && !IsIconic(h).as_bool()
                && IsWindowEnabled(h).as_bool()
            {
                let mut name = [0; 256];
                let n = GetWindowTextW(h, &mut name);
                if n > 0 && n < 255 {
                    let title = String::from_utf16_lossy(&name[..n as usize]);
                    if !title.trim().is_empty() && title == short(&title, 255) {
                        (*(arg.0 as *mut Vec<Target>)).push(Target {
                            handle: h.0 as usize,
                            pid,
                            title,
                        });
                    }
                }
            }
        }
        BOOL(1)
    }
    let mut rows: Vec<Target> = Vec::new();
    // SAFETY: callback does not keep the pointer after EnumWindows returns.
    unsafe {
        EnumWindows(Some(visit), LPARAM(std::ptr::from_mut(&mut rows) as isize))?;
    }
    Ok(rows)
}

pub(super) fn list() -> Result<String> {
    Ok(visible()?
        .into_iter()
        .take(24)
        .map(|t| format!("{} {}", t.key(), t.title))
        .collect::<Vec<_>>()
        .join("\n"))
}

impl Target {
    fn key(&self) -> String {
        format!("{}-{:x}", self.pid, self.handle)
    }
    pub fn find(key: &str) -> Result<Self> {
        visible()?
            .into_iter()
            .find(|t| t.key() == key)
            .context("Window changed. List windows again.")
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            Self::find(&self.key())? == *self,
            "Window changed since approval."
        );
        Ok(())
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: one successful CoInitializeEx on this same worker.
        unsafe { CoUninitialize() }
    }
}

struct Control {
    role: &'static str,
    name: String,
    bounds: [i32; 4],
}

pub(super) fn observe(target: Target, press: Option<String>) -> Result<String> {
    target.validate()?;
    // SAFETY: UIA calls run on a worker in an MTA. No interface leaves this call.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _apartment = Apartment;
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let walker = uia.ControlViewWalker()?;
        let root = uia.ElementFromHandle(HWND(target.handle as *mut _))?;
        ensure!(
            root.CurrentProcessId()? as u32 == target.pid,
            "Window process changed"
        );
        let mut queue = std::collections::VecDeque::from([root]);
        let mut matches = Vec::new();
        let mut found = Vec::new();
        let mut seen = 0;
        let start = std::time::Instant::now();
        let mut truncated = false;
        'tree: while let Some(parent) = queue.pop_front() {
            let mut next = walker.GetFirstChildElement(&parent);
            while let Ok(child) = next {
                seen += 1;
                if seen > 256 || start.elapsed().as_secs() >= 6 {
                    truncated = true;
                    break 'tree;
                }
                next = walker.GetNextSiblingElement(&child);
                if child.CurrentProcessId().unwrap_or_default() as u32 != target.pid
                    || child.CurrentIsPassword().map_or(true, |v| v.as_bool())
                    || child.CurrentIsOffscreen().map_or(true, |v| v.as_bool())
                {
                    continue;
                }
                let Ok(kind) = child.CurrentControlType() else {
                    continue;
                };
                // Text boxes can contain sensitive values. Never ask for the Value pattern.
                if kind == UIA_EditControlTypeId || kind == UIA_DocumentControlTypeId {
                    continue;
                }
                if kind != UIA_ButtonControlTypeId {
                    queue.push_back(child.clone());
                }
                let role = match kind {
                    UIA_ButtonControlTypeId => "button",
                    UIA_CheckBoxControlTypeId => "checkbox",
                    UIA_MenuItemControlTypeId => "menu",
                    UIA_TabItemControlTypeId => "tab",
                    UIA_TextControlTypeId => "text",
                    UIA_ListItemControlTypeId => "item",
                    _ => continue,
                };
                let Ok(name) = child.CurrentName() else {
                    continue;
                };
                let label = name.to_string();
                if label.trim().is_empty() {
                    continue;
                }
                let Ok(r) = child.CurrentBoundingRectangle() else {
                    continue;
                };
                if r.left >= r.right || r.top >= r.bottom {
                    continue;
                }
                let enabled = child.CurrentIsEnabled().is_ok_and(|v| v.as_bool());
                if role == "button" && enabled && press.as_ref() == Some(&label) {
                    matches.push(child);
                }
                if found.len() < 32 {
                    found.push(Control {
                        role: if enabled { role } else { "disabled" },
                        name: short(&label, 68),
                        bounds: [r.left, r.top, r.right, r.bottom],
                    });
                }
            }
        }
        target.validate()?;
        if let Some(name) = press {
            ensure!(
                !truncated && matches.len() == 1,
                "No unique enabled button. Inspect again."
            );
            let button = &matches[0];
            ensure!(
                button.CurrentProcessId()? as u32 == target.pid
                    && button.CurrentName()?.to_string() == name
                    && button.CurrentIsEnabled()?.as_bool()
                    && !button.CurrentIsOffscreen()?.as_bool()
                    && !button.CurrentIsPassword()?.as_bool(),
                "Button changed."
            );
            let invoke: IUIAutomationInvokePattern =
                button.GetCurrentPatternAs(UIA_InvokePatternId)?;
            target.validate()?;
            invoke.Invoke()?;
            return Ok("Invoked once. Inspect to verify the result.".to_owned());
        }
        if found.is_empty() {
            bail!("No accessible controls. No input was sent.")
        }
        let mut summary = String::new();
        for row in found {
            let [x, y, _, _] = row.bounds;
            summary.push_str(&format!("{} ({x},{y}) {}\n", row.role, row.name));
        }
        if truncated {
            summary.push_str("… partial tree");
        }
        Ok(summary)
    }
}
