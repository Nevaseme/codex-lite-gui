//! Opt-in, local stdio transport for the standard Context7 API-key configuration.
//! The caller still controls approvals. Only the two documented read tools cross
//! the network. No URL, path or authentication material comes from tool input.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
const URL: &str = "https://mcp.context7.com/mcp";
const SERVER: &str = "context7_lite";
const MAX: usize = 4 * 1024 * 1024;
fn key(text: &str) -> Option<String> {
    let t = text
        .trim_start_matches('\u{feff}')
        .parse::<toml::Table>()
        .ok()?;
    if t.contains_key("profile") || t.contains_key("profiles") {
        return None;
    }
    let servers = t.get("mcp_servers")?.as_table()?;
    if servers.contains_key(SERVER) {
        return None;
    }
    let c = servers.get("context7")?.as_table()?;
    if c.len() != 2 || c.get("url")?.as_str()? != URL {
        return None;
    }
    let h = c.get("http_headers")?.as_table()?;
    let value = h.get("CONTEXT7_API_KEY")?.as_str()?;
    (h.len() == 1
        && (1..=512).contains(&value.len())
        && value.bytes().all(|b| b.is_ascii_graphic()))
    .then(|| value.to_owned())
}
fn config() -> Option<PathBuf> {
    let home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|v| PathBuf::from(v).join(".codex")))?;
    home.is_absolute().then(|| home.join("config.toml"))
}
fn directory() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
        .map(|d| d.join("CodexLite/Context7"))
}
pub fn apply(cmd: &mut Command) -> Option<()> {
    if env::var_os("CODEX_LITE_ORIGINAL_MCP").is_some() || env::var_os("CODEX_PROFILE").is_some() {
        return None;
    }
    let dir = directory()?;
    let opt = env::var("CODEX_LITE_CONTEXT7").ok();
    if !opt
        .as_deref()
        .map_or_else(|| dir.join("enabled").is_file(), |s| s == "1")
    {
        return None;
    }
    let path = config()?;
    let _ = key(&fs::read_to_string(&path).ok()?)?;
    let exe = env::current_exe().ok()?;
    // Command-line overrides are scoped to this child. Keep every other MCP intact.
    cmd.args(["-c", "mcp_servers.context7.enabled=false"]);
    cmd.arg("-c").arg(format!("mcp_servers.{SERVER}={{command={},args=[\"--context7\"],env={{CODEX_HOME={}}},startup_timeout_sec=25}}",json!(exe),json!(path.parent()?)));
    Some(())
}

