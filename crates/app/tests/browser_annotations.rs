#[path = "common/mod.rs"]
mod common;

use anyhow::{Result, bail, ensure};
use common::{Fx, SUBTRACT};
use serde_json::json;
use ui::composer::DiffCommentsChanged;
use ui::confirmation::Outcome;
use ui::screens::diff::panel::comments::Comment;

#[test]
fn proxy() {
    common::proxy_child();
}

fn comment(value: serde_json::Value) -> Comment {
    serde_json::from_value(value).expect("a stored comment")
}

fn browser_comment(text: &str) -> Comment {
    comment(json!({
        "content": [{"content_type": "text", "text": text}],
        "position": {"path": "browser:Save", "side": "right", "line": 1},
        "localBrowserCommentMetadata": {"kind": "element"},
        "localBrowserContext": {"pageUrl": "https://example.com/docs"}
    }))
}

/// The selected browser tab's annotation mode and pending count.
fn mode(fx: &Fx) -> (bool, usize) {
    fx.read(|root, cx| {
        let tab = root.active_browser_tab().expect("a browser tab");
        let tab = tab.read(cx);
        (tab.annotating(), tab.pending_annotations())
    })
}

fn set_comments(fx: &mut Fx, comments: Vec<Comment>) {
    let composer = fx.composer();
    composer.update(&mut fx.cx, |_, cx| cx.emit(DiffCommentsChanged(comments)));
    fx.cx.run_until_parked();
}

fn pending_texts(fx: &Fx) -> Vec<String> {
    fx.read(|root, cx| {
        root.composer(cx)
            .read(cx)
            .diff_comments()
            .iter()
            .map(Comment::text)
            .collect()
    })
}

/// A control of the annotation toolbar under the page: Exit and Discard on the left,
/// Send on the right, centered in its 44 px row.
fn toolbar(fx: &Fx, control: &str) -> (f32, f32) {
    let bounds = fx.read(|root, cx| root.active_browser_tab().unwrap().read(cx).page_bounds());
    let y = f32::from(bounds.origin.y + bounds.size.height) + 22.;
    let x = match control {
        "exit" => f32::from(bounds.origin.x) + 22.,
        "discard" => f32::from(bounds.origin.x) + 56.,
        _ => f32::from(bounds.origin.x + bounds.size.width) - 22.,
    };
    (x, y)
}

