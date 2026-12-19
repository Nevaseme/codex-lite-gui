//! Drives the macOS browser page hooks (`evaluate`, `add_user_script`, `ScriptMessage`,
//! `snapshot`) in a hidden, unfocused window against a local fixture page.
//! Run: `cargo run -p ui --example browser_hooks_smoke -- out.png`.

#[cfg(target_os = "macos")]
mod smoke {
    use std::{
        io::{Read as _, Write as _},
        net::TcpListener,
        time::Duration,
    };

    use gpui::{AppContext as _, Bounds, Entity, WindowOptions, point, px, size};
    use ui::browser::{BrowserEvent, BrowserTab};
    use url::Url;

    const PAGE: &str = "<!doctype html><title>hooks</title>\
        <body style='margin:0;background:#2a6'>\
        <div style='width:200px;height:120px;background:#c33'></div>\
        <script>window.ipc.postMessage('page:loaded')</script>";

    fn serve() -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let url =
            Url::parse(&format!("http://{}/", listener.local_addr().expect("addr"))).expect("url");
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.read(&mut [0; 2048]);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                    PAGE.len()
                );
            }
        });
        url
    }

    pub fn main() -> anyhow::Result<()> {
        let out = std::env::args()
            .nth(1)
            .ok_or_else(|| anyhow::anyhow!("Pass the output PNG path"))?;
        let url = serve();
        gpui_platform::application()
            .with_assets(theme::Assets)
            .run(move |cx| {
                cx.set_global(theme::Theme::dark());
                theme::load_fonts(cx);
                let options = WindowOptions {
                    window_bounds: Some(gpui::WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(800.), px(600.)),
                    })),
                    show: false,
                    focus: false,
                    ..Default::default()
                };
                let window = cx
                    .open_window(options, |window, cx| {
                        cx.new(|cx| BrowserTab::new(None, window, cx))
                    })
                    .expect("window");
                let tab: Entity<BrowserTab> = window.entity(cx).expect("tab");
                let messages = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
                let sink = messages.clone();
                cx.subscribe(&tab, move |_, event: &BrowserEvent, _| {
                    if let BrowserEvent::ScriptMessage(body) = event {
                        sink.borrow_mut().push(body.clone());
                    }
                })
                .detach();
                // The user script must register before the document loads.
                tab.update(cx, |tab, _| {
                    tab.add_user_script(
                        "window.ipc.postMessage('userscript:' + location.pathname)",
                    )
                    .expect("add_user_script");
                });
                tab.update(cx, |tab, cx| tab.navigate(url.as_str(), cx));
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(Duration::from_secs(4)).await;
                    let (bad, good, eval) = cx.update(|cx| {
                        tab.update(cx, |tab, _| {
                            let eval = tab.evaluate("window.ipc.postMessage('eval:' + (6 * 7))");
                            let bad = tab.snapshot(Bounds::new(
                                point(px(0.), px(0.)),
                                size(px(99999.), px(10.)),
                            ));
                            let good = tab.snapshot(Bounds::new(
                                point(px(0.), px(0.)),
                                size(px(120.), px(72.)),
                            ));
                            (bad, good, eval)
                        })
                    });
                    eval.expect("evaluate");
                    let outside = bad.await.is_err();
                    let png = good.await.expect("snapshot");
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                        .expect("png");
                    std::fs::write(&out, &png).expect("write");
                    println!("messages={:?}", messages.borrow());
                    println!("out_of_bounds_rejected={outside}");
                    println!(
                        "png={}x{} bytes={}",
                        image.width(),
                        image.height(),
                        png.len()
                    );
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        Ok(())
    }
}

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    return smoke::main();
    #[cfg(not(target_os = "macos"))]
    anyhow::bail!("The page hooks exist on macOS only")
}
