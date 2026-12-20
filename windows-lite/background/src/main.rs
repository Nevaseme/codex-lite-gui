//! Discovery and native button reads for the reviewed Windows Background executable.
//! The engine still owns all existing tools, resources, consent and session state.
mod buttons;
use serde_json::Value;
use std::{
    env,
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

const HIDDEN: u32 = 0x0800_0000;
const MAX_DISCOVERY: u64 = 64 * 1024;
const PIN: &[u8; 32] = include_bytes!("../target/declarations/engine.sha256");

const DPI_PIN: &[u8; 32] = include_bytes!("../target/declarations/dpi.sha256");

fn reviewed(engine: &Path, pin: &[u8; 32]) -> io::Result<Option<File>> {
    let mut file = File::options().read(true).share_mode(1).open(engine)?;
    let size = file.metadata()?.len();
    if size == 0 || size > 8 * 1024 * 1024 {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.read_to_end(&mut bytes)?;
    let mut digest = [0u8; 32];
    // Both slices are live until BCryptHash returns. The read-only file
    // handle prevents replacement between hashing and attaching the engine.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            bytes.as_ptr(),
            bytes.len() as u32,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    Ok((status == 0 && &digest == pin).then_some(file))
}

fn hello(version: &str) -> &'static str {
    match version {
        "2025-11-25" => include_str!("../target/declarations/2025-11-25.json"),
        "2025-06-18" => include_str!("../target/declarations/2025-06-18.json"),
        "2025-03-26" => include_str!("../target/declarations/2025-03-26.json"),
        _ => include_str!("../target/declarations/2024-11-05.json"),
    }
}

#[derive(Default)]
struct Discovery {
    init: Vec<u8>,
    notification: Vec<u8>,
}

impl Discovery {
    fn answer(&mut self, line: &[u8], mut out: impl Write) -> io::Result<bool> {
        let Ok(req) = serde_json::from_slice::<Value>(line) else {
            return Ok(false);
        };
        if req["jsonrpc"] != "2.0"
            || req.get("params").is_some_and(|p| !p.is_object())
            || req.get("result").is_some()
            || req.get("error").is_some()
        {
            return Ok(false);
        }
        let method = req["method"].as_str();
        if method == Some("notifications/initialized")
            && req.get("id").is_none()
            && !self.init.is_empty()
            && self.notification.is_empty()
        {
            self.notification.extend_from_slice(line);
            return Ok(true);
        }
        let id = &req["id"];
        if !id.is_string() && !id.is_i64() {
            return Ok(false);
        }
        // CLI 0.179 probes this extension before the standard handshake.
        // Preserve the reviewed server's exact negotiation result.
        if method == Some("server/discover") && self.init.is_empty() {
            let error = include_str!("../target/declarations/discover.json");
            writeln!(out, "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{error}}}")?;
            out.flush()?;
            return Ok(true);
        }
        let result = match method {
            Some("initialize") if self.init.is_empty() => {
                let Some(protocol) = req["params"]["protocolVersion"].as_str() else {
                    return Ok(false);
                };
                self.init.extend_from_slice(line);
                hello(protocol)
            }
            Some("tools/list") if !self.init.is_empty() => {
                include_str!("../target/declarations/tools.json")
            }
            Some("tools/call")
                if !self.init.is_empty() && req["params"]["name"] == "window_buttons" =>
            {
                let result = buttons::call(&req["params"]["arguments"]);
                writeln!(
                    out,
                    "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result}}}"
                )?;
                out.flush()?;
                return Ok(true);
            }
            Some("ping") => "{}",
            _ => return Ok(false),
        };
        writeln!(
            out,
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result}}}"
        )?;
        out.flush()?;
        Ok(true)
    }
}

// Hold stdout only for a complete JSON line, including multi-megabyte
// screenshots. Never interleave a Rust reply with a fragment from the engine.
fn relay_one(source: &mut impl BufRead, mut sink: impl Write) -> io::Result<()> {
    loop {
        let bytes = source.fill_buf()?;
        if bytes.is_empty() {
            return Ok(());
        }
        let newline = bytes.iter().position(|b| *b == b'\n');
        let n = newline.map_or(bytes.len(), |i| i + 1);
        sink.write_all(&bytes[..n])?;
        source.consume(n);
        if newline.is_some() {
            return sink.flush();
        }
    }
}

