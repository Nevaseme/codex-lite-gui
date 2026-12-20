//! Conditional edits to an already-open document. No Office process at startup.
use crate::{
    Root, host_settings,
    windows_tools::{Target, generation, policy},
};
use anyhow::{Context as _, Result, bail, ensure};
use base64::Engine as _;
use bridge::types::{ThreadItem, UserInput};
use gpui::{App, BorrowAppContext as _, Context, PromptLevel};
use serde_json::{Value, json};
use std::{
    io::Write as _,
    process::Stdio,
    time::{Duration, Instant},
};

const FIELDS: [&str; 6] = ["window", "app", "document", "target", "before", "after"];
pub(super) fn tool() -> Value {
    let props: serde_json::Map<_, _> = FIELDS
        .iter()
        .map(|s| ((*s).to_owned(), json!({"type":"string"})))
        .collect();
    json!({"type":"function","name":"office_edit","deferLoading":true,
        "description":"Edit one plain value in an open document on explicit request. window from list_windows, app Excel/Word/PowerPoint, document exact FullName, target Sheet!A1 (active sheet, number or text-formatted cell), paragraph:2 or slide:1:shape:3 (shape ID). Exact before and after, one line. No save. Never retry a refusal or uncertain outcome.",
        "inputSchema":{"type":"object","properties":props,"required":FIELDS,"additionalProperties":false}})
}

