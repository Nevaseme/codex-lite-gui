//! Local-only, interactive WebView2 regression. Run through BrowserControls.ps1.
#![windows_subsystem = "windows"]
use gpui::{AppContext as _, Bounds, WindowOptions, point, px, size};
use std::{
    io::{Read, Write},
    time::Duration,
};
use ui::browser::{BrowserEvent, BrowserTab};
fn main() {
    // SAFETY: no other thread is running yet.
    unsafe {
        std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "1");
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut buf = [0; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let file = buf[..n].starts_with(b"GET /dl ");
                let body = if buf[..n].starts_with(b"GET /frame ") {
                    "<!doctype html><body><p>FRAME_MARKER</p><button onclick=\"document.body.innerText='FRAME_DONE'\">Nested</button></body>"
                } else if file {
                    "fixture"
                } else {
                    r#"<!doctype html><meta charset="utf-8"><title>Local browser test</title><body style="background:#102f58;color:white"><h1>fixture</h1><input id="field"><button onclick="const v=document.querySelector('input').value; if(v==='pending'){window.submitCount=(window.submitCount||0)+1;setTimeout(()=>document.title='confirmed-'+window.submitCount,100)}else document.title=v">Go</button><a href="/dl" download>Download</a><select><option>Blue</option><option>Green</option></select><input type="password" id="secret"><button hidden>Hidden</button><div style="height:180vh"></div><button>End</button></body>"#
                };
                let headers = if file {
                    "Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=Lite-local-probe.txt"
                } else {
                    "Content-Type: text/html"
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\n{headers}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(60));
        eprintln!("FAIL timeout");
        std::process::exit(3);
    });
    gpui_platform::application()
        .with_assets(theme::Assets)
        .run(move |cx| {
            theme::load_fonts(cx);
            cx.set_global(theme::Theme::dark());
            cx.open_window(WindowOptions::default(), move |win, cx| {
                cx.new(move |cx| setup(url, win, cx))
            })
            .unwrap();
        });
}

