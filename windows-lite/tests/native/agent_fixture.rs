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
    if args == ["models"] {
        println!(
            "gemini-helium-low\tGemini Helium (Low)\ngemini-4-hydrogen-low\tGemini Hydrogen (Low)\ngemini-4-hydrogen-medium\tGemini Hydrogen (Medium)"
        );
        writeln!(log, "catalog").unwrap();
        return;
    }
    let mut model = String::new();
    let mut level = String::from("high");
    const EXTERNAL: &str = "12345678-abcd-4000-8000-123456789abc";
    let mut session = String::from("fixture");
    let mut turns = 0;
    assert_eq!(args, ["acp"]);
    assert!(std::env::var_os("CODEX_GPUI_ACP").is_none());
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let r: Value = serde_json::from_str(&line).unwrap();
        let result = match r["method"].as_str().unwrap() {
            "initialize" => {
                assert_eq!(r["params"]["protocolVersion"], 1);
                writeln!(log, "initialized").unwrap();
                json!({"protocolVersion":1,"agentInfo":{"name":"qa-agent","version":"1"},"agentCapabilities":{"loadSession":true}})
            }
            "session/new" => {
                let path = std::path::Path::new(r["params"]["cwd"].as_str().unwrap());
                assert_eq!(
                    path.canonicalize().unwrap(),
                    std::env::current_dir().unwrap().canonicalize().unwrap()
                );
                writeln!(log, "workspace").unwrap();
                turns += 1;
                session = format!("fixture-{turns}");
                json!({"sessionId":session})
            }
            "session/load" => {
                let p = &r["params"];
                assert!(p["sessionId"] == "fixture-1" || p["sessionId"] == EXTERNAL);
                assert_eq!(p["mcpServers"], json!([]));
                assert_eq!(
                    std::path::Path::new(p["cwd"].as_str().unwrap())
                        .canonicalize()
                        .unwrap(),
                    std::env::current_dir().unwrap().canonicalize().unwrap()
                );
                session = p["sessionId"].as_str().unwrap().to_owned();
                for (kind, text) in [
                    (
                        "user_message_chunk",
                        "Reply with LITE_ACP_OK only. No tools.",
                    ),
                    ("agent_message_chunk", "LITE_ACP_OK"),
                ] {
                    println!(
                        "{}",
                        json!({"jsonrpc":"2.0","method":"session/update","params":{
                        "sessionId":session,"update":{"sessionUpdate":kind,
                        "content":{"type":"text","text":text}}}})
                    );
                }
                writeln!(log, "loaded").unwrap();
                // The real agent may return defaults instead of the previous selection.
                model = "gemini-helium".into();
                json!({"sessionId":session,"configOptions":[{"id":"model","currentValue":model},
                        {"id":"thought_level","currentValue":level}]})
            }
            "session/set_config_option" => {
                let p = &r["params"];
                assert_eq!(p["sessionId"], session);
                match p["configId"].as_str().unwrap() {
                    "model" => model = p["value"].as_str().unwrap().to_owned(),
                    "thought_level" => level = p["value"].as_str().unwrap().to_owned(),
                    _ => panic!("unexpected config"),
                }
                writeln!(log, "config {model} {level}").unwrap();
                json!({"configOptions":[{"id":"model","currentValue":model},{"id":"thought_level","currentValue":level}]})
            }
            "session/prompt" => {
                assert_eq!(r["params"]["sessionId"], session);
                let body = r["params"]["prompt"][0]["text"].as_str().unwrap();
                if body == "Repeat your previous reply only. No tools." {
                    assert!(session == "fixture-1" || session == EXTERNAL);
                    assert_eq!(model, "gemini-4-hydrogen");
                    assert!(matches!(level.as_str(), "medium" | "low"));
                    writeln!(log, "continued").unwrap();
                } else if body.ends_with("ROUNDTRIP") {
                    assert!(body.contains("CODEX_ANSWER") && body.contains("LITE_ACP_OK"));
                    assert!(!body.contains("HIDDEN_MARKER"));
                    if let Ok(mode) = std::env::var("LITE_HANDOFF_PROBE") {
                        if mode == "full" {
                            assert!(
                                !body.contains("履歴の一部を省略") && body.contains("DROP_THIS")
                            );
                            assert!((210000..=210512).contains(&body.len()));
                        } else {
                            assert!(
                                body.contains("履歴の一部を省略") && !body.contains("DROP_THIS")
                            );
                            assert!((16384..=16896).contains(&body.len()));
                        }
                        writeln!(log, "handoff-bytes {}", body.len()).unwrap();
                    }
                    writeln!(log, "codex-to-gemini").unwrap();
                } else {
                    assert_eq!(body, "Reply with LITE_ACP_OK only. No tools.");
                }
                for text in ["LITE_", "ACP_OK"] {
                    println!(
                        "{}",
                        json!({"jsonrpc":"2.0","method":"session/update","params":{
                        "sessionId":session,"update":{"sessionUpdate":"agent_message_chunk",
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
