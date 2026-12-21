//! Idle release only affects the subscription created by this Lite backend.
//! Never archive, terminate tools or replace the app-server to recover memory.
use crate::{mobile::Rpc, relay::Shared};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Check {
    pub thread: String,
    pub ticket: u64,
    pub manual: Option<(usize, Value)>,
}

pub struct Idle {
    delay: Duration,
    // A true value means the pending start displaced a local release timer.
    user_turns: HashMap<String, bool>,
    realtime: HashSet<String>,
    released: HashSet<String>,
    schedule: HashMap<String, Instant>,
    pending: Option<Check>,
    supervisor: Option<std::sync::mpsc::SyncSender<()>>,
    next: u64,
}
impl Default for Idle {
    fn default() -> Self {
        let seconds = std::env::var("CODEX_LITE_IDLE_SECONDS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(120);
        Self {
            delay: Duration::from_secs(seconds.min(86400)),
            user_turns: HashMap::new(),
            realtime: HashSet::new(),
            released: HashSet::new(),
            schedule: HashMap::new(),
            pending: None,
            supervisor: None,
            next: 0,
        }
    }
}

impl Idle {
    /// Activity never carries the draft. It renews just the local idle deadline.
    pub fn editing(&mut self, id: &str) {
        if self.delay.is_zero() || !crate::mobile::valid_thread_id(id)
            || self.user_turns.contains_key(id) || self.realtime.contains(id) {
            return;
        }
        self.invalidate(id);
        self.schedule_at(id, Instant::now() + self.delay);
    }