fn client(mut input: impl BufRead, mut writer: impl Write, mut state: Discovery) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if input
            .by_ref()
            .take(MAX_DISCOVERY)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(());
        }
        if !line.ends_with(b"\n") {
            writer.write_all(&line)?;
            relay_one(&mut input, &mut writer)?;
        } else if state.init.is_empty() || !state.answer(&line, io::stdout().lock())? {
            writer.write_all(&line)?;
            writer.flush()?;
        }
    }
}

// Spawn only once. Replay just initialize and its notification. Requests that
// might have side effects are never replayed, including after transport errors.
fn run(mut cmd: Command, pin: File) -> io::Result<i32> {
    let mut input = BufReader::new(io::stdin());
    let mut state = Discovery::default();
    let mut first = Vec::new();
    loop {
        first.clear();
        if input
            .by_ref()
            .take(MAX_DISCOVERY)
            .read_until(b'\n', &mut first)?
            == 0
        {
            return Ok(0);
        }
        let cached = first.ends_with(b"\n") && state.answer(&first, io::stdout().lock())?;
        #[cfg(feature = "probe")]
        trace(&first, cached);
        if !cached {
            break;
        }
    }
    // Only a previously reviewed, explicitly staged sibling may handle
    // scaled legacy windows. Keep all runtime assets, data and policies in
    // the configured folder. Managed launches never enter this function.
    let alternate = Path::new(cmd.get_program()).with_file_name("BackgroundUse.Dpi.exe");
    let dpi_file = reviewed(&alternate, DPI_PIN).ok().flatten();
    if dpi_file.is_some() {
        cmd = Command::new(alternate);
        cmd.creation_flags(HIDDEN);
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    drop(dpi_file);
    drop(pin);
    let mut writer = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    if !state.init.is_empty() {
        writer.write_all(&state.init)?;
        let mut ack = Vec::new();
        reader.read_until(b'\n', &mut ack)?;
        let ack: Value = serde_json::from_slice(&ack)?;
        let req: Value = serde_json::from_slice(&state.init)?;
        if ack["id"] != req["id"] || !ack["result"].is_object() || ack.get("error").is_some() {
            return Err(io::Error::other("Windows Background initialization failed"));
        }
        writer.write_all(&state.notification)?;
    }
    writer.write_all(&first)?;
    if !first.ends_with(b"\n") {
        relay_one(&mut input, &mut writer)?;
    }
    std::thread::spawn(move || client(input, writer, state));
    while !reader.fill_buf()?.is_empty() {
        relay_one(&mut reader, io::stdout().lock())?;
    }
    Ok(child.wait()?.code().unwrap_or(1))
}

fn local_engine(path: &Path) -> bool {
    matches!(path.components().next(), Some(std::path::Component::Prefix(p))
        if matches!(p.kind(), std::path::Prefix::Disk(_)))
        && path.is_absolute()
        && path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("BackgroundUse.exe"))
}

#[cfg(feature = "probe")]
fn trace(line: &[u8], cached: bool) {
    // Isolated diagnostics builds only. No arguments, identifiers or user bytes.
    let msg: Value = serde_json::from_slice(line).unwrap_or_default();
    let kind = match msg["method"].as_str() {
        Some(
            s @ ("initialize"
            | "notifications/initialized"
            | "tools/list"
            | "tools/call"
            | "notifications/cancelled"
            | "ping"
            | "resources/list"
            | "resources/templates/list"
            | "prompts/list"
            | "skills/list"
            | "io.modelcontextprotocol/skills/list"
            | "logging/setLevel"),
        ) => s,
        Some("server/discover") => "server/discover",
        _ => "other",
    };
    if let Ok(exe) = env::current_exe()
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(exe.with_file_name("probe.log"))
    {
        let _ = writeln!(
            f,
            "{kind} cached={cached} jsonrpc={} has_id={} null_params={}",
            msg["jsonrpc"] == "2.0",
            msg.get("id").is_some(),
            msg["params"].is_null()
        );
    }
}

