mod background;
mod chat_tools;
mod context7;
mod engine;
mod idle;
mod kiro;
mod lifecycle;
mod mobile;
#[path = "../plugin_modes.rs"]
mod plugin_modes;
mod plugin_tools;
mod plugins;
mod relay;
mod tray;
#[path = "../shared.rs"]
mod shared;

use serde_json::{Value, json};
use std::sync::{Arc, Mutex, mpsc};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, BufWriter, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::Duration,
};
use uds_windows::{UnixListener, UnixStream};

// Write one complete JSONL message before the CLI can be expected to reply.
// Normal calls share the buffer. Long strings (including PNG data URLs) go
// straight to the pipe, without allocating an extra frame-sized Vec.
fn write_frame(writer: &mut impl Write, frame: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, frame)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

#[test]
fn streams_large_images_and_flushes_small_frames() {
    let image = json!({"result":{"data":"a".repeat(128 * 1024)}});
    let next = json!({"id":2, "text":"次の\n操作"});
    let mut out = BufWriter::with_capacity(4096, Vec::new());
    write_frame(&mut out, &image).unwrap();
    assert_eq!(out.get_ref().last(), Some(&b'\n'));
    write_frame(&mut out, &next).unwrap();
    let lines: Vec<Value> = out
        .get_ref()
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    assert_eq!(lines, [image, next]);
}

// Keep the asynchronous scheduler small on many-core machines. This is a
// default for the Lite app-server child, never a process-wide environment edit.
// Blocking work uses a separate pool. Respect inherited settings verbatim.
fn configure_workers(cmd: &mut Command, cpus: Option<usize>, configured: bool, keep: bool) {
    const LIMIT: usize = 4;
    if !configured && !keep && cpus.is_some_and(|n| n > LIMIT) {
        cmd.env("TOKIO_WORKER_THREADS", LIMIT.to_string());
    }
}

