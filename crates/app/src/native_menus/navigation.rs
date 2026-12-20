use crate::*;
use ui::screens::diff::panel::{FileTreeRequest, GitBlame, OpenTargets};

/// A Files tab read: text lines, or an image or PDF's bytes and MIME type.
enum FileRead {
    /// The text and its `mtimeMs`, which a save expects.
    Text(String, Option<u64>),
    Media(std::sync::Arc<Vec<u8>>, Option<String>),
}

pub(crate) fn available(root: &Root, cx: &App) -> bool {
    super::active_thread(root, cx).is_some()
        && match root.side {
            Some(SidePanel::Changes) => root.diff.is_some(),
            Some(SidePanel::File(key) | SidePanel::Artifact(key)) => root.file(key).is_some(),
            _ => false,
        }
}

pub(super) fn actions(root: gpui::Div, owner: &Root, cx: &mut Context<Root>) -> gpui::Div {
    if !available(owner, cx) {
        return root;
    }
    root.on_action(
        cx.listener(|root, _: &super::ToggleNavigationPanel, window, cx| {
            if !available(root, cx) {
                return;
            }
            match root.side {
                Some(SidePanel::Changes) => {
                    if let Some(panel) = &root.diff {
                        panel.update(cx, |panel, cx| panel.toggle_file_tree(cx));
                    }
                }
                Some(SidePanel::File(key) | SidePanel::Artifact(key)) => {
                    if let Some(file) = root.file(key) {
                        file.update(cx, |file, cx| file.toggle_file_tree(window, cx));
                    }
                }
                _ => {}
            }
        }),
    )
}

