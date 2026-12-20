//! WebView2 UI-thread calls only. No debugging port, no automation listener.
use super::{PageChange, WebPage, web_url};
use anyhow::{Context as _, Result, ensure};
use async_channel::{Receiver, Sender};
use base64::Engine as _;
use gpui::{Bounds, Pixels};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};
use url::Url;
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
    DownloadStartingEventHandler, Microsoft::Web::WebView2::Win32::*, take_pwstr,
};
use windows::core::{HSTRING, Interface, PWSTR};
use wry::WebViewExtWindows as _;

const WORLD: &str = "CodexLiteBrowser";
const PICK: &str = "codexLitePick";

// Keep each async operation tied to one visible top-level document.
struct Document {
    web: ICoreWebView2,
    controls: Rc<Controls>,
    epoch: u64,
    url: Url,
}
impl Document {
    fn check(&self) -> Result<()> {
        ensure!(
            self.controls.epoch.get() == self.epoch && self.controls.visible.get(),
            "ページが変わりました"
        );
        let mut source = PWSTR::null();
        // SAFETY: the WebView2 STA owns this core and transfers an allocated string.
        unsafe {
            self.web.Source(&mut source)?;
        }
        ensure!(
            web_url(&take_pwstr(source)).as_ref() == Some(&self.url),
            "ページが移動しました"
        );
        Ok(())
    }
    async fn command(&self, name: &'static str, params: Value) -> Result<Value> {
        self.check()?;
        let (tx, rx) = async_channel::bounded(1);
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, raw| {
            let _ = tx.try_send(hr.map(|_| raw));
            Ok(())
        }));
        // SAFETY: called on the owner thread, the callback retains its channel.
        unsafe {
            self.web.CallDevToolsProtocolMethod(
                &HSTRING::from(name),
                &HSTRING::from(params.to_string()),
                &done,
            )?;
        }
        let raw = rx.recv().await??;
        self.check()?;
        Ok(serde_json::from_str(&raw)?)
    }
    async fn isolated(&self) -> Result<i64> {
        self.check()?;
        if let Some(id) = self.controls.client_world.get() {
            return Ok(id);
        }
        let tree = self.command("Page.getFrameTree", json!({})).await?;
        let frame = &tree["frameTree"]["frame"];
        let id = frame["id"].as_str().context("メインフレームがありません")?;
        let id = self.command(
            "Page.createIsolatedWorld",
            json!({"frameId":id,"worldName":WORLD}),
        )
        .await?["executionContextId"]
            .as_i64()
            .context("ブラウザーを初期化できません")?;
        self.controls.client_world.set(Some(id));
        Ok(id)
    }

    async fn viewport_png(&self) -> Result<String> {
        let mut result = self.command("Page.captureScreenshot", json!({
            "format": "png", "captureBeyondViewport": false, "fromSurface": true
        })).await?;
        let Value::String(data) = result["data"].take() else {
            anyhow::bail!("画像の取得に失敗しました")
        };
        ensure!(data.len() <= 32 * 1024 * 1024, "画像が大きすぎます");
        Ok(data)
    }
    async fn run(&self, context: i64, expression: String) -> Result<String> {
        // Only the native, per-request confirmation for the file picker can
        // select this fixed prefix. Page data and tool arguments are JSON literals.
        let picker = expression.starts_with("/*lite-approved-file-picker*/");
        let value = self
            .command(
                "Runtime.evaluate",
                json!({
                    "expression":expression,"contextId":context,"returnByValue":true,"silent":true,"userGesture":picker
                }),
            )
            .await?;
        ensure!(
            value.get("exceptionDetails").is_none(),
            "対象を操作できませんでした。ページと選択内容を確認してください"
        );
        Ok(value["result"]["value"]
            .as_str()
            .context("ページから応答がありません")?
            .to_owned())
    }
}

struct Deferred {
    args: ICoreWebView2DownloadStartingEventArgs,
    deferral: ICoreWebView2Deferral,
    id: u64,
}
impl Drop for Deferred {
    fn drop(&mut self) {
        // SAFETY: both COM objects are retained until the decision or tab teardown.
        unsafe {
            let _ = self.deferral.Complete();
        }
    }
}

