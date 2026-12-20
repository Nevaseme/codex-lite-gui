//! Bounded, short-lived observations. A captioner sees public screen data only.
//! It cannot name targets, mint state IDs or authorize actions.
use super::Target;
use anyhow::{Context as _, Result, ensure};
use std::{
    fmt::Write,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(30);
static SERIAL: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub role: &'static str,
    pub name: String,
    pub bounds: [i32; 4],
    pub enabled: bool,
    pub status: &'static str,
}
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Control {
    pub node: Node,
    // Never forwarded to the model. Distinguishes otherwise identical controls.
    pub identity: String,
    pub actionable: bool,
    // Preserve the provider's exact value for revalidation. Reports round it for display.
    pub scroll_percent: Option<u64>,
}
pub trait LocalAnnotator: Send + Sync {
    /// Called off the UI thread. Return (one-based row, short description).
    fn describe(&self, nodes: &[&Node]) -> Result<Vec<(usize, String)>>;
}

pub(crate) enum Operation {
    Act,
    ActAndCheck,
    Fill(String),
    FillAndCheck(String),
    ScrollUp,
    ScrollDown,
}

impl Operation {
    pub fn check_after(&self) -> bool {
        matches!(self, Self::ActAndCheck | Self::FillAndCheck(_) | Self::ScrollUp | Self::ScrollDown)
    }
}

