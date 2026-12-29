//! Testing パネル本体（[`Testing`]）の描画: VR・GPUI の操作および各テスト画面を開くボタン。

use super::*;
use preferences::Preference;

/// ピクセル単位のスクロール（トラックパッド等）を行数に換算する際の1行の高さ。
const SCROLL_LINE_PX: f32 = 20.0;

impl Render for Testing {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus.is_none() {
            cx.observe_global::<updater::Updater>(|this, cx| ui::notify(this.panel, cx))
                .detach();
        }
        let st = cx
            .try_global::<PanelControl>()
            .and_then(|c| c.panels.get(&self.panel))
            .map(|c| c.status.clone())
            .unwrap_or_default();
        let saved = preferences::get(cx);
        let on = |d: &Device| st.attached.as_ref() == Some(d);
        let profiling = cx.try_global::<PanelControl>().is_some_and(|c| c.profiling);
        let tracker = st.trackers.first().map(|id| Device::Tracker(id.clone()));
        let focus = self.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let theme = Theme::current(cx);
        // この画面のボタンは現在のテーマで描画する（モジュールレベルの `button` をシャドーイングする）。
        macro_rules! button {
            ($($a:expr),+ $(,)?) => {
                themed_button(&theme, $($a),+)
            };
        }

        // 組み込みのテーマを順に切り替える（プラグインのテーマからは先頭へ）。
        let themes = ui::prefs::built_in_themes(cx);
        let at = themes.iter().position(|t| t.choice == saved.theme);
        let theme_name = at.map_or(saved.theme.key().into(), |i| themes[i].name.clone());
        let next_theme = themes[at.map_or(0, |i| (i + 1) % themes.len())].choice;
        let theme_label = i18n::tf(cx, "testing.panel.theme", &[("theme", &theme_name)]);
        let language_label = i18n::tf(
            cx,
            "testing.panel.language",
            &[("language", &saved.language.native_name())],
        );
        // このパネルの操作（表示・テーマ・言語・ロック・プロファイリング）。
        let panel_row = row()
            .child(
                button!(
                    "animate-panel",
                    i18n::t(cx, "testing.panel.animation"),
                    st.animated
                )
                .on_click(command(self.panel, PanelCommand::Animated(!st.animated))),
            )
            .child(
                button!("toggle-theme", theme_label, false)
                    .on_click(change(Preference::Theme(next_theme))),
            )
            .child(
                // 言語名はその言語自体で表示する（どの言語表示中でも読める）。
                button!("toggle-language", language_label, false)
                    .on_click(change(Preference::Language(next_language(saved.language)))),
            )
            .child(
                button!("lock", i18n::t(cx, "testing.panel.lock"), st.locked)
                    .on_click(command(self.panel, PanelCommand::Lock(!st.locked))),
            )
            .child(
                button!("toggle-profiler", i18n::t(cx, "profiler.title"), profiling).on_click(
                    |_, _, cx| {
                        let c = cx.default_global::<PanelControl>();
                        c.profiling = !c.profiling;
                    },
                ),
            );
        // アタッチ先（現在のアタッチ先がハイライトされる）。
        let attach_row = row()
            .child(
                button!(
                    "attach-hmd",
                    i18n::t(cx, "testing.attach.hmd"),
                    on(&Device::Hmd)
                )
                .on_click(command(
                    self.panel,
                    PanelCommand::Attach(Device::Hmd, attach_offset(self.panel, HMD_OFFSET)),
                )),
            )
            .child(
                button!(
                    "attach-left",
                    i18n::t(cx, "testing.attach.left_hand"),
                    on(&Device::Controller(Hand::Left)),
                )
                .on_click(command(
                    self.panel,
                    PanelCommand::Attach(
                        Device::Controller(Hand::Left),
                        attach_offset(self.panel, HAND_OFFSET),
                    ),
                )),
            )
            .child(
                button!(
                    "attach-right",
                    i18n::t(cx, "testing.attach.right_hand"),
                    on(&Device::Controller(Hand::Right)),
                )
                .on_click(command(
                    self.panel,
                    PanelCommand::Attach(
                        Device::Controller(Hand::Right),
                        attach_offset(self.panel, HAND_OFFSET),
                    ),
                )),
            )
            .child({
                // 最初の可視トラッカーにアタッチする。可視トラッカーがなければ何もしない。
                let b = button!(
                    "attach-tracker",
                    match &tracker {
                        Some(Device::Tracker(id)) => {
                            i18n::tf(cx, "testing.attach.tracker", &[("id", id)])
                        }
                        _ => i18n::t(cx, "testing.attach.tracker_none"),
                    },
                    tracker.as_ref().is_some_and(on),
                );
                match tracker {
                    Some(d) => b.on_click(command(
                        self.panel,
                        PanelCommand::Attach(d, attach_offset(self.panel, HAND_OFFSET)),
                    )),
                    None => b,
                }
            })
            .child(
                button!("detach", i18n::t(cx, "testing.attach.detach"), false)
                    .on_click(command(self.panel, PanelCommand::Detach)),
            );
        // コントローラー入力のインジケーター（非インタラクティブ）。見出し行に配置する。
        let input_row = row()
            .child(indicator(
                &theme,
                "menu-held",
                i18n::t(cx, "testing.menu_button"),
                st.menu,
            ))
            .child(indicator(
                &theme,
                "grabbed",
                i18n::t(cx, "testing.grabbing"),
                st.grabbed,
            ));