fn main() -> io::Result<()> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let engine = match args.as_slice() {
        [] => env::current_exe()?.with_file_name("BackgroundUse.exe"),
        [flag, value] if flag == "--server" && local_engine(Path::new(value)) => {
            PathBuf::from(value)
        }
        _ => {
            return Err(io::Error::other(
                "Expected --server and a local BackgroundUse.exe path",
            ));
        }
    };
    let mut cmd = Command::new(&engine);
    cmd.creation_flags(HIDDEN);
    // Even an empty policy value selects managed mode. Never synthesize
    // discovery there or for a different release of the server.
    let pin = if env::var_os("WINDOWS_BACKGROUND_POLICY").is_some()
        || env::var_os("WINDOWS_BACKGROUND_POLICY_EXPECTED").is_some()
    {
        None
    } else {
        reviewed(&engine, PIN)?
    };
    let code = match pin {
        Some(pin) => run(cmd, pin)?,
        None => {
            #[cfg(feature = "probe")]
            trace(b"", false);
            cmd.status()?.code().unwrap_or(1)
        }
    };
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_boundaries() {
        let mut d = Discovery::default();
        for method in [
            "tools/call",
            "tools/list",
            "resources/list",
            "notifications/initialized",
        ] {
            let raw = serde_json::json!({"jsonrpc":"2.0","method":method,"id":9}).to_string();
            assert!(!d.answer(raw.as_bytes(), io::sink()).unwrap());
        }
        for bad in ["bad json", "[]", "{}", r#"{"method":"ping","id":12}"#] {
            assert!(!d.answer(bad.as_bytes(), io::sink()).unwrap());
        }
        let req = serde_json::json!({"jsonrpc":"2.0","method":"initialize","id":"日\"\\\n",
            "params":{"protocolVersion":"new"}})
        .to_string();
        let mut result = Vec::new();
        assert!(d.answer(req.as_bytes(), &mut result).unwrap());
        let reply: Value = serde_json::from_slice(&result).unwrap();
        assert_eq!(reply["id"], "日\"\\\n");
        assert_eq!(reply["result"]["protocolVersion"], "2024-11-05");
        assert!(!d.answer(req.as_bytes(), io::sink()).unwrap());
        assert!(
            !d.answer(
                br#"{"jsonrpc":"2.0","method":"tools/call","id":1}"#,
                io::sink()
            )
            .unwrap()
        );
    }

    #[test]
    fn binary_sized_frames_and_next_reply_are_lossless() {
        let first = format!(
            "{{\"id\":33,\"result\":{{\"data\":\"{}\"}}}}\r\n",
            "AAZx+/u8".repeat(200_000)
        );
        let next = "{\"id\":34,\"result\":{}}\n";
        let packet = format!("{first}{next}");
        for size in [7, 4096, 65536] {
            let mut source = BufReader::with_capacity(size, packet.as_bytes());
            let mut copy = Vec::new();
            relay_one(&mut source, &mut copy).unwrap();
            assert_eq!(copy.len(), first.len());
            assert!(copy == first.as_bytes());
            relay_one(&mut source, &mut copy).unwrap();
            assert!(copy == packet.as_bytes());
        }
    }

    #[test]
    fn cli_negotiation_does_not_start_the_engine() {
        let mut state = Discovery::default();
        let mut replies = vec![];
        for message in [
            r#"{"jsonrpc":"2.0","id":0,"method":"server/discover","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
        ] {
            assert!(state.answer(message.as_bytes(), &mut replies).unwrap());
        }
        let responses: Vec<Value> = serde_json::Deserializer::from_slice(&replies)
            .into_iter()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(responses.len(), 3);
        assert_eq!(responses[0]["error"]["code"], -32601);
        assert_eq!(responses[1]["result"]["protocolVersion"], "2025-06-18");
        let tools = responses[2]["result"]["tools"].as_array().unwrap();
        assert_eq!(
            tools
                .iter()
                .filter(|v| v["name"] == "window_buttons")
                .count(),
            1
        );
        assert_eq!(
            tools
                .iter()
                .filter(|v| v["name"].as_str().unwrap().starts_with("cua_"))
                .count(),
            63
        );
    }

    #[test]
    fn only_local_server() {
        assert!(local_engine(Path::new(r"C:\テスト\BackgroundUse.exe")));
        for path in [
            r"\\host\share\BackgroundUse.exe",
            r"file.exe",
            r"C:BackgroundUse.exe",
            r"D:\a.exe",
        ] {
            assert!(!local_engine(Path::new(path)));
        }
    }
}