    pub fn observe(&mut self, method: &str, id: &str) {
        if !crate::mobile::valid_thread_id(id) {
            return;
        }
        match method {
            "turn/start" => {
                let scheduled = self.schedule.contains_key(id)
                    || self.pending.as_ref().is_some_and(|c| c.thread == id && c.ticket != 0);
                self.user_turns.entry(id.into()).or_insert(scheduled);
            }
            "thread/realtime/start" => {
                self.realtime.insert(id.into());
            }
            "thread/realtime/stop" => {
                self.realtime.remove(id);
            }
            "thread/resume"
            | "thread/queue/add"
            | "thread/queue/start"
            | "thread/queue/update"
            | "thread/compact/start"
            | "thread/goal/set"
            | "thread/settings/update"
            | "thread/shellCommand"
            | "thread/backgroundTerminals/terminate"
            | "mcpServer/tool/call"
            | "thread/unsubscribe"
            | "thread/archive"
            | "thread/delete"
            | "thread/fork"
            | "turn/steer" => {}
            _ => return,
        }
        self.schedule.remove(id);
        self.invalidate(id);
    }
    fn invalidate(&mut self, id: &str) {
        self.released.remove(id);
        if let Some(check) = self.pending.as_mut().filter(|c| c.thread == id) {
            check.ticket = 0;
        }
    }
    pub fn started(&mut self, id: &str) {
        self.schedule.remove(id);
        self.invalidate(id);
    }
    pub fn closed(&mut self, id: &str) {
        self.user_turns.remove(id);
        self.realtime.remove(id);
        self.started(id);
    }
    pub fn rejected(&mut self, id: &str) {
        if self.user_turns.remove(id) == Some(true) {
            self.editing(id);
        }
    }
    pub fn completed(&mut self, id: &str) {
        if self.user_turns.remove(id).is_some() && !self.delay.is_zero() && !self.realtime.contains(id) {
            self.schedule_at(id, Instant::now() + self.delay);
        }
    }
    pub fn known_released(&self, ids: &[String]) -> bool {
        ids.iter().all(|id| self.released.contains(id))
    }
    pub fn drained(&self)->bool {
        self.user_turns.is_empty() && self.realtime.is_empty() && self.schedule.is_empty() && self.pending.is_none()
    }
    pub fn supervise(&mut self, sender: std::sync::mpsc::SyncSender<()>) {
        self.supervisor = Some(sender);
    }
    pub fn wake(&self) {
        // One signal suffices. Recompute all deadlines while holding the hub lock.
        if let Some(wake) = &self.supervisor {
            let _ = wake.try_send(());
        }
    }
    pub fn sleep_for(&self) -> Option<Duration> {
        if self.pending.is_some() {
            return None;
        }
        let due = self.schedule.values().min()?;
        // Retry only an expired but busy deadline. Never spin on a connected remote peer.
        let wait = due.saturating_duration_since(Instant::now());
        Some(if wait.is_zero() { Duration::from_secs(2) } else { wait })
    }
    fn schedule_at(&mut self, id: &str, due: Instant) {
        let previous = self.schedule.insert(id.into(), due);
        // Repeated keystrokes can postpone an existing timer without waking the supervisor.
        if previous.is_none_or(|old| due < old) {
            self.wake();
        }
    }
    #[cfg(test)]
    pub(crate) fn expire_for_test(&mut self, id: &str) {
        self.schedule_at(id, Instant::now());
    }
    #[cfg(test)]
    pub(crate) fn scheduled_for_test(&self, id: &str) -> bool {
        self.schedule.contains_key(id)
    }
    #[cfg(test)]
    pub fn due(&mut self) -> Option<Check> {
        self.due_unless(|_| false)
    }
    pub fn due_unless(&mut self, active: impl Fn(&str) -> bool) -> Option<Check> {
        if self.pending.is_some() || self.schedule.is_empty() {
            return None;
        }
        let now = Instant::now();
        let (id, due) = self.schedule.iter()
            .filter(|(id, _)| !active(id))
            .min_by_key(|(_, due)| **due)?;
        if now < *due {
            return None;
        }
        let id = id.clone();
        self.begin(id, None)
    }
    pub fn begin(&mut self, thread: String, manual: Option<(usize, Value)>) -> Option<Check> {
        if self.pending.is_some()
            || !crate::mobile::valid_thread_id(&thread)
            || self.realtime.contains(&thread)
        {
            return None;
        }
        self.schedule.remove(&thread);
        self.next += 1;
        let check = Check {
            thread,
            ticket: self.next,
            manual,
        };
        self.pending = Some(check.clone());
        Some(check)
    }
    pub fn current(&self, thread: &str, ticket: u64) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|c| ticket != 0 && c.ticket == ticket && c.thread == thread)
    }
    pub fn finish(&mut self, c: &Check, ok: bool) -> bool {
        let valid = self.current(&c.thread, c.ticket);
        self.pending = None;
        self.wake();
        if valid && !ok && c.manual.is_none() {
            self.schedule_at(
                &c.thread,
                Instant::now() + self.delay.max(Duration::from_secs(120)),
            );
        }
        if ok && valid {
            self.released.insert(c.thread.clone());
        }
        ok && valid
    }
}
fn plain_idle(thread: &Value, id: &str) -> bool {
    thread["id"] == id
        && thread["ephemeral"] == false
        && thread["status"]["type"] == "idle"
        && (thread["threadSource"].is_null() || thread["threadSource"]=="user")
        && thread["attachedToThreadId"].is_null()
        && thread["parentThreadId"].is_null()
        && thread["agentRole"].is_null()
}
fn empty(page: &Value) -> bool {
    page["data"].as_array().is_some_and(Vec::is_empty)
        && page.get("nextCursor").is_some_and(Value::is_null)
}
fn quiet(rpc: &mut Rpc, id: &str) -> io::Result<bool> {
    let state = rpc.call("thread/read", json!({"threadId":id,"includeTurns":false}))?;
    if !plain_idle(&state["thread"], id) {
        return Ok(false);
    }
    let goal = rpc.call("thread/goal/get", json!({"threadId":id}))?;
    if !goal.get("goal").is_some_and(Value::is_null) && goal["goal"]["status"] != "complete" {
        return Ok(false);
    }
    for method in ["thread/backgroundTerminals/list", "thread/queue/list"] {
        if !empty(&rpc.call(method, json!({"threadId":id,"limit":1}))?) {
            return Ok(false);
        }
    }
    Ok(true)
}