fn setup(url: String, win: &mut gpui::Window, cx: &mut gpui::Context<BrowserTab>) -> BrowserTab {
    let tab = BrowserTab::new(Some(url.parse().unwrap()), win, cx);
    let decision_seen = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = decision_seen.clone();
    let output = std::env::var_os("LITE_PROBE_DOWNLOAD_DIR").map(std::path::PathBuf::from);
    let check_download = output.is_some();
    cx.subscribe(
        &cx.entity(),
        move |this: &mut BrowserTab, _tab, event: &BrowserEvent, _cx| {
            if let BrowserEvent::DownloadRequested(id, _, name) = event {
                let save = check_download && name == "Lite-local-probe.txt";
                this.download_answer(*id, save);
                println!("Download decision for {name}: allow={save}");
                seen.set(true);
            }
        },
    )
    .detach();
    cx.spawn(async move |tab, cx| {
        let run = |js: &str, cx: &gpui::AsyncApp| {
            tab.read_with(cx, |t, _| t.evaluate_in_client_world(js))
                .unwrap()
        };
        // A tab knows the requested URL before WebView2 has replaced
        // about:blank. Probe only readiness until the final document loads.
        let mut loaded = false;
        for _ in 0..120 {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            if !tab
                .read_with(cx, |t, _| t.browser_tool_url().is_some())
                .unwrap()
            {
                continue;
            }
            let ready = run(
                "document.readyState === 'complete' && document.querySelector('#field') ? 'ready' : 'waiting'",
                cx,
            ).await;
            if ready.is_ok_and(|v| v == "ready") {
                loaded = true;
                break;
            }
        }
        assert!(loaded, "local fixture did not finish loading");
        let result = run("globalThis.secretProbe=123;document.body.innerText", cx)
            .await
            .unwrap();
        assert!(result.contains("fixture"));
        println!("PASS text");
        tab.read_with(cx, |t, _| t.evaluate("globalThis.secretProbe=0"))
            .unwrap()
            .unwrap();
        let result = run("String(globalThis.secretProbe)", cx).await.unwrap();
        assert_eq!(result, "123");
        println!("PASS isolated world");
        let op = |args: &str| format!("({})({args})", include_str!("../../../crates/app/src/browser_actions.js"));
        let summary = run(&op("'inspect'"), cx).await.unwrap();
        assert!(summary.contains("@1.1 text field") && summary.contains("@1.2 button Go"), "{summary}");
        assert!(!summary.contains("Hidden") && !summary.contains("secret"));
        let unchanged = run(&op("'changes'"),cx).await.unwrap();
        assert_eq!(unchanged,"controls unchanged");
        println!("PASS browser controls {} bytes, unchanged {} bytes",summary.len(),unchanged.len());
        assert!(run(&op("'type','#secret','bad'"), cx).await.is_err());
        assert!(run(&op("'click','button'"), cx).await.is_err());
        assert!(run(&op("'click','a'"), cx).await.is_err());
        assert!(run(&op(r#"'fill_submit','#secret','["no","@1.2"]'"#),cx).await.is_err());
        assert!(run(&op(r#"'fill_submit','@1.1','["no","a"]'"#),cx).await.is_err());
        assert_eq!(run("document.querySelector('input').value",cx).await.unwrap(),"");
        let sent=run(&op(r#"'fill_submit','@1.1','["sent-once","@1.2"]'"#),cx).await.unwrap();
        assert!(sent.contains("sent-once"));
        assert!(sent.starts_with("Clicked once."));
        let pending=run(&op(r#"'fill_submit','@1.1','["pending","@1.2"]'"#),cx).await.unwrap();
        let before=pending.strip_prefix("pending\n").unwrap_or_else(||panic!("expected delayed result, got {pending:?}"));
        assert!(before.contains("sent-once"));
        cx.background_executor().timer(std::time::Duration::from_millis(240)).await;
        for _ in 0..2 {
            let page=run(&op("'submit_result'"),cx).await.unwrap();
            assert!(page.starts_with("confirmed-1\n"));
            assert_ne!(page,before);
        }
        run("document.title='sent-once'; 'ready'", cx).await.unwrap();
        println!("PASS delayed result without repeating the click");
        run("document.querySelector('input').addEventListener('input',()=>document.querySelector('button').textContent='New action',{once:true}); 'ready'", cx).await.unwrap();
        assert!(run(&op(r#"'fill_submit','@1.1','["must-not-submit","@1.2"]'"#),cx).await.is_err());
        assert_eq!(run("document.title",cx).await.unwrap(), "sent-once");
        run("document.querySelector('button').textContent='Go';'reset'",cx).await.unwrap();
        println!("PASS single submit, secret, download and changed button rejection");
        run(&op("'type','@1.1','Lite'"), cx).await.unwrap();
        run(&op("'click','@1.2'"), cx).await.unwrap();
        run(&op("'select','@1.3','Green'"),cx).await.unwrap();
        assert_eq!(run("document.querySelector('select').value",cx).await.unwrap(), "Green");
        let changed = run(&op("'changes'"),cx).await.unwrap();
        assert!(changed.contains("[option 2]") && !changed.contains("button Go"),"{changed}");
        run("(()=>{const b=document.querySelector('button');b.replaceWith(b.cloneNode(true));return 'ok';})()",cx).await.unwrap();
        let rotated = run(&op("'changes'"),cx).await.unwrap();
        assert!(rotated.contains("@2.2 button Go"),"{rotated}");
        assert!(run(&op("'click','@1.2'"),cx).await.is_err());
        println!("PASS browser selection diff and identical replacement invalidates refs");
        assert!(run(&op("'scroll','','bottom'"), cx).await.unwrap().contains("button End"));
        run(&op("'scroll','','top'"), cx).await.unwrap();
        assert!(run(&op("'click','@1.2'"), cx).await.is_err());
        println!("PASS native control discovery, handles, stale/hidden/secret rejection, select, scroll ({} bytes)", summary.len());
        let result = run("document.title", cx).await.unwrap();
        assert_eq!(result, "Lite");
        println!("PASS click and type");
        run(r#"(() => {
            const s = document.createElement('div');
            s.id='extra';document.body.prepend(s);
            const host=document.createElement('div');s.append(host);
            host.attachShadow({mode:'open'}).innerHTML='<button>Shadow test</button>';
            host.shadowRoot.querySelector('button').addEventListener('mouseover',()=>document.title='hovered');
            const frame=document.createElement('iframe');frame.src='/frame';s.append(frame);
            const opaque=document.createElement('iframe');opaque.sandbox='';opaque.srcdoc='<button>Forbidden</button>';s.append(opaque);
            const upload=document.createElement('input');upload.type='file';upload.id='choose';s.append(upload);
            return 'mounted';
        })()"#,cx).await.unwrap();
        for _ in 0..30 {
            if run(&op("'wait','','FRAME_MARKER'"),cx).await.unwrap().contains("FRAME_MARKER"){break}
            cx.background_executor().timer(Duration::from_millis(80)).await;
        }
        let all = run(&op("'inspect'"),cx).await.unwrap();
        assert!(all.contains("Nested") && all.contains("Shadow test") && all.contains("file choose [0 selected]") && !all.contains("Forbidden"),"{all}");
        assert!(run(&op("'choose_file','#choose'"),cx).await.is_err());
        assert!(run(&op("'type','#choose','x'"),cx).await.is_err());
        if std::env::var_os("LITE_PROBE_PICKER_CANCEL").is_some() {
            let id = all.lines().find(|l| l.contains("file choose [0 selected]"))
                .unwrap().split_whitespace().next().unwrap();
            run("document.getElementById('choose').addEventListener('cancel',()=>document.title='picker-cancelled');'ready'",cx).await.unwrap();
            let script = format!("/*lite-approved-file-picker*/{}",op(&format!("'choose_file','{id}'")));
            let response = run(&script,cx).await.unwrap();
            assert!(response.starts_with("File picker opened"));
            for _ in 0..120 {
                if run("document.title",cx).await.unwrap() == "picker-cancelled" { break }
                cx.background_executor().timer(Duration::from_millis(180)).await;
            }
            assert_eq!(run("document.title",cx).await.unwrap(),"picker-cancelled");
            assert_eq!(run("String(document.getElementById('choose').files.length)",cx).await.unwrap(),"0");
            println!("PASS native picker cancelled without file access");
        }
        let find = run(&op("'find','','shadow'"),cx).await.unwrap();
        assert!(!find.contains("Nested"));
        let id=find.lines().find(|l|l.contains("Shadow test")).unwrap().split_whitespace().next().unwrap();
        run(&op(&format!("'hover','{id}'")),cx).await.unwrap();
        assert_eq!(run("document.title",cx).await.unwrap(),"hovered");
        let find = run(&op("'find','','Nested'"),cx).await.unwrap();
        let id=find.lines().find(|l|l.contains("Nested")).unwrap().split_whitespace().next().unwrap();
        run(&op(&format!("'click','{id}'")),cx).await.unwrap();
        assert!(run(&op("'read','','FRAME_DONE'"),cx).await.unwrap().contains("FRAME_DONE"));
        run("document.getElementById('extra').remove();'removed'",cx).await.unwrap();
        assert!(run(&op(&format!("'click','{id}'")),cx).await.is_err());
        println!("PASS same-origin iframe, sandbox exclusion, shadow, hover, file input and excerpt");
        let image = tab.read_with(cx, |t, _| t.viewport_base64()).unwrap().await.unwrap();
        assert!(image.starts_with("iVBORw0KGgo"));
        println!("PASS direct PNG to model ({} encoded bytes)", image.len());
        let png = tab
            .read_with(cx, |t, _| {
                t.snapshot(Bounds::new(point(px(8.), px(8.)), size(px(80.), px(45.))))
            })
            .unwrap()
            .await
            .unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        println!("PASS viewport crop {} bytes", png.len());
        tab.update(cx, |t, cx| t.toggle_annotation_mode(cx))
            .unwrap();
        let mut installed = false;
        for _ in 0..30 {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let api = run(
                "typeof globalThis.codexAnnotation+' '+typeof globalThis.codexLitePick",
                cx,
            )
            .await
            .unwrap();
            if api == "function function" {
                installed = true;
                break;
            }
        }
        assert!(installed, "annotation API was not installed");
        println!("PASS annotation handler and isolated binding");
        tab.update(cx, |t, cx| t.toggle_annotation_mode(cx))
            .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(450))
            .await;
        if std::env::var_os("LITE_PROBE_BLOB").is_some() {
            run("(() => { const a=document.querySelector('a');a.href=URL.createObjectURL(new Blob(['fixture'],{type:'text/plain'}));a.download='Lite-local-probe.txt';a.click();return 'requested';})()",cx).await.unwrap();
            println!("Testing generated blob file");
        } else {
            let _ = run("document.querySelector('a').click();'requested'", cx).await;
        }
        for _ in 0..30 {
            if decision_seen.get() {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
        }
        assert!(decision_seen.get());
        if !check_download {
            println!("PASS download intercepted and denied");
        }
        if let Some(output) = output {
            let path = output.join("Lite-local-probe.txt");
            for _ in 0..40 {
                if path.is_file() {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
            }
            assert_eq!(std::fs::read_to_string(path).unwrap(), "fixture");
            println!("PASS accepted download contents");
        }
        println!("PASS all WebView2 checks");
        cx.update(|cx| cx.quit());
    })
    .detach();
    tab
}
