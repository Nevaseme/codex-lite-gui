#[cfg(target_os = "macos")]
use crate::chatgpt::Gate;
use crate::{Root, SidePanel, Toast, host_settings::Settings};
use gpui::{App, AppContext as _, Context, Entity, EntityId, Task, Window};
use serde_json::Value;
use std::collections::HashMap;
use ui::browser::{BrowserTab, SiteAnnotationRequest};
use ui::confirmation::{Confirmation, Outcome};

const ANSWERED: &str = "browser-site-annotation-permission-answered-hostnames";
const BLOCKED: &str = "browser-disabled-site-annotation-hostnames";

#[cfg(any(test, target_os = "macos"))]
fn enabled(rollout: bool, cli: Option<bool>, workspace: Option<bool>) -> bool {
    cli != Some(false)
        && workspace != Some(false)
        && (rollout || (cli == Some(true) && workspace == Some(true)))
}

#[cfg(target_os = "macos")]
pub(crate) async fn availability(bridge: &bridge::Bridge, gates: &Value) -> Option<bool> {
    if !Gate::BrowserAnnotationApi.enabled(gates) {
        return None;
    }
    let requirements = bridge.config_requirements().await.ok()?;
    let workspace =
        requirements["requirements"]["featureRequirements"]["browser_annotation_api"].as_bool();
    let mut cursor = None;
    let cli = loop {
        let page: Value = bridge
            .request(
                "experimentalFeature/list",
                serde_json::json!({"cursor": cursor, "limit": 100}),
            )
            .await
            .ok()?;
        if let Some(feature) = page["data"]
            .as_array()?
            .iter()
            .find(|feature| feature["name"] == "browser_annotation_api")
        {
            break feature["enabled"].as_bool();
        }
        let next = page["nextCursor"].as_str().map(str::to_owned);
        if next.is_none() {
            break None;
        }
        if next == cursor {
            return None;
        }
        cursor = next;
    };
    enabled(
        Gate::BrowserAnnotationApiRollout.enabled(gates),
        cli,
        workspace,
    )
    .then(|| Gate::BrowserAnnotationPermission.enabled(gates))
}

fn contains(values: Option<&Value>, host: &str) -> bool {
    values
        .and_then(Value::as_array)
        .is_some_and(|values| values.iter().any(|value| value == host))
}

fn permission(
    host: &str,
    answered: Option<&Value>,
    blocked: Option<&Value>,
    required: bool,
) -> Option<bool> {
    if contains(blocked, host) {
        Some(false)
    } else if !required || contains(answered, host) {
        Some(true)
    } else {
        None
    }
}

fn hostname(url: &url::Url) -> Option<&str> {
    let host = url.host_str()?;
    Some(host.strip_suffix('.').unwrap_or(host))
}

pub(crate) fn sync_blocked(tab: &Entity<BrowserTab>, cx: &mut App) {
    let blocked = tab.read(cx).url().and_then(hostname).is_some_and(|host| {
        cx.try_global::<Settings>()
            .is_some_and(|settings| contains(settings.read_all().get(BLOCKED), host))
    });
    tab.update(cx, |tab, _| tab.set_site_annotation_blocked(blocked));
}

/// Pushes the account's annotation gates into an open tab.
pub(crate) fn apply_gates(
    tab: &Entity<BrowserTab>,
    multi_select: bool,
    permission: Option<bool>,
    cx: &mut App,
) {
    sync_blocked(tab, cx);
    tab.update(cx, |tab, _| {
        tab.set_annotation_multi_select(multi_select);
        tab.set_site_annotation_api(permission);
    });
}

/// Applies the blocked-site lists and re-reads the gates for every tab that is already open.
pub(crate) fn sync_open_tabs(root: &Root, cx: &mut Context<Root>) {
    for (_, tab) in &root.browser_tabs {
        sync_blocked(tab, cx);
        root.refresh_annotation_gates(tab, cx);
    }
}

/// Remembers the newest gate read of each tab, so a slower, older read cannot overwrite it.
pub(crate) struct AnnotationGates {
    /// The epoch of the newest read of each tab. Epochs come from `issued` and never repeat,
    /// so a read cancelled by a reset cannot match a later one.
    newest: HashMap<EntityId, u64>,
    issued: u64,
    /// No read starts until an account read or the startup read returns an account.
    signed_out: bool,
}

