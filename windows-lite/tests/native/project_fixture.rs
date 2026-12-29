//! Local, offline protocol fixture for the Windows project layout smoke test.
//! No credentials, subprocesses or model access. Emit only fixed test markers.
use serde_json::{Value, json};
use std::io::{self, BufRead};
fn main() {
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let request: Value = serde_json::from_str(&line).unwrap();
        let Some(id) = request.get("id") else {
            continue;
        };
        let result = match request["method"].as_str().unwrap_or("") {
            "initialize" => json!({"userAgent":"layout-fixture/1","platformOs":"windows",
                "codexHome":std::env::var("CODEX_HOME").unwrap()}),
            "account/read" => {
                json!({"account":null,"requiresOpenaiAuth":std::env::var_os("LITE_LOGIN_REQUIRED").is_some()})
            }
            "remoteControl/status/read" if std::env::var_os("LITE_TRAY_TEST").is_some() => {
                let marker=std::path::PathBuf::from(std::env::var_os("CODEX_HOME").unwrap()).join("tray-state");
                let mode=std::fs::read_to_string(marker).unwrap_or_default();
                match mode.as_str() {
                    "busy" => {
                        println!("{}",json!({"method":"turn/started","params":{"threadId":"tray-qa-12345678","turn":{"id":"t1"}}}));
                        println!("{}",json!({"id":88,"method":"item/commandExecution/requestApproval",
                            "params":{"threadId":"tray-qa-12345678","turnId":"t1","command":"test only"}}));
                    }
                    "done" => println!("{}",json!({"method":"turn/completed",
                        "params":{"threadId":"tray-qa-12345678","turn":{"id":"t1"}}})),
                    _ => {}
                }
                json!({"status":if mode=="remote" {"connected"} else {"disabled"}})
            }
            "getAuthStatus" => json!({"requiresOpenaiAuth":false}),
            "account/rateLimits/read" => json!({"rateLimits":{
                "primary":{"windowDurationMins":300,"usedPercent":27},
                "secondary":{"windowDurationMins":10080,"usedPercent":58}
            }}),
            "windowsSandbox/readiness" => json!({"status":"ready"}),
            "model/list" => json!({"data":[{
                "id":"qa","model":"qa","displayName":"Test Model","description":"Offline fixture",
                "defaultReasoningEffort":"low","supportedReasoningEfforts":[{"reasoningEffort":"low"}],
                "hidden":false,"isDefault":true
            }],"nextCursor":null}),
            "permissionProfile/list" => json!({"data":[
                {"id":":read-only","allowed":true},
                {"id":":workspace","allowed":true},
                {"id":":danger-full-access","allowed":true}
            ],"nextCursor":null}),
            "config/read" => json!({"config":{}}),
            "config/value/write" if std::env::var_os("LITE_SPEED_PROBE").is_some() => {
                let path = std::path::PathBuf::from(std::env::var_os("LITE_SPEED_PROBE").unwrap());
                let p = &request["params"];
                assert_eq!(p["keyPath"], "service_tier");
                assert_eq!(p["mergeStrategy"], "upsert");
                if !path.exists() {
                    assert_eq!(p["value"], "priority");
                    std::fs::write(&path, "rejected").unwrap();
                    println!(
                        "{}",
                        json!({"id":id,"error":{"code":-32602,"message":"deliberate test rejection"}})
                    );
                    continue;
                }
                let saved = if p["value"] == "priority" {
                    "fast"
                } else {
                    assert!(p["value"].is_null());
                    "standard"
                };
                std::fs::write(&path, saved).unwrap();
                json!({"status":"ok"})
            }
            "plugin/installed" if std::env::var_os("LITE_QA_SLOW_APPS").is_some() => {
                json!({"marketplaces":[{"name":"qa", "plugins":[{"id":"sample@qa","name":"sample",
                    "interface":{"displayName":"QA-Sample","shortDescription":"Only for the offline fixture"},
                    "installed":true,"enabled":true}]}],"marketplaceLoadErrors":[]})
            }
            "app/list" if std::env::var_os("LITE_QA_SLOW_APPS").is_some() => {
                let marker = std::path::PathBuf::from(std::env::var_os("LITE_QA_SLOW_APPS").unwrap());
                std::fs::write(&marker, "pending").unwrap();
                for _ in 0..200 {
                    if marker.with_extension("release").exists() { break; }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                std::fs::write(&marker, "ready").unwrap();
                json!({"data":[],"nextCursor":null})
            }
            "plugin/installed" => json!({"marketplaces":[]}),
            "thread/start" | "turn/start" | "thread/read"
                if std::env::var_os("LITE_MODELS").is_some() =>
            {
                let p = &request["params"];
                let marker = std::path::PathBuf::from(std::env::var_os("LITE_MODELS").unwrap());
                let mut thread = json!({"id":"qa-return","model":"qa","modelProvider":"qa","cwd":std::env::current_dir().unwrap(),
                    "status":{"type":"idle"},"createdAt":1,"updatedAt":1,"preview":"BACK_TO_CODEX","turns":[]});
                match request["method"].as_str().unwrap() {
                    "thread/start" => {
                        assert_eq!(p["model"], "qa");
                        thread["cwd"] = p["cwd"].clone();
                        json!({"thread":thread,"model":"qa","cwd":p["cwd"]})
                    }
                    "turn/start" => {
                        let body = p["input"][0]["text"].as_str().unwrap();
                        assert_eq!(p["threadId"], "qa-return");
                        assert_eq!(p["model"], "qa");
                        if body.ends_with("NEW_ONLY") {
                            assert_eq!(body, "NEW_ONLY");
                            std::fs::write(marker, "draft-only").unwrap();
                        } else {
                            assert!(
                                body.contains("LITE_ACP_OK") && body.ends_with("BACK_TO_CODEX")
                            );
                            std::fs::write(marker, "gemini-to-codex").unwrap();
                        }
                        json!({"turn":{"id":"qa-turn","items":[],"status":"completed"}})
                    }
                    _ => {
                        assert_eq!(p["threadId"], "qa-return");
                        thread["turns"] = json!([{"id":"qa-turn","status":"completed","items":[
                            {"type":"userMessage","id":"a","content":[{"type":"text","text":"LITE_ACP_OK"},{"type":"image","url":"HIDDEN_MARKER"}]},
                            {"type":"agentMessage","id":"b","text":"CODEX_ANSWER"},
                            {"type":"agentMessage","id":"c","text":"HIDDEN_MARKER","phase":"commentary"}
                        ]}]);
                        if let Ok(mode) = std::env::var("LITE_HANDOFF_PROBE") {
                            let repeats = if mode == "overflow" { 40000 } else { 30000 };
                            thread["turns"][0]["items"][1]["text"] =
                                json!(format!("DROP_THIS{}CODEX_ANSWER", "あ💡".repeat(repeats)));
                        }
                        json!({"thread":thread})
                    }
                }
            }
            "thread/start" | "turn/start"
                if std::env::var_os("LITE_PERMISSION_PROBE").is_some() =>
            {
                let p = &request["params"];
                assert_eq!(p["permissions"], ":read-only");
                assert_ne!(p["approvalPolicy"], "never");
                let marker =
                    std::path::PathBuf::from(std::env::var_os("LITE_PERMISSION_PROBE").unwrap());
                if request["method"] == "thread/start" {
                    if let Ok(expected) = std::env::var("LITE_PROJECT_PROBE") {
                        assert_eq!(p["projectId"], expected);
                        assert_eq!(std::path::Path::new(p["cwd"].as_str().unwrap()).file_name().unwrap(), "Alpha");
                        std::fs::write(marker.with_extension("project"), expected).unwrap();
                    }
                    std::fs::write(marker.with_extension("thread"), "read").unwrap();
                    json!({"thread":{"id":"qa-read","model":"qa","modelProvider":"qa","cwd":p["cwd"],
                        "status":{"type":"idle"},"createdAt":1,"updatedAt":1,"preview":"","turns":[]},
                        "model":"qa","cwd":p["cwd"]})
                } else {
                    assert_eq!(p["input"][0]["text"], "QA_READ_ONLY");
                    std::fs::write(marker.with_extension("turn"), "read").unwrap();
                    json!({"turn":{"id":"qa-turn","items":[],"status":"completed"}})
                }
            }
            "thread/start" | "thread/resume" | "turn/start" => panic!("Unexpected request"),
            _ => json!({"data":[],"nextCursor":null}),
        };
        println!("{}", json!({"id":id,"result":result}));
    }
}
