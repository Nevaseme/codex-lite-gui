//! Static discovery for @sohampatwardhan/kiro-mcp-server 0.1.1 (MIT, see LICENSE).
//! Metadata only. The actual server owns all tools, subscriptions and permissions.
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};

const INIT: &str = include_str!("init.json");
const TOOLS: &str = include_str!("tools.json");
const TEMPLATES: &str = include_str!("templates.json");
const MAX: u64 = 128 * 1024;

#[derive(Default)]
struct Discovery {
    init: Option<Value>,
    ready: bool,
}

impl Discovery {
    fn reply(&mut self, req: Value, mut out: impl Write) -> io::Result<bool> {
        if req["jsonrpc"] != "2.0" {
            return Ok(false);
        }
        let method = req["method"].as_str().unwrap_or("");
        let id = &req["id"];
        if id.is_null() {
            if method == "notifications/initialized" && self.init.is_some() && !self.ready {
                self.ready = true;
                return Ok(true);
            }
            return Ok(false);
        }
        if !id.is_string() && !id.is_number() {
            return Ok(false);
        }
        let empty = req["params"].is_null()
            || req["params"].as_object().is_some_and(|p| {
                p.keys()
                    .all(|k| k == "_meta" || (k == "cursor" && p[k].is_null()))
            });
        let result = match method {
            "server/discover" if self.init.is_none() => {
                writeln!(
                    out,
                    "{}",
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})
                )?;
                return Ok(true);
            }
            "initialize" if self.init.is_none() => {
                let Some(version @ ("2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25")) =
                    req["params"]["protocolVersion"].as_str()
                else {
                    return Ok(false);
                };
                let mut init: Value = serde_json::from_str(INIT)?;
                init["protocolVersion"] = json!(version);
                writeln!(out, "{}", json!({"jsonrpc":"2.0","id":id,"result":init}))?;
                self.init = Some(req);
                return Ok(true);
            }
            "ping" => "{}",
            "tools/list" if self.ready && empty => TOOLS.trim_end(),
            "resources/list" if self.ready && empty => r#"{"resources":[]}"#,
            "resources/templates/list" if self.ready && empty => TEMPLATES.trim_end(),
            _ => return Ok(false),
        };
        writeln!(out, r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#)?;
        Ok(true)
    }
}

pub fn stdio(node: &str, entry: &str, aot: Option<&str>) -> io::Result<()> {
    let mut state = Discovery::default();
    let mut input = BufReader::new(io::stdin());
    let mut first = Vec::new();
    loop {
        first.clear();
        if input.by_ref().take(MAX).read_until(b'\n', &mut first)? == 0 {
            return Ok(());
        }
        if !first.ends_with(b"\n") {
            break;
        }
        let Ok(req) = serde_json::from_slice(&first) else {
            break;
        };
        if !state.reply(req, io::stdout().lock())? {
            break;
        }
    }
    // Unknown protocol, real tool call or subscription. Replay only the handshake;
    // the triggering message and later requests are always forwarded exactly once.
    let spawn = |cmd: &mut Command| {
        cmd.creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
    };
    let mut child = match aot.filter(|p| std::path::Path::new(p).is_absolute()) {
        Some(path) => {
            spawn(&mut Command::new(path)).or_else(|_| spawn(Command::new(node).arg(entry)))?
        }
        None => spawn(Command::new(node).arg(entry))?,
    };
    let result = (|| -> io::Result<()> {
        let mut tx = child.stdin.take().unwrap();
        let mut rx = BufReader::new(child.stdout.take().unwrap());
        if let Some(init) = state.init {
            writeln!(tx, "{init}")?;
            let mut ack = String::new();
            rx.by_ref().take(MAX).read_line(&mut ack)?;
            let msg: Value = serde_json::from_str(&ack)?;
            if msg["id"] != init["id"]
                || msg["result"]["protocolVersion"] != init["params"]["protocolVersion"]
                || msg["result"]["serverInfo"]["name"] != "kiro-mcp-server"
            {
                return Err(io::Error::other("Unexpected Kiro handshake"));
            }
            if state.ready {
                writeln!(
                    tx,
                    "{}",
                    json!({"jsonrpc":"2.0","method":"notifications/initialized"})
                )?;
            }
        }
        tx.write_all(&first)?;
        std::thread::spawn(move || {
            let _ = io::copy(&mut input, &mut tx);
        });
        io::copy(&mut rx, &mut io::stdout())?;
        Ok(())
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("Kiro MCP stopped with error"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_static_discovery_is_answered() {
        let mut d = Discovery::default();
        let call = |method: &str| json!({"jsonrpc":"2.0","id":"test","method":method});
        assert!(!d.reply(call("tools/list"), io::sink()).unwrap());
        let mut init = call("initialize");
        init["params"] = json!({"protocolVersion":"next"});
        assert!(!d.reply(init.clone(), io::sink()).unwrap());
        init["params"]["protocolVersion"] = json!("2025-06-18");
        assert!(d.reply(init, io::sink()).unwrap());
        assert!(
            d.reply(
                json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
                io::sink()
            )
            .unwrap()
        );
        for method in [
            "tools/call",
            "resources/read",
            "resources/subscribe",
            "future/request",
        ] {
            assert!(!d.reply(call(method), io::sink()).unwrap());
        }
        let mut list = call("tools/list");
        list["params"] = json!({"cursor":"next"});
        assert!(!d.reply(list, io::sink()).unwrap());
        let mut out = Vec::new();
        assert!(d.reply(call("tools/list"), &mut out).unwrap());
        let tools: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(tools["id"], "test");
        assert!(
            tools["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["name"] == "kiro_status")
        );
    }
}
