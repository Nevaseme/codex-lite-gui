//! PANEL-20: the side panel's `New tab` button opens the `New tab` page, and a pick
//! replaces that tab with the tab it opens, as the original's `thread-side-panel-new-tab`.
mod common;

use anyhow::{Context as _, Result};
use app::SidePanel;
use common::*;
use std::path::Path;

#[test]
fn proxy() {
    proxy_child();
}

#[test]
fn new_tab_page_opens_a_picked_tab() -> Result<()> {
    common::skip_unless_macos!("new_tab");
    let mut fx = Fx::captured("dark", (1280., 832.), script(None, |_| {})?)?;
    fx.click(fx.at("home", "Add a subtract")?)?;
    fx.wait_thread(SUBTRACT)?;
    // The titlebar's `New tab` button, shown while no side panel is open.
    fx.click((1258., 22.))?;
    fx.wait("new tab", |fx| {
        fx.read(|r, _| r.side_tabs() == [SidePanel::NewTab])
    })?;
    let proof = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fx.shot()?.save(proof.join("new-tab.png"))?;
    // `Browser` replaces the `New tab` tab.
    fx.click_id("new-tab-browser")?;
    fx.wait("browser tab", |fx| {
        fx.read(|r, _| matches!(r.side_tabs(), [SidePanel::Browser(_)]))
    })?;
    // The strip's `New tab` button opens the page after the other tabs.
    fx.click((928., 21.))?;
    fx.wait("strip new tab", |fx| {
        fx.read(|r, _| matches!(r.side_tabs(), [SidePanel::Browser(_), SidePanel::NewTab]))
    })?;
    Ok(())
}

/// `Files` opens the workspace's `Open file` tab with its tree; a second `Files` selects
/// that tab, and a file picked in the tree replaces it.
#[test]
fn files_opens_the_workspace_tree_tab() -> Result<()> {
    let workspace = tempfile::tempdir()?;
    let root = workspace.path().to_string_lossy().into_owned();
    std::fs::create_dir(workspace.path().join("src"))?;
    std::fs::write(
        workspace.path().join("src/math.py"),
        "def add(a, b):\n    return a + b\n",
    )?;
    let script = script(None, |_| {})?
        .into_iter()
        // The recording also carries the canonical macOS form `/private{CWD}`.
        .map(|line| {
            let line = line.to_string().replace(&format!("/private{CWD}"), &root);
            serde_json::from_str(&line.replace(CWD, &root))
        })
        .collect::<serde_json::Result<Vec<_>>>()?;
    let mut fx = Fx::scripted(script)?;
    fx.action(Box::new(app::GoToRecentChat(1)))?;
    fx.wait_thread(SUBTRACT)?;
    // `CGX_FILES_TAB_EVIDENCE=<dir>` saves the page, the `Open file` tab and the picked file.
    let evidence = "CGX_FILES_TAB_EVIDENCE";
    let open_files = |fx: &mut Fx| -> Result<()> {
        fx.action(Box::new(ui::screens::diff::panel::OpenNewSideTab))?;
        // The page measures its width while painting and reflows between one and two
        // columns, so the row's center moves; its left edge does not.
        fx.advance(std::time::Duration::ZERO)?;
        fx.capture_evidence(evidence, "files-new-tab")?;
        let row = fx
            .cx
            .debug_bounds(fx.window, "new-tab-files")?
            .context("no Files row")?;
        fx.click((f32::from(row.origin.x) + 20., f32::from(row.center().y)))
    };
    open_files(&mut fx)?;
    fx.wait("the workspace tree", |fx| {
        fx.read(|r, cx| {
            r.file_view().is_some_and(|file| {
                let file = file.read(cx);
                file.path.is_empty() && file.visible_file_paths().any(|path| path == "src")
            })
        })
    })?;
    let tabs = fx.read(|r, _| r.side_tabs().to_vec());
    let [SidePanel::File(browser)] = tabs[..] else {
        anyhow::bail!("tabs after Files: {tabs:?}");
    };
    fx.capture_evidence(evidence, "files-open-file")?;
    open_files(&mut fx)?;
    assert_eq!(fx.read(|r, _| r.side_tabs().to_vec()), tabs);
    let tree = fx.read(|r, _| r.file_view().cloned()).unwrap();
    tree.update(&mut fx.cx, |_, cx| {
        cx.emit(ui::screens::diff::panel::FileTreeRequest::Open(
            "src/math.py".into(),
        ));
    });
    fx.wait("the picked file", |fx| {
        fx.read(|r, cx| {
            r.file_view()
                .is_some_and(|file| file.read(cx).contents.as_ref().is_some_and(Result::is_ok))
        })
    })?;
    let tabs = fx.read(|r, _| r.side_tabs().to_vec());
    assert!(
        matches!(tabs[..], [SidePanel::File(key)] if key != browser),
        "{tabs:?}"
    );
    let path = fx.read(|r, cx| r.file_view().unwrap().read(cx).path.clone());
    assert!(path.ends_with("src/math.py"), "{path}");
    assert!(fx.read(|r, cx| r.file_view().unwrap().read(cx).file_tree_open()));
    fx.capture_evidence(evidence, "files-picked")?;
    Ok(())
}
