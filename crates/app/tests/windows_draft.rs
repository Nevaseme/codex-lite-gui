//! Real Windows composer and application, with a recorded app-server. No model requests.
#![cfg(windows)]

mod common;

use anyhow::{Context as _, Result};
use app::Route;
use common::{Fx, SUBTRACT, exchange, recorded_thread, refusal, script};
use serde_json::json;
use std::{cell::RefCell, path::PathBuf, rc::Rc};

#[test]
fn proxy() {
    common::proxy_child();
}

#[test]
fn rejected_turn_keeps_the_original_file_reference() -> Result<()> {
    verify_refusal(false)
}

#[test]
fn delayed_refusal_keeps_the_newer_draft_separate() -> Result<()> {
    verify_refusal(true)
}

fn verify_refusal(type_again: bool) -> Result<()> {
    let mut lines = exchange(
        "thread/resume",
        json!({"thread":recorded_thread(SUBTRACT)?}),
    )
    .to_vec();
    lines.extend(refusal("turn/start", "Test refusal"));
    lines.extend(script(None, |_| {})?);
    let mut fx = Fx::captured_at(
        "dark",
        (1280., 832.),
        lines,
        common::recorded_host_settings()?,
        Route::Thread(SUBTRACT.into()),
    )?;
    fx.wait_thread(SUBTRACT)?;
    fx.focus_composer()?;
    let file = PathBuf::from(r"C:\fixture\参照 資料.txt");
    fx.composer().update(&mut fx.cx, |c, cx| {
        c.set_text("この資料を確認", cx);
        c.add_context_file(file.clone(), cx);
    });
    if type_again {
        let composer = fx.composer();
        fx.cx.update_window(fx.window, |_, window, cx| {
            composer.update(cx, |c, cx| {
                c.send_draft(false, window, cx);
                c.set_text("次の依頼", cx);
            });
        })?;
    } else {
        fx.keys("enter")?;
    }
    fx.wait("submission error", |fx| {
        fx.read(|root, cx| {
            root.toasts(cx)
                .iter()
                .any(|t| t.as_ref() == "Error submitting message")
        })
    })?;
    let requests = fx.sent()?;
    let turns: Vec<_> = requests
        .iter()
        .filter(|m| m["method"] == "turn/start")
        .collect();
    assert_eq!(
        turns.len(),
        1,
        "failure must occur at turn/start, without auto-retry"
    );
    assert_eq!(turns[0]["params"]["threadId"], SUBTRACT);
    if type_again {
        assert_eq!(fx.composer_text()?, "次の依頼");
        fx.read(|root, cx| {
            let composer = root.composer(cx);
            let c = composer.read(cx);
            assert!(!c.has_attachment(&file));
            let rows = c.queued();
            let failed: Vec<_> = rows.iter().filter(|row| row.failed).collect();
            assert_eq!(failed.len(), 1);
            assert_eq!(
                failed[0].submission.input,
                turns[0]["params"]["input"].as_array().unwrap().as_slice()
            );
        });
        return Ok(());
    }
    assert_eq!(fx.composer_text()?, "この資料を確認");
    let submitted = Rc::new(RefCell::new(None));
    let observed = submitted.clone();
    fx.composer().update(&mut fx.cx, |c, _| {
        c.on_submit(move |s, _, _| *observed.borrow_mut() = Some(s.clone()));
    });
    fx.keys("enter")?;
    let retry = submitted
        .borrow_mut()
        .take()
        .context("no restored request")?;
    assert_eq!(retry.text, "この資料を確認");
    assert_eq!(retry.context_files, [file]);
    assert!(retry.attachments.is_empty());
    Ok(())
}