#[test]
fn worker_default_only_applies_to_large_unconfigured_runtimes() {
    for (cpus, configured, keep, expected) in [
        (None, false, false, None),
        (Some(1), false, false, None),
        (Some(4), false, false, None),
        (Some(22), true, false, None),
        (Some(22), false, true, None),
        (Some(22), false, false, Some("4")),
    ] {
        let mut command = Command::new("codex.exe");
        configure_workers(&mut command, cpus, configured, keep);
        let changes: Vec<_> = command.get_envs().collect();
        assert_eq!(changes.len(), usize::from(expected.is_some()));
        if let Some(value) = expected {
            assert_eq!(changes[0].0, "TOKIO_WORKER_THREADS");
            assert_eq!(changes[0].1.unwrap(), value);
        }
    }
}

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
    configure_workers(
        &mut command,
        thread::available_parallelism().ok().map(usize::from),
        env::var_os("TOKIO_WORKER_THREADS").is_some(),
        env::var_os("CODEX_LITE_KEEP_WORKERS").is_some(),
    );
    let policy = plugins::apply(&mut command);
    background::apply(&mut command);
    context7::apply(&mut command);
    if let Some((node, entry)) = kiro::cached_server() {
        let (exe, args) = if env::var_os("CODEX_LITE_EAGER_KIRO").is_some() {
            (node, json!([entry]))
        } else {
            let exe = env::current_exe()?;
            let mut args = vec![json!("--kiro-stdio"), json!(node), json!(entry)];
            // Only builds explicitly packaged with the AOT runtime use it.
            let aot = exe.with_file_name("kiro-mcp-server-0.1.1-aot.exe");
            if option_env!("CODEX_LITE_BUNDLE_KIRO") == Some("1")
                && env::var_os("CODEX_LITE_NO_KIRO_AOT").is_none() && aot.is_file() {
                args.push(json!(aot));
            }
            (exe, Value::Array(args))
        };
        for (name, value) in [
            ("command", json!(exe)),
            ("args", args),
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
    let mut input = BufWriter::with_capacity(16 * 1024, child.stdin.take().unwrap());
    let output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::sync_channel::<Value>(128);
    thread::spawn(move || {
        for v in rx {
            if write_frame(&mut input, &v).is_err() {
                break;
            }
        }
    });
    let init = json!({"id":0,"method":"initialize","params":{"clientInfo":{"name":"codex_lite","title":"Codex Lite","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true,"requiredHumanApproval":true}}});
    tx.send(init).unwrap();
    let mut broker = relay::Hub::new(tx);
    broker.plugins = policy;
    let (wake, events) = mpsc::sync_channel(1);
    broker.idle.supervise(wake);
    let state = Arc::new(Mutex::new(broker));
    let hub = state.clone();
    thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            hub.lock().unwrap().line(line);
        }
        let mut state = hub.lock().unwrap();
        state.ending = true;
        state.idle.wake();
    });
    let hub = state.clone();
    thread::spawn(move || {
        for (i, stream) in listener.incoming().enumerate() {
            let Ok(stream) = stream else { break };
            let h = hub.clone();
            thread::spawn(move || {
                if let Err(e) = client(stream, i + 1, &h) {
                    eprintln!("client {}: {e}", i + 1);
                }
                let show = {
                    let mut state = h.lock().unwrap();
                    state.disconnect(i + 1);
                    state.tray.detach(i + 1) && !state.ending
                };
                if show {
                    tray::run(&h, i + 1);
                }
            });
        }
    });
    loop {
        // The stdout reader signals EOF. Explicit quit and earlier deadlines use the same
        // bounded channel, including notifications arriving between unlock and recv.
        let mut hub = state.lock().unwrap();
        if hub.ending || child.try_wait()?.is_some() {
            break;
        }
        let check = hub.due_release();
        let sleep = hub.idle.sleep_for();
        drop(hub);
        if let Some(check) = check {
            idle::check(state.clone(), check);
        }
        match sleep {
            Some(delay) => { let _ = events.recv_timeout(delay); }
            None => { if events.recv().is_err() { break; } }
        }
    }
    // Only this process tree is part of the job. Leave other Codex processes alone.
    let window = state.lock().unwrap().tray.take_window();
    tray::remove(window);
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
    let trace = env::var_os("CODEX_LITE_TRACE_METHODS").is_some();
    if trace {
        eprintln!("client {id}: {} {}", first["method"], first["lite"]);
    }
    if let Some(action) = first["lite"].as_str() {
        let answer = match action {
            "catalog" | "invoke" => chat_tools::call(h, &first),
            "sleep" => {
                let allowed = h.lock().unwrap().may_sleep(1);
                if allowed
                    && let Ok(mut rpc) = mobile::Rpc::connect(&shared::socket()?, Duration::from_millis(500))
                    && let Ok(ids) = idle::sleep_candidates(&mut rpc)
                {
                    let mut hub = h.lock().unwrap();
                    if hub.may_sleep(2) && hub.idle.known_released(&ids) {
                        // Acknowledge while holding the hub lock. A concurrent
                        // attachment cannot slip between the check and shutdown.
                        writeln!(out,"{}", json!({"ok":true}))?;
                        hub.ending=true;
                        hub.idle.wake();
                        return Ok(());
                    }
                }
                json!({"ok":false})
            }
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
    // The desktop host starts background account reads while the window is being
    // constructed. Hold only these reads until the client handshake is complete.
    let mut early = Vec::new();
    let mut first = first;
    while first["method"] != "initialize" {
        if !defer_read(&mut early, first) {
            return Ok(());
        }
        let Some(line) = lines.next() else {
            return Ok(());
        };
        first = serde_json::from_str(&line?)?;
    }
    let (tx, rx) = mpsc::sync_channel::<relay::Packet>(256);
    thread::spawn(move || {
        for frame in rx {
            if let Err(error) = out.write_all(frame.as_bytes()) {
                eprintln!("client {id} write failed: {error}");
                break;
            }
        }
        let _ = out.shutdown(std::net::Shutdown::Both);
    });
    {
        let mut state = h.lock().unwrap();
        if state.ending {return Ok(());}
        state.tray.attach(id, first["params"]["clientInfo"]["name"].as_str());
        state.attach(id, tx, first["id"].clone());
    }
    let mut live = false;
    for line in lines {
        let frame: Value = serde_json::from_str(&line?)?;
        if trace {
            eprintln!("client {id}: {}", frame["method"]);
        }
        if !live && frame["method"] != "initialized" {
            if !defer_read(&mut early, frame) {
                break;
            }
            continue;
        }
        let mut state = h.lock().unwrap();
        if live && frame["method"] == "lite/release" {
            if let Some(check) = state.manual_release(id, &frame) {
                drop(state);
                idle::check(h.clone(), check);
            }
            continue;
        }
        if !state.request(id, frame) {
            eprintln!("client {id} disconnected by broker");
            break;
        }
        if !live {
            live = true;
            for request in early.drain(..) {
                if !state.request(id, request) {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

fn defer_read(queue: &mut Vec<Value>, v: Value) -> bool {
    if queue.len() >= 16
        || v["id"].is_null()
        || !matches!(
            v["method"].as_str(),
            Some("getAuthStatus" | "account/read" | "config/read")
        )
    {
        return false;
    }
    queue.push(v);
    true
}

#[test]
fn only_bounded_startup_reads_can_wait_for_initialize() {
    let mut q = Vec::new();
    assert!(!defer_read(&mut q, json!({"id":1,"method":"turn/start"})));
    assert!(!defer_read(&mut q, json!({"method":"getAuthStatus"})));
    for i in 1..=16 {
        assert!(defer_read(&mut q, json!({"id":i,"method":"getAuthStatus"})));
    }
    assert!(!defer_read(
        &mut q,
        json!({"id":17,"method":"account/read"})
    ));
}

fn main() -> io::Result<()> {
    let a: Vec<_> = env::args().collect();
    if let [_, mode, node, entry, rest @ ..] = a.as_slice()
        && mode == "--kiro-stdio" && rest.len() <= 1
    {
        return kiro::stdio(node, entry, rest.first().map(String::as_str));
    }
    if a.get(1).is_some_and(|v| v == "version") {
        let engine = engine::choose()?;
        println!("{}", engine.display());
        Command::new(engine).arg("--version").status()?;
        return Ok(());
    }
    if a.len() == 2 && a[1] == "--context7" {
        return context7::serve();
    }
    if a.get(1).map(String::as_str) == Some("--plugin-tools") {
        return plugin_tools::serve();
    }
    if a.get(1).map(String::as_str) == Some("--chat-tools") {
        return chat_tools::serve();
    }
    if a.get(1).map(String::as_str) == Some("--serve") {
        return serve();
    }
    if a.get(1).map(String::as_str) == Some("remote-status") {
        println!("{}", mobile::remote_status()?);
        return Ok(());
    }
    let msg = match a.get(1).map(String::as_str) {
        Some("watch") if a.len() == 7 => {
            json!({"lite":"mobile","host":a[2],"user":a[3],"ip":a[4],"cwd":a[5],"watch":a[6]})
        }
        Some("mobile") if a.len() == 6 => {
            json!({"lite":"mobile","host":a[2],"user":a[3],"ip":a[4],"cwd":a[5]})
        }
        Some("mobile-off") => json!({"lite":"mobile-off"}),
        Some("quit") => json!({"lite":"quit"}),
        Some("status") | None => json!({"lite":"status"}),
        _ => {
            return Err(io::Error::other(
                "Use status | remote-status | quit | mobile HOST USER IP CWD | watch HOST USER IP CWD THREAD | mobile-off",
            ));
        }
    };
    let reply = match shared::control(msg) {
        Ok(response) => response,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            json!({"ok":false,"ready":false,"state":"stopped"})
        }
        Err(e) => return Err(e),
    };
    println!("{reply}");
    Ok(())
}