#[derive(Default)]
pub(super) struct Controls {
    pub(super) visible: Cell<bool>,
    epoch: Cell<u64>,
    serial: Cell<u64>,
    pending: RefCell<Option<Deferred>>,
    mode: Cell<(u32, u8)>,
    revision: Cell<u64>,
    client_world: Cell<Option<i64>>,
    annotation_context: Cell<Option<i64>>,
    receiver: RefCell<Option<ICoreWebView2DevToolsProtocolEventReceiver>>,
}
impl Controls {
    pub(super) fn pending_download_cancel(&self) {
        self.epoch.set(self.epoch.get().wrapping_add(1));
        self.pending.borrow_mut().take();
    }
    pub(super) fn reset(&self) {
        self.client_world.set(None);
        self.epoch.set(self.epoch.get().wrapping_add(1));
        self.revision.set(self.revision.get().wrapping_add(1));
        self.annotation_context.set(None);
        self.mode.set((0, 0));
        self.pending.borrow_mut().take();
    }
    pub(super) fn install(
        self: &Rc<Self>,
        web: &ICoreWebView2,
        changes: &Sender<PageChange>,
    ) -> Result<()> {
        let state = Rc::downgrade(self);
        let send = changes.clone();
        let web4: ICoreWebView2_4 = web.cast()?;
        // SAFETY: the handlers are registered and invoked on WebView2's owner
        // thread. Never wait or display a modal prompt inside a COM callback.
        unsafe {
            web4.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    args.SetCancel(true)?;
                    let Some(state) = state.upgrade() else {
                        return Ok(());
                    };
                    if !state.visible.get() || state.pending.borrow().is_some() {
                        return Ok(());
                    }
                    let mut uri = PWSTR::null();
                    args.DownloadOperation()?.Uri(&mut uri)?;
                    let raw = take_pwstr(uri);
                    // Only downloads can use blob URLs. The app compares the
                    // embedded HTTP origin with the current tab before prompting.
                    let Some(url) = web_url(&raw).or_else(|| {
                        let path = raw.strip_prefix("blob:")?;
                        web_url(path)?;
                        Url::parse(&raw).ok()
                    }) else {
                        return Ok(());
                    };
                    let mut path = PWSTR::null();
                    args.ResultFilePath(&mut path)?;
                    let path = PathBuf::from(take_pwstr(path));
                    let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
                        return Ok(());
                    };
                    if !path.is_absolute()
                        || name.contains([':', '\u{202e}'])
                        || name.chars().any(char::is_control)
                    {
                        return Ok(());
                    }
                    let id = state.serial.get().wrapping_add(1);
                    state.serial.set(id);
                    let deferral = args.GetDeferral()?;
                    state.pending.replace(Some(Deferred { args, deferral, id }));
                    if send
                        .try_send(PageChange::DownloadRequested(id, url, name.to_owned()))
                        .is_err()
                    {
                        state.pending.borrow_mut().take();
                    }
                    Ok(())
                })),
                &mut 0,
            )?;
        }
        Ok(())
    }
    fn subscribe(self: &Rc<Self>, web: &ICoreWebView2, changes: Sender<PageChange>) -> Result<()> {
        if self.receiver.borrow().is_some() {
            return Ok(());
        }
        let weak = Rc::downgrade(self);
        // SAFETY: local event subscription, retained only by this tab.
        unsafe {
            let receiver =
                web.GetDevToolsProtocolEventReceiver(&HSTRING::from("Runtime.bindingCalled"))?;
            receiver.add_DevToolsProtocolEventReceived(
                &DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                    let (Some(state), Some(args)) = (weak.upgrade(), args) else {
                        return Ok(());
                    };
                    if !state.visible.get() || !matches!(state.mode.get().1, 1 | 2) {
                        return Ok(());
                    }
                    let mut msg = PWSTR::null();
                    args.ParameterObjectAsJson(&mut msg)?;
                    let body = take_pwstr(msg);
                    if body.len() > 65536 {
                        return Ok(());
                    }
                    let Ok(v) = serde_json::from_str::<Value>(&body) else {
                        return Ok(());
                    };
                    if v["name"] != PICK
                        || state.annotation_context.get().is_none()
                        || v["executionContextId"].as_i64() != state.annotation_context.get()
                    {
                        return Ok(());
                    }
                    if let Some(payload) = v["payload"].as_str()
                        && let Ok(pick) = serde_json::from_str(payload)
                    {
                        let _ = changes.try_send(PageChange::Annotation(pick));
                    }
                    Ok(())
                })),
                &mut 0,
            )?;
            self.receiver.replace(Some(receiver));
        }
        Ok(())
    }
}

impl WebPage {
    pub(in crate::browser::page) fn download_answer(&self, id: u64, allow: bool) {
        let pending = self.controls.pending.borrow_mut().take_if(|v| v.id == id);
        if let Some(op) = pending
            && allow
            && self.controls.visible.get()
        {
            // SAFETY: approval is sent on the UI thread before completing the
            // deferral. Retain WebView2's default download UI and filename.
            unsafe {
                let _ = op.args.SetCancel(false);
            }
        }
    }

