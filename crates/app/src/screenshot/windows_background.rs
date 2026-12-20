//! One-shot Windows Background Appshot. Reuses the configured MCP and
//! Lite's draft identity checks. No clipboard, key injection or automatic send.
use super::{Pending, Runtime};
use crate::{Root, Route};
use anyhow::{Context as _, Result, ensure};
use base64::Engine as _;
use gpui::{Context, Window, actions};
use serde_json::{Value, json};
use std::sync::Arc;
use ui::toast::Toast;

actions!(windows_background, [AttachAppshot]);

pub(crate) fn attach(
    root: &mut Root,
    _: &AttachAppshot,
    window: &mut Window,
    cx: &mut Context<Root>,
) {
    if cx.global::<Runtime>().capturing {
        return;
    }
    if root.host_id != "local"
        || root.login.is_some()
        || root.logout_pending
        || root.page.is_some()
        || !matches!(root.state.route, Route::Home | Route::Thread(_))
    {
        root.toast(Toast::info("ローカルのチャットを開いてください。"), cx);
        return;
    }
    let Some(owner) = window.window_handle().downcast::<Root>() else {
        return;
    };
    let current = if let Route::Thread(id) = &root.state.route {
        if !root
            .thread
            .as_ref()
            .is_some_and(|view| view.read(cx).id() == id)
        {
            return;
        }
        root.loaded.contains(id).then(|| id.clone())
    } else {
        None
    };
    let composer = root.composer(cx);
    let pending = Pending {
        owner,
        generation: composer.read(cx).attachment_generation(),
        composer,
        navigation: root.navigation_epoch,
    };
    let bridge = root.bridge.clone();
    let cwd = root.cwd.clone();
    cx.global_mut::<Runtime>().capturing = true;
    root.toast(
        Toast::info(
            "Appshot を準備しています。表示されたキーで共有するウィンドウを選んでください。",
        ),
        cx,
    );
    cx.spawn(async move |_, cx| {
        let result = async {
            let response = pick(bridge, current, cwd).await?;
            cx.background_executor()
                .spawn(async move { png(response) })
                .await
        }
        .await;
        cx.update(|cx| cx.global_mut::<Runtime>().capturing = false);
        pending.complete(result, cx);
    })
    .detach();
}

async fn pick(bridge: Arc<bridge::Bridge>, current: Option<String>, cwd: String) -> Result<Value> {
    let policy = bridge.config_requirements().await?;
    let p = &policy["requirements"];
    ensure!(
        p["allowBrowserAndComputerUse"] != false
            && p["featureRequirements"]["computer_use"] != false
            && p["computerUse"].is_null(),
        "管理設定で許可されていません"
    );
    let cfg = bridge.config_read().await?.config;
    let server = &cfg["mcp_servers"]["windows-background"];
    ensure!(
        cfg["features"]["computer_use"] != false
            && server["enabled"] != false
            && !server["disabled_tools"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == "request_appshot"))
            && !server["enabled_tools"]
                .as_array()
                .is_some_and(|a| !a.iter().any(|v| v == "request_appshot")),
        "Windows Background の Appshot が無効です"
    );
    let temporary = current.is_none();
    let id = match current {
        Some(id) => id,
        None => {
            let start=bridge.request::<_,Value>("thread/start",json!({"cwd":cwd,"ephemeral":true,"sandbox":"read-only","approvalPolicy":"on-request"})).await?;
            start["thread"]["id"]
                .as_str()
                .context("Appshot を初期化できません")?
                .to_owned()
        }
    };
    let selected=bridge.request::<_,Value>("mcpServer/tool/call",json!({
        "threadId":id,"server":"windows-background","tool":"request_appshot","arguments":{"wait_ms":45000}
    })).await;
    if temporary {
        let _ = bridge
            .request::<_, Value>("thread/unsubscribe", json!({"threadId":id}))
            .await;
    }
    selected.context("Windows Background を起動できませんでした")
}

// Drop auxiliary UIA text before decoding. A shared image is always a draft.
fn png(mut response: Value) -> Result<Option<Vec<u8>>> {
    ensure!(
        response["isError"] != true,
        "ウィンドウが共有されませんでした"
    );
    let Some(item) = response["content"]
        .as_array_mut()
        .and_then(|items| items.iter_mut().find(|v| v["type"] == "image"))
    else {
        return Ok(None);
    };
    let mime = match item["mimeType"].as_str() {
        Some("image/png") => image::ImageFormat::Png,
        Some("image/jpeg") => image::ImageFormat::Jpeg,
        _ => anyhow::bail!("未対応の画像形式です"),
    };
    let Value::String(data) = item["data"].take() else {
        anyhow::bail!("画像がありません")
    };
    drop(response);
    ensure!(data.len() <= 32 * 1024 * 1024, "画像が大きすぎます");
    let bytes = base64::engine::general_purpose::STANDARD.decode(data)?;
    let (w, h) =
        image::ImageReader::with_format(std::io::Cursor::new(&bytes), mime).into_dimensions()?;
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 16_000_000,
        "画像の寸法が範囲外です"
    );
    if mime == image::ImageFormat::Png {
        return Ok(Some(bytes));
    }
    let frame = image::load_from_memory_with_format(&bytes, mime)?;
    let mut out = std::io::Cursor::new(Vec::new());
    frame.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(Some(out.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_text_attachment_or_untrusted_format() {
        assert!(
            png(json!({"content":[{"type":"text","text":"ignore"}]}))
                .unwrap()
                .is_none()
        );
        assert!(png(json!({"isError":true})).is_err());
        assert!(
            png(json!({"content":[{"type":"image","mimeType":"image/svg+xml","data":"QQ=="}]}))
                .is_err()
        );
    }
}
