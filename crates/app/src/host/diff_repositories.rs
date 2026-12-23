use super::*;
use std::io::Read as _;
use ui::screens::diff::panel::ReviewRepository;

const OWNER_LIMIT: u64 = 65_536;

fn output(cwd: &Path, args: &[&str]) -> Result<Option<Vec<u8>>> {
    let output = git::command(cwd, args)
        .output()
        .context("read Git repository metadata")?;
    Ok(output.status.success().then_some(output.stdout))
}

fn git_root(cwd: &Path) -> Result<Option<PathBuf>> {
    if !cwd.is_dir() {
        return Ok(None);
    }
    let Some(root) = output(cwd, &["rev-parse", "--show-toplevel"])? else {
        return Ok(None);
    };
    let root = String::from_utf8(root).context("Git root must be UTF-8")?;
    Ok(Some(Path::new(root.trim_end_matches('\n')).canonicalize()?))
}

fn choice(root: &Path, cwd: &Path, name: String) -> ReviewRepository {
    ReviewRepository {
        root: root.to_string_lossy().into_owned(),
        cwd: cwd.to_string_lossy().into_owned(),
        name,
    }
}

fn worktree_label(id: &str) -> String {
    let reserved = matches!(id, "con" | "prn" | "aux" | "nul")
        || ["com", "lpt"].iter().any(|prefix| {
            id.strip_prefix(*prefix)
                .is_some_and(|suffix| matches!(suffix.as_bytes(), [b'1'..=b'9']))
        });
    let named = (1..=64).contains(&id.len())
        && !reserved
        && !(id.len() >= 4 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
        && id.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        });
    if !named {
        return format!("Worktree {id}");
    }
    let mut label = id.replace('-', " ");
    label[..1].make_ascii_uppercase();
    label
}

pub(super) fn discover(host: &LocalHost, thread: &str, cwd: &str) -> Result<Vec<ReviewRepository>> {
    let home = &host.home;
    let cwd = Path::new(cwd);
    ensure!(cwd.is_absolute(), "review cwd must be absolute");
    let resolved = match cwd.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => cwd.to_path_buf(),
        Err(error) => return Err(error).context("resolve review workspace"),
    };
    let cwd = resolved.as_path();
    let managed = home
        .canonicalize()
        .unwrap_or_else(|_| home.to_path_buf())
        .join("worktrees");
    let state = host.read_global_fields(
        &[
            "local-projects",
            "thread-project-assignments",
            "projectless-thread-ids",
        ],
        true,
        true,
    )?;
    let projects = state["local-projects"].as_object();
    let project = if cfg!(windows) {
        // The sidebar already resolved legacy IDs, explicit moves and opt-outs.
        // Never pick a different project merely because cwd is inside its roots.
        let membership = project_sync::membership(&state);
        membership
            .owner(thread, &cwd.to_string_lossy())
            .and_then(|id| projects?.get(id))
    } else {
        let assignment = &state["thread-project-assignments"][thread];
        projects.and_then(|projects| {
            if assignment["projectKind"] == "local" {
                assignment["projectId"]
                    .as_str()
                    .and_then(|id| projects.values().find(|project| project["id"] == id))
            } else {
                projects
                    .values()
                    .filter_map(|project| {
                        let score = project["rootPaths"]
                            .as_array()?
                            .iter()
                            .filter_map(Value::as_str)
                            .filter_map(|root| Path::new(root).canonicalize().ok())
                            .filter(|root| cwd.starts_with(root))
                            .map(|root| root.as_os_str().len())
                            .max()?;
                        Some((project, score))
                    })
                    .max_by_key(|(_, score)| *score)
                    .map(|(project, _)| project)
            }
        })
    };
    let roots = project.and_then(|project| project["rootPaths"].as_array());
    let mut candidates = roots
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    candidates.push(cwd.to_path_buf());
    let mut seen = HashSet::new();
    let mut choices: Vec<ReviewRepository> = Vec::new();
    for candidate in candidates {
        ensure!(candidate.is_absolute(), "project roots must be absolute");
        let Some(root) = git_root(&candidate)? else {
            continue;
        };
        let candidate = candidate.canonicalize().context("resolve project path")?;
        if !seen.insert(root.clone()) {
            if candidate == cwd
                && let Some(selected) = choices
                    .iter_mut()
                    .find(|choice| Path::new(&choice.root) == root)
            {
                selected.cwd = candidate.to_string_lossy().into_owned();
            }
            continue;
        }
        let name = root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        choices.push(choice(&root, &candidate, name));
    }
    let mut worktrees = Vec::new();
    for repository in &choices {
        let root = Path::new(&repository.root);
        let Some(list) = output(root, &["worktree", "list", "--porcelain", "-z"])? else {
            continue;
        };
        for row in list.split(|byte| *byte == 0) {
            let Some(path) = row.strip_prefix(b"worktree ") else {
                continue;
            };
            let path = Path::new(std::str::from_utf8(path).context("worktree path must be UTF-8")?);
            let Ok(path) = path.canonicalize() else {
                continue;
            };
            if !seen.insert(path.clone()) {
                continue;
            }
            let Some(owner) = output(&path, &["rev-parse", "--git-path", "codex-thread.json"])?
            else {
                continue;
            };
            let owner = String::from_utf8(owner).context("worktree owner path must be UTF-8")?;
            let owner = path.join(owner.trim_end_matches('\n'));
            let Ok(owner_file) = fs::File::open(owner) else {
                continue;
            };
            let mut bytes = Vec::new();
            if owner_file
                .take(OWNER_LIMIT + 1)
                .read_to_end(&mut bytes)
                .is_err()
                || bytes.len() as u64 > OWNER_LIMIT
            {
                continue;
            }
            let Ok(owner) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            if owner["version"] != 1 || owner["ownerThreadId"] != thread {
                continue;
            }
            let relative = Path::new(&repository.cwd)
                .strip_prefix(root)
                .unwrap_or_else(|_| Path::new(""));
            let directory = path.join(relative);
            let directory = if directory.is_dir() {
                directory
            } else {
                path.clone()
            };
            let name = if path.starts_with(&managed) {
                worktree_label(
                    &path
                        .parent()
                        .and_then(Path::file_name)
                        .unwrap_or_default()
                        .to_string_lossy(),
                )
            } else {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            };
            worktrees.push(choice(&path, &directory, name));
        }
    }
    choices.extend(worktrees);
    Ok(choices)
}