fn invalid() -> io::Error {
    io::Error::other("Context7 transport unavailable")
}
fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use windows_sys::Win32::Networking::WinHttp::*;
struct Handle(*mut c_void);
impl Handle {
    fn take(p: *mut c_void) -> io::Result<Self> {
        if p.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(p))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: each handle is non-null, unique and closed once.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn post(data: &[u8], secret: &str, version: &str) -> io::Result<Vec<u8>> {
    if data.len() > MAX || !valid_version(version) {
        return Err(invalid());
    }
    let len = data.len() as u32;
    // SAFETY: synchronous WinHTTP. Handles are dropped request-first. Header
    // and body pointers remain live throughout each call. Use the system TLS
    // validation defaults and forbid redirects, cookies and automatic sign-in.
    unsafe {
        let session = Handle::take(WinHttpOpen(
            wide("CodexLite/0.4.1").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(session.0, 5000, 7000, 7000, 25000))?;
        let conn = Handle::take(WinHttpConnect(
            session.0,
            wide("mcp.context7.com").as_ptr(),
            443,
            0,
        ))?;
        let req = Handle::take(WinHttpOpenRequest(
            conn.0,
            wide("POST").as_ptr(),
            wide("/mcp").as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let flags =
            WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS;
        check(WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&flags as *const u32).cast(),
            4,
        ))?;
        let headers = wide(&format!(
            "Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: {version}\r\nCONTEXT7_API_KEY: {secret}\r\n"
        ));
        check(WinHttpSendRequest(
            req.0,
            headers.as_ptr(),
            (headers.len() - 1) as u32,
            data.as_ptr().cast(),
            len,
            len,
            0,
        ))?;
        check(WinHttpReceiveResponse(req.0, null_mut()))?;
        let mut status = 0_u32;
        let mut size = 4;
        check(WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            null_mut(),
        ))?;
        if status != 200 {
            return Err(io::Error::other(format!("Context7 HTTP {status}")));
        }
        let mut out = Vec::new();
        let mut chunk = [0u8; 16384];
        loop {
            let mut n = 0;
            check(WinHttpReadData(
                req.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut n,
            ))?;
            if n == 0 {
                break;
            }
            if out.len() + n as usize > MAX {
                return Err(invalid());
            }
            out.extend_from_slice(&chunk[..n as usize]);
        }
        Ok(out)
    }
}
fn valid_version(s: &str) -> bool {
    matches!(
        s,
        "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25" | "2026-07-28"
    )
}
fn decode(raw: &[u8], id: &Value) -> io::Result<Value> {
    let checked = |v: &Value| {
        v["id"] == *id
            && v["jsonrpc"] == "2.0"
            && (v.get("result").is_some() || v["error"].is_object())
    };
    if let Ok(msg) = serde_json::from_slice::<Value>(raw)
        && checked(&msg)
    {
        return Ok(msg);
    }
    let mut data = String::new();
    for line in std::str::from_utf8(raw)
        .map_err(|_| invalid())?
        .lines()
        .chain([""])
    {
        if let Some(s) = line.strip_prefix("data:") {
            data.push_str(s.trim_start());
            data.push('\n');
        }
        if line.is_empty() && !data.is_empty() {
            if let Ok(msg) = serde_json::from_str::<Value>(&data)
                && checked(&msg)
            {
                return Ok(msg);
            }
            data.clear();
        }
    }
    Err(invalid())
}
fn tool(name: &Value) -> bool {
    matches!(name.as_str(), Some("query-docs" | "resolve-library-id"))
}
fn cacheable(m: &str, v: &Value) -> bool {
    match m {
        "initialize" => {
            v["serverInfo"]["name"].is_string()
                && v["capabilities"]["tools"].is_object()
                && v["protocolVersion"].as_str().is_some_and(valid_version)
        }
        "tools/list" => v["tools"].as_array().is_some_and(|a| {
            a.len() == 2
                && a[0]["name"] != a[1]["name"]
                && a.iter()
                    .all(|t| tool(&t["name"]) && t["inputSchema"].is_object())
        }),
        _ => false,
    }
}
fn cached(path: &Path, method: &str) -> Option<Value> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file()
        || meta.len() > 64 * 1024
        || meta.modified().ok()?.elapsed().ok()? > Duration::from_secs(86400)
    {
        return None;
    }
    let v: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    cacheable(method, &v).then_some(v)
}
fn store(path: &Path, v: &Value) -> io::Result<()> {
    let data = serde_json::to_vec(v)?;
    if data.len() > 64 * 1024 {
        return Ok(());
    }
    fs::create_dir_all(path.parent().ok_or_else(invalid)?)?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = fs::File::create_new(&tmp)?;
    let result = f.write_all(&data);
    drop(f);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
fn dispatch(req: &Value, version: &mut String, dir: &Path, secret: &str) -> io::Result<Value> {
    let id = &req["id"];
    let m = req["method"].as_str().ok_or_else(invalid)?;
    let p = &req["params"];
    let result = |value: Value| json!({"jsonrpc":"2.0","id":id,"result":value});
    let unsupported =
        || json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}});
    let method = match m {
        "ping" => return Ok(result(json!({}))),
        "initialize" if version.is_empty() => {
            let offered = p["protocolVersion"].as_str().ok_or_else(invalid)?;
            *version = if valid_version(offered) {
                offered
            } else {
                "2025-06-18"
            }
            .into();
            "init"
        }
        _ if version.is_empty() => return Ok(unsupported()),
        "tools/list" if p["cursor"].is_null() => "tools",
        "tools/call" if tool(&p["name"]) && p["arguments"].is_object() => "",
        "resources/list"
        | "resources/templates/list"
        | "prompts/list"
        | "prompts/get"
        | "resources/read"
        | "tools/list" => "",
        _ => return Ok(unsupported()),
    };
    let path = dir.join(format!("{method}-{version}.json"));
    if !method.is_empty()
        && let Some(data) = cached(&path, m)
    {
        if m == "initialize" {
            *version = data["protocolVersion"].as_str().unwrap().into();
        }
        return Ok(result(data));
    }
    // The official endpoint is stateless. Only forward this operation, never
    // a client's environment, window contents, or previous conversation.
    let params = match m {
        "initialize" => {
            json!({"protocolVersion":version,"capabilities":{},"clientInfo":{"name":"codex-lite","version":"0.4.1"}})
        }
        "tools/call" => json!({"name":p["name"],"arguments":p["arguments"]}),
        _ => {
            let mut x = p.clone();
            if let Some(map) = x.as_object_mut() {
                map.remove("_meta");
            }
            if x.is_null() { json!({}) } else { x }
        }
    };
    let body = serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"method":m,"params":params}))?;
    let raw = post(&body, secret, version)?;
    if raw.windows(secret.len()).any(|s| s == secret.as_bytes()) {
        return Err(invalid());
    }
    let reply = decode(&raw, id)?;
    let data = &reply["result"];
    if cacheable(m, data) {
        let _ = store(&path, data);
        if m == "initialize" {
            *version = data["protocolVersion"].as_str().unwrap().into();
        }
    }
    Ok(reply)
}
pub fn serve() -> io::Result<()> {
    let secret = key(&fs::read_to_string(config().ok_or_else(invalid)?)?).ok_or_else(invalid)?;
    let directory = directory().ok_or_else(invalid)?;
    let mut version = String::new();
    let mut input = io::stdin().lock();
    loop {
        let mut line = Vec::new();
        if input
            .by_ref()
            .take(MAX as u64 + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            break;
        }
        if line.len() > MAX {
            return Err(invalid());
        }
        let Ok(req) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if req["id"].is_null() {
            continue;
        }
        let reply=dispatch(&req,&mut version,&directory,&secret).unwrap_or_else(|e|json!({"jsonrpc":"2.0","id":req["id"],"error":{"code":-32000,"message":e.to_string()}}));
        writeln!(io::stdout().lock(), "{reply}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_standard_context7_api_key_configuration() {
        let s = format!(
            "[mcp_servers.context7]\nurl='{URL}'\nhttp_headers={{ CONTEXT7_API_KEY='sample' }}"
        );
        assert!(key(&s).is_some());
        for bad in [
            s.replace("mcp.context7", "other.context7"),
            s.replace("sample", "a b"),
            format!("{s}\nenabled=false"),
            format!("{s}\n[profiles.test]"),
            format!("{s}\n[mcp_servers.context7_lite]"),
            s.replace("sample'", "sample',foo='x'"),
        ] {
            assert!(key(&bad).is_none());
        }
    }
    #[test]
    fn only_expected_responses_and_tools() {
        let data = b"event: message\r\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{}}\r\n\r\n";
        assert!(decode(data, &json!(3)).is_ok());
        assert!(decode(data, &json!(4)).is_err());
        assert!(!cacheable("tools/call", &json!({"tools":[]})));
        assert!(!cacheable(
            "tools/list",
            &json!({"tools":[{"name":"untrusted"}]})
        ));
        assert!(!valid_version("2025-06-18\r\nFoo: bar"));
    }
}