#[derive(Debug)]
pub(crate) struct Scene {
    id: u64,
    born: Instant,
    pub(super) target: Target,
    pub(super) rows: Vec<Control>,
    pub(super) partial: bool,
    hints: Vec<(usize, String)>,
}
impl Scene {
    pub(super) fn new(target: Target, rows: Vec<Control>, partial: bool) -> Self {
        Self {
            id: SERIAL.fetch_add(1, Ordering::Relaxed),
            born: Instant::now(),
            target,
            rows,
            partial,
            hints: vec![],
        }
    }
    pub fn window(&self) -> &Target {
        &self.target
    }
    pub fn token(&self) -> String {
        format!("s{}", self.id)
    }
    pub fn fresh(&self) -> Result<()> {
        ensure!(self.born.elapsed() < TTL, "State expired. Inspect again.");
        Ok(())
    }
    pub fn action(&self, index: usize, op: &Operation) -> Result<(&'static str, &Node)> {
        self.fresh()?;
        let c = self
            .rows
            .get(index.checked_sub(1).context("Bad ref")?)
            .context("Unknown ref")?;
        ensure!(c.actionable && c.node.enabled, "Read-only control");
        let verb = match (c.node.role, op) {
            ("button" | "menu" | "link", Operation::Act | Operation::ActAndCheck) => "実行",
            ("checkbox", Operation::Act | Operation::ActAndCheck) => "切り替え",
            ("tab" | "radio" | "item", Operation::Act | Operation::ActAndCheck) => "選択",
            ("edit", Operation::Fill(_) | Operation::FillAndCheck(_)) => "入力内容の置換",
            ("scroll", Operation::ScrollUp) => {
                ensure!(
                    c.scroll_percent.map(f64::from_bits) != Some(0.0),
                    "Already at top."
                );
                "上に1ページスクロール"
            }
            ("scroll", Operation::ScrollDown) => {
                ensure!(
                    c.scroll_percent.map(f64::from_bits) != Some(100.0),
                    "Already at bottom."
                );
                "下に1ページスクロール"
            }
            _ => anyhow::bail!(
                "Wrong operation for this ref. Use fill for edits or scroll for scroll regions."
            ),
        };
        Ok((verb, &c.node))
    }
    pub(super) fn validate(&self, target: &Target, rows: &[Control], partial: bool) -> Result<()> {
        self.fresh()?;
        ensure!(
            self.target == *target && self.rows == rows && partial == self.partial,
            "Changed screen. No input sent. Inspect again."
        );
        Ok(())
    }
    pub(crate) fn annotate(&mut self, model: Option<&dyn LocalAnnotator>, before: Option<&Self>) {
        let Some(model) = model else { return };
        if let Some(b) = before.filter(|b| b.target == self.target && b.rows == self.rows) {
            self.hints.clone_from(&b.hints);
            return;
        }
        let nodes: Vec<_> = self.rows.iter().map(|r| &r.node).collect();
        if let Ok(hints) = model.describe(&nodes) {
            for (i, hint) in hints.into_iter().take(8) {
                if i > 0
                    && i <= nodes.len()
                    && !hint.trim().is_empty()
                    && super::short(&hint, 48) == hint
                    && !self.hints.iter().any(|(n, _)| *n == i)
                {
                    self.hints.push((i, hint));
                }
            }
        }
    }
    fn hint(&self, n: usize) -> Option<&str> {
        self.hints
            .iter()
            .find(|(i, _)| *i == n)
            .map(|(_, s)| s.as_str())
    }
    fn render(&self, before: Option<&Self>, only: Option<usize>) -> String {
        let mut out = format!("state {}", self.token());
        if let Some(b) = before {
            let _ = write!(out, " vs {}", b.token());
        }
        if self.partial {
            out.push_str(" partial");
        }
        let mut count = 0;
        for (i, c) in self.rows.iter().enumerate() {
            let n = i + 1;
            if only.is_some_and(|v| v != n)
                || before.is_some_and(|b| b.rows.get(i) == Some(c) && b.hint(n) == self.hint(n))
            {
                continue;
            }
            let Node {
                role,
                name,
                bounds: [x, y, _, _],
                enabled,
                status,
            } = &c.node;
            let flag = if !enabled {
                " disabled"
            } else if !c.actionable && !matches!(*role, "text" | "status") {
                " read-only"
            } else {
                ""
            };
            let _ = write!(out, "\n#{n} {role}{status}{flag}");
            if let Some(bits) = c.scroll_percent {
                let _ = write!(out, " {:.0}%", f64::from_bits(bits));
            }
            let _ = write!(out, " ({x},{y}) {name}");
            if let Some(h) = self.hint(n) {
                let _ = write!(out, " [local: {h}]");
            }
            count += 1;
        }
        if let Some(b) = before {
            if b.rows.len() > self.rows.len() {
                let _ = write!(out, "\nremoved #{}..#{}", self.rows.len() + 1, b.rows.len());
            } else if count == 0 && b.partial == self.partial {
                out.push_str(" unchanged");
            }
        }
        out
    }
    pub fn report(&self, before: Option<&Self>) -> String {
        if let Some(b) = before.filter(|b| b.target == self.target) {
            let changes = self.render(Some(b), None);
            if changes.ends_with(" unchanged") || changes.lines().count() <= self.rows.len() {
                return changes;
            }
        }
        self.render(None, None)
    }
    pub fn recall(&self, n: usize) -> Result<String> {
        self.fresh()?;
        ensure!(n > 0 && n <= self.rows.len(), "Unknown ref");
        Ok(self.render(None, Some(n)))
    }
}

// One in-memory observation per viewer, with no history on disk.
#[derive(Default)]
pub(crate) struct Cache(Option<(String, Arc<Scene>)>, bool);
impl Cache {
    pub fn save(&mut self, thread: String, scene: Scene) {
        self.0 = Some((thread, Arc::new(scene)));
        self.1 = false;
    }
    pub fn lookup(&self, thread: &str, id: &str) -> Result<Arc<Scene>> {
        let (_, scene) = self
            .0
            .as_ref()
            .filter(|(owner, s)| owner == thread && s.token() == id)
            .context("Unknown state. Inspect again.")?;
        scene.fresh()?;
        Ok(scene.clone())
    }
    pub fn consume(&mut self, thread: &str, id: &str) -> Result<()> {
        self.lookup(thread, id)?;
        ensure!(!self.1, "State already used. Refresh via changes.");
        self.1 = true;
        Ok(())
    }
    pub fn clear(&mut self) {
        self.0 = None;
    }
}
