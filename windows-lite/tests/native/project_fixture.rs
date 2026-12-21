//! Local, offline protocol fixture for the Windows project layout smoke test.
//! No credentials, subprocesses, filesystem access or turn implementation.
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
            "config/read" => json!({"config":{}}),
            "plugin/installed" => json!({"marketplaces":[]}),
            "thread/start" | "thread/resume" | "turn/start" => panic!("Unexpected request"),
            _ => json!({"data":[],"nextCursor":null}),
        };
        println!("{}", json!({"id":id,"result":result}));
    }
}