impl Default for AnnotationGates {
    fn default() -> Self {
        Self {
            newest: HashMap::new(),
            issued: 0,
            signed_out: true,
        }
    }
}

impl AnnotationGates {
    /// Drops every read still pending for `tab`, so none of them can apply afterwards.
    fn cancel(&mut self, tab: EntityId) {
        self.newest.remove(&tab);
    }

    /// Makes `read` the newest read of `tab` and applies its result unless a later read began.
    fn refresh(
        &mut self,
        tab: &Entity<BrowserTab>,
        read: Task<(bool, Option<bool>)>,
        cx: &mut Context<Self>,
    ) {
        let id = tab.entity_id();
        self.issued += 1;
        let epoch = self.issued;
        self.newest.insert(id, epoch);
        let weak = tab.downgrade();
        cx.spawn(async move |this, cx| {
            let (multi_select, permission) = read.await;
            let Some(tab) = weak.upgrade() else {
                this.update(cx, |this, _| this.newest.remove(&id)).ok();
                return;
            };
            let newest = this
                .update(cx, |this, _| this.newest.get(&id) == Some(&epoch))
                .unwrap_or(false);
            if newest {
                cx.update(|cx| apply_gates(&tab, multi_select, permission, cx));
            }
        })
        .detach();
    }
}

/// An account signed in: reads may start again, and every open tab reads its gates.
pub(crate) fn sign_in_open_tabs(root: &Root, cx: &mut Context<Root>) {
    root.annotation_gates
        .update(cx, |gates, _| gates.signed_out = false);
    sync_open_tabs(root, cx);
}

/// Signed out: the account's gates no longer hold. Pending reads are dropped and every open tab
/// gets the closed gates without a new read, which could still use the old credentials.
pub(crate) fn reset_open_tabs(root: &Root, cx: &mut Context<Root>) {
    root.annotation_gates
        .update(cx, |gates, _| gates.signed_out = true);
    for (_, tab) in &root.browser_tabs {
        root.annotation_gates
            .update(cx, |gates, _| gates.cancel(tab.entity_id()));
        apply_gates(tab, false, None, cx);
    }
}

impl Root {
    /// Stops tracking the gate reads of a closed tab.
    pub(crate) fn forget_annotation_gates(&self, tab: &Entity<BrowserTab>, cx: &mut Context<Self>) {
        self.annotation_gates
            .update(cx, |gates, _| gates.cancel(tab.entity_id()));
    }

    /// Re-reads the gates in the background so a tab that is already open follows changes;
    /// runs when the tab opens, on each navigation, after a config write and on account changes.
    pub(crate) fn refresh_annotation_gates(
        &self,
        tab: &Entity<BrowserTab>,
        cx: &mut Context<Self>,
    ) {
        if self.annotation_gates.read(cx).signed_out {
            return;
        }
        let host = self.host.clone();
        #[cfg(target_os = "macos")]
        let bridge = self.bridge.clone();
        let read = cx.background_spawn(async move {
            let Some(identity) = host.identity() else {
                return (false, None);
            };
            let gates = crate::usage::statsig(host.as_ref(), &identity);
            let multi_select = crate::chatgpt::Gate::BrowserAnnotationMultiSelect.enabled(&gates);
            #[cfg(target_os = "macos")]
            let permission = availability(&bridge, &gates).await;
            #[cfg(not(target_os = "macos"))]
            let permission = None;
            (multi_select, permission)
        });
        self.annotation_gates
            .update(cx, |gates, cx| gates.refresh(tab, read, cx));
    }