impl Root {
    pub(crate) fn open_file(
        &mut self,
        action: &OpenFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let thread = super::active_thread(self, cx);
        if thread.is_none() && !std::path::Path::new(&action.path).is_absolute() {
            return;
        }
        // An absolute path inside a review repository opens with that repository as root.
        let root = self
            .diff
            .as_ref()
            .and_then(|panel| {
                panel
                    .read(cx)
                    .repositories()
                    .iter()
                    .filter(|repository| {
                        std::path::Path::new(&action.path).starts_with(&repository.root)
                    })
                    .max_by_key(|repository| repository.root.len())
                    .map(|repository| repository.root.clone())
            })
            .or_else(|| thread.map(|thread| thread.read(cx).cwd().to_owned()))
            .or_else(|| {
                std::path::Path::new(&action.path)
                    .parent()
                    .map(|parent| parent.to_string_lossy().into_owned())
            })
            .unwrap_or_default();
        let cwd = std::path::Path::new(&root)
            .components()
            .as_path()
            .to_string_lossy()
            .into_owned();
        let path = if std::path::Path::new(&action.path).is_absolute() {
            action.path.clone()
        } else {
            format!("{cwd}/{}", action.path.trim_start_matches("./"))
        };
        let artifact = FileView::artifact_type(&path).is_some();
        // The tab already showing `path`, else the preview tab of the same kind, else a new tab.
        let reuse = self
            .files
            .iter()
            .find(|(_, file)| file.read(cx).path == path)
            .or_else(|| {
                self.files.iter().find(|(_, file)| {
                    let file = file.read(cx);
                    file.is_preview()
                        && file.workspace_root() == cwd
                        && FileView::artifact_type(&file.path).is_some() == artifact
                })
            })
            .map(|(key, file)| (*key, file.clone()));
        // Unsaved edits stay on screen: a link to the same file only selects its tab.
        if let Some((key, file)) = &reuse
            && file.read(cx).has_unsaved_changes(cx)
        {
            self.set_side(SidePanel::File(*key), window, cx);
            return;
        }
        let (key, file) = if let Some((key, file)) = reuse {
            file.update(cx, |file, cx| {
                file.navigate_file(path.clone(), action.line, cx)
            });
            (key, file)
        } else {
            let file = cx.new(|_| {
                let mut file = FileView::new(&cwd, path.clone(), action.line);
                file.set_editable(true);
                file
            });
            cx.subscribe_in(&file, window, |root, file, request, window, cx| {
                root.navigate_file_tree(file, request, window, cx);
            })
            .detach();
            let key = self.next_file;
            self.next_file += 1;
            self.files.push((key, file.clone()));
            (key, file)
        };
        // A tab keeps its kind; a new one is an artifact tab for an artifact file.
        let side = self
            .tabs
            .iter()
            .copied()
            .find(|side| matches!(side, SidePanel::File(k) | SidePanel::Artifact(k) if *k == key))
            .unwrap_or(if artifact {
                SidePanel::Artifact(key)
            } else {
                SidePanel::File(key)
            });
        if self.side == Some(side) {
            self.sync(window, cx);
        } else {
            self.set_side(side, window, cx);
        }
        if !FileView::artifact_viewable(&path) {
            return;
        }
        let revision = file.read(cx).file_revision();
        self.load_blame(&file, cx);
        let host = self.host.clone();
        let media = FileView::previews(&path);
        let endpoint = if media {
            "read-file-binary"
        } else {
            "read-file"
        };
        let mut params = json!({ "cwd": cwd, "path": path });
        if cfg!(windows) && media && FileView::artifact_type(&path).is_some() {
            params["maxBytes"] = json!(32 * 1024 * 1024);
        }
        let read = cx.background_spawn(async move {
            if cfg!(windows) && media && let Some(result) = host.local_preview(&params) {
                return result.map(|(bytes, mime)| FileRead::Media(std::sync::Arc::new(bytes), mime))
                    .map_err(|error| format!("{error:#}"));
            }
            let request = host::Request::post(endpoint, Some(params));
            host.fetch(&request)
                .and_then(|response| host::json_body(&response))
                .and_then(|body| {
                    if media {
                        let bytes = body["contentsBase64"]
                            .as_str()
                            .context("file response has no binary contents")?;
                        let bytes = base64::Engine::decode(
                            &base64::engine::general_purpose::STANDARD,
                            bytes,
                        )?;
                        let mime = body["mimeType"].as_str().map(str::to_owned);
                        return Ok(FileRead::Media(std::sync::Arc::new(bytes), mime));
                    }
                    body["contents"]
                        .as_str()
                        .map(|text| FileRead::Text(text.to_owned(), body["mtimeMs"].as_u64()))
                        .context("file response has no text contents")
                })
                .map_err(|error| format!("{error:#}"))
        });
        let target = file.downgrade();
        cx.spawn(async move |root, cx| {
            let contents = read.await;
            let failed = contents.is_err();
            if target
                .update(cx, |file, cx| match contents {
                    Ok(FileRead::Media(bytes, mime)) => {
                        file.set_file_media(revision, Ok((bytes, mime)), cx)
                    }
                    Ok(FileRead::Text(text, mtime)) => {
                        let current = file.set_file_contents(revision, Ok(text), cx);
                        if current {
                            file.set_disk_mtime(mtime);
                        }
                        current
                    }
                    Err(error) => file.set_file_contents(revision, Err(error), cx),
                })
                .ok()
                != Some(true)
            {
                return;
            }
            root.update(cx, |root, cx| {
                if failed {
                    root.toast(Toast::danger("Could not open file"), cx);
                } else {
                    root.remember_file(&cwd, &path, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// `Files` (`thread.sidePanel.openFile`): the workspace's `Open file` tab, one per
    /// workspace, with the tree open and its filter focused.
    pub(crate) fn open_file_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = super::active_thread(self, cx) else {
            return;
        };
        let cwd = std::path::Path::new(thread.read(cx).cwd())
            .components()
            .as_path()
            .to_string_lossy()
            .into_owned();
        let open = self.files.iter().find_map(|(key, file)| {
            let file = file.read(cx);
            (file.path.is_empty() && file.workspace_root() == cwd).then_some(*key)
        });
        if let Some(key) = open {
            self.set_side(SidePanel::File(key), window, cx);
            return;
        }
        let file = cx.new(|_| FileView::browser(&cwd));
        cx.subscribe_in(&file, window, |root, file, request, window, cx| {
            root.navigate_file_tree(file, request, window, cx);
        })
        .detach();
        let key = self.next_file;
        self.next_file += 1;
        self.files.push((key, file.clone()));
        self.set_side(SidePanel::File(key), window, cx);
        file.update(cx, |file, cx| file.focus_file_search(window, cx));
    }

    /// `git.toggleBlame`: flips the active-line blame and loads it for the open file.
    pub(crate) fn toggle_git_blame(&mut self, cx: &mut Context<Self>) {
        cx.set_global(GitBlame(!GitBlame::enabled(cx)));
        for file in self
            .files
            .iter()
            .map(|(_, file)| file.clone())
            .collect::<Vec<_>>()
        {
            self.load_blame(&file, cx);
            file.update(cx, |_, cx| cx.notify());
        }
    }

    /// The host's `git-blame-file` for the open file, while blame is on.
    fn load_blame(&self, file: &Entity<FileView>, cx: &mut Context<Self>) {
        if !GitBlame::enabled(cx) {
            return;
        }
        let file_view = file.read(cx);
        if FileView::previews(&file_view.path) {
            return;
        }
        let revision = file_view.file_revision();
        let request = host::Request::post(
            "git-blame-file",
            Some(json!({ "cwd": file_view.workspace_root(), "path": file_view.path })),
        );
        let host = self.host.clone();
        let task = cx.background_spawn(async move {
            host.fetch(&request)
                .and_then(|response| host::json_body(&response))
                .map_err(|error| format!("{error:#}"))
        });
        let file = file.downgrade();
        cx.spawn(async move |_, cx| {
            let result = task.await;
            file.update(cx, |file, cx| file.set_blame(revision, result, cx))
                .ok();
        })
        .detach();
    }

    fn navigate_file_tree(
        &mut self,
        file: &Entity<FileView>,
        request: &FileTreeRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A save or close must not be lost to a thread switch.
        match request {
            FileTreeRequest::Save { contents, mtime } => {
                self.save_file(file, contents, *mtime, window, cx);
                return;
            }
            FileTreeRequest::Close => {
                if let Some(key) = self.files.iter().find(|(_, f)| f == file).map(|(k, _)| *k) {
                    self.close_side(SidePanel::File(key), window, cx);
                }
                return;
            }
            _ => {}
        }
        if super::active_thread(self, cx).is_none() || !self.files.iter().any(|(_, f)| f == file) {
            if let FileTreeRequest::Directory(directory) = request {
                file.update(cx, |file, cx| {
                    file.set_tree_directory(
                        directory,
                        Err("The workspace is no longer active".into()),
                        cx,
                    );
                });
            }
            return;
        }
        match request {
            FileTreeRequest::PinPreview => {
                let focus = window.focused(cx);
                self.sync(window, cx);
                if let Some(focus) = focus {
                    window.focus(&focus, cx);
                }
            }
            FileTreeRequest::Directory(directory) => {
                let root = file.read(cx).workspace_root();
                let directory = directory.clone();
                let host = self.host.clone();
                let request = host::Request::post(
                    "workspace-directory-entries",
                    Some(json!({
                        "hostId": "local", "workspaceRoot": root,
                        "directoryPath": if directory.is_empty() { None } else { Some(directory.as_str()) },
                        "includeHidden": true,
                    })),
                );
                let task = cx.background_spawn(async move {
                    host.fetch(&request)
                        .and_then(|response| host::json_body(&response))
                        .map_err(|error| format!("{error:#}"))
                });
                let file = file.downgrade();
                cx.spawn(async move |_, cx| {
                    let result = task.await;
                    file.update(cx, |file, cx| {
                        file.set_tree_directory(&directory, result, cx)
                    })
                    .ok();
                })
                .detach();
            }
            FileTreeRequest::Search { query, generation } => {
                let root = file.read(cx).workspace_root().to_owned();
                let query = query.clone();
                let generation = *generation;
                let bridge = self.bridge.clone();
                let file = file.downgrade();
                cx.spawn(async move |_, cx| {
                    let result = bridge
                        .request::<_, Value>(
                            "fuzzyFileSearch",
                            json!({ "query": query, "roots": [root], "cancellationToken": null }),
                        )
                        .await
                        .and_then(search_paths)
                        .map_err(|error| format!("{error:#}"));
                    file.update(cx, |file, cx| {
                        file.set_tree_search(generation, &query, result, cx)
                    })
                    .ok();
                })
                .detach();
            }
            FileTreeRequest::Open(path) => {
                let path = std::path::Path::new(path);
                if path.is_absolute()
                    || path
                        .components()
                        .any(|component| matches!(component, std::path::Component::ParentDir))
                {
                    self.toast(Toast::danger("File path is outside the workspace"), cx);
                    return;
                }
                // The `Open file` tab gives way to the file picked in its tree.
                let browser = file.read(cx).path.is_empty();
                self.open_file(
                    &OpenFile {
                        path: PathBuf::from(file.read(cx).workspace_root())
                            .join(path)
                            .to_string_lossy()
                            .into_owned(),
                        line: None,
                    },
                    window,
                    cx,
                );
                if let Some(file) = self.file_view() {
                    file.update(cx, |file, cx| {
                        // The picked file keeps the `Open file` tab's tree beside it.
                        if browser && !file.file_tree_open() {
                            file.toggle_file_tree(window, cx);
                        }
                        file.focus_file_tree(window, cx)
                    });
                }
                if browser
                    && let Some(key) = self.files.iter().find(|(_, f)| f == file).map(|(k, _)| *k)
                {
                    self.close_side(SidePanel::File(key), window, cx);
                }
            }
            FileTreeRequest::OpenTargets => {
                let view = file.read(cx);
                let params = json!({
                    "cwd": view.workspace_root(), "path": view.path, "line": view.line,
                });
                let host = self.host.clone();
                let task = cx.background_spawn(async move {
                    host.fetch(&host::Request::post("open-in-targets", Some(params)))
                        .and_then(|response| host::json_body(&response))
                        .map_err(|error| format!("{error:#}"))
                });
                let file = file.downgrade();
                cx.spawn_in(window, async move |_, cx| {
                    // `OpenTargets` holds app icons, which stay on the main thread.
                    let catalog = task.await.and_then(|value| {
                        serde_json::from_value::<OpenTargets>(value).map_err(|e| e.to_string())
                    });
                    file.update_in(cx, |file, window, cx| {
                        file.show_open_targets(catalog, window, cx)
                    })
                    .ok();
                })
                .detach();
            }
            FileTreeRequest::OpenIn(request) => self.launch_diff_target(request, cx),
            FileTreeRequest::SendAnnotations(comments) => {
                if self.send_artifact_annotations(comments, window, cx) {
                    file.update(cx, |file, cx| file.artifact_annotations_sent(cx));
                }
            }
            FileTreeRequest::Save { .. } | FileTreeRequest::Close => {}
        }
    }

    /// The host's `write-file` for an edited Files tab; a conflict or failure keeps the edit
    /// and shows `Could not save file`.
    fn save_file(
        &mut self,
        file: &Entity<FileView>,
        contents: &str,
        mtime: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = file.read(cx);
        let params = json!({
            "cwd": view.workspace_root(), "path": view.path,
            "content": contents, "expectedMtimeMs": mtime,
        });
        let host = self.host.clone();
        let write = cx.background_spawn(async move {
            let body = host
                .fetch(&host::Request::post("write-file", Some(params)))
                .and_then(|response| host::json_body(&response))
                .map_err(|error| format!("{error:#}"))?;
            match body["outcome"].as_str() {
                Some("saved") => Ok(body["mtimeMs"].as_u64()),
                _ => Err("the file changed on disk".to_owned()),
            }
        });
        let file = file.downgrade();
        cx.spawn_in(window, async move |root, cx| {
            let result = write.await;
            let failed = result.is_err();
            file.update_in(cx, |file, window, cx| file.saved(result, window, cx))
                .ok();
            if failed {
                root.update(cx, |root, cx| {
                    root.toast(Toast::danger("Could not save file"), cx)
                })
                .ok();
            }
        })
        .detach();
    }
}

fn search_paths(result: Value) -> Result<Vec<String>> {
    result["files"]
        .as_array()
        .context("file search response has no files")?
        .iter()
        .map(|file| {
            file["path"]
                .as_str()
                .map(str::to_owned)
                .context("file search result has no path")
        })
        .collect()
}