        // 隣に開くテスト画面群。
        let open_row = row()
            .child(
                button!("spawn-panel", i18n::t(cx, "testing.open.testing"), false)
                    .on_click(spawn(self.panel)),
            )
            .child(
                button!(
                    "spawn-transparent",
                    i18n::t(cx, "testing.open.transparent"),
                    false
                )
                .on_click(spawn_transparent(self.panel)),
            )
            .child(
                button!("spawn-anim", i18n::t(cx, "testing.open.moving"), false).on_click(
                    spawn_view(self.panel, "testing.open.moving", TestingAnim::new),
                ),
            )
            .child(
                button!("spawn-lod", i18n::t(cx, "testing.open.lod"), false).on_click(spawn_view(
                    self.panel,
                    "testing.open.lod",
                    |id, _| TestingLod::new(id),
                )),
            )
            .child(
                button!("spawn-font", i18n::t(cx, "testing.open.font"), false).on_click(
                    spawn_view(self.panel, "testing.open.font", |id, _| {
                        TestingFont::new(id)
                    }),
                ),
            )
            .child(
                button!(
                    "variable-font-test",
                    i18n::t(cx, "testing.open.variable_font"),
                    false
                )
                .on_click({
                    let panel = self.panel;
                    move |_, _, cx| {
                        cx.default_global::<PanelControl>()
                            .spawns
                            .push(VariableFontTest::spec(panel));
                    }
                }),
            )
            .child(
                button!("emoji-test", i18n::t(cx, "testing.open.emoji"), false).on_click(
                    spawn_view(self.panel, "testing.open.emoji", |id, _| EmojiTest::new(id)),
                ),
            )
            .children(cx.try_global::<SetupWizardSpawn>().map(|s| {
                let open = s.0;
                let panel = self.panel;
                button!("setup-wizard", i18n::t(cx, "testing.open.setup"), false).on_click(
                    move |_, _, cx| cx.default_global::<PanelControl>().spawns.push(open(panel)),
                )
            }))
            .child(
                // ダッシュボードのチュートリアルを始める（このデバッグ画面は閉じ、ダッシュボードで案内が始まる）。
                button!("tutorial", i18n::t(cx, "testing.open.tutorial"), false)
                    .on_click(|_, _, cx| ui::tour::start(cx)),
            )
            .child(
                button!("wizard-test", i18n::t(cx, "testing.open.wizard"), false)
                    .on_click(wizard::spawn(self.panel)),
            )
            .child(
                button!("logo-test", i18n::t(cx, "testing.open.logo"), false).on_click(spawn_view(
                    self.panel,
                    "testing.open.logo",
                    |id, _| LogoTest::new(id),
                )),
            )
            .child(
                button!("lottie-test", i18n::t(cx, "testing.open.lottie"), false).on_click({
                    let panel = self.panel;
                    move |_, _, cx| {
                        cx.default_global::<PanelControl>()
                            .spawns
                            .push(LottieTest::spec(panel));
                    }
                }),
            )
            .child(
                button!(
                    "superellipse-test",
                    i18n::t(cx, "testing.open.superellipse"),
                    false
                )
                .on_click(spawn_view(
                    self.panel,
                    "testing.open.superellipse",
                    |id, _| SuperellipseTest::new(id),
                )),
            )
            .child(
                button!(
                    "keyboard-test",
                    i18n::t(cx, "testing.keyboard.title"),
                    false
                )
                .on_click({
                    let panel = self.panel;
                    move |_, _, cx| {
                        cx.default_global::<PanelControl>()
                            .spawns
                            .push(KeyboardTest::spec(panel));
                    }
                }),
            )
            .child(
                button!(
                    "spawn-scrollbar",
                    i18n::t(cx, "testing.open.scrollbar"),
                    false
                )
                .on_click(spawn_view(
                    self.panel,
                    "testing.open.scrollbar",
                    |id, _| TestingScrollbar::new(id),
                )),
            )
            .child(
                button!("pointer-test", i18n::t(cx, "testing.open.pointer"), false)
                    .on_click(spawn_pointer_test(self.panel)),
            )
            .child(
                button!("desktop-test", i18n::t(cx, "testing.desktop.title"), false).on_click(
                    spawn_view(self.panel, "testing.desktop.title", |id, _| {
                        DesktopTest::new(id)
                    }),
                ),
            )
            .child(
                button!("audio-test", i18n::t(cx, "testing.audio.title"), false).on_click(
                    spawn_view(self.panel, "testing.audio.title", |id, _| {
                        AudioTest::new(id)
                    }),
                ),
            )
            .child({
                let active = updater::simulating(cx);
                let button = button!(
                    "update-test",
                    if active {
                        i18n::t(cx, "testing.open.stop_update")
                    } else {
                        i18n::t(cx, "testing.open.update")
                    },
                    active
                );
                if !active
                    && cx
                        .try_global::<updater::Updater>()
                        .is_some_and(|u| !matches!(u.step, updater::Step::Idle))
                {
                    button.disabled()
                } else {
                    button.on_click(|_, _, cx| {
                        updater::simulate(
                            i18n::t(cx, "testing.open.update").to_string(),
                            i18n::t(cx, "testing.open.update_notes").to_string(),
                            cx,
                        )
                    })
                }
            })
            .child(
                button!(
                    "notification-test",
                    i18n::t(cx, "testing.notification.title"),
                    false
                )
                .on_click(spawn_view(
                    self.panel,
                    "testing.notification.title",
                    |_, _| NotificationTest,
                )),
            )
            .child(
                button!(
                    "skeleton-test",
                    i18n::t(cx, "testing.skeleton.title"),
                    false
                )
                .on_click({
                    let panel = self.panel;
                    move |_, _, cx| {
                        cx.default_global::<PanelControl>().spawns.push(
                            PanelSpec::spawn(panel, |id, _, cx| SkeletonTest::new(id, cx))
                                .sized(SKELETON_SIZE, SKELETON_PX)
                                .titled("testing.skeleton.title"),
                        )
                    }
                }),
            )
            .child(
                button!("guide-test", i18n::t(cx, "testing.open.guide"), false).on_click({
                    let panel = self.panel;
                    move |_, _, cx| {
                        cx.default_global::<PanelControl>()
                            .spawns
                            .push(GuideTest::spec(panel))
                    }
                }),
            )
            .child(
                button!("smoothing-test", i18n::t(cx, "testing.open.laser"), false).on_click(
                    spawn_view(self.panel, "testing.open.laser", |id, _| {
                        SmoothingTest::new(id)
                    }),
                ),
            )
            .child(
                button!("tooltip-test", i18n::t(cx, "testing.open.tooltip"), false).on_click(
                    spawn_view(self.panel, "testing.open.tooltip", |id, _| {
                        TooltipTest::new(id)
                    }),
                ),
            )
            .child(
                button!("dialog-test", i18n::t(cx, "testing.open.dialog"), false)
                    .on_click(spawn_dialog_test(self.panel)),
            )
            .child(
                button!("settings-test", i18n::t(cx, "testing.open.settings"), false).on_click({
                    let panel = self.panel;
                    move |_, _, cx| {
                        cx.default_global::<PanelControl>()
                            .spawns
                            .push(::settings::spec(panel, |_, _| {}))
                    }
                }),
            )
            .child(
                button!("nav-test", i18n::t(cx, "testing.open.navigation"), false).on_click(
                    spawn_view(self.panel, "testing.open.navigation", |id, _| {
                        NavTest::new(id)
                    }),
                ),
            )
            .child(
                button!("mirror-test", i18n::t(cx, "testing.open.mirror"), false)
                    .on_click(spawn_mirror_test(self.panel)),
            )
            .child(
                button!("resize-test", i18n::t(cx, "testing.open.resize"), false).on_click({
                    let panel = self.panel;
                    move |_, _, cx| {
                        cx.default_global::<PanelControl>()
                            .spawns
                            .push(ResizeTest::spec(panel, false))
                    }
                }),
            )
            .child(
                button!(
                    "resize-test-aspect",
                    i18n::t(cx, "testing.open.resize_aspect"),
                    false
                )
                .on_click({
                    let panel = self.panel;
                    move |_, _, cx| {
                        cx.default_global::<PanelControl>()
                            .spawns
                            .push(ResizeTest::spec(panel, true))
                    }
                }),
            )
            .child(
                button!("layer-test", i18n::t(cx, "testing.open.layers"), false).on_click({
                    let panel = self.panel;
                    move |_, _, cx| {
                        cx.default_global::<PanelControl>()
                            .spawns
                            .push(LayerTest::spec(panel))
                    }
                }),
            )
            .child(
                button!("slide-test", i18n::t(cx, "testing.open.slide"), false).on_click(
                    spawn_view(self.panel, "testing.open.slide", |id, _| SlideTest::new(id)),
                ),
            )
            .child(
                button!("stress-test", i18n::t(cx, "testing.open.stress"), false).on_click(
                    spawn_view(self.panel, "testing.open.stress", |id, _| {
                        StressTest::new(id)
                    }),
                ),
            )
            .child(
                button!("spawn-catalog", i18n::t(cx, "testing.open.catalog"), false)
                    .on_click(spawn_catalog(self.panel)),
            )
            .child(
                button!(
                    "locale-test",
                    i18n::t(cx, "testing.open.localization"),
                    false
                )
                .on_click({
                    let panel = self.panel;
                    move |_, _, cx| {
                        // 全キーの一覧を表示するため Testing と同一サイズ。
                        cx.default_global::<PanelControl>().spawns.push(
                            PanelSpec::spawn(panel, |id, _, _| LocaleTest::new(id))
                                .sized(TESTING_SIZE, TESTING_PX)
                                .titled("testing.locale.title"),
                        )
                    }
                }),
            );