struct Edit {
    target: Target,
    args: Value,
}
impl Edit {
    fn parse(args: &Value) -> Result<Self> {
        ensure!(
            args.as_object().is_some_and(|o| o.len() == FIELDS.len()),
            "Invalid fields"
        );
        for k in FIELDS {
            let v = args[k].as_str().context("Missing field")?;
            ensure!(
                (k == "before" || !v.trim().is_empty())
                    && v.len() <= 1024
                    && v.chars().count() <= 512
                    && !v.chars().any(|c| c.is_control()
                        || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
                "Invalid text"
            );
        }
        ensure!(
            matches!(args["app"].as_str(), Some("Excel" | "Word" | "PowerPoint"))
                && args["before"] != args["after"],
            "Invalid edit"
        );
        let target = Target::find(args["window"].as_str().unwrap())?;
        Ok(Self {
            target,
            args: args.clone(),
        })
    }
    fn recognized(&self, root: &Root, cx: &App) -> bool {
        // No model-provided authorization flag. Only a literal directive in the
        // active user's entire message, including the exact window and values.
        let Some(turn) = root.thread.as_ref().and_then(|v| v.read(cx).turns().last()) else {
            return false;
        };
        let mut rows = turn.items.iter().filter_map(|item| {
            if let ThreadItem::UserMessage { content, .. } = item {
                Some(content)
            } else {
                None
            }
        });
        let Some([UserInput::Text { text }]) = rows.next().map(Vec::as_slice) else {
            return false;
        };
        rows.next().is_none()
            && text
                .strip_prefix("Office編集 ")
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .as_ref()
                == Some(&self.args)
    }
    fn execute(mut self) -> Result<()> {
        let key = self.target.key();
        ensure!(Target::find(&key)? == self.target, "Window changed");
        self.args["hwnd"] = json!(usize::from_str_radix(
            key.split_once('-').context("Invalid window")?.1,
            16
        )?);
        let program = std::path::PathBuf::from(
            std::env::var_os("SystemRoot").context("Missing Windows root")?,
        )
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let code: Vec<u8> = include_str!("office_edit.ps1")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut child = crate::process::background(program)
            .args(["-NoProfile", "-NonInteractive", "-STA", "-EncodedCommand"])
            .arg(base64::engine::general_purpose::STANDARD.encode(code))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let sent = child
            .stdin
            .take()
            .context("Missing input")?
            .write_all(&serde_json::to_vec(&self.args)?);
        let result = crate::process::wait_timeout(
            &mut child,
            Duration::from_secs(12),
            Duration::from_millis(30),
        )?;
        sent?;
        match result.and_then(|s| s.code()) {
            Some(0) => Ok(()),
            Some(2) => bail!(
                "No change. Active document, selection, protection or value check failed. Do not retry."
            ),
            _ => bail!("Edit outcome uncertain. Inspect the document, do not retry."),
        }
    }
}

struct Consent {
    scope: Value,
    at: Instant,
}
impl gpui::Global for Consent {}
fn mode(cx: &App) -> Value {
    cx.try_global::<host_settings::Settings>()
        .and_then(|s| s.read_all().get("lite-office-confirm").cloned())
        .unwrap_or(Value::Null)
}
fn allowed(edit: &Edit, scope: &Value, root: &Root, cx: &App) -> bool {
    match mode(cx).as_str() {
        Some("explicit") => edit.recognized(root, cx),
        Some("first") => cx
            .try_global::<Consent>()
            .is_some_and(|s| s.scope == *scope && s.at.elapsed() < Duration::from_secs(300)),
        _ => false,
    }
}
impl Root {
    pub(super) fn office_tool_call(
        &mut self,
        id: &Value,
        p: &Value,
        cx: &mut Context<Self>,
    ) -> bool {
        if p["namespace"] != "windows_app" || p["tool"] != "office_edit" {
            return false;
        }
        if self.browser_tool_pending.as_ref() == Some(id) {
            return true;
        }
        let bridge = self.bridge.clone();
        let epoch = generation(cx);
        let ready = (|| -> Result<_> {
            ensure!(
                self.browser_tool_pending.is_none(),
                "Interactive operation pending"
            );
            let thread = p["threadId"]
                .as_str()
                .context("Missing thread")?
                .to_string();
            let turn = p["turnId"].as_str().context("Missing turn")?.to_string();
            self.check_native(&thread, &turn, epoch, cx)?;
            Ok((thread, turn, Edit::parse(&p["arguments"])?))
        })();
        let (thread, turn, edit) = match ready {
            Ok(t) => t,
            Err(e) => {
                let _ = bridge.respond_value(id.clone(), super::browser::reply(Err(e)));
                return true;
            }
        };
        let id = id.clone();
        self.browser_tool_pending = Some(id.clone());
        cx.spawn(async move |root,cx|{
            let outcome=async{
                policy(&bridge).await?;
                let a=&edit.args;
                let scope=json!([thread,turn,epoch,a["app"],a["window"],a["document"]]);
                let prompt=root.update(cx,|root,cx|->Result<_>{
                    root.check_native(&thread,&turn,epoch,cx)?;
                    if allowed(&edit,&scope,root,cx){return Ok(None)}
                    let first=mode(cx)=="first";
                    let detail=format!("{}\n{} {}\n対象 {}\n変更前 {}\n変更後 {}\n自動保存が有効なら同期されます。",edit.target.title,a["app"],a["document"],a["target"],a["before"],a["after"]);
                    let label=if first {"この作業の同じ資料を5分間許可"}else{"この変更のみ許可"};
                    Ok(Some((first,root.context_window.update(cx,|_,window,cx|window.prompt(PromptLevel::Warning,
                        "開いている Office 資料を編集しますか？",Some(&detail),&["拒否",label],cx))?)))
                })??;
                let asked=prompt.is_some();
                let mut remember=false;
                if let Some((first,p))=prompt{
                    let timer=cx.background_executor().timer(Duration::from_secs(90));
                    let answer=futures_lite::future::race(async{p.await.ok()},async{timer.await;None}).await;
                    ensure!(answer==Some(1),"Denied or expired. Do not retry.");
                    policy(&bridge).await?;
                    remember=first;
                }
                root.update(cx,|root,cx|->Result<()>{
                    root.check_native(&thread,&turn,epoch,cx)?;
                    ensure!(asked || allowed(&edit,&scope,root,cx),"Authorization expired");
                    root.windows_cache.clear();
                    Ok(())
                })??;
                cx.background_executor().spawn(async move{edit.execute()}).await?;
                root.update(cx,|root,cx|->Result<()>{
                    root.check_native(&thread,&turn,epoch,cx)?;
                    if remember && mode(cx)=="first"{ cx.set_global(Consent{scope,at:Instant::now()}); }
                    Ok(())
                })??;
                Ok(json!({"type":"inputText","text":"Changed one value and verified it. No save command issued."}))
            }.await;
            let _=root.update(cx,|root,_|root.browser_tool_pending=None);
            let _=bridge.respond_value(id,super::browser::reply(outcome));
        }).detach();
        true
    }
}
