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
use anyhow::{Context as _, Result, ensure};

#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct Target {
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
    pub fn key(&self) -> String {
        format!("{}-{:x}", self.pid, self.handle)
    }
    pub fn find(key: &str) -> Result<Self> {
        visible()?
            .into_iter()
            .find(|t| t.key() == key)
            .context("Window changed. List windows again.")
    }
    pub fn by_title(title: &str) -> Result<Option<Self>> {
        Ok(Self::unique_title(visible()?, title))
    }
    pub(super) fn unique_title(rows: Vec<Self>, title: &str) -> Option<Self> {
        let mut matches = rows.into_iter().filter(|t| t.title == title);
        let target = matches.next()?;
        matches.next().is_none().then_some(target)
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

#[path = "windows_scene.rs"]
mod scene;
use scene::Control;
pub(crate) use scene::{Cache, Operation, Scene};
pub use scene::{LocalAnnotator, Node};

fn read(
    child: &IUIAutomationElement,
    pid: u32,
    walker: &IUIAutomationTreeWalker,
) -> Result<Option<Control>> {
    // SAFETY: called only from the worker's MTA; don't traverse protected subtrees.
    unsafe {
        ensure!(
            child.CurrentProcessId()? as u32 == pid
                && !child.CurrentIsPassword()?.as_bool()
                && !child.CurrentIsOffscreen()?.as_bool(),
            "Hidden element"
        );
        let mut scroll_percent = None;
        let role = match child.CurrentControlType()? {
            UIA_ButtonControlTypeId => "button",
            UIA_CheckBoxControlTypeId => "checkbox",
            UIA_MenuItemControlTypeId => "menu",
            UIA_TabItemControlTypeId => "tab",
            UIA_RadioButtonControlTypeId => "radio",
            UIA_HyperlinkControlTypeId => "link",
            UIA_TextControlTypeId => "text",
            UIA_ListItemControlTypeId => "item",
            UIA_EditControlTypeId => "edit",
            UIA_StatusBarControlTypeId => "status",
            UIA_ListControlTypeId | UIA_TreeControlTypeId | UIA_DataGridControlTypeId => {
                let Ok(p) =
                    child.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
                else {
                    return Ok(None);
                };
                if !p.CurrentVerticallyScrollable().is_ok_and(|v| v.as_bool()) {
                    return Ok(None);
                }
                let Ok(percent) = p.CurrentVerticalScrollPercent() else {
                    return Ok(None);
                };
                if !(0.0..=100.0).contains(&percent) {
                    return Ok(None);
                }
                scroll_percent = Some(percent.to_bits());
                "scroll"
            }
            UIA_DocumentControlTypeId => anyhow::bail!("Document excluded"),
            _ => return Ok(None),
        };
        // An edit's name may be its contents. Only accept a distinct, visible
        // static label. Never request the value, placeholder or selection.
        let name = if role == "edit" {
            let label = if let Ok(l) = child.CurrentLabeledBy() {
                l
            } else {
                // WinForms often exposes its static label as the preceding sibling.
                let l = walker.GetPreviousSiblingElement(child)?;
                let b = l.CurrentBoundingRectangle()?;
                let e = child.CurrentBoundingRectangle()?;
                ensure!(
                    (b.left < e.right
                        && b.right > e.left
                        && (0..=32).contains(&e.top.saturating_sub(b.bottom)))
                        || (b.top < e.bottom
                            && b.bottom > e.top
                            && (0..=32).contains(&e.left.saturating_sub(b.right))),
                    "Unrelated label"
                );
                l
            };
            ensure!(
                label.CurrentProcessId()? as u32 == pid
                    && label.CurrentControlType()? == UIA_TextControlTypeId
                    && !label.CurrentIsPassword()?.as_bool()
                    && !label.CurrentIsOffscreen()?.as_bool(),
                "No visible label"
            );
            label.CurrentName()?.to_string()
        } else {
            child.CurrentName()?.to_string()
        };
        let display = short(&name, 68);
        if matches!(role, "scroll" | "status") && display.trim().is_empty() {
            return Ok(None);
        }
        ensure!(!display.trim().is_empty(), "No label");
        let r = child.CurrentBoundingRectangle()?;
        ensure!(r.left < r.right && r.top < r.bottom, "Empty bounds");
        let enabled = child.CurrentIsEnabled()?.as_bool();
        let status = match role {
            "checkbox" => match child
                .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?
                .CurrentToggleState()?
            {
                ToggleState_On => " checked",
                ToggleState_Off => " unchecked",
                _ => " mixed",
            },
            "radio" | "tab" | "item" => match child
                .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
                .and_then(|s| s.CurrentIsSelected())
            {
                Ok(b) if b.as_bool() => " selected",
                Ok(_) => "",
                Err(_) => " unavailable",
            },
            "edit"
                if child
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?
                    .CurrentIsReadOnly()?
                    .as_bool() =>
            {
                " unavailable"
            }
            _ => "",
        };
        let label_only = matches!(role, "text" | "status");
        let id = if !label_only {
            child
                .CurrentAutomationId()
                .map(|s| s.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let identity = short(&id, 128);
        let actionable =
            name == display && id == identity && !label_only && status != " unavailable";
        Ok(Some(Control {
            node: Node {
                role,
                name: display,
                enabled,
                status,
                bounds: [r.left, r.top, r.right, r.bottom],
            },
            identity,
            actionable,
            scroll_percent,
        }))
    }
}

pub(crate) enum Request<'a> {
    Inspect,
    Button(&'a str),
    Act(&'a Scene, usize, &'a Operation),
}

pub(crate) fn run(target: &Target, request: Request<'_>) -> Result<Option<Scene>> {
    target.validate()?;
    if let Request::Act(scene, n, op) = &request {
        scene.action(*n, op)?;
    }
    // SAFETY: All COM interfaces are dropped before their apartment.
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
        let mut candidate = None;
        let mut found = Vec::new();
        let mut seen = 0;
        let start = std::time::Instant::now();
        let mut partial = false;
        'tree: while let Some(parent) = queue.pop_front() {
            let mut next = walker.GetFirstChildElement(&parent);
            while let Ok(child) = next {
                seen += 1;
                if seen > 256 || start.elapsed().as_secs() >= 6 {
                    partial = true;
                    break 'tree;
                }
                next = walker.GetNextSiblingElement(&child);
                let c = match read(&child, target.pid, &walker) {
                    Ok(Some(c)) => c,
                    Ok(None) => {
                        queue.push_back(child);
                        continue;
                    }
                    Err(_) => continue,
                };
                if matches!(c.node.role, "item" | "tab" | "menu" | "scroll" | "status") {
                    queue.push_back(child.clone());
                }
                let wanted = match request {
                    Request::Inspect => false,
                    Request::Button(name) => {
                        c.node.role == "button" && c.node.enabled && c.node.name == name
                    }
                    Request::Act(_, n, _) => found.len() + 1 == n,
                };
                if wanted {
                    ensure!(
                        candidate.is_none(),
                        "Ambiguous control. Inspect and use a ref."
                    );
                    candidate = Some((child, found.len()));
                }
                found.push(c);
                if found.len() == 48 {
                    partial = true;
                    break 'tree;
                }
            }
        }
        target.validate()?;
        ensure!(!found.is_empty(), "No accessible controls. No input sent.");
        let op = match request {
            Request::Inspect => return Ok(Some(Scene::new(target.clone(), found, partial))),
            Request::Button(_) => {
                ensure!(!partial, "Partial tree. Inspect and use a ref.");
                &Operation::Act
            }
            Request::Act(scene, _, op) => {
                scene.validate(target, &found, partial)?;
                op
            }
        };
        let (child, at) = candidate.context("Missing control. Inspect again.")?;
        let control = &found[at];
        ensure!(
            control.node.enabled
                && control.actionable
                && read(&child, target.pid, &walker)?.as_ref() == Some(control),
            "Control changed."
        );
        target.validate()?;
        if let Request::Act(scene, ..) = request {
            scene.fresh()?;
        }
        match control.node.role {
            "scroll" => {
                let amount = match op {
                    Operation::ScrollUp => ScrollAmount_LargeDecrement,
                    Operation::ScrollDown => ScrollAmount_LargeIncrement,
                    _ => anyhow::bail!("Missing scroll direction"),
                };
                child
                    .GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)?
                    .Scroll(ScrollAmount_NoAmount, amount)?;
            }
            "checkbox" => child
                .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?
                .Toggle()?,
            "radio" => {
                match child.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                    Ok(pattern) => pattern.Invoke()?,
                    Err(_) => child
                        .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                            UIA_SelectionItemPatternId,
                        )?
                        .Select()?,
                }
            }
            "tab" | "item" => child
                .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )?
                .Select()?,
            "edit" => {
                let pattern: IUIAutomationValuePattern =
                    child.GetCurrentPatternAs(UIA_ValuePatternId)?;
                ensure!(
                    !child.CurrentIsPassword()?.as_bool()
                        && !pattern.CurrentIsReadOnly()?.as_bool(),
                    "Protected input"
                );
                let (Operation::Fill(text) | Operation::FillAndCheck(text)) = op else {
                    anyhow::bail!("Missing text")
                };
                pattern.SetValue(&::windows::core::BSTR::from(text.as_str()))?;
            }
            "button" | "menu" | "link" => child
                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?
                .Invoke()?,
            _ => anyhow::bail!("Not actionable"),
        }
        Ok(None)
    }
}