        // ボタン・トグル・長押し・ポップアップメニュー。
        let press_row = row()
            .child(
                button!(
                    "click-me",
                    i18n::tf(cx, "testing.clicked", &[("count", &self.clicks)]),
                    false
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.clicks += 1;
                    cx.notify();
                })),
            )
            .child(
                button!("toggle", i18n::t(cx, "testing.toggle"), self.toggled).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.toggled = !this.toggled;
                        cx.notify();
                    }),
                ),
            )
            .child(
                button!("hold-me", i18n::t(cx, "testing.hold"), false)
                    .active(|s| s.bg(rgba(theme.control_active))),
            )
            .child(
                div()
                    .child(
                        button!(
                            "open-menu",
                            i18n::tf(cx, "testing.menu", &[("item", &self.picked.unwrap_or("-"))]),
                            self.menu_open,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.menu_open = !this.menu_open;
                            cx.notify();
                        })),
                    )
                    .when(self.menu_open, |d| {
                        d.child(deferred(
                            anchored().child(
                                div()
                                    .mt(px(spacing::XS))
                                    .p(px(spacing::XS))
                                    .flex()
                                    .flex_col()
                                    .gap(px(spacing::XS))
                                    .rounded(px(radius::LG))
                                    .bg(rgba(theme.card))
                                    .shadow_md()
                                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                        this.menu_open = false;
                                        cx.notify();
                                    }))
                                    .children(["menu-a", "menu-b"].map(|id| {
                                        button!(id, id, self.picked == Some(id)).on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.picked = Some(id);
                                                this.menu_open = false;
                                                cx.notify();
                                            }),
                                        )
                                    })),
                            ),
                        ))
                    }),
            );
        // ドラッグ＆ドロップ: 左のアイテムを右のターゲットへ搬送する。
        let drag_row = row()
            .child(
                button!("drag-chip", i18n::t(cx, "testing.drag_me"), false)
                    .on_drag(Chip, |_, _, _, cx| ui::drag_preview(cx, ChipPreview)),
            )
            .child(
                div()
                    .id("drop-zone")
                    .debug_selector(|| "drop-zone".into())
                    .flex_1()
                    .h(px(54.0))
                    .px(px(spacing::LG))
                    .flex()
                    .items_center()
                    .rounded(px(radius::LG))
                    .border_2()
                    .border_dashed()
                    .border_color(rgba(theme.neutral_text_low))
                    .bg(rgba(theme.control))
                    .drag_over::<Chip>(|s, _, _, _| s.bg(rgb(DROP_TARGET_BG)))
                    .on_drop(cx.listener(|this, _: &Chip, _, cx| {
                        this.dropped += 1;
                        cx.notify();
                    }))
                    .child(i18n::tf(
                        cx,
                        "testing.drop_here",
                        &[("count", &self.dropped)],
                    )),
            );

        let field = div()
            .id("text-field")
            .debug_selector(|| "text-field".into())
            .track_focus(&focus)
            .h(px(54.0))
            .px(px(spacing::LG))
            .flex()
            .items_center()
            .rounded(px(radius::LG))
            .bg(rgba(theme.control))
            .focus(|s| s.bg(rgba(theme.accent_bg_active)))
            .on_click(cx.listener(move |this, _, window, cx| {
                ui::keyboard::focus_input(this.panel, &focus, window, cx);
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let k = &e.keystroke;
                match (k.key.as_str(), &k.key_char) {
                    ("backspace", _) => {
                        this.text.pop();
                    }
                    (_, Some(c)) => this.text.push_str(c),
                    ("space", None) => this.text.push(' '),
                    (key, None) if key.chars().count() == 1 => this.text.push_str(key),
                    _ => return,
                }
                cx.notify();
            }))
            .child(ui::keyboard::field_text(
                &self.text,
                i18n::t(cx, "testing.type_hint"),
                self.focus.as_ref(),
            ));

        let scrolled = format!("{:.1}", self.scrolled);
        let rows: Vec<SharedString> = (0..LIST_ROWS)
            .map(|i| i18n::tf(cx, "testing.row", &[("index", &i), ("scrolled", &scrolled)]))
            .collect();
        let list =
            div()
                .id("scroll-list")
                .debug_selector(|| "scroll-list".into())
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.list)
                .rounded(px(radius::LG))
                .bg(rgba(theme.control))
                .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                    this.scrolled += match e.delta {
                        ScrollDelta::Lines(p) => p.y,
                        ScrollDelta::Pixels(p) => f32::from(p.y) / SCROLL_LINE_PX,
                    };
                    cx.notify();
                }))
                .child(components::elastic("pull-list", &self.list).children(
                    rows.into_iter().map(|row| {
                        div()
                            .h(design::font::scaled(ROW_PX))
                            .px(px(spacing::LG))
                            .flex()
                            .items_center()
                            .child(row)
                    }),
                ));

        // ヘッダー: 画面タイトル、現在のパネル状態、閉じるボタン。
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(spacing::SM))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(spacing::MD))
                    .child(
                        div()
                            .text_size(px(font_size::LG))
                            .font_weight(FontWeight::BOLD)
                            .child(i18n::t(cx, "testing.title")),
                    )
                    .child(
                        div()
                            .debug_selector(|| "panel-status".into())
                            .text_color(rgba(theme.neutral_text_low))
                            .child(i18n::tf(
                                cx,
                                "testing.status",
                                &[
                                    ("runtime", &format!("{:?}", st.runtime)),
                                    (
                                        "attached",
                                        &st.attached
                                            .as_ref()
                                            .map_or(i18n::t(cx, "testing.common.none"), |d| {
                                                format!("{d:?}").into()
                                            }),
                                    ),
                                    (
                                        "lock",
                                        &i18n::t(
                                            cx,
                                            if st.locked {
                                                "testing.locked"
                                            } else {
                                                "testing.unlocked"
                                            },
                                        ),
                                    ),
                                ],
                            )),
                    )
                    .child(input_row),
            );

        // 複数カードのため背景を敷く。左列 = パネル操作と画面起動、右列 = コンポーネント操作。
        components::panel(&theme)
            .flex()
            .flex_col()
            .gap(px(spacing::MD))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(spacing::MD))
                    .child(
                        div()
                            .id("testing-left")
                            .flex_1()
                            .min_w_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(spacing::MD))
                            .child(
                                section(&theme, i18n::t(cx, "testing.section.this_panel"))
                                    .child(labeled(
                                        &theme,
                                        i18n::t(cx, "testing.label.view"),
                                        panel_row,
                                    ))
                                    .child(labeled(
                                        &theme,
                                        i18n::t(cx, "testing.label.attach_to"),
                                        attach_row,
                                    )),
                            )
                            .child(
                                section(&theme, i18n::t(cx, "testing.section.open"))
                                    .child(open_row),
                            )
                            .child(plugin_list::plugin_section(&theme, self.panel, cx)),
                    )
                    .child(
                        section(&theme, i18n::t(cx, "testing.section.interact"))
                            .flex_1()
                            .min_w_0()
                            .child(labeled(
                                &theme,
                                i18n::t(cx, "testing.label.press"),
                                press_row,
                            ))
                            .child(labeled(&theme, i18n::t(cx, "testing.label.drag"), drag_row))
                            .child(labeled(&theme, i18n::t(cx, "testing.label.type"), field))
                            .child(
                                labeled(
                                    &theme,
                                    i18n::t(cx, "testing.label.scroll"),
                                    div().relative().flex_1().min_h_0().child(list).child(
                                        components::scrollbars(&theme, "scroll-bars", &self.list)
                                            .pulled_by("pull-list"),
                                    ),
                                )
                                .flex_1()
                                .min_h_0(),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests;
