//! Windows private working set, sampled only while the panel is visible.
use super::*;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    },
};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn process(pid: u32) -> Option<Handle> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!h.is_null()).then(|| Handle(h))
}

fn installed_at(pid: u32, dir: &std::path::Path) -> bool {
    use std::os::windows::ffi::OsStringExt;
    let Some(h) = process(pid) else { return false };
    let mut name = [0u16; 1024];
    let mut len = name.len() as u32;
    if unsafe { QueryFullProcessImageNameW(h.0, 0, name.as_mut_ptr(), &mut len) } == 0 {
        return false;
    }
    let path = PathBuf::from(std::ffi::OsString::from_wide(&name[..len as usize]));
    path.parent() == Some(dir)
}

fn private_bytes(pid: u32) -> Option<usize> {
    let h = process(pid)?;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
    counters.cb = std::mem::size_of_val(&counters) as u32;
    let ok = unsafe { K32GetProcessMemoryInfo(h.0, (&raw mut counters).cast(), counters.cb) };
    (ok != 0).then_some(counters.PrivateWorkingSetSize)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Sample {
    groups: [usize; 5],
    missing: usize,
    processes: usize,
}
impl Sample {
    fn total(self) -> usize {
        self.groups.iter().sum()
    }
}

struct Process {
    pid: u32,
    parent: u32,
    group: usize,
    root: bool,
}

fn aggregate(rows: &[Process], read: impl Fn(u32) -> Option<usize>) -> Sample {
    let mut selected: HashSet<u32> = rows.iter().filter(|r| r.root).map(|r| r.pid).collect();
    loop {
        let before = selected.len();
        for r in rows {
            if selected.contains(&r.parent) {
                selected.insert(r.pid);
            }
        }
        if selected.len() == before {
            break;
        }
    }
    let mut sample = Sample::default();
    for r in rows {
        if !selected.remove(&r.pid) {
            continue;
        }
        if let Some(bytes) = read(r.pid) {
            sample.groups[r.group] += bytes;
            sample.processes += 1;
        } else {
            sample.missing += 1;
        }
    }
    sample
}

fn sample() -> Option<Sample> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let gui = exe.file_name()?.to_str()?;
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return None;
    }
    let snapshot = Handle(snapshot);
    let mut entry = PROCESSENTRY32W::default();
    entry.dwSize = std::mem::size_of_val(&entry) as u32;
    if unsafe { Process32FirstW(snapshot.0, &mut entry) } == 0 {
        return None;
    }
    let mut rows = Vec::with_capacity(512);
    loop {
        let pid = entry.th32ProcessID;
        let end = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
        let group = if name.eq_ignore_ascii_case(gui) {
            0
        } else if name.eq_ignore_ascii_case("codex-session.exe") {
            1
        } else if name.eq_ignore_ascii_case("codex.exe") {
            2
        } else if name.eq_ignore_ascii_case("agy.exe") {
            3
        } else {
            4
        };
        // A detached broker can outlive a GUI. Never include another install
        // (or unrelated Codex and agy processes) by executable name alone.
        let root = pid == std::process::id() || (group < 2 && installed_at(pid, dir));
        rows.push(Process {
            pid,
            parent: entry.th32ParentProcessID,
            group,
            root,
        });
        if unsafe { Process32NextW(snapshot.0, &mut entry) } == 0 {
            break;
        }
    }
    let result = aggregate(&rows, private_bytes);
    (result.groups[0] > 0).then_some(result)
}

#[derive(Default)]
struct Meter {
    now: Option<Sample>,
    peak: Option<Sample>,
}

impl Meter {
    fn record(&mut self, value: Option<Sample>) {
        self.now = value;
        if let Some(s) = value
            && self.peak.is_none_or(|p| s.total() > p.total())
        {
            self.peak = Some(s);
        }
    }
}

pub(super) struct Panel {
    owner: WeakEntity<Root>,
    meter: Meter,
    pending: bool,
    _poll: Task<()>,
}