/// Cmd+Shift+. toggles annotation mode on a page; the toolbar counts the chat's pending
/// browser annotations, Exit keeps them, Send sends them as one turn and Discard drops them
/// after its confirmation. Diff comments stay pending throughout.
#[test]
fn annotation_mode_toolbar_sends_discards_and_exits() -> Result<()> {
    let evidence = "CGX_BROWSER_ANNOTATION_EVIDENCE";
    let mut fx = Fx::captured("dark", (1280., 832.), common::script(None, |_| {})?)?;
    fx.keys("cmd-2")?;
    fx.wait_thread(SUBTRACT)?;
    fx.keys("cmd-t")?;
    // No page yet: the shortcut leaves the mode off.
    fx.keys("cmd-shift-.")?;
    ensure!(mode(&fx) == (false, 0), "{:?}", mode(&fx));
    fx.type_text("example.com/docs")?;
    fx.keys("enter")?;
    fx.capture_evidence(evidence, "before")?;

    fx.keys("cmd-shift-.")?;
    ensure!(mode(&fx) == (true, 0), "{:?}", mode(&fx));
    fx.capture_evidence(evidence, "annotating")?;

    let diff = comment(json!({
        "content": [{"content_type": "text", "text": "Keep this check"}],
        "position": {"path": "src/a.rs", "side": "right", "line": 3}
    }));
    set_comments(
        &mut fx,
        vec![
            browser_comment("Make Save bold"),
            diff.clone(),
            browser_comment("Fix the typo"),
        ],
    );
    ensure!(mode(&fx) == (true, 2), "{:?}", mode(&fx));
    fx.capture_evidence(evidence, "annotating-pending")?;

    let exit = toolbar(&fx, "exit");
    fx.click(exit)?;
    ensure!(
        mode(&fx) == (false, 2),
        "Exit dropped the pending annotations"
    );
    fx.keys("cmd-shift-.")?;
    ensure!(mode(&fx) == (true, 2), "{:?}", mode(&fx));

    let discard = toolbar(&fx, "discard");
    fx.click(discard)?;
    let dialog = fx.read(|root, _| root.diff_comment_confirmation().cloned());
    let dialog = dialog.ok_or_else(|| anyhow::anyhow!("Discard asked nothing"))?;
    ensure!(
        mode(&fx) == (true, 2),
        "the dialog changed the pending list early"
    );
    fx.capture_evidence(evidence, "discard-confirm")?;
    dialog.update(&mut fx.cx, |_, cx| cx.emit(Outcome::Confirm));
    fx.cx.run_until_parked();
    ensure!(mode(&fx) == (true, 0), "{:?}", mode(&fx));
    ensure!(pending_texts(&fx) == ["Keep this check"]);

    set_comments(
        &mut fx,
        vec![
            browser_comment("Make Save bold"),
            diff,
            browser_comment("Fix the typo"),
        ],
    );
    let send = toolbar(&fx, "send");
    fx.click(send)?;
    fx.wait("annotation turn", |fx| {
        fx.sent()
            .is_ok_and(|sent| sent.iter().any(|request| request["method"] == "turn/start"))
    })?;
    let requests = fx.sent()?;
    let text = requests
        .iter()
        .find(|request| request["method"] == "turn/start")
        .and_then(|request| request["params"]["input"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|input| input["text"].as_str())
        .collect::<String>();
    ensure!(
        text.starts_with("# Browser comments:\n")
            && text.contains("Make Save bold")
            && text.contains("Fix the typo")
            && !text.contains("Keep this check")
            && text.ends_with("## My request:\n"),
        "The annotation turn lost its context: {text}"
    );
    ensure!(mode(&fx) == (false, 0), "{:?}", mode(&fx));
    ensure!(pending_texts(&fx) == ["Keep this check"]);
    Ok(())
}

/// The user's next prompt sent with Enter carries the pending browser annotations after
/// the diff comments, with the typed request under `## My request:`, and clears both.
#[test]
fn annotations_ride_with_the_next_typed_turn() -> Result<()> {
    let mut fx = Fx::captured("dark", (1280., 832.), common::script(None, |_| {})?)?;
    fx.keys("cmd-2")?;
    fx.wait_thread(SUBTRACT)?;
    fx.keys("cmd-t")?;
    fx.type_text("example.com/docs")?;
    fx.keys("enter")?;
    fx.keys("cmd-shift-.")?;
    let diff = comment(json!({
        "content": [{"content_type": "text", "text": "Keep this check"}],
        "position": {"path": "src/a.rs", "side": "right", "line": 3}
    }));
    set_comments(&mut fx, vec![browser_comment("Make Save bold"), diff]);
    ensure!(mode(&fx) == (true, 1), "{:?}", mode(&fx));

    fx.focus_composer()?;
    fx.type_text("Apply these")?;
    fx.keys("enter")?;
    fx.wait("typed annotation turn", |fx| {
        fx.sent()
            .is_ok_and(|sent| sent.iter().any(|request| request["method"] == "turn/start"))
    })?;
    let requests = fx.sent()?;
    let text = requests
        .iter()
        .find(|request| request["method"] == "turn/start")
        .and_then(|request| request["params"]["input"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|input| input["text"].as_str())
        .collect::<String>();
    let diff_at = text.find("# Diff comments:\n");
    let browser_at = text.find("\n# Browser comments:\n");
    let request_at = text.find("\n## My request:\n");
    let (Some(diff_at), Some(browser_at), Some(request_at)) = (diff_at, browser_at, request_at)
    else {
        bail!("The typed turn lost a section: {text}");
    };
    let (diff, browser) = (&text[diff_at..browser_at], &text[browser_at..request_at]);
    ensure!(
        diff_at == 0
            && diff.contains("Keep this check")
            && !diff.contains("Make Save bold")
            && browser.contains("Make Save bold")
            && !browser.contains("Keep this check")
            && text.ends_with("\n## My request:\nApply these"),
        "The typed turn lost its annotations: {text}"
    );
    ensure!(mode(&fx).1 == 0, "{:?}", mode(&fx));
    ensure!(pending_texts(&fx).is_empty());
    Ok(())
}

#[test]
fn annotation_send_waits_for_the_screenshot() -> Result<()> {
    for use_toolbar in [true, false] {
        let mut fx = Fx::captured("dark", (1280., 832.), common::script(None, |_| {})?)?;
        fx.keys("cmd-2")?;
        fx.wait_thread(SUBTRACT)?;
        fx.keys("cmd-t")?;
        fx.type_text("example.com/docs")?;
        fx.keys("enter")?;
        fx.advance(std::time::Duration::ZERO)?;
        fx.keys("cmd-shift-.")?;
        ensure!(mode(&fx).0);
        set_comments(&mut fx, vec![browser_comment("First comment")]);
        let composer = fx.composer();
        let tab = fx.read(|root, _| root.active_browser_tab().unwrap().clone());
        let button = toolbar(&fx, "send");
        let send = |fx: &mut Fx| -> Result<()> {
            if use_toolbar {
                fx.click(button)?;
            } else {
                fx.cx.update_window(fx.window, |_, window, cx| {
                    composer.update(cx, |composer, cx| composer.send_draft(false, window, cx));
                })?;
                fx.cx.run_until_parked();
            }
            Ok(())
        };
        composer.update(&mut fx.cx, |composer, cx| {
            composer.set_browser_annotation_capture_pending(true, cx)
        });
        tab.update(&mut fx.cx, |tab, cx| {
            tab.set_annotation_capture_pending(true, cx);
        });
        fx.advance(std::time::Duration::ZERO)?;
        send(&mut fx)?;
        ensure!(mode(&fx) == (true, 1));
        ensure!(pending_texts(&fx) == ["First comment"]);
        ensure!(
            !fx.sent()?
                .iter()
                .any(|request| request["method"] == "turn/start")
        );

        let mut captured = browser_comment("Comment with screenshot");
        let image = json!("data:image/png;base64,iVBORw0KGgo=");
        captured
            .extra
            .insert("localBrowserScreenshot".into(), json!({"dataUrl": image}));
        set_comments(&mut fx, vec![browser_comment("First comment"), captured]);
        tab.update(&mut fx.cx, |tab, cx| {
            tab.set_annotation_capture_pending(false, cx);
        });
        composer.update(&mut fx.cx, |composer, cx| {
            composer.set_browser_annotation_capture_pending(false, cx)
        });
        fx.advance(std::time::Duration::ZERO)?;
        send(&mut fx)?;
        fx.wait("annotation turn with screenshot", |fx| {
            fx.sent()
                .is_ok_and(|sent| sent.iter().any(|request| request["method"] == "turn/start"))
        })?;
        let sent = fx.sent()?;
        let request = sent
            .iter()
            .find(|request| request["method"] == "turn/start")
            .unwrap();
        let input = request["params"]["input"].as_array().unwrap();
        ensure!(
            input
                .iter()
                .any(|item| *item == json!({"type": "image", "url": image}))
        );
        ensure!(input.iter().any(|item| {
            item["text"]
                .as_str()
                .is_some_and(|text| text.contains("Comment with screenshot"))
        }));
    }
    Ok(())
}
