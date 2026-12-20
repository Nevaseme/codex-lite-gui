//! Thread-scoped realtime voice and transcript.

mod media;

use crate::*;
use ui::screens::thread::view::{VoiceCard, VoiceLine};

pub(crate) mod tasks;

#[derive(Clone, PartialEq, Debug)]
enum Status {
    Starting,
    Live,
    Failed(String),
    Closed(Option<String>),
}

struct Line {
    role: String,
    text: String,
    done: bool,
}

struct TaskLine {
    item: String,
    target: String,
    kind: tasks::Kind,
    body: String,
}

/// One row of the thread's voice card, in arrival order.
enum Entry {
    Speech(Line),
    Task(TaskLine),
}

pub(crate) struct VoiceChat {
    thread_id: String,
    status: Status,
    lines: Vec<Entry>,
    media: Option<media::Session>,
    request_sent: bool,
}

impl VoiceChat {
    fn new(thread_id: &str) -> Self {
        Self {
            thread_id: thread_id.to_owned(),
            status: Status::Starting,
            lines: Vec::new(),
            media: None,
            request_sent: false,
        }
    }

    fn is_live(&self) -> bool {
        matches!(self.status, Status::Starting | Status::Live)
    }

    /// Applies one `thread/realtime/*` notification of this session's thread.
    fn apply(&mut self, method: &str, params: &Value) {
        let role = params["role"].as_str().unwrap_or("assistant");
        match method {
            "thread/realtime/sdp" => {
                if let (Some(media), Some(sdp)) = (&self.media, params["sdp"].as_str()) {
                    media.answer(sdp);
                }
            }
            "thread/realtime/transcript/delta" => {
                let delta = params["delta"].as_str().unwrap_or_default();
                match self.lines.last_mut() {
                    Some(Entry::Speech(line)) if !line.done && line.role == role => {
                        line.text.push_str(delta)
                    }
                    _ => self.lines.push(Entry::Speech(Line {
                        role: role.to_owned(),
                        text: delta.to_owned(),
                        done: false,
                    })),
                }
            }
            "thread/realtime/transcript/done" => {
                let text = params["text"].as_str().unwrap_or_default();
                match self.lines.last_mut() {
                    Some(Entry::Speech(line)) if !line.done && line.role == role => {
                        line.text = text.to_owned();
                        line.done = true;
                    }
                    _ => self.lines.push(Entry::Speech(Line {
                        role: role.to_owned(),
                        text: text.to_owned(),
                        done: true,
                    })),
                }
            }
            "thread/realtime/error" => {
                let message = params["message"].as_str().unwrap_or("Voice chat failed");
                self.media.take();
                self.status = Status::Failed(message.to_owned());
            }
            // An error keeps its message; the close that follows it adds nothing.
            "thread/realtime/closed" if !matches!(self.status, Status::Failed(_)) => {
                self.media.take();
                self.status = Status::Closed(params["reason"].as_str().map(str::to_owned));
            }
            _ => {}
        }
    }

    /// Adds the delegated-task updates of one `item/completed`; returns whether any was new.
    /// Like Mini, a task's repeated item, creation or running update adds nothing.
    fn task_updates(&mut self, params: &Value) -> bool {
        let lines = &mut self.lines;
        let mut added = false;
        tasks::updates(&self.thread_id, params, |update| {
            let mut prior = lines.iter().rev().filter_map(|line| match line {
                Entry::Task(task) if task.target == update.target => Some(task),
                _ => None,
            });
            let repeat = prior.clone().any(|task| task.item == update.item)
                || prior.next().is_some_and(|task| {
                    task.kind == update.kind
                        && matches!(update.kind, tasks::Kind::Created | tasks::Kind::Running)
                });
            if repeat {
                return;
            }
            lines.push(Entry::Task(TaskLine {
                item: update.item.to_owned(),
                target: update.target.to_owned(),
                kind: update.kind,
                body: update.message.unwrap_or(update.kind.body()).to_owned(),
            }));
            added = true;
        });
        added
    }

    fn card(&self) -> VoiceCard {
        let status = match &self.status {
            Status::Starting => "Starting voice chat…".to_owned(),
            Status::Live => "Voice chat".to_owned(),
            Status::Failed(message) => format!("Voice chat failed: {message}"),
            Status::Closed(Some(reason)) => format!("Voice chat ended ({reason})"),
            Status::Closed(None) => "Voice chat ended".to_owned(),
        };
        VoiceCard {
            status: status.into(),
            live: self.is_live(),
            lines: self
                .lines
                .iter()
                .map(|line| match line {
                    Entry::Speech(line) => VoiceLine::Speech {
                        user: line.role == "user",
                        text: line.text.clone().into(),
                    },
                    Entry::Task(task) => VoiceLine::Task {
                        title: task.kind.title().into(),
                        body: task.body.clone().into(),
                    },
                })
                .collect(),
        }
    }
}

