//! Reuse the exact distribution already installed by npx. This avoids keeping an npm
//! launcher alive, and works when npx has lost its own cache wrapper's package.json.
//! Never rewrite the user's settings, change package version or download from here.
use std::{
    env, fs,
    path::{Path, PathBuf},
};
mod discovery;
pub use discovery::stdio;
const PACKAGE: &str = "@sohampatwardhan/kiro-mcp-server";
const VERSION: &str = "0.1.1";
fn pinned(config: &str) -> Option<PathBuf> {
    let table = config.parse::<toml::Table>().ok()?;
    let entry = table.get("mcp_servers")?.get("kiro")?;
    if entry.get("enabled").and_then(|b| b.as_bool()) == Some(false) {
        return None;
    }
    let npx = PathBuf::from(entry.get("command")?.as_str()?);
    let args = entry.get("args")?.as_array()?;
    if !npx.is_absolute()
        || npx.file_name()? != "npx.exe"
        || args.len() != 2
        || args[0].as_str()? != "-y"
        || args[1].as_str()? != format!("{PACKAGE}@{VERSION}")
    {
        return None;
    }
    Some(npx.with_file_name("node.exe"))
}
fn installed(root: &Path) -> Option<PathBuf> {
    let dir = root.join("node_modules").join(PACKAGE);
    let pkg: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("package.json")).ok()?).ok()?;
    if pkg["name"] != PACKAGE
        || pkg["version"] != VERSION
        || pkg["bin"]["kiro-mcp-server"] != "dist/src/index.js"
    {
        return None;
    }
    let entry = dir.join("dist/src/index.js");
    if !entry.is_file()
        || !entry
            .canonicalize()
            .ok()?
            .starts_with(root.canonicalize().ok()?)
    {
        return None;
    }
    Some(entry)
}
pub fn cached_server() -> Option<(PathBuf, PathBuf)> {
    if env::var_os("CODEX_LITE_ORIGINAL_MCP").is_some() {
        return None;
    }
    let home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|s| PathBuf::from(s).join(".codex")))?;
    let node = pinned(&fs::read_to_string(home.join("config.toml")).ok()?)?;
    if !node.is_file() {
        return None;
    }
    let cache = PathBuf::from(env::var_os("LOCALAPPDATA")?).join("npm-cache/_npx");
    let mut found = fs::read_dir(&cache)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_hexdigit())
        })
        .filter_map(|e| installed(&e.path()));
    let entry = found.next()?;
    if found.next().is_some() {
        return None;
    }
    Some((node, entry))
}
#[test]
fn only_exact_npx_launch_is_eligible() {
    let sample = r#"[mcp_servers.kiro]
command='C:\Programs\Volta\npx.exe'
args=['-y','@sohampatwardhan/kiro-mcp-server@0.1.1']"#;
    assert!(pinned(sample).unwrap().ends_with("node.exe"));
    for s in [
        sample.replace("0.1.1", "latest"),
        sample.replace("-y", "--other"),
        format!("{sample}\nenabled=false"),
    ] {
        assert!(pinned(&s).is_none())
    }
}
