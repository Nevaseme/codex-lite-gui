//! Protocol shared by the GPUI client and its local session process.
use serde_json::Value;
use std::{
    env,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    time::Duration,
};
use uds_windows::UnixStream;

fn local() -> io::Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("LOCALAPPDATA missing"))
}

pub fn socket() -> io::Result<PathBuf> {
    let mut hash = DefaultHasher::new();
    // A launch from Explorer typically omits CODEX_HOME. A shell that explicitly
    // sets the same directory must reconnect to that very same session.
    let home = env::var_os("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))
        .ok_or_else(|| io::Error::other("Codex home missing"))?;
    home.canonicalize().unwrap_or(home).hash(&mut hash);
    // AF_UNIX only, in the user's private profile. Never use a shared temporary directory.
    Ok(local()?
        .join("CodexLite")
        .join(format!("{:x}.sock", hash.finish())))
}

#[allow(dead_code)]
pub fn cli() -> io::Result<PathBuf> {
    let path = env::var_os("CODEX_BIN")
        .map(PathBuf::from)
        .unwrap_or(local()?.join(r"Programs\OpenAI\Codex\bin\codex.exe"));
    if !path.is_absolute() || !path.is_file() {
        return Err(io::Error::other(
            "CODEX_BIN must be the absolute path to codex.exe",
        ));
    }
    Ok(path)
}

pub fn control(value: Value) -> io::Result<Value> {
    let mut stream = UnixStream::connect(socket()?)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    writeln!(stream, "{value}")?;
    let mut result = String::new();
    BufReader::new(stream).read_line(&mut result)?;
    Ok(serde_json::from_str(&result)?)
}