impl Root {
    /// Pushes the session state into the open thread view when it shows the session's thread.
    pub(crate) fn sync_voice(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.thread.clone() else {
            return;
        };
        let card = self
            .voice_chat
            .as_ref()
            .filter(|voice| voice.thread_id == view.read(cx).id())
            .map(VoiceChat::card);
        view.update(cx, |view, cx| view.set_voice(card, cx));
    }

    pub(crate) fn start_voice_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Route::Thread(id) = self.state.route.clone() else {
            self.toast(Toast::info("Open a conversation to start a voice chat"), cx);
            return;
        };
        if self.voice_chat.as_ref().is_some_and(VoiceChat::is_live) {
            return;
        }
        let mut voice = VoiceChat::new(&id);
        let (media, events) = match media::Session::start() {
            Ok(session) => session,
            Err(error) => {
                voice.status = Status::Failed(error.to_string());
                self.voice_chat = Some(voice);
                self.sync_voice(cx);
                return;
            }
        };
        let token = media.token();
        voice.media = Some(media);
        self.voice_chat = Some(voice);
        self.sync_voice(cx);
        let bridge = self.bridge.clone();
        let task = cx.spawn_in(window, async move |this, cx| -> Result<()> {
            let failure = loop {
                match events.recv().await {
                    Ok(media::Update::Offer(sdp)) => {
                        // History-only and idle-released chats have no live CLI thread.
                        // Re-check the media token below after the asynchronous resume.
                        let resume = this.update(cx, |this, _| {
                            cfg!(windows)
                                && this.host_id == "local"
                                && !this.bridge.is_acp()
                                && !this.loaded.contains(&id)
                                && this
                                    .voice_chat
                                    .as_ref()
                                    .and_then(|v| v.media.as_ref())
                                    .is_some_and(|m| m.matches(&token))
                        })?;
                        if let Err(error) = resume_if(resume, &bridge, &this, &id, cx).await {
                            break (format!("{error:#}"), false);
                        }
                        let active = this.update(cx, |this, _| {
                            let Some(voice) = this.voice_chat.as_mut().filter(|voice| {
                                voice
                                    .media
                                    .as_ref()
                                    .is_some_and(|media| media.matches(&token))
                            }) else {
                                return false;
                            };
                            voice.request_sent = true;
                            true
                        })?;
                        if !active {
                            return Ok(());
                        }
                        let params = json!({
                            "threadId": id,
                            "outputModality": "audio",
                            // App-server maps v3 to the AVAS quicksilver=v2 header.
                            "version": "v3",
                            "transport": { "type": "webrtc", "sdp": sdp },
                            "flushTranscriptTailOnSessionEnd": true,
                        });
                        if let Err(error) = bridge
                            .request::<_, Value>("thread/realtime/start", params)
                            .await
                        {
                            break (format!("{error:#}"), false);
                        }
                    }
                    Ok(media::Update::Connected) => {
                        this.update(cx, |this, cx| {
                            if let Some(voice) = this.voice_chat.as_mut().filter(|voice| {
                                voice
                                    .media
                                    .as_ref()
                                    .is_some_and(|media| media.matches(&token))
                            }) {
                                voice.status = Status::Live;
                                this.sync_voice(cx);
                            }
                        })?;
                    }
                    Ok(media::Update::Failed(error)) => break (error, true),
                    Err(_) => return Ok(()),
                }
            };
            let stop = this.update(cx, |this, cx| {
                let Some(voice) = this.voice_chat.as_mut().filter(|voice| {
                    voice
                        .media
                        .as_ref()
                        .is_some_and(|media| media.matches(&token))
                }) else {
                    return false;
                };
                voice.media.take();
                voice.status = Status::Failed(failure.0);
                let stop = voice.request_sent && failure.1;
                this.sync_voice(cx);
                stop
            })?;
            if stop {
                bridge
                    .request::<_, Value>("thread/realtime/stop", json!({ "threadId": id }))
                    .await?;
            }
            Ok(())
        });
        log_err(task, cx);
    }

    pub(crate) fn end_voice_chat(&mut self, cx: &mut Context<Self>) {
        let Some(voice) = self.voice_chat.take() else {
            return;
        };
        tasks::VoiceTasks::stop(cx);
        self.sync_voice(cx);
        if !voice.is_live() || !voice.request_sent {
            return;
        }
        let bridge = self.bridge.clone();
        let task = cx.spawn(async move |_, _| -> Result<()> {
            let params = json!({ "threadId": voice.thread_id });
            bridge
                .request::<_, Value>("thread/realtime/stop", params)
                .await?;
            Ok(())
        });
        log_err(task, cx);
    }

    /// While a session is live, typed text goes to it instead of starting a turn.
    pub(crate) fn voice_text(
        &mut self,
        thread_id: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .voice_chat
            .as_ref()
            .is_some_and(|voice| voice.is_live() && voice.thread_id == thread_id)
        {
            return false;
        }
        let bridge = self.bridge.clone();
        let params = json!({ "threadId": thread_id, "role": "user", "text": text });
        let task = cx.spawn(async move |_, _| -> Result<()> {
            bridge
                .request::<_, Value>("thread/realtime/appendText", params)
                .await?;
            Ok(())
        });
        log_err(task, cx);
        true
    }

    pub(crate) fn voice_event(&mut self, event: &Event, cx: &mut Context<Self>) {
        let Event::Notification { method, params } = event else {
            if matches!(event, Event::Closed) {
                tasks::VoiceTasks::stop(cx);
            }
            return;
        };
        if method == "item/completed" {
            if let Some(voice) = self
                .voice_chat
                .as_mut()
                .filter(|v| v.status == Status::Live)
            {
                tasks::VoiceTasks::apply(&voice.thread_id, params, cx);
                if voice.task_updates(params) {
                    self.sync_voice(cx);
                }
            }
            return;
        }
        if !method.starts_with("thread/realtime/") {
            return;
        }
        if let Some(voice) = self
            .voice_chat
            .as_mut()
            .filter(|voice| params["threadId"] == voice.thread_id.as_str())
        {
            voice.apply(method, params);
            match method.as_str() {
                "thread/realtime/started" => tasks::VoiceTasks::start(cx),
                "thread/realtime/error" | "thread/realtime/closed" => tasks::VoiceTasks::stop(cx),
                _ => {}
            }
            self.sync_voice(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deltas_grow_one_line_per_speaker_turn_and_done_replaces_it() {
        let mut voice = VoiceChat::new("t");
        voice.apply("thread/realtime/started", &json!({}));
        voice.apply(
            "thread/realtime/transcript/delta",
            &json!({"role": "user", "delta": "he"}),
        );
        voice.apply(
            "thread/realtime/transcript/delta",
            &json!({"role": "user", "delta": "llo"}),
        );
        voice.apply(
            "thread/realtime/transcript/delta",
            &json!({"role": "assistant", "delta": "hi"}),
        );
        voice.apply(
            "thread/realtime/transcript/done",
            &json!({"role": "assistant", "text": "hi there"}),
        );
        voice.apply(
            "thread/realtime/transcript/done",
            &json!({"role": "assistant", "text": "again"}),
        );
        let lines: Vec<_> = voice
            .lines
            .iter()
            .filter_map(|l| match l {
                Entry::Speech(l) => Some((l.role.as_str(), l.text.as_str(), l.done)),
                Entry::Task(_) => None,
            })
            .collect();
        assert_eq!(
            lines,
            [
                ("user", "hello", false),
                ("assistant", "hi there", true),
                ("assistant", "again", true)
            ]
        );
    }

    #[test]
    fn task_updates_join_the_transcript_once_each() {
        let mut voice = VoiceChat::new("voice");
        voice.apply(
            "thread/realtime/transcript/done",
            &json!({"role": "user", "text": "fix the build"}),
        );
        let call = |id: &str, tool: &str, states: Value| {
            json!({"threadId": "voice", "item": {
                "id": id, "type": "collabAgentToolCall", "tool": tool, "status": "completed",
                "senderThreadId": "voice", "receiverThreadIds": ["a", "b"],
                "prompt": "Fix the build", "agentsStates": states,
            }})
        };
        let running = json!({"a": {"status": "running"}, "b": {"status": "running"}});
        let added: Vec<_> = [
            call("spawn", "spawnAgent", json!({})),
            json!({"threadId": "voice", "item": {"id": "act", "type": "subAgentActivity",
                "agentThreadId": "a", "kind": "started"}}),
            call("wait-1", "wait", running.clone()),
            call("wait-2", "wait", running),
            call("wait-1", "wait", json!({})),
            call(
                "wait-3",
                "wait",
                json!({
                "a": {"status": "completed", "message": "Build fixed"},
                "b": {"status": "errored"}}),
            ),
        ]
        .iter()
        .map(|params| voice.task_updates(params))
        .collect();
        assert_eq!(added, [true, false, true, false, false, true]);
        let lines: Vec<_> = voice
            .card()
            .lines
            .into_iter()
            .map(|line| match line {
                VoiceLine::Speech { text, .. } => text.to_string(),
                VoiceLine::Task { title, body } => format!("{title}: {body}"),
            })
            .collect();
        assert_eq!(
            lines,
            [
                "fix the build",
                "Created task: Fix the build",
                "Created task: Fix the build",
                "Task update: Task is still working",
                "Task update: Task is still working",
                "Task returned: Build fixed",
                "Task update: Task failed",
            ]
        );
    }

    #[test]
    fn an_error_keeps_its_message_through_the_close() {
        let mut voice = VoiceChat::new("t");
        voice.apply("thread/realtime/error", &json!({"message": "boom"}));
        voice.apply("thread/realtime/closed", &json!({"reason": "error"}));
        assert_eq!(voice.status, Status::Failed("boom".into()));
        assert!(!voice.is_live());
        let mut voice = VoiceChat::new("t");
        voice.apply("thread/realtime/closed", &json!({"reason": "requested"}));
        assert_eq!(voice.status, Status::Closed(Some("requested".into())));
    }
}
