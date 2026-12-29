use gpui::{TestAppContext, px};
use kernel::{DominantHand, PanelCommand};
use preferences::{Language, TEXT_SCALE_MAX, ThemeChoice, WristDesign};
use setup::{SetupWizard, Step};
use testing::{BACKGROUND, DIALOG_BG, SetupWizardSpawn, Testing};
use testkit::{Action, Button, Driver, NoVrKit, Vec2, VrKit};

/// The style page: choosing a style applies at once, and immersive is the default. Basic clicks, so it runs on every
/// runtime.
fn choosing_a_dashboard_style(kit: &mut impl Driver<SetupWizard>) {
    for _ in 0..10 {
        if kit.read(|v| v.step()) == Step::Style {
            break;
        }
        kit.click("setup-next");
    }
    assert_eq!(kit.read(|v| v.step()), Step::Style);
    let style = |kit: &mut _| Driver::app(kit, |cx| preferences::get(cx)).dashboard_style;
    assert_eq!(style(kit), preferences::DashboardStyle::Immersive);
    kit.click("setting-style-compact");
    assert_eq!(style(kit), preferences::DashboardStyle::Compact);
    kit.click("setting-style-immersive");
    assert_eq!(style(kit), preferences::DashboardStyle::Immersive);
}
testkit::on_every_runtime!(
    choosing_a_dashboard_style,
    |_, cx| SetupWizard::build(0, cx),
    ui::install
);