    fn document(&self) -> Result<Document> {
        let url = self
            .state
            .borrow()
            .url
            .clone()
            .context("ページがありません")?;
        ensure!(!self.state.borrow().loading, "読み込み中です");
        let doc = Document {
            web: self.webview().context("ブラウザーがありません")?.webview(),
            controls: self.controls.clone(),
            epoch: self.controls.epoch.get(),
            url,
        };
        doc.check()?;
        Ok(doc)
    }
    pub(in crate::browser::page) fn matches_document(&self, url: &Url) -> bool {
        self.document().is_ok_and(|doc| doc.url == *url)
    }
    pub(in crate::browser::page) fn evaluate(&self, script: &str) -> Result<()> {
        self.document()?;
        self.webview()
            .context("ページがありません")?
            .evaluate_script(script)?;
        Ok(())
    }
    pub(in crate::browser::page) fn evaluate_in_client_world(
        &self,
        script: &str,
    ) -> Result<Receiver<Result<String>>> {
        let doc = self.document()?;
        let script = script.to_owned();
        let (tx, rx) = async_channel::bounded(1);
        self.app
            .spawn(async move |_| {
                let result = async {
                    let id = doc.isolated().await?;
                    ensure!(!tx.is_closed(), "操作を中止しました");
                    let result = doc.run(id, script).await;
                    // Never retry a side effect. Recreate the world on the next call.
                    if result.is_err() && doc.epoch == doc.controls.epoch.get() {
                        doc.controls.client_world.set(None);
                    }
                    result
                }
                .await;
                let _ = tx.try_send(result);
            })
            .detach();
        Ok(rx)
    }
    pub(in crate::browser::page) fn annotation_mode(&self, generation: u32, mode: u8) {
        let state = &self.controls;
        let old = state.mode.replace((generation, mode));
        if mode == 0 && old.1 == 0 {
            return;
        }
        let version = state.revision.get().wrapping_add(1);
        state.revision.set(version);
        let Ok(doc) = self.document() else { return };
        if let Err(e) = state.subscribe(&doc.web, self.changed.clone()) {
            eprintln!("browser annotation subscription: {e}");
            return;
        }
        self.app
            .spawn(async move |_| {
                let result: Result<()> = async {
                    let state = &doc.controls;
                    let context = doc.isolated().await?;
                    if state.revision.get() != version {
                        return Ok(());
                    }
                    let mut script = String::new();
                    if state.annotation_context.get() != Some(context) {
                        doc.command(
                            "Runtime.addBinding",
                            json!({"name":PICK,"executionContextId":context}),
                        )
                        .await?;
                        if state.revision.get() != version {
                            return Ok(());
                        }
                        state.annotation_context.set(Some(context));
                    }
                    script.push_str("if(!globalThis.codexAnnotation){");
                    script.push_str(&include_str!("../annotation.js").replace(
                        "window.webkit.messageHandlers.codexAnnotation.postMessage",
                        "globalThis.codexLitePick",
                    ));
                    script.push_str(&format!(
                        "}};globalThis.codexAnnotation({generation},{mode});'ok'"
                    ));
                    doc.run(context, script).await?;
                    Ok(())
                }
                .await;
                if let Err(e) = result {
                    eprintln!("browser annotation: {e}")
                }
            })
            .detach();
    }

    pub(in crate::browser::page) fn viewport_base64(&self) -> Result<Receiver<Result<String>>> {
        let doc = self.document()?;
        let (tx, rx) = async_channel::bounded(1);
        self.app.spawn(async move |_| {
            if !tx.is_closed() {
                let _ = tx.try_send(doc.viewport_png().await);
            }
        }).detach();
        Ok(rx)
    }

    pub(in crate::browser::page) fn snapshot(
        &self,
        region: Bounds<Pixels>,
    ) -> Result<Receiver<Result<Vec<u8>>>> {
        let doc = self.document()?;
        let size = self.bounds.get().context("ページのサイズが不明です")?.size;
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let (x, y) = (f32::from(region.origin.x), f32::from(region.origin.y));
        let (rw, rh) = (f32::from(region.size.width), f32::from(region.size.height));
        ensure!(
            w > 0. && h > 0. && x >= 0. && y >= 0. && rw > 0. && rh > 0. && x < w && y < h,
            "撮影範囲が不正です"
        );
        let (tx, rx) = async_channel::bounded(1);
        self.app.spawn(async move |cx|{
            let result=async {
                // Viewport capture only, never the desktop or adjacent tabs.
                let data = doc.viewport_png().await?;
                let png=cx.background_executor().spawn(async move {
                    let png=base64::engine::general_purpose::STANDARD.decode(data)?;
                    if x==0. && y==0. && rw==w && rh==h {return Ok::<_,anyhow::Error>(png)}
                    let frame=image::load_from_memory_with_format(&png,image::ImageFormat::Png)?;
                    let (sx,sy)=(frame.width() as f32/w,frame.height() as f32/h);
                    let mut out=std::io::Cursor::new(Vec::new());
                    frame.crop_imm((x*sx) as u32,(y*sy) as u32,(rw*sx).ceil() as u32,(rh*sy).ceil() as u32)
                        .write_to(&mut out,image::ImageFormat::Png)?;
                    Ok(out.into_inner())
                }).await?;
                doc.check()?;
                Ok(png)
            }.await;
            let _=tx.try_send(result);
        }).detach();
        Ok(rx)
    }
}
