//! Proves `Clear browsing data` removes cookies and site storage from a hidden, unfocused
//! browser tab on macOS. Run: `cargo run -p ui --example browser_clear_data_smoke`.

#[cfg(target_os = "macos")]
mod smoke {
    use std::{
        io::{Read as _, Write as _},
        net::TcpListener,
        time::Duration,
    };

    use gpui::{AppContext as _, Bounds, Entity, WindowOptions, point, px, size};
    use ui::browser::BrowserTab;
    use url::Url;

    const PAGE: &str = "<!doctype html><title>clear</title><body>x";
    const READ: &str = "(() => document.cookie + '|' + (localStorage.getItem('k') ?? 'none'))()";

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
                    "HTTP/1.1 200 OK\r\nSet-Cookie: c=1; Max-Age=3600\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                    PAGE.len()
                );
            }
        });
        url
    }

    pub fn main() -> anyhow::Result<()> {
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
                tab.update(cx, |tab, cx| tab.navigate(url.as_str(), cx));
                cx.spawn(async move |cx| {
                    let pause = |cx: &gpui::AsyncApp| {
                        cx.background_executor().timer(Duration::from_secs(3))
                    };
                    pause(cx).await;
                    let read = |cx: &gpui::AsyncApp, script: &str| {
                        let script = script.to_owned();
                        cx.update(|cx| {
                            tab.update(cx, |tab, _| tab.evaluate_in_client_world(&script))
                        })
                    };
                    read(
                        cx,
                        "(() => { localStorage.setItem('k','v'); return 'ok'; })()",
                    )
                    .await
                    .expect("set");
                    let before = read(cx, READ).await.expect("read before");
                    cx.update(|_| ui::browser::clear_site_data());
                    pause(cx).await;
                    let after = read(cx, READ).await.expect("read after");
                    println!("before={before:?} after={after:?}");
                    assert!(before.contains("c=1") && before.ends_with("|v"));
                    assert_eq!(after, "|none");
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
    anyhow::bail!("Browser site data exists on macOS only")
}
