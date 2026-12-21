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
            "account/read" => json!({"account": null,"requiresOpenaiAuth":false}),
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
            "plugin/installed" => json!({"marketplaces":[]}),
            "thread/start" | "turn/start"
                if std::env::var_os("LITE_PERMISSION_PROBE").is_some() =>
            {
                let p = &request["params"];
                assert_eq!(p["permissions"], ":read-only");
                assert_ne!(p["approvalPolicy"], "never");
                let marker =
                    std::path::PathBuf::from(std::env::var_os("LITE_PERMISSION_PROBE").unwrap());
                if request["method"] == "thread/start" {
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