    pub(crate) fn request_site_annotation(
        &mut self,
        key: usize,
        tab: &Entity<BrowserTab>,
        request: SiteAnnotationRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.side != Some(SidePanel::Browser(key))
            || self.has_dialog()
            || !tab.read(cx).accepts_site_annotation(request)
            || tab.read(cx).annotating() == request.active
        {
            return;
        }
        let page = tab.read(cx);
        let Some(host) = page.url().and_then(hostname) else {
            return;
        };
        let Some(settings) = cx.try_global::<Settings>() else {
            return;
        };
        let choice = {
            let values = settings.read_all();
            permission(
                host,
                values.get(ANSWERED),
                values.get(BLOCKED),
                page.site_annotation_permission_required(),
            )
        };
        if let Some(allow) = choice {
            if allow {
                tab.update(cx, |tab, cx| tab.apply_site_annotation(request, cx));
            }
            return;
        }
        let host = host.to_owned();
        let title = if request.active {
            "Let this site start annotation mode?"
        } else {
            "Let this site toggle annotation mode?"
        };
        let description = format!(
            "Annotation mode lets you leave comments for ChatGPT on the page. {host} can suggest comments and add context but can’t read or submit your prompts."
        );
        let dialog = cx.new(|cx| {
            Confirmation::new(title, description, "Allow", window, cx).site_annotation(window, cx)
        });
        cx.subscribe(&dialog, move |root, _, outcome, cx| {
            root.diff_confirmation = None;
            root.sync_browser_pages(cx);
            cx.notify();
            let allow = match outcome {
                Outcome::Confirm => true,
                Outcome::Alternate => false,
                Outcome::Cancel => return,
            };
            let Some(tab) = root.browser_tab(key).cloned() else {
                return;
            };
            if root.side != Some(SidePanel::Browser(key))
                || !tab.read(cx).accepts_site_annotation(request)
                || tab.read(cx).url().and_then(hostname) != Some(host.as_str())
            {
                return;
            }
            let written = cx.global_mut::<Settings>().update(
                if allow { ANSWERED } else { BLOCKED },
                |old| {
                    let mut hosts = old.and_then(Value::as_array).cloned().unwrap_or_default();
                    if !hosts.iter().any(|value| value == host.as_str()) {
                        hosts.push(Value::String(host.clone()));
                    }
                    Ok(Value::Array(hosts))
                },
            );
            if written.is_err() {
                root.toast(Toast::danger("Could not save your choice. Please try again."), cx);
            } else if allow {
                tab.update(cx, |tab, cx| tab.apply_site_annotation(request, cx));
            } else {
                for (_, tab) in &root.browser_tabs {
                    sync_blocked(tab, cx);
                }
                root.toast(Toast::info("Annotation features blocked for this site. You can still annotate the page yourself."), cx);
            }
        })
        .detach();
        self.diff_confirmation = Some(dialog);
        self.sync_browser_pages(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn workspace_and_cli_denials_override_rollout() {
        assert!(!enabled(true, Some(false), Some(true)));
        assert!(!enabled(true, Some(true), Some(false)));
        assert!(!enabled(false, Some(true), None));
        assert!(enabled(false, Some(true), Some(true)));
        assert!(enabled(true, None, None));
    }

    #[test]
    fn block_wins_even_when_the_gate_skips_the_prompt() {
        let allowed = json!(["example.com", "other.test"]);
        let blocked = json!(["example.com"]);
        assert_eq!(
            permission("example.com", Some(&allowed), Some(&blocked), false),
            Some(false)
        );
        assert_eq!(
            permission("other.test", Some(&allowed), Some(&blocked), true),
            Some(true)
        );
        assert_eq!(
            permission("new.test", Some(&allowed), Some(&blocked), true),
            None
        );
    }
}

#[cfg(test)]
mod gate_tests {
    use super::*;

    #[gpui::test]
    fn open_tab_follows_a_changed_gate(cx: &mut gpui::TestAppContext) {
        let window = cx.add_empty_window();
        let tab = window.update(|window, cx| cx.new(|cx| BrowserTab::new(None, window, cx)));
        window.update(|_, cx| {
            assert!(tab.read(cx).site_annotation_permission_required());
            apply_gates(&tab, true, Some(false), cx);
            assert!(!tab.read(cx).site_annotation_permission_required());
            apply_gates(&tab, true, Some(true), cx);
            assert!(tab.read(cx).site_annotation_permission_required());
        });
    }

    #[gpui::test]
    fn older_read_finishing_last_cannot_restore_stale_gates(cx: &mut gpui::TestAppContext) {
        let window = cx.add_empty_window();
        let tab = window.update(|window, cx| cx.new(|cx| BrowserTab::new(None, window, cx)));
        let gates = window.update(|_, cx| cx.new(|_| AnnotationGates::default()));
        let (finish_old, old) = async_channel::bounded::<(bool, Option<bool>)>(1);
        let old = window
            .background_executor
            .spawn(async move { old.recv().await.unwrap() });
        let new = window
            .background_executor
            .spawn(async { (true, Some(false)) });
        window.update(|_, cx| {
            gates.update(cx, |gates, cx| {
                gates.refresh(&tab, old, cx);
                gates.refresh(&tab, new, cx);
            });
        });
        window.run_until_parked();
        window.update(|_, cx| assert!(!tab.read(cx).site_annotation_permission_required()));
        finish_old.send_blocking((false, Some(true))).unwrap();
        window.run_until_parked();
        window.update(|_, cx| assert!(!tab.read(cx).site_annotation_permission_required()));
    }
}

#[cfg(test)]
mod root_tests {
    use super::*;
    use crate::{State, chatgpt::Gate, host};
    use bridge::Bridge;
    use serde_json::json;
    use std::io::Write as _;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    /// Statsig answers multi-select `false` until `granted` is set; `identity` stays cached.
    #[derive(Default)]
    struct Account {
        granted: AtomicBool,
        reads: AtomicUsize,
    }

    impl host::Host for Account {
        fn identity(&self) -> Option<host::Identity> {
            Some(host::Identity {
                account_id: "account".into(),
                user_id: "user".into(),
                device_id: "device".into(),
            })
        }

        fn fetch(&self, request: &host::Request) -> anyhow::Result<Value> {
            // Other features fetch too; only the Statsig bootstrap is a gate read.
            if matches!(request, host::Request::Http(http) if http["url"].as_str().is_some_and(|url| url.ends_with("/statsig/bootstrap")))
            {
                self.reads.fetch_add(1, Ordering::SeqCst);
            }
            let gate = Gate::BrowserAnnotationMultiSelect.id();
            let body =
                json!({"feature_gates": {gate: {"value": self.granted.load(Ordering::SeqCst)}}});
            Ok(
                json!({"responseType": "success", "status": 200, "bodyJsonString": body.to_string()}),
            )
        }
    }

    fn pump(cx: &mut gpui::HeadlessAppContext, done: impl Fn(&gpui::HeadlessAppContext) -> bool) {
        let started = Instant::now();
        loop {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    struct Fixture {
        cx: gpui::HeadlessAppContext,
        root: Entity<Root>,
        tab: Entity<BrowserTab>,
        window: gpui::WindowHandle<Root>,
        account: Arc<Account>,
        _recording: tempfile::NamedTempFile,
    }

    fn signed_in() -> bridge::types::AccountReadResponse {
        bridge::types::AccountReadResponse {
            account: Some(bridge::types::Account::ApiKey),
            requires_openai_auth: false,
        }
    }

    fn fixture() -> Fixture {
        let mut recording = tempfile::NamedTempFile::new().unwrap();
        for line in [
            json!({"dir": "send", "msg": {"id": 1, "method": "config/value/write", "params": {}}}),
            json!({"dir": "recv", "msg": {"id": 1, "result": {"status": "ok"}}}),
            json!({"dir": "send", "msg": {"id": 2, "method": "account/logout", "params": {}}}),
            json!({"dir": "recv", "msg": {"id": 2, "result": {}}}),
            json!({"dir": "send", "msg": {"id": 3, "method": "account/read", "params": {}}}),
            json!({"dir": "recv", "msg": {"id": 3, "result": {"account": null, "requiresOpenaiAuth": true}}}),
        ] {
            writeln!(recording, "{line}").unwrap();
        }
        let (bridge, events) = Bridge::replay(recording.path()).unwrap();
        let mut cx = gpui::HeadlessAppContext::with_platform(
            textsys::text_system(),
            Arc::new(theme::Assets),
            gpui_platform::current_headless_renderer,
        );
        cx.update(|cx| {
            theme::load_fonts(cx);
            cx.set_global(theme::Theme::dark());
            crate::init(cx);
        });
        cx.allow_parking();
        let window = cx
            .open_window(gpui::size(gpui::px(900.), gpui::px(700.)), |window, cx| {
                cx.new(|cx| Root::new(State::default(), bridge, events, "/tmp".into(), window, cx))
            })
            .unwrap();
        let root = cx.read_window(&window, |root, _| root).unwrap();
        let account = Arc::new(Account::default());
        let tab = cx
            .update_window(window.into(), |_, window, cx| {
                root.update(cx, |root, cx| {
                    root.host = account.clone();
                    root.set_account(Some(&signed_in()), cx);
                    root.open_browser_tab(None, window, cx)
                })
            })
            .unwrap();
        pump(&mut cx, |_| account.reads.load(Ordering::SeqCst) > 0);
        cx.run_until_parked();
        Fixture {
            cx,
            root,
            tab,
            window,
            account,
            _recording: recording,
        }
    }

    #[test]
    fn open_tab_follows_the_gate_after_a_config_write() {
        let mut f = fixture();
        assert!(
            !f.tab
                .read_with(&f.cx, |tab, _| tab.annotation_multi_select())
        );
        let before = f.account.reads.load(Ordering::SeqCst);
        f.account.granted.store(true, Ordering::SeqCst);
        f.root.update(&mut f.cx, |root, cx| {
            root.write_config("config/value/write", json!({}), cx, |_| {});
        });
        pump(&mut f.cx, |cx| {
            f.tab.read_with(cx, |tab, _| tab.annotation_multi_select())
        });
        assert!(f.account.reads.load(Ordering::SeqCst) > before);
    }

    #[test]
    fn logout_closes_the_gate_and_a_late_old_read_cannot_change_the_new_account() {
        let mut f = fixture();
        let multi = |f: &Fixture| {
            f.tab
                .read_with(&f.cx, |tab, _| tab.annotation_multi_select())
        };
        let settle = |f: &mut Fixture| {
            f.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(200));
            f.cx.run_until_parked();
        };
        // The account's gate is open, and a read that will answer "closed" is still pending.
        f.account.granted.store(true, Ordering::SeqCst);
        f.root
            .update(&mut f.cx, |root, cx| sync_open_tabs(root, cx));
        pump(&mut f.cx, |cx| {
            f.tab.read_with(cx, |tab, _| tab.annotation_multi_select())
        });
        let (release, held) = async_channel::bounded::<(bool, Option<bool>)>(1);
        let held =
            f.cx.background_executor()
                .spawn(async move { held.recv().await.unwrap() });
        let tab = f.tab.clone();
        f.root.update(&mut f.cx, |root, cx| {
            root.annotation_gates
                .update(cx, |gates, cx| gates.refresh(&tab, held, cx));
        });

        let (root, window) = (f.root.clone(), f.window);
        f.cx.update_window(window.into(), |_, window, cx| {
            root.update(cx, |root, cx| {
                root.login = None;
                root.logout(window, cx)
            })
        })
        .unwrap();
        pump(&mut f.cx, |cx| {
            !f.tab.read_with(cx, |tab, _| tab.annotation_multi_select())
        });

        // Signed out, the host still answers "open" from cached credentials. A config write and
        // a navigation must not read it.
        f.root.update(&mut f.cx, |root, cx| {
            root.write_config("config/value/write", json!({}), cx, |_| {});
            let tab = root.browser_tabs[0].1.clone();
            root.refresh_annotation_gates(&tab, cx);
        });
        settle(&mut f);
        assert!(!multi(&f), "a read ran while signed out");

        // The new account reads on the same tab; the old read then finishes last.
        f.root.update(&mut f.cx, |root, cx| {
            root.set_account(Some(&signed_in()), cx);
        });
        pump(&mut f.cx, |cx| {
            f.tab.read_with(cx, |tab, _| tab.annotation_multi_select())
        });
        release.send_blocking((false, None)).unwrap();
        settle(&mut f);
        assert!(multi(&f), "the old account's result applied");
    }

    #[test]
    fn account_updated_with_no_account_closes_the_tab_and_reads_nothing() {
        let mut f = fixture();
        f.account.granted.store(true, Ordering::SeqCst);
        f.root
            .update(&mut f.cx, |root, cx| sync_open_tabs(root, cx));
        pump(&mut f.cx, |cx| {
            f.tab.read_with(cx, |tab, _| tab.annotation_multi_select())
        });
        // Logged out elsewhere: the host still has the old identity, the server says no account.
        // Other features read Statsig on an account change, so count the annotation reads.
        let started = |f: &Fixture| {
            f.root
                .read_with(&f.cx, |root, cx| root.annotation_gates.read(cx).issued)
        };
        let before = started(&f);
        f.root.update(&mut f.cx, |root, cx| {
            root.ready = true;
            root.on_event(
                bridge::Event::Notification {
                    method: "account/updated".into(),
                    params: json!({}),
                },
                cx,
            );
        });
        pump(&mut f.cx, |cx| {
            !f.tab.read_with(cx, |tab, _| tab.annotation_multi_select())
        });
        f.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(200));
        f.cx.run_until_parked();
        assert_eq!(started(&f), before, "an annotation read started");
    }
}
