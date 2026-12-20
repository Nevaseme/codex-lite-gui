use super::*;
use crate::tooltip::{Side, tooltip};
use gpui::{Anchor, Edges, anchored, deferred};

const ACTIONS: [(&str, Option<&str>, bool); 9] = [
    (
        "Rename",
        Some(if cfg!(windows) {
            "Ctrl+Alt+R"
        } else {
            "⌥⌘R"
        }),
        false,
    ),
    (
        "Pin",
        Some(if cfg!(windows) {
            "Ctrl+Alt+P"
        } else {
            "⌥⌘P"
        }),
        false,
    ),
    (
        "New side chat",
        Some(if cfg!(windows) {
            "Ctrl+Alt+S"
        } else {
            "⌥⌘S"
        }),
        false,
    ),
    ("Fork", None, true),
    ("Share", None, false),
    ("Copy", None, true),
    ("Open in new window", None, false),
    ("Open in", None, true),
    (
        "Archive",
        Some(if cfg!(windows) {
            "Ctrl+Shift+A"
        } else {
            "⇧⌘A"
        }),
        false,
    ),
];

const SHARE: usize = 4;

impl ThreadView {
    pub fn header_title(&self) -> SharedString {
        if self.title.is_empty() {
            "Chat".into()
        } else {
            self.title.clone()
        }
    }

    pub fn set_title(&mut self, title: SharedString, cx: &mut Context<Self>) {
        if self.title != title {
            self.title = title;
            cx.notify();
        }
    }

    pub fn set_branch(&mut self, branch: SharedString, cx: &mut Context<Self>) {
        self.branch = Some(branch);
        cx.notify();
    }

    pub fn set_environment(&mut self, connected: bool, cx: &mut Context<Self>) {
        self.environment_connected = Some(connected);
        cx.notify();
    }

    /// The selected local environment's run actions; the header's `Run` control runs them.
    pub fn set_environment_actions(&mut self, names: Vec<SharedString>, cx: &mut Context<Self>) {
        self.environment_actions = names;
        self.run_menu = false;
        cx.notify();
    }

