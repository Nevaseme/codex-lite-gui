//! Test peer. Writes fixed markers only. Accepts only the fixed test input.
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
fn main() {
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::var_os("LITE_ACP_LOG").unwrap())
        .unwrap();
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["acp", "--help"] {
        writeln!(log, "help").unwrap();
        return;
    }
    assert_eq!(args, ["acp"]);
    assert!(std::env::var_os("CODEX_GPUI_ACP").is_none());
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let r: Value = serde_json::from_str(&line).unwrap();
        let result = match r["method"].as_str().unwrap() {
            "initialize" => {
                assert_eq!(r["params"]["protocolVersion"], 1);
                writeln!(log, "initialized").unwrap();
                json!({"protocolVersion":1,"agentInfo":{"name":"qa-agent","version":"1"},"agentCapabilities":{}})
            }
            "session/new" => {
                let path = std::path::Path::new(r["params"]["cwd"].as_str().unwrap());
                assert_eq!(
                    path.canonicalize().unwrap(),
                    std::env::current_dir().unwrap().canonicalize().unwrap()
                );
                writeln!(log, "workspace").unwrap();
                json!({"sessionId":"fixture"})
            }
            "session/prompt" => {
                assert_eq!(r["params"]["sessionId"], "fixture");
                assert_eq!(
                    r["params"]["prompt"][0]["text"],
                    "Reply with LITE_ACP_OK only. No tools."
                );
                for text in ["LITE_", "ACP_OK"] {
                    println!(
                        "{}",
                        json!({"jsonrpc":"2.0","method":"session/update","params":{
                        "sessionId":"fixture","update":{"sessionUpdate":"agent_message_chunk",
                        "content":{"type":"text","text":text}}}})
                    );
                }
                writeln!(log, "answered").unwrap();
                json!({"stopReason":"end_turn"})
            }
            other => panic!("unexpected ACP method {other}"),
        };
        println!("{}", json!({"jsonrpc":"2.0","id":r["id"],"result":result}));
    }
}