/// The wizard walks through every decision. Each choice applies at once, and only opening the dashboard from the
/// last page (the shortcut pressed twice) marks the setup done.
#[gpui::test]
fn setup_decides_each_setting_and_marks_done(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| SetupWizard::build(0, cx));
    let [chronometer, a, _] = kit.app(crate::install_plugin_faces);
    assert!(!kit.app(|cx| preferences::get(cx)).setup_done);
    // 起動仕様（`setup::spec`）と同様に、表示時点からロックダウンを有効にする。表示中は閉じることができない。
    kit.kernel.apply(0, PanelCommand::Lockdown(true));
    kit.step();
    assert!(kit.kernel.settings().lockdown);
    kit.kernel.apply(0, PanelCommand::Close);
    assert!(!kit.kernel.panel(0).closed);

    // 1ページ目: 言語は左下のドロップダウンで選択し、即座に反映される（「次へ」の押下を待たない）。
    assert_eq!(kit.read(|v| v.step()), Step::Welcome);
    kit.click("setup-language");
    assert!(kit.read(|v| v.language_open));
    kit.click("setup-lang-ja");
    assert_eq!(kit.app(|cx| preferences::get(cx)).language, Language::JA);
    assert!(
        !kit.read(|v| v.language_open),
        "選択後にドロップダウンが閉じる"
    );
    kit.click("setup-next");

    // 利き手の選択。前のページに戻っても選択状態は保持される。
    assert_eq!(kit.read(|v| v.step()), Step::Hand);
    kit.click("setup-hand-left");
    assert_eq!(kit.kernel.settings().dominant_hand, DominantHand::Left);
    kit.click("setup-back");
    assert_eq!(kit.read(|v| v.step()), Step::Welcome);
    kit.click("setup-next").click("setup-next");
    assert_eq!(kit.kernel.settings().dominant_hand, DominantHand::Left);

    // アクセシビリティ: 外観の前に視認性を設定する（設定画面と共通のコンポーネント。上段にプレビュー、下段に同等の3項目）。
    assert_eq!(kit.read(|v| v.step()), Step::Accessibility);
    let [sample, text, ui, bold] = [
        "a11y-preview",
        "setting-text-size",
        "setting-ui-scale",
        "setting-bold-text",
    ]
    .map(|s| kit.bounds(s));
    assert!(
        sample.bottom() <= text.top() && text.bottom() <= ui.top() && ui.bottom() <= bold.top()
    );
    assert_eq!((text.size, ui.size), (ui.size, bold.size));
    kit.click("setting-bold-text");
    assert!(
        kit.app(|cx| preferences::get(cx)).bold_text,
        "選択が即座に反映される"
    );
    kit.click("setting-bold-text");
    assert!(!kit.app(|cx| preferences::get(cx)).bold_text);
    kit.click("setup-next");

    // 外観: テーマとパーソナルカラーを1ページで設定する（設定画面と共通のコンポーネント。上からテーマの一覧・色）。
    assert_eq!(kit.read(|v| v.step()), Step::Appearance);
    let [dark, midnight, colors] = [
        "setting-theme-net.chanfoo.nyaw.theme/dark",
        "setting-theme-net.chanfoo.nyaw.theme/midnight",
        "accent-custom",
    ]
    .map(|s| kit.bounds(s));
    assert_eq!(dark.top(), midnight.top(), "one row");
    assert!(dark.bottom() <= colors.top());
    kit.click("setting-theme-net.chanfoo.nyaw.theme/light");
    assert_eq!(kit.app(|cx| preferences::get(cx)).theme, ThemeChoice::Light);
    assert_eq!(kit.app(|cx| preferences::get(cx)).personal_color, None);
    kit.click("accent-pink");
    let pink = kit
        .app(|cx| preferences::get(cx))
        .personal_color
        .expect("picked");
    assert_eq!(pink.hue, 350.0);
    kit.click("setup-next");

    // 文字盤: 送りボタンだけでは変更されず、「設定する」で確定する。種類での絞り込みも可能。
    assert_eq!(kit.read(|v| v.step()), Step::Wrist);
    kit.click("watch-next");
    assert_eq!(kit.app(|cx| preferences::get(cx)).wrist_design, chronometer);
    kit.click("watch-set");
    assert_eq!(kit.app(|cx| preferences::get(cx)).wrist_design, a);
    scenarios::choose(&mut kit, "watch-kind", "watch-kind-digital");
    kit.click("watch-set");
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).wrist_design,
        WristDesign::Ring
    );
    kit.click("setup-next");

    // スタイル: 選び方は `choosing_a_dashboard_style`（どちらのランタイムでも確認する）。
    assert_eq!(kit.read(|v| v.step()), Step::Style);
    // novr モードでは SteamVR のステップは表示されず、スタイルの次が完了画面になる（戻る際も省略される）。
    kit.click("setup-next");

    // 完了画面: 「完了」ボタンは無く、左下の「戻る」だけ。下に左手のコントローラーを映し、ショートカット（novr は Index
    // として報告し、X キーが左手の A）を示す。この画面ではロックダウンを解き、ダッシュボードを開けるようにする。
    assert!(kit.read(|v| v.wizard.is_last()));
    assert!(kit.try_bounds("setup-finish").is_none());
    assert!(kit.try_bounds("zoom-ring-a").is_some(), "左手の A を示す");
    let (back, ring) = (kit.bounds("setup-back"), kit.bounds("zoom-ring-a"));
    assert!(back.left() < ring.left() && ring.top() > kit.bounds("setup-description").bottom());
    kit.step();
    assert!(
        !kit.kernel.settings().lockdown,
        "完了画面ではロックダウンを解く"
    );
    // 戻るとロックダウンをかけ直す。二回押しても完了しない。
    kit.click("setup-back").step();
    assert_eq!(kit.read(|v| v.step()), Step::Style);
    assert!(kit.kernel.settings().lockdown);
    press_x_twice(&mut kit);
    assert!(!kit.app(|cx| preferences::get(cx)).setup_done);
    assert!(!kit.kernel.panel(0).closed);
    kit.click("setup-next");
    assert!(kit.read(|v| v.wizard.is_last()));
    kit.step();
    assert!(!kit.app(|cx| preferences::get(cx)).setup_done);
    // X を二回押す（ダッシュボードを開く操作）と完了する。
    press_x_twice(&mut kit);
    kit.step();
    assert!(kit.app(|cx| preferences::get(cx)).setup_done);
    assert!(
        !kit.kernel.settings().lockdown,
        "完了後にロックダウンが解除される"
    );
    assert!(kit.kernel.panel(0).closed);
}

/// Presses the left hand's X button twice in a row (novr: the X key), ticking only the kernel so both presses land
/// within `kernel::DOUBLE_PRESS` (see the dashboard scenario), then lets the views see it.
fn press_x_twice(kit: &mut NoVrKit<SetupWizard>) {
    for held in [true, false, true, false] {
        kit.kernel.subsystems.backend.set_button(Button::X, held);
        kit.kernel.tick();
    }
    kit.step();
}

