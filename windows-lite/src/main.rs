mod engine;
mod kiro;
mod lifecycle;
mod mobile;
mod relay;
#[path = "../shared.rs"]
mod shared;

use serde_json::{Value, json};
use std::sync::{Arc, Mutex, mpsc};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::Duration,
};
use uds_windows::{UnixListener, UnixStream};

fn serve() -> io::Result<()> {
    let path = shared::socket()?;
    fs::create_dir_all(path.parent().unwrap())?;
    let lock = fs::File::create(path.with_extension("lock"))?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    if path.exists() {
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    let cli = engine::choose()?;
    let mut command = Command::new(cli);
    command.arg("app-server");
    if let Some((node, entry)) = kiro::cached_server() {
        for (name, value) in [
            ("command", json!(node)),
            ("args", json!([entry])),
            ("startup_timeout_sec", json!(45)),
        ] {
            command
                .arg("-c")
                .arg(format!("mcp_servers.kiro.{name}={value}"));
        }
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .spawn()?;
    let _job = match lifecycle::job(&child) {
        Ok(job) => job,
        Err(e) => {
            let _ = child.kill();
            return Err(e);
        }
    };
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::sync_channel::<Value>(128);
    thread::spawn(move || {
        for v in rx {
            // ChildStdin is unbuffered. Coalesce small JSON writes into one frame.
            let Ok(mut data) = serde_json::to_vec(&v) else {
                break;
            };
            data.push(b'\n');
            if input.write_all(&data).is_err() {
                break;
            }
        }
    });
    let init = json!({"id":0,"method":"initialize","params":{"clientInfo":{"name":"codex_lite","title":"Codex Lite","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true,"requiredHumanApproval":true}}});
    tx.send(init).unwrap();
    let state = Arc::new(Mutex::new(relay::Hub::new(tx)));
    let hub = state.clone();
    thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            hub.lock().unwrap().line(&line);
        }
        hub.lock().unwrap().ending = true;
    });
    let hub = state.clone();
    thread::spawn(move || {
        for (i, stream) in listener.incoming().enumerate() {
            let Ok(stream) = stream else { break };
            let h = hub.clone();
            thread::spawn(move || {
                let _ = client(stream, i + 1, &h);
                h.lock().unwrap().disconnect(i + 1);
            });
        }
    });
    loop {
        thread::sleep(Duration::from_millis(250));
        if state.lock().unwrap().ending || child.try_wait()?.is_some() {
            break;
        }
    }
    // Only this process tree is part of the job. Leave other Codex processes alone.
    drop(state);
    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

fn client(s: UnixStream, id: usize, h: &relay::Shared) -> io::Result<()> {
    let mut out = s.try_clone()?;
    out.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut lines = BufReader::new(s).lines();
    let Some(line) = lines.next() else {
        return Ok(());
    };
    let first: Value = serde_json::from_str(&line?)?;
    if let Some(action) = first["lite"].as_str() {
        let answer = match action {
            "mobile" => mobile::enable(h, &first),
            "mobile-off" => {
                h.lock().unwrap().mobile = None;
                json!({"ok":true})
            }
            _ => h.lock().unwrap().control(action, &first),
        };
        writeln!(out, "{answer}")?;
        return Ok(());
    }
    if first["method"] != "initialize" {
        return Ok(());
    }
    let (tx, rx) = mpsc::sync_channel::<relay::Packet>(256);
    thread::spawn(move || {
        for frame in rx {
            if out.write_all(frame.as_bytes()).is_err() {
                break;
            }
        }
        let _ = out.shutdown(std::net::Shutdown::Both);
    });
    h.lock().unwrap().attach(id, tx, first["id"].clone());
    for line in lines {
        let frame: Value = serde_json::from_str(&line?)?;
        if !h.lock().unwrap().request(id, frame) {
            break;
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let a: Vec<_> = env::args().collect();
    if a.get(1).is_some_and(|v| v == "version") {
        let engine = engine::choose()?;
        println!("{}", engine.display());
        Command::new(engine).arg("--version").status()?;
        return Ok(());
    }
    if a.get(1).map(String::as_str) == Some("--serve") {
        return serve();
    }
    let msg = match a.get(1).map(String::as_str) {
        Some("mobile") if a.len() == 6 => {
            json!({"lite":"mobile","host":a[2],"user":a[3],"ip":a[4],"cwd":a[5]})
        }
        Some("mobile-off") => json!({"lite":"mobile-off"}),
        Some("quit") => json!({"lite":"quit"}),
        Some("status") | None => json!({"lite":"status"}),
        _ => {
            return Err(io::Error::other(
                "Use status | quit | mobile HOST USER IP CWD | mobile-off",
            ));
        }
    };
    println!("{}", shared::control(msg)?);
    Ok(())
}