    /// `Run: {actionName}` runs the first action; its chevron lists all of them (`Actions`).
    fn run_control(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let hover = t.ghost_hover;
        let first = &self.environment_actions[0];
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .child(
                div()
                    .id("environment-run")
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .hover(move |s| s.bg(hover))
                    .child(text(
                        format!("Run: {first}"),
                        13.,
                        18.,
                        430.,
                        t.text_secondary,
                    ))
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(RunEnvironmentAction(0)), cx)
                    }),
            )
            .when(self.environment_actions.len() > 1, |d| {
                d.child(
                    icon_button(
                        "environment-run-menu",
                        icon("chevron-down", 16., t.text_tertiary),
                        t,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.run_menu = true;
                        cx.notify();
                    })),
                )
            })
            .when(self.run_menu, |d| d.child(self.run_menu_popup(cx)))
    }

    fn run_menu_popup(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let hover = t.menu_item_hover;
        let content = crate::composer::popover(t, 220., |mut menu| {
            for (index, name) in self.environment_actions.iter().enumerate() {
                menu = menu.child(
                    div()
                        .id(("environment-action", index))
                        .h(px(28.5625))
                        .px(px(8.))
                        .rounded(px(12.))
                        .flex()
                        .items_center()
                        .hover(move |s| s.bg(hover))
                        .child(text(name.clone(), 13., 18.5714, 430., t.text).flex_1())
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.run_menu = false;
                            cx.notify();
                            window.dispatch_action(Box::new(RunEnvironmentAction(index)), cx);
                        })),
                );
            }
            menu
        });
        deferred(
            div().absolute().top(px(30.)).right_0().child(
                anchored()
                    .anchor(Anchor::TopRight)
                    .snap_to_window_with_margin(Edges::all(px(7.)))
                    .child(
                        div()
                            .id("environment-run-actions")
                            .occlude()
                            .on_mouse_down_out(cx.listener(|view, _, _, cx| {
                                view.run_menu = false;
                                cx.notify();
                            }))
                            .child(content),
                    ),
            ),
        )
        .with_priority(1)
    }

    pub fn chat_action_labels(&self) -> Option<impl Iterator<Item = &'static str>> {
        self.chat_actions
            .as_ref()
            .map(|_| ACTIONS.iter().map(|item| item.0))
    }

    fn close_chat_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_actions = None;
        if let Some(trigger) = &self.chat_actions_trigger {
            trigger.focus(window, cx);
        }
        cx.notify();
    }

    fn actions_popup(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let hover = t.menu_item_hover;
        let content = crate::composer::popover(t, 220., |mut menu| {
            for (index, &(label, shortcut, submenu)) in ACTIONS.iter().enumerate() {
                if matches!(index, 2 | 4 | 6 | 8) {
                    menu = menu.child(
                        div()
                            .h(px(9.))
                            .flex()
                            .items_center()
                            .child(div().h(px(1.)).w_full().bg(t.border)),
                    );
                }
                menu = menu.child(
                    div()
                        .id(("chat-action", index))
                        .h(px(28.5625))
                        .px(px(8.))
                        .rounded(px(12.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .hover(move |s| s.bg(hover))
                        .when(index == SHARE, |d| {
                            d.on_click(cx.listener(|view, _, window, cx| {
                                view.close_chat_actions(window, cx);
                                window.dispatch_action(Box::new(ShareThread), cx);
                            }))
                        })
                        .child(
                            div()
                                .relative()
                                .size(px(16.))
                                .flex_none()
                                .child(action_icon(index, t.text)),
                        )
                        .child(text(crate::ja::label(label), 13., 18.5714, 430., t.text).flex_1())
                        .when_some(shortcut, |d, keys| {
                            d.child(text(keys, 12., 16., 430., t.text_tertiary))
                        })
                        .when(submenu, |d| {
                            d.child(icon("thread-chevron-right", 16., t.text_tertiary))
                        }),
                );
            }
            menu
        });
        let menu = div()
            .id("chat-actions-menu")
            .occlude()
            .when_some(self.chat_actions.as_ref(), |d, focus| d.track_focus(focus))
            .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    view.close_chat_actions(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down_out(cx.listener(|view, _, _, cx| {
                if !view.chat_actions_hovered {
                    view.chat_actions = None;
                    cx.notify();
                }
            }))
            .child(content);
        deferred(
            div().absolute().top(px(30.)).left_0().child(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .snap_to_window_with_margin(Edges::all(px(7.)))
                    .child(menu),
            ),
        )
        .with_priority(1)
    }

    /// The thread titlebar actions and identity. A titled thread shows its identity, as in
    /// every retained single-pane original; an untitled thread (the original `mediaExplore`
    /// empty thread) shows it only beside a side pane.
    pub fn titlebar_header(&self, side_pane: bool, cx: &Context<Self>) -> Div {
        div()
            .absolute()
            .top_0()
            .left(Theme::SIDEBAR_WIDTH)
            // The page end inset (4 px), then the `-ms-1.5` slot of the titlebar end group.
            .right(px(47.))
            // Its composited `group/titlebar` layer is the caller's (`diff::split_screen`).
            .child(self.header(side_pane || !self.title.is_empty(), cx))
    }

    pub(super) fn header(&self, show_identity: bool, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        div()
            .relative()
            .h(Theme::TITLEBAR_HEIGHT)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .pl(px(8.))
            .pr(px(6.))
            .when(show_identity, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(14.))
                        .w(px(1.))
                        .h(px(16.))
                        .bg(over(t.border, layout_color(t)))
                        // The quad is part of the layer's recorded bounds.
                        .child(
                            canvas(
                                |bounds, window, _| shapes::record_painted(bounds, window),
                                |_, (), _, _| {},
                            )
                            .size_full(),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .when(show_identity, |d| {
                        d.child(
                            div()
                                .size(px(28.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("folder", 16., t.text)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .ml(px(-2.))
                                .px(px(8.))
                                .overflow_hidden()
                                .child(
                                    text(self.header_title(), 14., 24., 500., t.text)
                                        .text_ellipsis(),
                                ),
                        )
                    })
                    .when_some(self.branch.clone(), |d, branch| {
                        d.child(text(branch, 12., 16., 400., t.text_tertiary).text_ellipsis())
                    })
                    .when_some(self.environment_connected, |d, connected| {
                        d.child(
                            text(
                                if connected {
                                    "Environment connected"
                                } else {
                                    "Environment disconnected"
                                },
                                12.,
                                16.,
                                400.,
                                if connected {
                                    t.text_tertiary
                                } else {
                                    t.text_error
                                },
                            )
                            .flex_none(),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .when(!self.environment_actions.is_empty(), |d| {
                        d.child(self.run_control(cx))
                    })
                    .child(
                        icon_button(
                            "chat-actions",
                            icon("thread-chat-actions", 16., t.text_tertiary),
                            t,
                        )
                        .when(self.chat_actions.is_some(), |d| d.bg(t.ghost_hover))
                        .when_some(self.chat_actions_trigger.as_ref(), |d, focus| {
                            d.track_focus(focus)
                        })
                        .on_hover(cx.listener(|view, hovered: &bool, _, _| {
                            view.chat_actions_hovered = *hovered;
                        }))
                        .on_click(cx.listener(|view, _, window, cx| {
                            if view.chat_actions.is_some() {
                                view.close_chat_actions(window, cx);
                            } else {
                                view.chat_actions_trigger
                                    .get_or_insert_with(|| cx.focus_handle());
                                let focus = cx.focus_handle();
                                focus.focus(window, cx);
                                view.chat_actions = Some(focus);
                                cx.notify();
                            }
                        }))
                        .when(self.chat_actions.is_some(), |d| {
                            d.child(self.actions_popup(cx))
                        }),
                    )
                    .child(tooltip(
                        icon_button(
                            "share-thread",
                            div()
                                .relative()
                                .size(px(16.))
                                .child(action_icon(SHARE, t.text_tertiary)),
                            t,
                        )
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ShareThread), cx)
                        }),
                        "Share",
                        None,
                        Side::Bottom,
                    ))
                    .child(tooltip(
                        if self.summary_open {
                            // Pressed: `bg-text/10` squircle, primary icon.
                            div()
                                .id("toggle-summary")
                                .relative()
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation()
                                })
                                .child(shapes::decoration(shapes::Decoration {
                                    radius: Corners::all(px(12.5)),
                                    corner: shapes::Corner::Squircle,
                                    // Translucent in the titlebar's transparent layer.
                                    fill: Some(t.text_alpha_10),
                                    ..Default::default()
                                }))
                                .child(icon("thread-summary", 16., t.text).runtime())
                        } else {
                            icon_button(
                                "toggle-summary",
                                icon("thread-summary", 16., t.text_tertiary)
                                    .runtime_unless_positioned(),
                                t,
                            )
                        }
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.summary_open ^= true;
                            cx.notify();
                        })),
                        "Toggle summary",
                        None,
                        Side::Bottom,
                    )),
            )
    }
}