/// On OpenVR, a step after the watch face asks whether nyaw starts with SteamVR. It stays off until chosen.
#[gpui::test]
fn openvr_asks_whether_to_launch_with_steamvr(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| SetupWizard::new(0));
    // OpenVR バックエンドのみが自動起動の切り替えに対応する（モックで OpenVR を模倣）。
    kit.kernel.subsystems.backend.auto_launch = Some(false);
    kit.step();
    for _ in 0..6 {
        kit.click("setup-next");
    }
    assert_eq!(kit.read(|v| v.step()), Step::AutoLaunch);
    kit.click("setup-auto-launch-on").step();
    assert_eq!(kit.kernel.settings().auto_launch, Some(true));
    kit.click("setup-auto-launch-off").step();
    assert_eq!(kit.kernel.settings().auto_launch, Some(false));
    kit.click("setup-next");
    assert!(kit.read(|v| v.wizard.is_last()));
    kit.click("setup-back");
    assert_eq!(kit.read(|v| v.step()), Step::AutoLaunch);
}

/// The first screen: the logo, the title and one line sit in the middle of the screen. The buttons are in the
/// bottom corners like on a step: Next at the right; at the left, the power button and then the language dropdown,
/// opening upward.
#[gpui::test]
fn welcome_centers_the_logo_over_next_and_the_language_in_the_corners(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| SetupWizard::new(0));
    let panel = kit.bounds("setup-nav");
    let [hero, title, about, next, quit, language] = [
        "setup-hero",
        "setup-title",
        "setup-description",
        "setup-next",
        "setup-quit",
        "setup-language",
    ]
    .map(|s| kit.bounds(s));
    let near = |a: gpui::Pixels, b: gpui::Pixels| (a - b).abs() < px(2.0);
    // ロゴ・タイトル・説明のグループが画面の上下左右中央に配置される。ロゴは大きいサイズで表示。
    for part in [hero, title, about] {
        assert!(near(part.center().x, panel.center().x), "{part:?}");
    }
    assert!(near((hero.top() + about.bottom()) / 2.0, panel.center().y));
    assert!(hero.size.height >= px(160.0), "{:?}", hero.size);
    assert!(hero.bottom() <= title.top() && title.bottom() <= about.top());
    // 「次へ」は右下に配置。左下に終了ボタンとその右に言語ドロップダウン（同一高さ）。
    assert!(about.bottom() < next.top() && language.right() < next.left());
    assert!(next.right() > panel.center().x && language.left() < panel.center().x);
    assert!(quit.right() < language.left());
    assert_eq!(next.bottom(), language.bottom());
    assert_eq!(quit.bottom(), language.bottom());
    assert!(near(
        panel.right() - next.right(),
        quit.left() - panel.left()
    ));
    // ドロップダウンは上方向に展開する（下端が画面の縁に近いため）。左端はボタンに揃い、画面外にはみ出さない。
    kit.click("setup-language").step();
    let options = ["setup-lang-en", "setup-lang-ja"].map(|s| kit.bounds(s));
    let language = kit.bounds("setup-language");
    assert!(options.iter().all(|o| o.bottom() <= language.top()));
    assert!(options.iter().all(|o| o.left() >= language.left()));
    // 外部クリックで、未選択のまま閉じる。
    kit.click("setup-title");
    assert!(!kit.read(|v| v.language_open));
    assert_eq!(kit.read(|v| v.step()), Step::Welcome);
}

/// The power button on the first screen asks in a dialog, the wizard's child (even in lockdown), before it quits the app.
/// Cancel only closes the dialog.
#[gpui::test]
fn setup_asks_before_it_quits_the_app(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| SetupWizard::new(0));
    kit.kernel.apply(0, PanelCommand::Lockdown(true));
    kit.click("setup-quit").step().step();
    let dialog = 1;
    assert_eq!(kit.kernel.status(dialog).parent, Some(0));
    let tint = kit.kernel.subsystems.backend.overlays[0].tint;
    assert!(tint < 1.0, "the wizard behind is dimmed");
    kit.panel(dialog).click("quit-cancel").step().step();
    assert!(kit.kernel.panel(dialog).closed);
    assert!(!kit.panel_control(|c| c.quit));
    assert!(!kit.kernel.panel(0).closed && kit.kernel.settings().lockdown);
    kit.panel(0).click("setup-quit").step().step();
    let dialog = 2;
    assert_eq!(kit.kernel.status(dialog).parent, Some(0));
    kit.panel(dialog).click("quit-confirm");
    assert!(kit.panel_control(|c| c.quit));
    assert!(
        !kit.app(|cx| preferences::get(cx)).setup_done,
        "the wizard comes back next time"
    );
}