impl Panel {
    pub(super) fn new(owner: WeakEntity<Root>, cx: &mut Context<Self>) -> Self {
        let poll = cx.spawn(async move |view, cx| {
            loop {
                let next = cx.background_spawn(async { sample() }).await;
                if view
                    .update(cx, |this, cx| {
                        if this.pending || this.meter.now != next {
                            this.pending = false;
                            this.meter.record(next);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
            }
        });
        Self {
            owner,
            meter: Meter::default(),
            pending: true,
            _poll: poll,
        }
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let ja = ui::ja::enabled();
        let tr = |jp: &'static str, en: &'static str| if ja { jp } else { en };
        let title = tr("メモリ使用量", "Memory usage");
        let now = self.meter.now;
        let peak = self.meter.peak;
        let cell = |label: String| div().w(px(76.)).text_right().child(label);
        let row = |label: &'static str, col: Option<usize>| {
            let value = |s: Option<Sample>| {
                s.map(|v| {
                    let n = col.map_or_else(|| v.total(), |i| v.groups[i]);
                    format!("{:.1}", n as f64 / 1048576.)
                })
                .unwrap_or_else(|| "—".into())
            };
            let current = value(now);
            let high = value(peak);
            div()
                .id(("lite-ram", col.unwrap_or(5)))
                .role(gpui::Role::Group)
                .aria_label(format!(
                    "{label} · {} {current} MiB · {} {high} MiB",
                    tr("現在", "Now"),
                    tr("最大時", "At peak")
                ))
                .flex()
                .items_center()
                .child(div().flex_1().child(label))
                .child(cell(current))
                .child(cell(high))
        };
        let status = match now {
            None if self.pending => tr("計測中…", "Measuring…").to_string(),
            None => tr("計測できません。再試行中…", "Unavailable. Retrying…").to_string(),
            Some(s) if s.missing > 0 || peak.is_some_and(|p| p.missing > 0) => tr(
                "一部のプロセスを取得できませんでした",
                "Some processes unavailable",
            )
            .to_string(),
            Some(s) => format!("{} {} · 500 ms", s.processes, tr("プロセス", "processes")),
        };
        let button = |id: &'static str, text: &'static str| {
            div()
                .id(id)
                .role(gpui::Role::Button)
                .aria_label(text)
                .px(px(10.))
                .py(px(4.))
                .rounded(px(7.))
                .cursor_pointer()
                .bg(t.button_secondary)
                .hover(|el| el.bg(t.control_background))
                .child(text)
        };
        div()
            .id("lite-memory")
            .role(gpui::Role::Group)
            .occlude()
            .aria_label(title)
            .flex()
            .flex_col()
            .gap(px(7.))
            .w(px(352.))
            .p(px(16.))
            .rounded(px(14.))
            .border_1()
            .border_color(t.border)
            .bg(t.menu_background)
            .text_color(t.text)
            .text_size(px(13.))
            .line_height(px(19.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(ui::text(title, 15., 21., 600., t.text))
                    .child(
                        button("memory-close", tr("閉じる", "Close")).on_click(cx.listener(
                            |this, _, _, cx| {
                                let _ = this.owner.update(cx, |root, cx| {
                                    root.resources = None;
                                    cx.notify();
                                });
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .text_color(t.text_secondary)
                    .child(
                        div()
                            .flex_1()
                            .child(tr("専用 RAM (MiB)", "Private RAM (MiB)")),
                    )
                    .child(cell(tr("現在", "Now").into()))
                    .child(cell(tr("最大時", "At peak").into())),
            )
            .children(
                [
                    tr("Lite 画面", "Lite GUI"),
                    tr("バックエンド", "Backend"),
                    "Codex CLI",
                    "Gemini (agy)",
                    tr("MCP・その他", "MCP & others"),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, label)| row(label, Some(i))),
            )
            .child(
                row(tr("合計", "Total"), None)
                    .border_t_1()
                    .border_color(t.border)
                    .pt(px(7.)),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(t.text_secondary)
                    .child(tr(
                        "最大時は合計が最も大きかった時点の内訳です。",
                        "Peak shows the breakdown at the highest total.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(t.text_secondary)
                            .child(status),
                    )
                    .child(
                        button("memory-reset", tr("リセット", "Reset")).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.meter.peak = this.meter.now;
                                cx.notify();
                            },
                        )),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lite_resources_separate_install_and_deduplicate_descendants() {
        let rows = [
            (6, 5, 4, false),
            (5, 4, 2, false),
            (3, 1, 3, false),
            (4, 99, 1, true),
            (1, 99, 0, true),
            (8, 7, 2, false),
            (7, 99, 1, false),
            (9, 4, 4, false),
            (10, 11, 4, false),
            (11, 10, 4, false),
            (6, 5, 4, false),
        ];
        let processes = rows.map(|(pid, parent, group, root)| Process {
            pid,
            parent,
            group,
            root,
        });
        let s = aggregate(&processes, |pid| (pid != 9).then_some(pid as usize));
        assert_eq!(s.groups, [1, 4, 5, 3, 6]);
        assert_eq!((s.processes, s.missing), (5, 1));
    }

    #[test]
    fn lite_resources_uses_simultaneous_peak() {
        let mut m = Meter::default();
        for (gui, cli) in [(80, 0), (55, 110), (90, 10)] {
            m.record(Some(Sample {
                groups: [gui, 0, cli, 0, 0],
                ..Default::default()
            }));
        }
        assert_eq!(m.now.unwrap().total(), 100);
        assert_eq!(m.peak.unwrap().groups, [55, 0, 110, 0, 0]);
        m.record(None);
        assert_eq!(m.peak.unwrap().total(), 165);
    }

    #[test]
    fn lite_resources_can_measure_self() {
        assert!(private_bytes(std::process::id()).unwrap() > 0);
        assert!(sample().unwrap().groups[0] > 0);
    }
}

/// Fail closed on enumeration failures. Desktop editions use ChatGPT.exe or
/// Codex.exe. The lowercase CLI may remain running for the current Lite session.
pub(crate) fn desktop_running() -> bool {
    use windows_sys::Win32::Foundation::{ERROR_NO_MORE_FILES, GetLastError};
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return true;
    }
    let snapshot = Handle(snapshot);
    let mut entry = PROCESSENTRY32W::default();
    entry.dwSize = std::mem::size_of_val(&entry) as u32;
    if unsafe { Process32FirstW(snapshot.0, &mut entry) } == 0 {
        return true;
    }
    loop {
        let end = entry
            .szExeFile
            .iter()
            .position(|&v| v == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
        if name.eq_ignore_ascii_case("ChatGPT.exe") {
            return true;
        }
        if name.eq_ignore_ascii_case("codex.exe") {
            let Some(h) = process(entry.th32ProcessID) else {
                return true;
            };
            let mut path = [0u16; 1024];
            let mut len = path.len() as u32;
            if unsafe { QueryFullProcessImageNameW(h.0, 0, path.as_mut_ptr(), &mut len) } == 0 {
                return true;
            }
            let path = String::from_utf16_lossy(&path[..len as usize])
                .replace('\\', "/")
                .to_lowercase();
            if !path.ends_with("/resources/codex.exe")
                && !path.contains("/bin/")
                && !path.contains("/vendor/")
            {
                return true;
            }
        }
        if unsafe { Process32NextW(snapshot.0, &mut entry) } == 0 {
            return unsafe { GetLastError() } != ERROR_NO_MORE_FILES;
        }
    }
}
