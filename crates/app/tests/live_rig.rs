//! Live proof rig for Mac screenshots (#1743). Runs the real `Root` in the headless Metal
//! window on a host that sends HTTP requests to chatgpt.com with the signed-in account's token
//! from `~/.codex/auth.json` (read only, never refreshed), and reads the sidebar projects from
//! `~/.codex` the way the original app does.
//! Run on macOS: `cargo test -p app --test live_rig -- --ignored --nocapture --exact live_rig`
//! with `CGX_RIG_OUT` (screenshot folder), `CGX_RIG_CMDS` (command file) and `CGX_RIG_USER`
//! (ChatGPT user id). Commands come one per line: `newtab`, `live`, `click x y`, `keys k`,
//! `type text`, `wait ms`, `refresh`, `shot name`, `state`, `quit`.
mod common;

use anyhow::{Context as _, Result, bail};
use app::host::{Host, Request};
use common::*;
use serde_json::{Value, json};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

struct Live {
    local: app::host::LocalHost,
    token: String,
    account: String,
    user: String,
}

impl Host for Live {
    fn fetch(&self, request: &Request) -> Result<Value> {
        let Request::Http(http) = request else {
            bail!("only HTTP")
        };
        let url = format!(
            "https://chatgpt.com/backend-api{}",
            http["url"].as_str().context("url")?
        );
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let mut builder = ureq::http::Request::builder()
            .method(http["method"].as_str().unwrap_or("GET"))
            .uri(&url)
            .header("Authorization", format!("Bearer {}", self.token))
            .header("ChatGPT-Account-Id", &self.account);
        for (key, value) in http["headers"].as_object().into_iter().flatten() {
            if !key.starts_with("X-OpenAI-Attach") {
                builder = builder.header(key, value.as_str().unwrap_or_default());
            }
        }
        let body = http["body"].as_str().unwrap_or_default().to_owned();
        let mut response = agent.run(builder.body(body)?)?;
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string()?;
        say(format!("http {} {url} -> {status}", http["method"]));
        Ok(json!({"status": status, "body": text}))
    }

    fn identity(&self) -> Option<app::host::Identity> {
        Some(app::host::Identity {
            account_id: self.account.clone(),
            user_id: self.user.clone(),
            device_id: "cgx-live-rig".into(),
        })
    }

    fn projects(&self) -> Result<Vec<ui::screens::sidebar::Project>> {
        self.local.projects()
    }
}

fn say(line: impl AsRef<str>) {
    println!("{}", line.as_ref());
    let _ = std::io::stdout().flush();
}

fn state(fx: &Fx) -> String {
    fx.read(|root, _| format!("route={:?}", root.route()))
}

#[test]
fn proxy() {
    proxy_child();
}

#[test]
#[ignore = "drives a live signed-in account; run by hand on the Mac rig"]
fn live_rig() -> Result<()> {
    common::skip_unless_macos!("live_rig");
    let out = PathBuf::from(std::env::var("CGX_RIG_OUT")?);
    let cmds = PathBuf::from(std::env::var("CGX_RIG_CMDS")?);
    std::fs::create_dir_all(&out)?;
    let codex = PathBuf::from(std::env::var("HOME")?).join(".codex");
    let auth: Value = serde_json::from_str(&std::fs::read_to_string(codex.join("auth.json"))?)?;
    let host = Arc::new(Live {
        local: app::host::LocalHost::new(codex),
        token: auth["tokens"]["access_token"]
            .as_str()
            .context("token")?
            .into(),
        account: auth["tokens"]["account_id"]
            .as_str()
            .context("account")?
            .into(),
        user: std::env::var("CGX_RIG_USER")?,
    });
    let mut fx = Fx::captured("dark", (1280., 832.), script(None, |_| {})?)?;
    let mut host = Some(host);
    say("ready");
    let mut done = 0;
    loop {
        let text = std::fs::read_to_string(&cmds).unwrap_or_default();
        let lines: Vec<String> = text.lines().map(str::to_owned).collect();
        if lines.len() == done {
            fx.advance(Duration::from_millis(100))?;
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        for line in &lines[done..] {
            done += 1;
            say(format!("> {line}"));
            let words: Vec<&str> = line.split_whitespace().collect();
            let result = (|| -> Result<bool> {
                match words.as_slice() {
                    ["click", x, y] => fx.click((x.parse()?, y.parse()?))?,
                    ["live"] => {
                        let host = host.take().context("host already set")?;
                        fx.root
                            .update(&mut fx.cx, |root, cx| root.set_host(host, cx));
                    }
                    ["newtab"] => {
                        fx.click(fx.at("home", "Add a subtract")?)?;
                        fx.wait_thread(SUBTRACT)?;
                        fx.click((1258., 22.))?;
                    }
                    ["keys", keys] => fx.keys(keys)?,
                    ["type", ..] => fx.type_text(&line[5..])?,
                    ["wait", ms] => {
                        for _ in 0..(ms.parse::<u64>()? / 50) {
                            fx.advance(Duration::from_millis(50))?;
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                    ["shot", name] => {
                        let path = out.join(format!("{name}.png"));
                        fx.shot()?.save(&path)?;
                        say(format!("shot {}", path.display()));
                    }
                    ["refresh"] => {
                        fx.cx
                            .update_window(fx.window, |_, window, _| window.refresh())?;
                        fx.advance(Duration::from_millis(100))?;
                    }
                    ["state"] => say(state(&fx)),
                    ["quit"] => return Ok(true),
                    _ => say("unknown command"),
                }
                Ok(false)
            })();
            match result {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(error) => say(format!("error: {error:#}")),
            }
        }
    }
}