pub(crate) fn inspect(target: &Target) -> Result<Scene> {
    run(target, Request::Inspect)?.context("No observation")
}

pub(crate) fn act(
    before: &Scene,
    n: usize,
    op: &Operation,
    annotator: Option<&dyn LocalAnnotator>,
) -> Result<(String, Option<Scene>)> {
    run(before.window(), Request::Act(before, n, op))?;
    if !op.check_after() {
        return Ok(("Sent once. Verify via changes.".into(), None));
    }
    // Never repeat an input if the window changed or a provider became unavailable.
    let Ok(mut after) = observe_result(before, op) else {
        return Ok((
            "Sent once. Same-window check unavailable. Do not repeat.".into(),
            None,
        ));
    };
    after.annotate(annotator, Some(before));
    let report = after.report(Some(before));
    if after.partial == before.partial && after.rows == before.rows {
        return Ok((
            format!(
                "Sent once. No visible change yet. Check via changes before further input.\n{report}"
            ),
            Some(after),
        ));
    }
    Ok((format!("Sent once.\n{report}"), Some(after)))
}

// One approved action, up to four read-only snapshots of that exact target.
// Text values are private, so an unchanged edit is expected after a fill.
// Stop on the first visible delta, partial tree, expiry or changed window.
fn observe_result(before: &Scene, op: &Operation) -> Result<Scene> {
    use std::time::{Duration, Instant};
    let started = Instant::now();
    let mut latest = inspect(before.window())?;
    if matches!(
        op,
        Operation::ActAndCheck | Operation::ScrollUp | Operation::ScrollDown
    ) {
        for offset in [70, 225, 525] {
            if before.partial
                || latest.partial
                || latest.rows != before.rows
                || started.elapsed() >= Duration::from_millis(600)
            {
                break;
            }
            let delay = Duration::from_millis(offset).saturating_sub(started.elapsed());
            if delay.is_zero() {
                continue;
            }
            std::thread::sleep(delay);
            if started.elapsed() >= Duration::from_millis(700) {
                break;
            }
            before.fresh()?;
            latest = inspect(before.window())?;
        }
    }
    Ok(latest)
}
