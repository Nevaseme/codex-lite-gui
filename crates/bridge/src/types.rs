//! v2 app-server types at `rust-v0.162.0-alpha.17.2`, only the fields the UI reads.
//! MCP calls retain unknown metadata; other unknown fields are ignored and unknown enum tags land in `Other`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResponse {
    pub user_agent: String,
    pub codex_home: String,
    pub platform_os: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedSubmission {
    pub id: String,
    pub input: Vec<Value>,
    pub client_user_message_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadQueueListResponse {
    pub data: Vec<QueuedSubmission>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    pub preview: String,
    pub name: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub model_provider: String,
    pub cwd: String,
    pub path: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub section: Option<ThreadSection>,
    pub status: ThreadStatus,
    pub git_info: Option<Value>,
    /// Server value of the model picker's Daybreak toggle (`thread/metadata/update`).
    #[serde(default)]
    pub daybreak_enabled: Option<bool>,
    /// The chat this one was forked from.
    #[serde(default)]
    pub forked_from_id: Option<String>,
    /// Filled only by `thread/read` with `includeTurns`, `thread/resume` and `thread/fork`.
    #[serde(default)]
    pub turns: Vec<Turn>,
    /// `thread/turns/list` cursor for the turns older than `turns`; `None` when all are loaded.
    #[serde(skip)]
    pub older_cursor: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ThreadSection {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ThreadStatus {
    NotLoaded,
    Idle,
    SystemError,
    Active,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub id: String,
    pub items: Vec<ThreadItem>,
    pub status: TurnStatus,
    pub error: Option<TurnError>,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
    pub duration_ms: Option<i64>,
    /// A review's running sub-turn (`turn/started` with another `rootTurnId`): the id that
    /// `turn/interrupt` expects while `id` stays the review turn its items and completion name.
    #[serde(skip)]
    pub interrupt_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnStatus {
    Completed,
    Interrupted,
    Failed,
    InProgress,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnError {
    pub message: String,
    pub codex_error_info: Option<Value>,
    pub additional_details: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ThreadItem {
    UserMessage {
        id: String,
        content: Vec<UserInput>,
    },
    AgentMessage {
        id: String,
        text: String,
        #[serde(default)]
        phase: Option<String>,
        #[serde(default)]
        memory_citation: Option<MemoryCitation>,
    },
    Plan {
        id: String,
        text: String,
    },
    Reasoning {
        id: String,
        summary: Vec<String>,
        content: Vec<String>,
    },
    CommandExecution {
        id: String,
        command: String,
        cwd: String,
        /// `inProgress` | `completed` | `failed` | `declined`
        status: String,
        aggregated_output: Option<crate::CommandOutput>,
        exit_code: Option<i32>,
        duration_ms: Option<i64>,
        /// The server's parse of `command`: `read` / `search` / `list_files` actions name the
        /// file (`Read math.py`); anything else is `unknown`.
        #[serde(default)]
        command_actions: Vec<CommandAction>,
    },
    FileChange {
        id: String,
        changes: Vec<FileUpdateChange>,
        /// `inProgress` | `completed` | `failed` | `declined`
        status: String,
    },
    McpToolCall {
        id: String,
        server: String,
        tool: String,
        status: String,
        #[serde(default)]
        arguments: Box<Value>,
        result: Option<Value>,
        error: Option<Value>,
        duration_ms: Option<i64>,
        #[serde(default)]
        progress: Vec<Value>,
        #[serde(flatten)]
        metadata: serde_json::Map<String, Value>,
    },
    /// A generated image: `savedPath` is the PNG on disk, else `result` holds it as base64.
    ImageGeneration {
        id: String,
        /// `inProgress` | `completed` | `failed`
        status: String,
        #[serde(default)]
        revised_prompt: Option<String>,
        #[serde(default)]
        result: Option<String>,
        #[serde(default)]
        saved_path: Option<String>,
        /// `{"type": "usageLimitExceeded", "resetsAt"?}`
        #[serde(default)]
        failure: Option<Value>,
    },
    /// A call to a client tool the thread was started with (`dynamicTools`).
    DynamicToolCall {
        id: String,
        tool: String,
        /// `inProgress` | `completed` | `failed`
        status: String,
    },
    /// A prompt a hook injected into the turn.
    HookPrompt {
        id: String,
        #[serde(default)]
        fragments: Vec<HookPromptFragment>,
    },
    ContextCompaction {
        id: String,
    },
    WebSearch {
        id: String,
        #[serde(default)]
        query: String,
        #[serde(default)]
        action: Option<WebSearchAction>,
    },
    /// A subagent tool call: `spawnAgent`, `sendInput`, `wait`, `resumeAgent`, `closeAgent`, ...
    CollabAgentToolCall {
        id: String,
        tool: String,
        /// `inProgress` | `completed` | `failed` | `interrupted`
        status: String,
        #[serde(default)]
        receiver_thread_ids: Vec<String>,
        #[serde(default)]
        prompt: Option<String>,
        /// Last known state of each receiver, by thread id.
        #[serde(default)]
        agents_states: std::collections::BTreeMap<String, CollabAgentState>,
        /// The model of a `spawnAgent` call.
        #[serde(default)]
        model: Option<String>,
    },
    ImageView {
        id: String,
        path: String,
    },
    /// `/review` began: `review` names what is reviewed.
    EnteredReviewMode {
        id: String,
        review: String,
    },
    /// `/review` finished: `review` is the review text.
    ExitedReviewMode {
        id: String,
        review: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookPromptFragment {
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MemoryCitation {
    pub entries: Vec<MemoryCitationEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCitationEntry {
    pub path: String,
    pub line_start: u32,
    pub line_end: u32,
    pub note: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WebSearchAction {
    Search {
        query: Option<String>,
        queries: Option<Vec<String>>,
    },
    OpenPage {
        url: Option<String>,
    },
    FindInPage {
        url: Option<String>,
        pattern: Option<String>,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CollabAgentState {
    /// `pendingInit` | `running` | `interrupted` | `completed` | `errored` | `shutdown` |
    /// `notFound`
    pub status: String,
    pub message: Option<String>,
}

/// One part of a user message. Every variant but `Other` serializes back to its `turn/start`
/// input, so an edited message resends its attachments.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UserInput {
    Text {
        text: String,
    },
    /// A remote or `data:` URL image; `url` is absent for an uploaded `fileId` image.
    Image {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file_id: Option<String>,
    },
    LocalImage {
        path: String,
    },
    Mention {
        name: String,
        path: String,
    },
    Skill {
        name: String,
        path: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FileUpdateChange {
    pub path: String,
    /// `{"type": "add" | "delete" | "update", "move_path"?}`
    pub kind: Value,
    pub diff: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandAction {
    /// `read` | `search` | `list_files` | `format` | `lint` | `noop` | `test` | `unknown`
    #[serde(rename = "type")]
    pub kind: String,
    pub command: String,
    /// File name of a `read`.
    pub name: Option<String>,
    /// Path of a `read` (as the command names it, maybe relative to the item's `cwd`), or the
    /// directory of a `search` / `list_files`.
    pub path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadStartResponse {
    pub thread: Thread,
    pub model: String,
    pub cwd: String,
    pub reasoning_effort: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TurnStartResponse {
    pub turn: Turn,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadListResponse {
    pub data: Vec<Thread>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ThreadReadResponse {
    pub thread: Thread,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelListResponse {
    pub data: Vec<Model>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub model: String,
    pub display_name: String,
    pub description: String,
    pub hidden: bool,
    pub default_reasoning_effort: String,
    pub supported_reasoning_efforts: Vec<Value>,
    pub is_default: bool,
    /// `inputModalities`; absent means the server default, text and image.
    #[serde(default)]
    pub input_modalities: Option<Vec<String>>,
    /// `availableAccessPrograms.cyber`, e.g. `standard`, `daybreakBlue`, `daybreakRed`.
    #[serde(default)]
    pub available_access_programs: Option<AccessPrograms>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AccessPrograms {
    #[serde(default)]
    pub cyber: Vec<String>,
}

impl Model {
    /// Whether the account may turn Daybreak on for this model.
    pub fn daybreak_available(&self) -> bool {
        self.available_access_programs
            .as_ref()
            .is_some_and(|p| p.cyber.iter().any(|c| c.starts_with("daybreak")))
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConfigReadResponse {
    /// Effective `config.toml` as JSON (`model`, `model_reasoning_effort`, ...).
    pub config: Value,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountReadResponse {
    pub account: Option<Account>,
    pub requires_openai_auth: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Account {
    ApiKey,
    Chatgpt {
        email: Option<String>,
        plan_type: String,
    },
    #[serde(other)]
    Other,
}

// Notifications, by method.

/// `thread/started`
#[derive(Debug, Clone, Deserialize)]
pub struct ThreadStartedNotification {
    pub thread: Thread,
}

/// `turn/started`, `turn/completed`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnNotification {
    pub thread_id: String,
    pub turn: Turn,
}

/// `hook/started`, `hook/completed`: one hook run of a turn.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookNotification {
    pub turn_id: String,
    pub run: HookRun,
}

/// The app-server's `HookRunSummary`, the fields the turn's `Hook stats` reads.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookRun {
    pub id: String,
    pub event_name: String,
    #[serde(default)]
    pub source: Option<String>,
    /// `running`, `completed`, `blocked`, `failed` or `stopped`.
    pub status: String,
    #[serde(default)]
    pub status_message: Option<String>,
    #[serde(default)]
    pub entries: Vec<HookOutputEntry>,
    #[serde(default)]
    pub completed_at: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HookOutputEntry {
    /// `warning`, `stop`, `feedback`, `context` or `error`.
    pub kind: String,
    pub text: String,
}

/// `item/started`, `item/completed`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemNotification {
    pub thread_id: String,
    pub turn_id: String,
    pub item: ThreadItem,
}

/// `item/agentMessage/delta`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMessageDeltaNotification {
    pub thread_id: String,
    pub turn_id: String,
    pub item_id: String,
    pub delta: String,
}

/// `turn/diff/updated`: the turn's aggregated unified diff.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnDiffUpdatedNotification {
    pub thread_id: String,
    pub turn_id: String,
    pub diff: String,
}

/// `error`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorNotification {
    pub thread_id: String,
    pub turn_id: String,
    pub error: TurnError,
    pub will_retry: bool,
}

// Server requests. Answer with `bridge.respond(id, json!({ "decision": ApprovalDecision::Accept }))`.

/// `item/commandExecution/requestApproval`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandApprovalRequest {
    pub thread_id: String,
    pub turn_id: String,
    pub item_id: String,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub reason: Option<String>,
    #[serde(default)]
    pub kind: String,
    pub available_decisions: Option<Vec<Value>>,
    /// The command prefix a session-wide approval would cover; the original offers
    /// `Allow similar commands` only with it.
    pub proposed_execpolicy_amendment: Option<Value>,
}

/// `item/fileChange/requestApproval`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeApprovalRequest {
    pub thread_id: String,
    pub turn_id: String,
    pub item_id: String,
    pub reason: Option<String>,
    pub grant_root: Option<String>,
}

/// `item/permissions/requestApproval`
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionsApprovalRequest {
    pub thread_id: String,
    pub turn_id: String,
    pub item_id: String,
    pub reason: Option<String>,
    pub permissions: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalDecision {
    Accept,
    AcceptForSession,
    Decline,
    Cancel,
}
