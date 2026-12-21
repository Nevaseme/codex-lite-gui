use super::*;

const SPINNER: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/icons/sidebar-cmd-spinner.svg"
));

fn paint_spinner(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window, cx: &App) {
    if !shapes::paint_icon(
        SPINNER,
        "composer-loading-spinner",
        bounds,
        false,
        color,
        Some(bounds.origin),
        window,
        cx,
    ) {
        window
            .paint_svg(
                bounds,
                "composer-loading-spinner".into(),
                Some(SPINNER),
                gpui::TransformationMatrix::default(),
                color,
                cx,
            )
            .ok();
    }
}

fn loading_send(background: Hsla, foreground: Hsla) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            shapes::with_composited_opacity(127, bounds, window, cx, |window| {
                shapes::paint(
                    &deco(9999., background, vec![]),
                    Some(bounds.origin),
                    bounds,
                    window,
                    cx,
                );
                let icon_bounds = Bounds::new(
                    bounds.center() - point(px(8.), px(8.)),
                    size(px(16.), px(16.)),
                );
                paint_spinner(icon_bounds, foreground, window, cx);
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn loading_model(color: Hsla) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            shapes::with_composited_opacity(102, bounds, window, cx, |window| {
                paint_spinner(bounds, color, window, cx);
            });
        },
    )
    .size(px(12.))
    .flex_none()
}