const ACTION_ICONS: [&[u8]; 9] = [
    br##"<svg width="21" height="21" viewBox="0 0 21 21" fill="none" xmlns="http://www.w3.org/2000/svg" > <path d="M11.7313 4.20472C13.1489 2.92391 15.3377 2.96644 16.7039 4.33265L16.8318 4.46742C18.0713 5.8393 18.0713 7.93343 16.8318 9.30531L16.7039 9.44007L10.4119 15.7311C10.0884 16.0546 9.85387 16.2917 9.62188 16.4821L9.3875 16.6588C9.18236 16.799 8.96432 16.9196 8.73711 17.0192L8.50762 17.1119C8.32585 17.1785 8.13845 17.2266 7.92168 17.2711L7.15703 17.4069L4.76348 17.8053C4.62062 17.8291 4.46916 17.8552 4.34063 17.8649C4.24185 17.8723 4.10835 17.875 3.9627 17.8395L3.81426 17.7907C3.59124 17.695 3.40749 17.5271 3.2918 17.316L3.2459 17.2223C3.1596 17.0209 3.16176 16.8276 3.17168 16.6959C3.18138 16.5674 3.20744 16.4159 3.23125 16.2731L3.62969 13.8795L3.76445 13.1149C3.80902 12.898 3.85797 12.7108 3.92461 12.5289L4.01738 12.2985C4.11693 12.0715 4.23774 11.854 4.37774 11.6491L4.55352 11.4147C4.74395 11.1825 4.98173 10.9484 5.30547 10.6246L11.5965 4.33265L11.7313 4.20472ZM6.2459 11.5651C5.89673 11.9142 5.71261 12.0998 5.58672 12.2526L5.47539 12.3991C5.38197 12.5358 5.30159 12.6812 5.23516 12.8327L5.17363 12.9869C5.1333 13.0971 5.1025 13.2125 5.06817 13.3815L4.94121 14.0983L4.54277 16.4918L4.5418 16.4938H4.54473L6.93828 16.0944L7.65508 15.9684C7.82408 15.9341 7.93949 15.9033 8.04961 15.8629L8.20293 15.8014C8.35464 15.7349 8.49956 15.6538 8.63652 15.5602L8.78399 15.4498C8.93677 15.3239 9.12233 15.1398 9.47149 14.7907L14.4588 9.80238L11.2332 6.57679L6.2459 11.5651ZM15.7635 5.27308C14.9282 4.43776 13.6058 4.38573 12.7098 5.11683L12.5369 5.27308L12.1736 5.63636L15.4002 8.86195L15.7635 8.49964L15.9197 8.32581C16.6016 7.48961 16.6016 6.28311 15.9197 5.44691L15.7635 5.27308Z" fill="currentColor" /> </svg>"##,
    br##"<svg width="20" height="20" viewBox="0 0 20 20" fill="none" xmlns="http://www.w3.org/2000/svg" > <path d="M11.8349 12.5C11.8349 11.7069 12.2795 11.0132 12.8613 10.5977L16.4121 8.06152L16.5019 7.98926C16.8971 7.63403 16.9472 7.02784 16.6162 6.6123L16.539 6.52637L13.4736 3.46094C13.06 3.04747 12.3913 3.07457 12.0107 3.49805L11.9384 3.58789L9.40229 7.13867C8.98671 7.72044 8.293 8.16504 7.49995 8.16504H5.41694C4.98338 8.16504 4.57411 8.46643 4.36714 8.94629C4.16208 9.4219 4.22383 9.91132 4.53901 10.2266L9.77339 15.4609L9.89936 15.5674C10.2107 15.7875 10.6375 15.8122 11.0537 15.6328C11.5335 15.4258 11.8349 15.0166 11.8349 14.583V12.5ZM13.165 14.583C13.165 15.6724 12.4217 16.4916 11.58 16.8545C10.787 17.1964 9.76258 17.1946 8.9853 16.541L8.83296 16.4014L6.6855 14.2539L2.97065 17.9707C2.71095 18.2304 2.28895 18.2304 2.02925 17.9707C1.76955 17.711 1.76955 17.289 2.02925 17.0293L5.74507 13.3135L3.59858 11.167C2.80692 10.3753 2.78076 9.26588 3.14546 8.41992C3.50834 7.57826 4.3275 6.83496 5.41694 6.83496H7.49995C7.78839 6.83496 8.10722 6.66349 8.32026 6.36523L10.8564 2.81445L10.9374 2.70703C11.8018 1.63041 13.4238 1.53039 14.414 2.52051L17.4794 5.58594L17.5722 5.68359C18.4623 6.67995 18.3348 8.2261 17.2929 9.0625L17.1855 9.14355L13.6347 11.6797C13.3365 11.8927 13.165 12.2116 13.165 12.5V14.583Z" fill="currentColor" /> </svg>"##,
    br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" fill="currentColor" viewBox="0 0 20 20" > <path d="M3.165 10c0-3.51 3.024-6.418 6.835-6.418S16.835 6.49 16.835 10a6.138 6.138 0 0 1-1.388 3.877.667.667 0 0 0-.136.54c.095.508.23 1.003.384 1.487a12.883 12.883 0 0 1-1.823-.376l-.126-.022a.664.664 0 0 0-.369.076 7.145 7.145 0 0 1-3.377.837c-3.811 0-6.835-2.91-6.835-6.42Zm-1.33 0c0 4.314 3.692 7.749 8.165 7.749a8.487 8.487 0 0 0 3.766-.873c.92.242 1.865.393 2.86.455a.665.665 0 0 0 .661-.903l-.207-.565c-.162-.468-.3-.933-.402-1.402A7.45 7.45 0 0 0 18.165 10c0-4.315-3.692-7.748-8.165-7.748-4.473 0-8.165 3.433-8.165 7.748Z" /> <path d="M10 6.335A.665.665 0 0 0 9.335 7v2.335L7 9.349l-.134.013a.665.665 0 0 0 0 1.303L7 10.68l2.335-.014V13a.665.665 0 0 0 1.33 0v-2.335L13 10.68a.665.665 0 0 0 0-1.33l-2.335-.014V7A.665.665 0 0 0 10 6.335Z" /> </svg>"##,
    br##"<svg width="20" height="20" viewBox="0 0 20 20" fill="none" xmlns="http://www.w3.org/2000/svg" > <circle cx="5.4165" cy="5" r="1.875" stroke="currentColor" stroke-width="1.33" /> <circle cx="5.4165" cy="15" r="1.875" stroke="currentColor" stroke-width="1.33" /> <circle cx="14.5833" cy="5" r="1.875" stroke="currentColor" stroke-width="1.33" /> <path d="M5.4165 6.66664V13.3333" stroke="currentColor" stroke-width="1.33" stroke-linejoin="round" /> <path d="M5.41658 12.5V11.6667C5.41658 10.7462 6.16278 10 7.08325 10H12.9166C13.8371 10 14.5833 9.25381 14.5833 8.33333V7.5" stroke="currentColor" stroke-width="1.33" stroke-linejoin="round" /> </svg>"##,
    br##"<svg width="20" height="20" viewBox="0 0 20 20" fill="none" xmlns="http://www.w3.org/2000/svg" > <path d="M9.33467 12.5V4.93978L7.13738 7.13707C6.87768 7.39677 6.45567 7.39677 6.19597 7.13707C5.93655 6.87747 5.93666 6.45631 6.19597 6.19664L9.52998 2.86263L9.63447 2.77767C9.8925 2.60753 10.2433 2.63564 10.4704 2.86263L13.8044 6.19664L13.8894 6.30114C14.0598 6.55925 14.0316 6.90985 13.8044 7.13707C13.5772 7.36417 13.2265 7.39245 12.9685 7.22203L12.864 7.13707L10.6647 4.9388V12.5C10.6647 12.8673 10.367 13.1651 9.99971 13.1651C9.63259 13.1649 9.33467 12.8672 9.33467 12.5ZM3.33334 11.8353C3.70061 11.8353 3.99838 12.1331 3.99838 12.5004V12.6664C3.99838 13.3773 3.99929 13.8708 4.03061 14.2543C4.0613 14.6299 4.11812 14.8414 4.19858 14.9994L4.26889 15.1263C4.4452 15.4138 4.69823 15.6482 5.00034 15.8021L5.13022 15.8578C5.27399 15.9092 5.4635 15.9471 5.74545 15.9701C6.12897 16.0014 6.62231 16.0013 7.33334 16.0013H12.6664C13.3772 16.0013 13.8708 16.0014 14.2542 15.9701C14.6296 15.9394 14.8414 15.8825 14.9994 15.8021L15.1263 15.7308C15.4137 15.5545 15.6482 15.3014 15.8021 14.9994L15.8578 14.8695C15.9092 14.7258 15.947 14.5361 15.9701 14.2543C16.0014 13.8708 16.0013 13.3772 16.0013 12.6664V12.5004C16.0013 12.1332 16.2992 11.8355 16.6664 11.8353C17.0336 11.8353 17.3314 12.1331 17.3314 12.5004V12.6664C17.3314 13.3554 17.332 13.9125 17.2953 14.3627C17.2625 14.7636 17.1975 15.1248 17.0531 15.4613L16.9867 15.6039C16.7212 16.1248 16.3173 16.5606 15.8216 16.8646L15.6039 16.9867C15.2271 17.1787 14.8206 17.2579 14.3626 17.2953C13.9124 17.3321 13.3554 17.3314 12.6664 17.3314H7.33334C6.64425 17.3314 6.0873 17.3321 5.63706 17.2953C5.23651 17.2626 4.87562 17.1982 4.5394 17.0541L4.39682 16.9867C3.8757 16.7212 3.4392 16.3175 3.1351 15.8217L3.01303 15.6039C2.82106 15.2271 2.74186 14.8207 2.70444 14.3627C2.66767 13.9125 2.66831 13.3554 2.66831 12.6664V12.5004C2.66831 12.1331 2.96607 11.8353 3.33334 11.8353Z" fill="currentColor" /> </svg>"##,
    br##"<svg width="21" height="21" viewBox="0 0 21 21" fill="none" xmlns="http://www.w3.org/2000/svg" > <path d="M13.468 11.1216C13.468 10.4107 13.468 9.91717 13.4367 9.53369C13.4137 9.25191 13.3758 9.0622 13.3244 8.91846L13.2687 8.78858C13.1148 8.48652 12.8803 8.23344 12.593 8.05713L12.466 7.98584C12.308 7.90546 12.0963 7.84854 11.7209 7.81787C11.3374 7.78656 10.8439 7.78662 10.133 7.78662H7.29999C6.58895 7.78662 6.09562 7.78654 5.7121 7.81787C5.43015 7.84091 5.24064 7.87872 5.09686 7.93018L4.96698 7.98584C4.66487 8.13977 4.41184 8.37419 4.23554 8.66162L4.16522 8.78858C4.08477 8.94657 4.02794 9.15811 3.99725 9.53369C3.96594 9.91718 3.96503 10.4107 3.96503 11.1216V13.9546C3.96503 14.6656 3.96592 15.159 3.99725 15.5425C4.02796 15.9182 4.08471 16.1296 4.16522 16.2876L4.23554 16.4136C4.41185 16.7012 4.66472 16.9353 4.96698 17.0894L5.09686 17.146C5.24061 17.1974 5.43024 17.2343 5.7121 17.2573C6.09562 17.2887 6.58895 17.2896 7.29999 17.2896H10.133C10.8439 17.2896 11.3374 17.2886 11.7209 17.2573C12.0965 17.2266 12.308 17.1698 12.466 17.0894L12.593 17.019C12.8804 16.8427 13.1148 16.5897 13.2687 16.2876L13.3244 16.1577C13.3759 16.0139 13.4137 15.8244 13.4367 15.5425C13.468 15.159 13.468 14.6656 13.468 13.9546V11.1216ZM14.798 13.1196C15.2528 13.118 15.6011 13.1147 15.8879 13.0913C16.2634 13.0606 16.475 13.0038 16.633 12.9233L16.759 12.8521C17.0466 12.6757 17.2808 12.4228 17.4348 12.1206L17.4914 11.9907C17.5428 11.847 17.5797 11.6572 17.6027 11.3755C17.634 10.992 17.6349 10.4985 17.6349 9.7876V6.95459C17.6349 6.24355 17.6341 5.75022 17.6027 5.3667C17.5797 5.08484 17.5428 4.89522 17.4914 4.75147L17.4348 4.62158C17.2807 4.31933 17.0466 4.06645 16.759 3.89014L16.633 3.81982C16.475 3.73932 16.2636 3.68256 15.8879 3.65186C15.5044 3.62052 15.011 3.61963 14.3 3.61963H11.467C10.7561 3.61963 10.2626 3.62054 9.87909 3.65186C9.59738 3.67487 9.40759 3.71179 9.26386 3.76318L9.13397 3.81982C8.83175 3.97382 8.57885 4.20802 8.40253 4.49561L8.33124 4.62158C8.25079 4.77957 8.19396 4.99114 8.16327 5.3667C8.13984 5.65352 8.13561 6.00178 8.13397 6.45654H10.133C10.822 6.45654 11.3791 6.4559 11.8293 6.49268C12.2873 6.5301 12.6937 6.6093 13.0705 6.80127L13.2883 6.92334C13.7839 7.22739 14.1878 7.66313 14.4533 8.18408L14.5197 8.32666C14.6642 8.66318 14.7291 9.02433 14.7619 9.42529C14.7987 9.8755 14.798 10.4326 14.798 11.1216V13.1196ZM18.965 9.7876C18.965 10.4766 18.9657 11.0337 18.9289 11.4839C18.8961 11.8848 18.8311 12.246 18.6867 12.5825L18.6203 12.7251C18.3548 13.246 17.9509 13.6818 17.4553 13.9858L17.2365 14.1079C16.8599 14.2998 16.4541 14.3791 15.9963 14.4165C15.6592 14.444 15.2624 14.4481 14.7951 14.4497C14.7935 14.917 14.7894 15.3138 14.7619 15.6509C14.7292 16.0516 14.664 16.4122 14.5197 16.7485L14.4533 16.8911C14.1878 17.4122 13.7841 17.8487 13.2883 18.1528L13.0705 18.2749C12.6937 18.4669 12.2873 18.5461 11.8293 18.5835C11.3791 18.6203 10.822 18.6196 10.133 18.6196H7.29999C6.6109 18.6196 6.05394 18.6203 5.6037 18.5835C5.20305 18.5508 4.84233 18.4855 4.50604 18.3413L4.36347 18.2749C3.84243 18.0094 3.40584 17.6056 3.10175 17.1099L2.97968 16.8911C2.78787 16.5145 2.70849 16.1087 2.67108 15.6509C2.6343 15.2006 2.63495 14.6437 2.63495 13.9546V11.1216C2.63495 10.4326 2.63431 9.8755 2.67108 9.42529C2.7085 8.96729 2.78771 8.56084 2.97968 8.18408L3.10175 7.96631C3.40585 7.47049 3.84235 7.06679 4.36347 6.80127L4.50604 6.73486C4.84236 6.59059 5.20302 6.52542 5.6037 6.49268C5.9405 6.46516 6.33707 6.4601 6.80389 6.4585C6.8055 5.99167 6.81056 5.5951 6.83807 5.2583C6.87549 4.80047 6.95482 4.39471 7.14667 4.01807L7.26874 3.79932C7.5728 3.30371 8.00855 2.89973 8.52948 2.63428L8.67206 2.56787C9.00854 2.42345 9.36978 2.35844 9.77069 2.32568C10.2209 2.28891 10.778 2.28955 11.467 2.28955H14.3C14.9891 2.28955 15.546 2.2889 15.9963 2.32568C16.4541 2.3631 16.8599 2.44247 17.2365 2.63428L17.4553 2.75635C17.951 3.06044 18.3548 3.49703 18.6203 4.01807L18.6867 4.16065C18.8309 4.49694 18.8962 4.85765 18.9289 5.2583C18.9657 5.70854 18.965 6.2655 18.965 6.95459V9.7876Z" fill="currentColor" /> </svg>"##,
    br##"<svg width="20" height="20" viewBox="0 0 20 20" fill="none" xmlns="http://www.w3.org/2000/svg" > <path d="M16.4182 13.5003C16.4182 13.0226 16.4177 12.7038 16.3977 12.4593C16.3784 12.2226 16.3439 12.1141 16.3088 12.0452C16.2128 11.8568 16.0597 11.7037 15.8713 11.6077C15.8025 11.5726 15.6939 11.5382 15.4573 11.5189C15.2127 11.4989 14.8939 11.4984 14.4163 11.4984H13.5002C13.0226 11.4984 12.7038 11.4989 12.4592 11.5189C12.2226 11.5382 12.114 11.5726 12.0452 11.6077C11.8568 11.7037 11.7037 11.8568 11.6077 12.0452C11.5726 12.1141 11.5381 12.2226 11.5188 12.4593C11.4988 12.7038 11.4983 13.0226 11.4983 13.5003V14.4163C11.4983 14.894 11.4988 15.2128 11.5188 15.4573C11.5381 15.694 11.5726 15.8025 11.6077 15.8714C11.7037 16.0598 11.8568 16.2129 12.0452 16.3089C12.114 16.344 12.2226 16.3784 12.4592 16.3978C12.7038 16.4177 13.0226 16.4183 13.5002 16.4183H14.4163C14.8939 16.4183 15.2127 16.4177 15.4573 16.3978C15.6939 16.3784 15.8025 16.344 15.8713 16.3089C16.0597 16.2129 16.2128 16.0598 16.3088 15.8714C16.3439 15.8025 16.3784 15.694 16.3977 15.4573C16.4177 15.2128 16.4182 14.894 16.4182 14.4163V13.5003ZM6.41821 10.0003V8.41632C6.41821 8.19406 6.41781 7.987 6.43188 7.81476C6.44661 7.63486 6.48034 7.43489 6.5813 7.23663L6.63892 7.13312C6.78288 6.89835 6.98984 6.70708 7.23657 6.58136C7.43483 6.4804 7.6348 6.44667 7.8147 6.43195C7.98693 6.41787 8.194 6.41827 8.41626 6.41827H10.0002C10.3674 6.41845 10.6653 6.71615 10.6653 7.08331C10.6653 7.45047 10.3674 7.74818 10.0002 7.74835H8.41626C8.17213 7.74835 8.02865 7.74852 7.9231 7.75714C7.87389 7.76117 7.84807 7.76629 7.83716 7.76886L7.79712 7.79718C7.78556 7.80873 7.77662 7.82267 7.7688 7.83722C7.76623 7.84813 7.76111 7.87395 7.75708 7.92316C7.74846 8.02871 7.74829 8.17219 7.74829 8.41632V10.0003C7.74812 10.3674 7.45041 10.6653 7.08325 10.6653C6.71609 10.6653 6.41839 10.3674 6.41821 10.0003ZM16.0012 6.66632C16.001 5.19279 14.8068 3.99835 13.3333 3.99835H8.66626C7.7221 3.99835 7.0539 3.99865 6.53149 4.04132C6.01679 4.08337 5.70247 4.16344 5.45532 4.28937C4.95324 4.54519 4.54513 4.9533 4.28931 5.45538C4.16338 5.70253 4.08331 6.01685 4.04126 6.53156C3.99858 7.05396 3.99829 7.72216 3.99829 8.66632V13.3333C3.99829 14.8069 5.19273 16.0011 6.66626 16.0013C7.03342 16.0013 7.33112 16.2992 7.3313 16.6663C7.3313 17.0336 7.03353 17.3314 6.66626 17.3314C4.45819 17.3312 2.66821 15.5414 2.66821 13.3333V8.66632C2.66821 7.74403 2.66793 7.01229 2.71606 6.42316C2.76482 5.8264 2.86655 5.31763 3.10376 4.85187C3.48709 4.09953 4.09947 3.48715 4.85181 3.10382C5.31757 2.86661 5.82634 2.76488 6.4231 2.71613C7.01223 2.66799 7.74397 2.66827 8.66626 2.66827H13.3333C15.5414 2.66827 17.3311 4.45825 17.3313 6.66632C17.3313 7.03359 17.0335 7.33136 16.6663 7.33136C16.2991 7.33118 16.0012 7.03348 16.0012 6.66632ZM17.7483 14.4163C17.7483 14.8721 17.7483 15.2545 17.7229 15.5657C17.6968 15.8845 17.6408 16.1875 17.4944 16.4749C17.2708 16.9136 16.9136 17.2709 16.4749 17.4944C16.1874 17.6408 15.8845 17.6969 15.5657 17.723C15.2544 17.7484 14.872 17.7484 14.4163 17.7484H13.5002C13.0445 17.7484 12.6621 17.7484 12.3508 17.723C12.032 17.6969 11.7291 17.6408 11.4417 17.4944C11.0029 17.2709 10.6457 16.9136 10.4221 16.4749C10.2757 16.1875 10.2197 15.8845 10.1936 15.5657C10.1682 15.2545 10.1682 14.8721 10.1682 14.4163V13.5003C10.1682 13.0446 10.1682 12.6622 10.1936 12.3509C10.2197 12.0321 10.2757 11.7292 10.4221 11.4417C10.6457 11.003 11.0029 10.6457 11.4417 10.4222C11.7291 10.2758 12.032 10.2197 12.3508 10.1937C12.6621 10.1682 13.0445 10.1683 13.5002 10.1683H14.4163C14.872 10.1683 15.2544 10.1682 15.5657 10.1937C15.8845 10.2197 16.1874 10.2758 16.4749 10.4222C16.9136 10.6457 17.2708 11.003 17.4944 11.4417C17.6408 11.7291 17.6968 12.0321 17.7229 12.3509C17.7483 12.6622 17.7483 13.0446 17.7483 13.5003V14.4163Z" fill="currentColor" /> </svg>"##,
    br##"<svg width="16" height="16" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg" > <path d="M11.949 3.47949C12.0997 3.46465 12.2553 3.51279 12.3709 3.62793C12.4863 3.74328 12.5338 3.89898 12.5193 4.0498C12.5206 4.06633 12.5251 4.08275 12.5252 4.09961V10.667C12.525 10.9565 12.2902 11.191 12.0007 11.1914C11.7109 11.1914 11.4755 10.9568 11.4754 10.667V5.2666L4.37184 12.376C4.16684 12.5807 3.83365 12.5808 3.62867 12.376C3.42385 12.1711 3.42396 11.8388 3.62867 11.6338L10.7332 4.52539H5.33375C5.0438 4.52539 4.80836 4.28995 4.80836 4C4.80836 3.71005 5.0438 3.47461 5.33375 3.47461H11.9002C11.9167 3.47462 11.9328 3.47822 11.949 3.47949Z" fill="currentColor" /> </svg>"##,
    br##"<svg width="20" height="20" viewBox="0 0 20 20" fill="none" xmlns="http://www.w3.org/2000/svg" > <path d="M11.8008 10.1816C12.1035 10.2438 12.3309 10.5119 12.3311 10.833C12.3311 11.1542 12.1036 11.4222 11.8008 11.4844L11.666 11.498H8.33301C7.96589 11.4979 7.66797 11.2002 7.66797 10.833C7.66814 10.466 7.966 10.1682 8.33301 10.168H11.666L11.8008 10.1816Z" fill="currentColor" /> <path fill-rule="evenodd" clip-rule="evenodd" d="M15.417 2.66797C16.7045 2.66815 17.7489 3.71251 17.749 5V5.83301C17.749 6.33171 17.59 6.79271 17.3232 7.17188C17.3263 7.19763 17.3311 7.22343 17.3311 7.25V12.667C17.3311 13.3559 17.3317 13.9131 17.2949 14.3633C17.2622 14.7639 17.197 15.1246 17.0527 15.4609L16.9863 15.6035C16.7209 16.1245 16.3169 16.5602 15.8213 16.8643L15.6035 16.9863C15.2268 17.1782 14.8202 17.2575 14.3623 17.2949C13.9121 17.3317 13.3549 17.332 12.666 17.332H7.33301C6.64407 17.332 6.08689 17.3317 5.63672 17.2949C5.23627 17.2622 4.87521 17.1979 4.53906 17.0537L4.39648 16.9863C3.8754 16.7208 3.43882 16.3171 3.13477 15.8213L3.0127 15.6035C2.82089 15.227 2.74153 14.821 2.7041 14.3633C2.66732 13.9131 2.66797 13.3559 2.66797 12.667V7.25C2.66797 7.22312 2.67268 7.19694 2.67578 7.1709C2.4096 6.79197 2.25195 6.33115 2.25195 5.83301V5C2.25212 3.7124 3.29634 2.66797 4.58398 2.66797H15.417ZM16.001 8.08789C15.8141 8.13621 15.619 8.16501 15.417 8.16504H4.58398C4.38146 8.16504 4.18541 8.13644 3.99805 8.08789V12.667C3.99805 13.3778 3.99895 13.8714 4.03027 14.2549C4.06097 14.6303 4.11779 14.8421 4.19824 15L4.26855 15.126C4.44482 15.4134 4.69792 15.6478 5 15.8018L5.12988 15.8574C5.27361 15.9089 5.4633 15.9467 5.74512 15.9697C6.12858 16.0011 6.62215 16.002 7.33301 16.002H12.666C13.3767 16.002 13.8705 16.001 14.2539 15.9697C14.6292 15.9391 14.8411 15.8821 14.999 15.8018L15.126 15.7305C15.4132 15.5542 15.6479 15.3019 15.8018 15L15.8574 14.8691C15.9088 14.7255 15.9467 14.5363 15.9697 14.2549C16.0011 13.8714 16.001 13.3779 16.001 12.667V8.08789ZM4.58398 3.99805C4.03088 3.99805 3.5822 4.44693 3.58203 5V5.83301C3.58203 6.38621 4.03078 6.83496 4.58398 6.83496H15.417C15.97 6.83478 16.4189 6.3861 16.4189 5.83301V5C16.4188 4.44705 15.9699 3.99823 15.417 3.99805H4.58398Z" fill="currentColor" /> </svg>"##,
];

fn action_icon(index: usize, color: Hsla) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            if !shapes::paint_icon(
                ACTION_ICONS[index],
                ACTIONS[index].0,
                bounds,
                false,
                color,
                None,
                window,
                cx,
            ) {
                window
                    .paint_svg(
                        bounds,
                        ACTIONS[index].0.into(),
                        Some(ACTION_ICONS[index]),
                        gpui::TransformationMatrix::default(),
                        color,
                        cx,
                    )
                    .ok();
            }
        },
    )
    .absolute()
    .left(px(-1.))
    .top(px(-1.))
    .size(px(18.))
}