/// On the appearance step, the dialog that makes a custom color opens as the wizard's child, even in lockdown.
#[gpui::test]
fn setup_makes_a_custom_color_in_a_child_dialog(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| SetupWizard::new(0));
    kit.kernel.apply(0, PanelCommand::Lockdown(true));
    kit.click("setup-next")
        .click("setup-next")
        .click("setup-next");
    assert_eq!(kit.read(|v| v.step()), Step::Appearance);
    kit.click("accent-custom").step().step();
    let dialog = 1;
    assert_eq!(kit.kernel.status(dialog).parent, Some(0));
    let tint = kit.kernel.subsystems.backend.overlays[0].tint;
    assert!(tint < 1.0, "the wizard behind is dimmed");
    kit.panel(dialog).click("color-ok").step().step();
    assert!(kit.kernel.panel(dialog).closed);
    let made = kit.app(|cx| preferences::get(cx)).personal_color;
    assert!(made.is_some());
    assert_eq!(kit.app(|cx| preferences::get(cx)).color_history[0], made);
    assert!(
        kit.kernel.settings().lockdown,
        "the wizard keeps the lockdown"
    );
    kit.panel(0).click("setup-next");
    assert_eq!(kit.read(|v| v.step()), Step::Wrist);
}

/// The wizard's panel has the backdrop color of the Settings content side, so the shared parts sit on it in their
/// own colors (cards on the backdrop) with no box around them.
#[gpui::test]
fn wizard_panel_is_the_backdrop_with_the_parts_in_their_own_colors(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| SetupWizard::new(0));
    kit.click("setup-next")
        .click("setup-next")
        .click("setup-next");
    assert_eq!(kit.read(|v| v.step()), Step::Appearance);
    // The themes share one card on the backdrop. Each has no ground of its own: the card shows around its graphic.
    let tile = kit.bounds("setting-theme-net.chanfoo.nyaw.theme/light");
    let corner = Vec2::new(f32::from(tile.left()) + 4.0, f32::from(tile.center().y));
    assert_eq!(kit.vr_color_at_px(corner), DIALOG_BG);
    // The watch faces too: around them is the panel's backdrop.
    kit.click("setup-next");
    let faces = kit.bounds("watch-faces");
    let corner = Vec2::new(f32::from(faces.left()) + 2.0, f32::from(faces.top()) + 2.0);
    assert_eq!(kit.vr_color_at_px(corner), BACKGROUND);
}

/// Grabs the handle of slider `id` and moves it to `at` along its travel (0 = start, 1 = end), still holding.
fn grab_to(kit: &mut VrKit<'_, SetupWizard>, id: &'static str, handle: &'static str, at: f32) {
    let (h, s) = (kit.bounds(handle), kit.bounds(id));
    let from = Vec2::new(f32::from(h.center().x), f32::from(h.center().y));
    let travel = f32::from(s.size.width - h.size.width);
    let to = f32::from(s.left() + h.size.width / 2.0) + at * travel;
    kit.point_at(from).press(Action::Select);
    for i in 1..=5 {
        kit.point_at(from + Vec2::new((to - from.x) * i as f32 / 5.0, 0.0));
    }
    kit.step();
}