impl Composer {
    /// The microphone, with the original's tooltip for its dictation state.
    pub(super) fn dictation_button(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> crate::tooltip::Tooltip {
        let label = self.dictation_label();
        let button = pill("dictate", t)
            .justify_center()
            .child(if self.dictation.is_some() {
                div()
                    .size(px(8.8))
                    .rounded(px(1.))
                    .bg(t.text)
                    .into_any_element()
            } else {
                icon("mic", 16., t.text)
                    .when(self.docked, |i| i.own_layer(None))
                    .into_any_element()
            })
            .role(gpui::Role::Button)
            .aria_label(label)
            .aria_disabled(label == "Transcribing")
            .track_focus(&self.dictate_focus)
            .focus_visible(crate::focus::trigger_focus)
            .size(px(28.))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.dictate(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_click(cx.listener(|this, _, window, cx| this.dictate(window, cx)));
        crate::tooltip::tooltip(
            button,
            self.dictation_tooltip(),
            None,
            crate::tooltip::Side::Top,
        )
        .focus_handle(&self.dictate_focus)
    }

    /// The ChatGPT Chat composer's model picker (`chatgptConversations.modelPicker.*`), the
    /// `composerPill` ghost trigger (`ps-3 pe-3.5 gap-1.5`, 16/26 text). With the account's
    /// model list it shows the selected label and the `Thinking effort` tooltip, and opens the
    /// version list; without it the original's load-error state: disabled, 40% opacity, the
    /// error as label and tooltip.
    fn chatgpt_model_picker(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (label, color, tooltip): (SharedString, _, _) = match &self.chatgpt_models {
            Some(models) => (
                models.current.trigger_label.clone(),
                t.text,
                "Thinking effort",
            ),
            None => (
                "Could not load ChatGPT models".into(),
                t.text_tertiary,
                "Could not load ChatGPT models",
            ),
        };
        let error = self.chatgpt_models.is_none();
        let open = self.menu == Some(Menu::ChatGptModels);
        let trigger = div()
            .id("chatgpt-model-picker")
            .role(gpui::Role::Button)
            .aria_label("Select ChatGPT model")
            .aria_disabled(error)
            .aria_expanded(open)
            .flex_none()
            .h(px(28.))
            .flex()
            .items_center()
            .rounded_full()
            .pl(px(12.))
            .pr(px(14.))
            .gap(px(6.))
            .when(error, |d| d.opacity(0.4).layer())
            .when(open, |d| d.bg(t.ghost_hover))
            .when(!error, |d| {
                d.track_focus(&self.model_focus)
                    .focus_visible(crate::focus::trigger_focus)
                    .on_key_down(cx.listener(|this, event, window, cx| {
                        this.trigger_key(Menu::ChatGptModels, event, window, cx)
                    }))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_menu(Menu::ChatGptModels, window, cx)
                    }))
            })
            .child(text(label, 16., 26., 400., color))
            .child(icon("chevron-down-small", 16., t.text_tertiary));
        div()
            .id("chatgpt-model-picker-slot")
            .relative()
            .when(!error, |d| {
                d.on_hover(
                    cx.listener(|this, hovered: &bool, _, _| this.menu_trigger_hovered = *hovered),
                )
            })
            .child(if open {
                trigger.into_any_element()
            } else {
                crate::tooltip::tooltip(trigger, tooltip, Some("⌃⇧M"), crate::tooltip::Side::Top)
                    .into_any_element()
            })
            // `S5e`: `align: end`, `alignOffset: (trigger width - 254) / 2` centers the menu.
            .when(open, |d| {
                d.child(self.anchored_menu(
                    self.chatgpt_models_menu(t, cx),
                    Some(EFFORT_MENU_SLOT),
                    cx,
                ))
            })
            .into_any_element()
    }

    /// The Chat picker's version list: `S5e`'s model list without the Work-only `Select model`
    /// heading and `Default` row; each `menuitemradio` row checks the selection. With internal
    /// models (`U3`'s `internalOptions`) an `Internal models` sub trigger follows the rows.
    // shortcut: no limits or effort view yet (#1544).
    fn chatgpt_models_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let hover = t.menu_item_hover;
        let Some(models) = &self.chatgpt_models else {
            return div();
        };
        popover(t, 254., |d| {
            d.children(models.rows.iter().enumerate().map(|(i, row)| {
                let selected = models.current.row == Some(i);
                let limit = self.chatgpt_row_limit(row);
                let item = div()
                    .id(("chatgpt-model", i))
                    .role(gpui::Role::MenuItemRadio)
                    .aria_label(row.label.clone())
                    .aria_toggled(if selected {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .aria_disabled(limit.is_some())
                    .px(px(8.))
                    .py(px(5.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(15.))
                    .hover(move |s| s.bg(hover))
                    .track_focus(&self.menu_focus.items[i])
                    .focus(move |s| s.bg(hover))
                    .when(limit.is_some(), |d| d.opacity(0.5))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.activate_menu_item(i, window, cx)
                    }))
                    .child(div().flex_1().min_w_0().child(text(
                        row.label.clone(),
                        13.,
                        18.5714,
                        430.,
                        t.text,
                    )))
                    .when(selected, |d| {
                        d.child(icon("menu-check", 16., t.text).opacity(0.75))
                    });
                limit_tooltip(item, limit)
            }))
            .when(!models.internal.is_empty(), |d| {
                d.child(self.chatgpt_internal_trigger(models, t, cx))
            })
        })
    }

    /// `mh.FlyoutSubmenuItem` `Internal models` and, while open, its `panelWide` (360 px)
    /// flyout: the search field, then up to 50 models whose title or slug matches (`xt`),
    /// else `No internal models found`.
    fn chatgpt_internal_trigger(
        &self,
        models: &ChatGptModels,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hover = t.menu_item_hover;
        let i = models.rows.len();
        let trigger = div()
            .id("chatgpt-internal-models")
            .relative()
            .role(gpui::Role::MenuItem)
            .px(px(8.))
            .py(px(5.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(15.))
            .hover(move |s| s.bg(hover))
            .track_focus(&self.menu_focus.items[i])
            .focus(move |s| s.bg(hover))
            .when(self.chatgpt_internal.is_some(), |d| d.bg(hover))
            .on_click(
                cx.listener(move |this, _, window, cx| this.activate_menu_item(i, window, cx)),
            )
            .child(div().flex_1().min_w_0().child(text(
                "Internal models",
                13.,
                18.5714,
                430.,
                t.text,
            )))
            .child(icon("chevron-right", 16., t.text_tertiary));
        let Some(search) = &self.chatgpt_internal else {
            return trigger;
        };
        let query = search.read(cx).field_text().trim().to_lowercase();
        let matches: Vec<&ChatGptModelOption> = models
            .internal
            .iter()
            .filter(|o| {
                o.title.to_lowercase().contains(&query)
                    || o.pick.slug.to_lowercase().contains(&query)
            })
            .take(50)
            .collect();
        let body =
            if matches.is_empty() {
                div().px(px(8.)).py(px(5.)).child(text(
                    "No internal models found",
                    12.,
                    16.,
                    400.,
                    t.text_tertiary,
                ))
            } else {
                let selected = &models.current.slug;
                div().max_h(px(250.)).flex().flex_col().children(
                    matches.into_iter().enumerate().map(|(n, o)| {
                        let pick = o.pick.clone();
                        // `disabled: Be.get(e.slug) != null`.
                        let limit = self.chatgpt_limit(&o.pick.slug);
                        let item = div()
                            .id(("chatgpt-internal-model", n))
                            .role(gpui::Role::MenuItem)
                            .aria_disabled(limit.is_some())
                            .px(px(8.))
                            .py(px(5.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(15.))
                            .hover(move |s| s.bg(hover))
                            .when(limit.is_some(), |d| d.opacity(0.5))
                            .when(limit.is_none(), |d| {
                                d.on_click(cx.listener(move |this, _, window, cx| {
                                    this.pick_chatgpt_internal(pick.clone(), window, cx)
                                }))
                            })
                            .child(div().flex_1().min_w_0().child(text(
                                o.title.clone(),
                                13.,
                                18.5714,
                                430.,
                                t.text,
                            )))
                            .when(&o.pick.slug == selected, |d| {
                                d.child(icon("menu-check", 16., t.text).opacity(0.75))
                            });
                        limit_tooltip(item, limit)
                    }),
                )
            };
        let flyout = popover(t, 360., |d| d.child(search.clone()).child(body));
        // Right of the 254 px menu's padding box, top-aligned with the trigger's menu box. The
        // root menu's mouse-down-out guard: the flyout lies outside its box.
        let flyout = div()
            .id("chatgpt-internal-flyout")
            .absolute()
            .left_full()
            .ml(px(9.))
            .top(px(-4.))
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
            .on_hover(
                cx.listener(|this, hovered: &bool, _, _| this.menu_trigger_hovered = *hovered),
            )
            .child(flyout);
        trigger.child(deferred(flyout).with_priority(2))
    }

    pub(super) fn footer(&self, window: &mut Window, t: &Theme, cx: &mut Context<Self>) -> Div {
        let open = matches!(self.menu, Some(Menu::Effort | Menu::Models));
        let hotkey_home = self.hotkey_controls.is_some();
        let model = self.current_model();
        let loading = model.is_none();
        let model_label = model.map_or("Loading model…".into(), |m| m.label.clone());
        // The original keeps the open trigger at least as wide as it was at open and as its
        // `Select effort` placeholder (`minimumContentWidth`), so picking an effort or a model
        // does not move the trigger or the menu centered on it. Widths are the labels' text in
        // LayoutUnits (ceiled, as layout measures text): painted bounds snap to device px.
        let closed_width = window.use_keyed_state("model-trigger-width", cx, |_, _| px(0.));
        let placeholder = "Select effort";
        let unit = window.scale_factor() * 64.;
        let measure = |s: &str, features: gpui::FontFeatures| {
            let font = gpui::Font {
                features,
                ..gpui::font(crate::SANS)
            };
            let run = TextRun {
                len: s.len(),
                font,
                color: t.text,
                ..Default::default()
            };
            let width = window
                .text_system()
                .layout_line(s, px(13.), &[run], None)
                .width;
            px((f32::from(width) * unit).ceil() / unit)
        };
        if let Some(model) = model.filter(|_| !open) {
            let effort = effort_label(self.displayed_effort());
            let width = measure(&model.label, tabular_features())
                + px(4.)
                + measure(effort, Default::default());
            closed_width.update(cx, |w, _| *w = width);
        }
        let min_width =
            open.then(|| (*closed_width.read(cx)).max(measure(placeholder, Default::default())));
        let labels = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(4.))
            .when_some(min_width, |d, w| d.min_w(w).justify_center())
            // The simple view shows the placeholder; the advanced view the live selection.
            .map(|d| {
                if self.menu == Some(Menu::Effort) {
                    d.child(text(placeholder, 13., 18., 400., t.text_tertiary))
                } else {
                    d.child(
                        tabular(text(model_label, 13., 18., 400., t.text))
                            .when(self.docked, |d| d.top_layer()),
                    )
                    .when_some(model, |d, _| {
                        d.child(label(
                            effort_label(self.displayed_effort()).to_string(),
                            t.text_tertiary,
                        ))
                    })
                }
            });
        let trigger = if loading {
            let value = "Loading model…";
            let width = crate::run_width(
                window
                    .text_system()
                    .layout_line(
                        value,
                        px(13.),
                        &[TextRun {
                            len: value.len(),
                            font: gpui::font(crate::SANS),
                            color: t.text_tertiary,
                            ..Default::default()
                        }],
                        None,
                    )
                    .width,
                window,
            );
            pill("model-picker", t)
                .aria_label(value)
                .aria_disabled(true)
                .px(px(8.))
                .gap(px(4.))
                .child(loading_model(t.text_tertiary))
                .child(label(value, t.text_tertiary.opacity(0.4)).w(width))
        } else {
            pill("model-picker", t).role(gpui::Role::Button)
                .aria_label(format!("モデル：{}",model.map_or("",|m|m.label.as_ref())))
                .px(px(8.)).gap(px(4.)).child(labels)
        };
        let model_button = div()
            .id("model-picker-slot")
            .relative()
            // The tooltip owns the trigger's hover listener; the slot's matches its bounds.
            .when(!loading, |d| {
                d.on_hover(
                    cx.listener(|this, hovered: &bool, _, _| this.menu_trigger_hovered = *hovered),
                )
            })
            // Chromium clips the open pill's fill to its 14 px rounded box: a rect under that
            // anti-aliased clip.
            .when(open, |d| {
                d.child(crate::rounded_clip(
                    px(14.),
                    shapes::Corner::Round,
                    div()
                        .absolute()
                        .inset_0()
                        .child(shapes::decoration(shapes::Decoration {
                            fill: Some(t.ghost_hover),
                            ..Default::default()
                        })),
                ))
            })
            .child({
                let trigger = trigger
                    .track_focus(&self.model_focus)
                    .focus_visible(crate::focus::trigger_focus)
                    .when(!loading, |d| {
                        d.on_key_down(cx.listener(|this, event, window, cx| {
                            this.trigger_key(Menu::Effort, event, window, cx)
                        }))
                        // As Radix's trigger, a press keeps focus where it is (the slider then
                        // inherits the editor's `:focus-visible` on open).
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_menu(Menu::Effort, window, cx)
                        }))
                    });
                // The original passes the menu's open state to its tooltip, which stays closed.
                if loading || open {
                    trigger.into_any_element()
                } else {
                    // `codex.command.composer.openModelPicker` (recorded in f1c step 32).
                    crate::tooltip::tooltip(
                        trigger,
                        "Select effort",
                        Some("⌃⇧M"),
                        crate::tooltip::Side::Top,
                    )
                    .focus_handle(&self.model_focus)
                    .into_any_element()
                }
            })
            .when(open, |d| {
                d.child(self.anchored_menu(
                    self.picker_menu(t, window, cx),
                    Some(EFFORT_MENU_SLOT),
                    cx,
                ))
            });
        let has_input = !self.content.is_empty()
            || !self.attachments.is_empty()
            || !self.diff_comments.is_empty();
        let stopping = self.running && !has_input;
        let waiting_for_model = loading && !self.running;
        let shell_disabled = self.shell_disabled_reason().is_some();
        let armed = stopping && self.stop_armed.is_some();
        // An empty draft turns Send into `Start new voice chat` (hotkey composers keep Send).
        let voice = !has_input && !hotkey_home && !self.running && !waiting_for_model;
        // The docked body is a cc layer: its icons blend onto its transparent tile, not onto
        // the card as the home composer's do (whose fitted pixels those are).
        let docked = self.docked;
        let voice_ring = t.text;
        let footer_icon =
            move |name: &str, color| icon(name, 16., color).when(docked, |i| i.own_layer(None));
        let left = div()
            .flex()
            .items_center()
            .child(
                crate::tooltip::tooltip(
                    pill("add-files", t)
                        .role(gpui::Role::Button)
                        .aria_label(crate::ja::tr("Add files and more"))
                        .aria_expanded(self.slash.open && self.slash.mention)
                        .track_focus(&self.add_focus)
                        .focus_visible(crate::focus::trigger_focus)
                        .w(px(28.))
                        .justify_center()
                        .child(footer_icon("plus", t.text))
                        .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                            this.slash.add_mouse_open = this.slash.open && this.slash.mention;
                        }))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                this.slash.add_mouse_open = false;
                                this.toggle_add(window, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_add(window, cx))),
                    "Add files and more",
                    Some("@"),
                    crate::tooltip::Side::Top,
                )
                .focus_handle(&self.add_focus)
                // The 1 px trigger border leaves a 4 px visible gap with this content-edge offset.
                .side_offset(px(5.)),
            )
            .when(!self.chat && !self.gemini_selected() && !self.bridge.as_ref().is_some_and(|b| b.is_acp()), |d| {
                d.child(
                    div()
                        .id("permissions-slot")
                        .relative()
                        // The tooltip owns the trigger's hover listener; the slot's matches its bounds.
                        .on_hover(cx.listener(|this, hovered: &bool, _, _| {
                            this.menu_trigger_hovered = *hovered
                        }))
                        .child({
                            let trigger = pill("permissions", t)
                                .role(gpui::Role::Button)
                                .aria_label(crate::ja::tr("Change permissions"))
                                .track_focus(&self.permissions_focus)
                                .focus_visible(crate::focus::trigger_focus)
                                .on_key_down(cx.listener(|this, event, window, cx| {
                                    this.trigger_key(Menu::Permissions, event, window, cx)
                                }))
                                .when(self.menu == Some(Menu::Permissions), |d| {
                                    d.bg(t.ghost_hover)
                                })
                                .px(px(6.))
                                .gap(px(4.))
                                // `iconOnlyWhenCollapsed`: the icon replaces the label.
                                .map(|d| {
                                    if self.footer_width > SM_WIDTH {
                                        d.child(
                                            text(
                                                crate::ja::tr(self.permission.short_label())
                                                    .to_owned(),
                                                13.,
                                                18.,
                                                400.,
                                                t.text_tertiary,
                                            )
                                            .when(self.docked, |d| d.top_layer()),
                                        )
                                    } else {
                                        d.child(footer_icon(
                                            if self.permission == Permission::Ask {
                                                "composer-permission-ask"
                                            } else {
                                                "permissions"
                                            },
                                            t.text_tertiary,
                                        ))
                                    }
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_menu(Menu::Permissions, window, cx)
                                }));
                            if self.menu == Some(Menu::Permissions) {
                                trigger.into_any_element()
                            } else {
                                crate::tooltip::tooltip(
                                    trigger,
                                    // `composer.permissionsDropdown.managed.tooltip`
                                    if self.permission == Permission::Managed {
                                        "Managed by enterprise policy"
                                    } else {
                                        "Change permissions"
                                    },
                                    None,
                                    crate::tooltip::Side::Top,
                                )
                                .focus_handle(&self.permissions_focus)
                                .into_any_element()
                            }
                        })
                        .when(self.menu == Some(Menu::Permissions), |d| {
                            d.child(self.anchored_menu(self.permissions_menu(t, cx), None, cx))
                        }),
                )
            })
            .when(self.hooks_to_review > 0, |d| {
                // `ComposerHookReview`: a ghost square with a 6 px yellow dot at its top right.
                let count = self.hooks_to_review;
                d.child(crate::tooltip::tooltip(
                    pill("review-hooks", t)
                        .role(gpui::Role::Button)
                        .aria_label("Review hooks")
                        .tab_index(0)
                        .focus_visible(crate::focus::trigger_focus)
                        .relative()
                        .w(px(28.))
                        .justify_center()
                        .child(footer_icon("composer-hooks", t.text_tertiary))
                        .child(
                            div()
                                .absolute()
                                .top(px(4.))
                                .right(px(4.))
                                .size(px(6.))
                                .rounded_full()
                                .bg(t.accent_yellow),
                        )
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ReviewHooks), cx)
                        }),
                    if count == 1 {
                        "Review hooks · 1 needs approval".to_owned()
                    } else {
                        format!("Review hooks · {count} need approval")
                    },
                    None,
                    crate::tooltip::Side::Top,
                ))
            })
            .when(self.plan && !self.chat, |d| {
                // `composer.planModeIndicator`: a divider, then a chip whose click turns plan
                // mode off; hovering swaps its icon for the close icon. Each indicator is its
                // own `flex items-center gap-1` group.
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(div().h(px(16.)).w(px(1.)).bg(t.border.opacity(0.7)))
                        .child(crate::tooltip::tooltip(
                            pill("plan-mode", t)
                                .group("plan-mode")
                                .role(gpui::Role::Button)
                                .aria_label(crate::ja::tr("Plan"))
                                .tab_index(0)
                                .focus_visible(crate::focus::trigger_focus)
                                .px(px(6.))
                                .gap(px(4.))
                                .child(div().group_hover("plan-mode", |s| s.hidden()).child(
                                    footer_icon("settings-personalization", t.text_tertiary),
                                ))
                                .child(
                                    div()
                                        .hidden()
                                        .group_hover("plan-mode", |s| s.block())
                                        .child(footer_icon("close", t.text_tertiary)),
                                )
                                .when(self.footer_width > SM_WIDTH, |d| {
                                    d.child(
                                        text(
                                            crate::ja::tr("Plan"),
                                            13.,
                                            18.,
                                            400.,
                                            t.text_tertiary,
                                        )
                                        .when(self.docked, |d| d.top_layer()),
                                    )
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_plan(cx))),
                            "Create a plan",
                            None,
                            crate::tooltip::Side::Top,
                        )),
                )
            })
            .when(self.slash.goal_mode.is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(div().h(px(16.)).w(px(1.)).bg(t.border.opacity(0.7)))
                        .child(crate::tooltip::tooltip(
                            pill("goal-mode", t)
                                .group("goal-mode")
                                .role(gpui::Role::Button)
                                .aria_label(crate::ja::tr("Clear goal"))
                                .tab_index(0)
                                .focus_visible(crate::focus::trigger_focus)
                                .px(px(6.))
                                .gap(px(4.))
                                .child(
                                    div()
                                        .group_hover("goal-mode", |s| s.hidden())
                                        .child(footer_icon("mention-goal", t.text_tertiary)),
                                )
                                .child(
                                    div()
                                        .hidden()
                                        .group_hover("goal-mode", |s| s.block())
                                        .child(footer_icon("close", t.text_tertiary)),
                                )
                                .when(self.footer_width > SM_WIDTH, |d| {
                                    d.child(text(
                                        crate::ja::tr("Goal"),
                                        13.,
                                        18.,
                                        400.,
                                        t.text_tertiary,
                                    ))
                                })
                                .on_key_down(cx.listener(
                                    |this, event: &gpui::KeyDownEvent, _, cx| {
                                        if matches!(event.keystroke.key.as_str(), "enter" | "space")
                                        {
                                            this.set_goal_mode(false, cx);
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.set_goal_mode(false, cx)),
                                ),
                            "Clear goal",
                            None,
                            crate::tooltip::Side::Top,
                        )),
                )
            });
        let send = div()
            .id("send")
            .role(gpui::Role::Button)
            .aria_label(if voice {
                crate::ja::tr("Start new voice chat")
            } else {
                self.send_label()
            })
            .aria_disabled(waiting_for_model || (hotkey_home && !has_input) || shell_disabled)
            .track_focus(&self.send_focus)
            .rounded(Theme::RADIUS_FULL)
            .focus_visible(move |style| {
                style.shadow(vec![gpui::BoxShadow {
                    color: voice_ring,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: false,
                }])
            })
            .ml(px(8.))
            .flex_none()
            .size(px(28.))
            .p(px(2.))
            .when(hotkey_home && !has_input, |button| {
                button.opacity(0.5).layer()
            })
            .when(shell_disabled, |button| button.opacity(0.5).layer())
            .flex()
            .items_center()
            .justify_center()
            .relative()
            .child(if waiting_for_model {
                loading_send(t.composer_primary, t.text_composer_primary).into_any_element()
            } else {
                shapes::decoration(deco(9999., t.composer_primary, vec![])).into_any_element()
            })
            .when(armed, |d| {
                // `keyboardShortcutLabel`: a 12 px `Esc` replaces the square while armed.
                d.child(text("Esc", 12., 16., 400., t.text_composer_primary))
            })
            .when(stopping && !armed, |d| {
                d.child(
                    div()
                        .size(px(8.8))
                        .rounded(px(1.))
                        .bg(t.text_composer_primary),
                )
            })
            .when(!stopping && !waiting_for_model, |d| {
                d.child(
                    icon(
                        if voice { "voice" } else { "composer-arrow-up" },
                        16.,
                        t.text_composer_primary,
                    )
                    .when(docked, |i| i.runtime()),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if waiting_for_model {
                    cx.stop_propagation();
                    return;
                }
                if stopping {
                    this.stop_armed = None;
                    this.focus_handle.focus(window, cx);
                    window.dispatch_action(Box::new(Stop), cx);
                } else if voice {
                    window.dispatch_action(Box::new(crate::StartVoiceChat), cx);
                } else {
                    this.submit(&Submit, window, cx);
                }
            }));
        // The submit labels are accessible names only; the voice start has a tooltip.
        let send = if voice {
            crate::tooltip::tooltip(
                send,
                crate::ja::tr("Start new voice chat"),
                None,
                crate::tooltip::Side::Top,
            )
            .focus_handle(&self.send_focus)
            .into_any_element()
        } else {
            send.into_any_element()
        };
        // The original's right group: the model picker's slot is `flex-1 min-w-0` and takes what
        // the microphone and send (`shrink-0`) leave, so it clips to nothing in a narrow
        // footer; the fixed pair overflows to the left of the footer's end.
        let right = div()
            .flex()
            .flex_1()
            .min_w_0()
            .justify_end()
            .items_center()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .overflow_hidden()
                    .children(self.context_donut(t))
                    .map(|d| {
                        if self.chat {
                            d.child(self.chatgpt_model_picker(t, cx))
                        } else {
                            d.child(model_button)
                        }
                    }),
            )
            .children(self.hotkey_controls.clone())
            .child(self.dictation_button(t, cx))
            .child(send);
        // Grid columns: controls, an empty column, then the right group, 5 px apart. The
        // ChatGPT pill puts the editor in the middle column, 5 px from each side.
        if self.chat {
            return div()
                .flex()
                .items_center()
                .gap(px(5.))
                .p(px(8.))
                .child(left)
                .child(
                    self.card_editor(false, window, cx)
                        .flex_1()
                        .min_w_0()
                        .px_0()
                        .pb_0()
                        .min_h(px(20.)),
                )
                .child(right.flex_none());
        }
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(if self.hotkey_controls.is_some() {
                0.
            } else {
                8.
            }))
            .pb(px(if self.hotkey_controls.is_some() {
                0.
            } else {
                8.
            }))
            .child(left.min_w_0().flex_shrink(1.))
            .child(right)
    }
}

/// A limited model row (`disabled`) and its `V3` limit tooltip, else the row as it is.
fn limit_tooltip(item: Stateful<Div>, limit: Option<&ChatGptLimit>) -> AnyElement {
    match limit {
        Some(limit) => crate::tooltip::tooltip(
            item,
            chatgpt_limit_text(&limit.resets_after, chrono::Local::now()),
            None,
            crate::tooltip::Side::Right,
        )
        .into_any_element(),
        None => item.into_any_element(),
    }
}
