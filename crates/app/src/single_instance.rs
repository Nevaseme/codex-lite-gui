//! Forwards arguments from a second process to the running app.

use anyhow::{Context as _, Result};
use async_channel::{Receiver, Sender};
use std::fs;
use std::io::{BufRead as _, BufReader, Write};
use std::path::Path;
use std::thread;

#[cfg(target_os = "linux")]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(target_os = "windows")]
use uds_windows::{UnixListener, UnixStream};

pub fn start(arguments: Vec<String>) -> Result<Option<Receiver<Vec<String>>>> {
    let path = crate::user_data::user_data_dir("codex-gpui").join("instance.sock");
    forward_or_bind(&path, arguments)
}

// Winsock's sockaddr_un holds at most 107 UTF-8 bytes, not 107 UTF-16 characters.
// Keep existing short endpoints so older launchers can still forward to a running app.
#[cfg(windows)]
fn socket_path(path: &Path) -> Result<std::path::PathBuf> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let fits = |p: &Path| p.to_str().is_some_and(|s| s.len() < 108);
    if fits(path) {
        return Ok(path.to_owned());
    }
    let mut key = DefaultHasher::new();
    path.hash(&mut key);
    let name = format!("{:016x}.sock", key.finish());
    // Keep each profile and ACP workspace separate, even for the same Windows user.
    for root in ["LOCALAPPDATA", "APPDATA", "USERPROFILE"] {
        if let Some(root) = std::env::var_os(root) {
            let candidate = Path::new(&root).join("codex-gpui").join(&name);
            if candidate.is_absolute() && fits(&candidate) {
                return Ok(candidate);
            }
        }
    }
    anyhow::bail!("Lite の起動用ソケットを作成できる短いユーザーパスがありません")
}

fn forward_or_bind(path: &Path, arguments: Vec<String>) -> Result<Option<Receiver<Vec<String>>>> {
    #[cfg(windows)]
    let endpoint = socket_path(path)?;
    #[cfg(windows)]
    let path = endpoint.as_path();
    fs::create_dir_all(path.parent().context("instance socket has no parent")?)
        .context("create instance socket directory")?;
    match UnixStream::connect(path) {
        Ok(mut stream) => {
            forward(&mut stream, &arguments)?;
            return Ok(None);
        }
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound
            ) =>
        {
            remove_stale_socket(path);
        }
        Err(error) => return Err(error).context("connect to running app"),
    }

    let listener = match UnixListener::bind(path) {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            let mut stream = UnixStream::connect(path).context("connect to running app")?;
            forward(&mut stream, &arguments)?;
            return Ok(None);
        }
        Err(error) => return Err(error).context("bind instance socket"),
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .context("secure instance socket")?;
    }

    let (sender, receiver) = async_channel::unbounded();
    thread::spawn(move || serve(listener, sender));
    Ok(Some(receiver))
}

fn forward(stream: &mut UnixStream, arguments: &[String]) -> Result<()> {
    serde_json::to_writer(&mut *stream, arguments).context("encode launch arguments")?;
    stream.write_all(b"\n").context("send launch arguments")?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn remove_stale_socket(path: &Path) {
    use std::os::unix::fs::FileTypeExt as _;
    if fs::metadata(path).is_ok_and(|metadata| metadata.file_type().is_socket()) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(target_os = "windows")]
fn remove_stale_socket(path: &Path) {
    use std::os::windows::fs::MetadataExt as _;
    // A Windows AF_UNIX socket is a reparse point. Never delete a regular file,
    // directory or symlink just because connecting to it failed.
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_attributes() & 0x400 != 0
        && !meta.is_dir()
        && !meta.is_symlink()
    {
        let _ = fs::remove_file(path);
    }
}

fn serve(listener: UnixListener, sender: Sender<Vec<String>>) {
    for connection in listener.incoming() {
        let Ok(mut stream) = connection else { continue };
        // The sender ends the message with a newline; a peer reset after that must not drop it.
        let mut message = Vec::new();
        let _ = BufReader::new(&mut stream).read_until(b'\n', &mut message);
        if let Ok(arguments) = serde_json::from_slice::<Vec<String>>(&message)
            && sender.send_blocking(arguments).is_err()
        {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_second_launch_arguments_to_primary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instance.sock");
        let receiver = forward_or_bind(&path, vec![]).unwrap().unwrap();
        let arguments = vec!["codex://threads/new".to_owned(), "/tmp/project".to_owned()];

        assert!(forward_or_bind(&path, arguments.clone()).unwrap().is_none());
        assert_eq!(receiver.recv_blocking().unwrap(), arguments);
    }

    #[cfg(windows)]
    #[test]
    fn long_profile_names_use_distinct_short_endpoints() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("長い名前".repeat(12));
        let first = dir.join("one/instance.sock");
        let second = dir.join("two/instance.sock");
        let endpoint = socket_path(&first).unwrap();
        assert!(endpoint.as_os_str().len() < 108);
        assert_ne!(endpoint, socket_path(&second).unwrap());
        fs::create_dir_all(endpoint.parent().unwrap()).unwrap();
        let listener = UnixListener::bind(&endpoint).unwrap();
        drop(listener);
        let receiver = forward_or_bind(&first, vec![]).unwrap().unwrap();
        let args = vec!["作業場所".to_owned()];
        assert!(forward_or_bind(&first, args.clone()).unwrap().is_none());
        assert_eq!(receiver.recv_blocking().unwrap(), args);
    }

    #[test]
    fn does_not_remove_a_regular_file_at_the_socket_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instance.sock");
        #[cfg(windows)]
        let path = socket_path(&path).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"keep").unwrap();

        assert!(forward_or_bind(&path, vec![]).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"keep");
        fs::remove_file(path).unwrap();
    }
}