/// The accessibility step comes right before the appearance. Text size applies while dragging; the UI scale would
/// move the wizard itself under the laser, so it only zooms the sample while dragging and applies on release.
/// Whatever the two are set to, the wizard still fits its panel and goes on.
#[gpui::test]
fn setup_adjusts_text_size_and_ui_scale_before_the_appearance(cx: &mut TestAppContext) {
    use kernel::UI_SCALE_MAX;
    let mut kit = scenarios::vr(cx, |_, _| SetupWizard::new(0));
    kit.kernel.apply(0, PanelCommand::Lockdown(true));
    kit.click("setup-next").click("setup-next");
    assert_eq!(kit.read(|v| v.step()), Step::Accessibility);
    let (next, back) = (kit.bounds("setup-next"), kit.bounds("setup-back"));
    let preview = kit.bounds("a11y-preview");
    let sample = kit.bounds("a11y-sample");

    // 文字サイズ: ドラッグ中も即座に反映される。プレビューは固定サイズの枠内で拡大される。見出しと説明も拡大されるため枠の
    // 上下位置は変化するが、スライダーの水平位置とフッター（「戻る」「次へ」）は動かない。
    let text = (
        "setting-text-size-slider",
        "setting-text-size-slider-handle",
    );
    let slider = kit.bounds(text.0);
    grab_to(&mut kit, text.0, text.1, 1.0);
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).text_scale,
        TEXT_SCALE_MAX
    );
    let held = kit.bounds(text.0);
    assert_eq!((held.left(), held.size), (slider.left(), slider.size));
    kit.release(Action::Select).step();
    let (grown, around) = (kit.bounds("a11y-sample"), kit.bounds("a11y-preview"));
    assert!(grown.size.height > sample.size.height);
    assert!(grown.top() >= around.top() && grown.bottom() <= around.bottom());
    assert_eq!(around.size, preview.size);
    // フッターのボタンは文字サイズに応じて横方向に拡大されるが、上下の位置と高さは維持される（左右端に寄せたまま）。
    let footer = (kit.bounds("setup-next"), kit.bounds("setup-back"));
    assert_eq!(
        (footer.0.top(), footer.0.size.height),
        (next.top(), next.size.height)
    );
    assert_eq!(
        (footer.0.right(), footer.1.left()),
        (next.right(), back.left())
    );
    assert_eq!(footer.1.top(), back.top());

    // UI スケール: リリースするまでウィザード自体のサイズは変更せず、リリース時に拡大する（内部レイアウトは同一）。
    let (size, resolution) = (kit.kernel.panel(0).size, kit.kernel.panel(0).resolution);
    let ui = ("setting-ui-scale-slider", "setting-ui-scale-slider-handle");
    grab_to(&mut kit, ui.0, ui.1, 1.0);
    assert_eq!(kit.kernel.settings().ui_scale, 1.0);
    assert_eq!(kit.kernel.panel(0).size, size);
    kit.release(Action::Select).step().step();
    assert_eq!(kit.kernel.settings().ui_scale, UI_SCALE_MAX);
    assert!(
        kit.kernel
            .panel(0)
            .size
            .abs_diff_eq(size * UI_SCALE_MAX, 1e-5)
    );
    assert_eq!(kit.kernel.panel(0).resolution, resolution);
    // パネルサイズが拡大されても、内部レイアウトは 1px も変化しない。
    assert_eq!((kit.bounds("setup-next"), kit.bounds("setup-back")), footer);
    assert!(
        kit.kernel.settings().lockdown,
        "the wizard keeps the lockdown"
    );

    // 文字サイズ・UI スケールの両方を最大にしても、項目はパネル内に収まり次へ進める（次のステップは外観）。
    let panel = kit.bounds("setup-nav");
    for row in ["setting-text-size", "setting-ui-scale", "setting-bold-text"] {
        let b = kit.bounds(row);
        assert!(
            b.left() >= panel.left() && b.right() <= panel.right(),
            "{row}"
        );
        assert!(b.bottom() <= next.top(), "{row} stays above the footer");
    }
    kit.click("setting-bold-text");
    assert!(kit.app(|cx| preferences::get(cx)).bold_text);
    kit.click("setup-next");
    assert_eq!(kit.read(|v| v.step()), Step::Appearance);
    kit.click("setup-back");
    assert_eq!(kit.read(|v| v.step()), Step::Accessibility);
    let s = kit.kernel.settings();
    let p = kit.app(|cx| preferences::get(cx));
    assert_eq!(
        (p.text_scale, s.ui_scale, p.bold_text),
        (TEXT_SCALE_MAX, UI_SCALE_MAX, true),
        "前のページに戻っても選択状態は保持される"
    );
}

#[gpui::test]
fn testing_can_retry_the_setup_wizard(cx: &mut TestAppContext) {
    let mut kit = scenarios::novr(cx, |_, cx| {
        cx.set_global(SetupWizardSpawn(setup::spawn_spec));
        Testing::default()
    });
    kit.click("setup-wizard");
    assert!(!kit.kernel.panel(1).closed);
}