// CLI 0.179 can keep an unsubscribed thread resident. Check the actual
// workload again and only accept IDs with a confirmed local release.
pub fn sleep_candidates(rpc:&mut Rpc)->io::Result<Vec<String>>{
    let page=rpc.call("thread/loaded/list",json!({"limit":64}))?;
    let unknown=||io::Error::other("unknown or active session");
    if !page.get("nextCursor").is_some_and(Value::is_null){return Err(unknown())}
    let ids:Vec<String>=serde_json::from_value(page["data"].clone()).map_err(|_|unknown())?;
    let start=Instant::now();
    for id in &ids {
        if !crate::mobile::valid_thread_id(id) || start.elapsed()>Duration::from_millis(1000) || !quiet(rpc,id)? {
            return Err(unknown())
        }
    }
    if rpc.call("remoteControl/status/read",json!({}))?["status"]!="disabled" || start.elapsed()>Duration::from_secs(2){return Err(unknown())}
    Ok(ids)
}
fn can_unsubscribe(rpc:&mut Rpc,c:&Check)->io::Result<bool>{
    let id=&c.thread;
    if !quiet(rpc,id)? || rpc.call("remoteControl/status/read", json!({}))?["status"] != "disabled" {
        return Ok(false);
    }
    let released = rpc.call(
        "lite/checkedUnsubscribe",
        json!({"threadId":id,"ticket":c.ticket}),
    )?;
    Ok(matches!(
        released["status"].as_str(),
        Some("unsubscribed" | "notLoaded" | "notSubscribed")
    ))
}
pub fn check(h: Shared, c: Check) {
    std::thread::spawn(move || {
        let released = Rpc::open()
            .and_then(|mut rpc| can_unsubscribe(&mut rpc, &c))
            .unwrap_or(false);
        h.lock().unwrap().finish_release(c, released)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "00000000-0000-0000-0000-000000000000";
    #[test]
    fn drafting_without_sending_is_releasable_but_never_during_work() {
        let mut s = Idle { delay: Duration::from_secs(60), ..Idle::default() };
        s.editing(ID);
        assert!(s.schedule.contains_key(ID));
        s.schedule_at(ID, Instant::now());
        s.editing(ID);
        assert!(s.due().is_none());
        s.observe("turn/start",ID);
        s.editing(ID);
        assert!(s.schedule.is_empty());
        s.completed(ID);
        assert!(s.schedule.contains_key(ID));
        s.observe("thread/realtime/start", ID);
        s.editing(ID);
        assert!(s.schedule.is_empty());
        s.closed(ID);
        s.editing("bad!");
        assert!(s.schedule.is_empty());
    }
    #[test]
    fn intervening_work_revokes_idle_ticket() {
        for method in [
            "turn/start",
            "thread/resume",
            "thread/queue/add",
            "thread/realtime/start",
            "mcpServer/tool/call",
        ] {
            let mut s = Idle::default();
            let a = s.begin(ID.into(), None).unwrap();
            s.observe(method, ID);
            assert!(!s.current(ID, a.ticket));
            assert!(!s.finish(&a, true));
        }
    }
    #[test]
    fn only_local_completed_turns_are_scheduled() {
        let mut s = Idle {
            delay: Duration::from_secs(1),
            ..Default::default()
        };
        s.completed(ID);
        assert!(s.schedule.is_empty());
        s.observe("turn/start", ID);
        s.started(ID);
        s.completed(ID);
        assert!(s.due().is_none());
        s.schedule_at(ID, Instant::now());
        let c = s.due().unwrap();
        assert!(s.current(ID, c.ticket));
        assert!(s.finish(&c, true));
        assert!(s.schedule.is_empty());
    }
    #[test]
    fn active_target_does_not_starve_other_due_timers() {
        let mut s = Idle::default();
        let other = "00000000-0000-0000-0000-000000000001";
        s.expire_for_test(ID);
        s.expire_for_test(other);
        let check = s.due_unless(|id| id == ID).unwrap();
        assert_eq!(check.thread, other);
        assert!(s.finish(&check, true));
        assert!(s.due_unless(|_| true).is_none());
        assert_eq!(s.due().unwrap().thread, ID);
    }

    #[test]
    fn rejected_start_without_a_local_timer_never_unsubscribes_a_foreign_thread() {
        let mut s = Idle::default();
        s.observe("turn/start", ID);
        s.rejected(ID);
        assert!(s.schedule.is_empty());
        assert!(!s.user_turns.contains_key(ID));
        s.editing(ID);
        s.observe("turn/start", ID);
        s.closed(ID);
        s.rejected(ID);
        assert!(s.schedule.is_empty());
    }

    #[test]
    fn no_lost_wakeup_on_signal_before_wait_or_overlapping_edits() {
        let mut s = Idle::default();
        let (tx,rx) = std::sync::mpsc::sync_channel(1);
        s.supervise(tx);
        s.editing(ID);
        s.editing(ID);
        rx.try_recv().unwrap();
        s.editing(ID);
        assert!(rx.try_recv().is_err());
        s.expire_for_test(ID);
        rx.try_recv().unwrap();
        assert!(s.sleep_for().unwrap() >= Duration::from_secs(1));
        let check = s.due().unwrap();
        assert!(s.finish(&check,true));
        rx.try_recv().unwrap();
    }

    #[test]
    fn sleep_until_next_unblocked_release() {
        let mut s = Idle::default();
        assert_eq!(s.sleep_for(), None);
        s.schedule_at(ID, Instant::now() + Duration::from_secs(90));
        assert!(s.sleep_for().unwrap() >= Duration::from_secs(89));
        s.schedule_at(ID, Instant::now());
        let c = s.due().unwrap();
        assert_eq!(s.sleep_for(),None);
        assert!(s.finish(&c, true));
        assert_eq!(s.sleep_for(),None);
        s.editing(ID);
        s.closed(ID);
        assert_eq!(s.sleep_for(),None);
    }

    #[test]
    fn cancelled_deadline_cannot_hide_an_earlier_new_chat() {
        let mut s = Idle::default();
        let other = "00000000-0000-0000-0000-000000000001";
        s.schedule_at(ID, Instant::now() + Duration::from_secs(120));
        assert!(s.due().is_none());
        s.schedule_at(other, Instant::now());
        let c = s.due().unwrap();
        assert_eq!(c.thread, other);
        s.closed(other);
        assert!(!s.finish(&c, true));
        assert!(s.due().is_none());
        assert_eq!(s.schedule.len(), 1);
    }
    #[test]
    fn sleep_accepts_only_confirmed_releases_until_new_activity() {
        let mut idle = Idle::default();
        let ids = [ID.to_owned()];
        assert!(!idle.known_released(&ids));
        let check=idle.begin(ID.into(),None).unwrap();
        assert!(idle.finish(&check,true));
        assert!(idle.drained() && idle.known_released(&ids));
        idle.observe("thread/resume", ID);
        assert!(!idle.known_released(&ids));
    }
    #[test]
    fn keep_incomplete_state_goals_queues_and_transient_threads() {
        assert!(!empty(&json!({"data":[{}]})));
        assert!(!empty(&json!({})));
        assert!(!empty(&json!({"data":[],"nextCursor":"next"})));
        assert!(empty(&json!({"data":[],"nextCursor":null})));
        let mut t = json!({"id":ID,"status":{"type":"idle"},"ephemeral":false});
        assert!(plain_idle(&t, ID));
        t["threadSource"] = json!("automation");
        assert!(!plain_idle(&t, ID));
        t["threadSource"] = Value::Null;
        t["ephemeral"] = true.into();
        assert!(!plain_idle(&t, ID));
    }
}
