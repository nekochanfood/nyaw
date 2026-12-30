//! 見た目の確認用: 設定画面の「外観」「時計」「キーボード」「アクセシビリティ」・色作成ダイアログ・明るさのダイアログ・ダイアログ・wrist の文字盤プレビュー・セットアップウィザードの各画面を、テーマとパーソナルカラーを切り替えながら実 GPU で描画し、
//! `target/tmp/look-*.bmp` に書き出す。塗りが選択した色のまま描画されていることのみ検査する（詳細な見た目は画像を目視確認する）。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::{Accent, Mode};
use gpui::{AppContext, Context, IntoElement, Render, Window, div, prelude::*, px, rgba};
use settings::{Category, Page, Settings};
use ui::{PanelControl, capture, open_panel_window};

/// `wrist` の文字盤プレビューを背景上に並べた画面（組み込みのデザインの後ろに、同梱プラグインの文字盤）。
pub struct Faces;

pub const FACES_PX: (u32, u32) = (900, 900);
/// セットアップウィザードのパネルサイズ。
const SETUP_PX: (u32, u32) = (1152, 864);
/// ダイアログのサイズ。高さは1行のタイトルと3行の概要の分（`components::dialog_height` で算出する値）。
const DIALOG_PX: (u32, u32) = (design::components::DIALOG_WIDTH, 376);

impl Render for Faces {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = design::Theme::current(cx);
        let faces = faces(cx).into_iter();
        let faces: Vec<_> = faces.map(|f| wrist::preview(f, 200.0, cx)).collect();
        div()
            .size_full()
            .bg(rgba(theme.background))
            .p(px(24.0))
            .flex()
            .flex_wrap()
            .content_start()
            .gap(px(17.0))
            .children(faces)
    }
}

/// 組み込みのデザインと、読み込んだプラグインの文字盤。
pub fn faces(cx: &gpui::App) -> Vec<preferences::WristChoice> {
    let builtin = preferences::WristFace::ALL.iter().flat_map(|f| f.designs());
    let plugins = plugins::faces(cx).into_iter();
    let plugins = plugins.map(|f| preferences::WristChoice::plugin(&f.name).unwrap());
    builtin.map(|&d| d.into()).chain(plugins).collect()
}

/// 書き出す状態: 名前、テーマ、パーソナルカラー（[`Accent::PRESETS`] の名前）、例のプラグインの色のテーマを使うか。
/// ダークは英語、ライトは日本語で描画する。
const STATES: [(&str, Mode, &str, bool); 8] = [
    ("dark-blue", Mode::Dark, "blue", false),
    ("dark-yellow", Mode::Dark, "yellow", false),
    ("light-yellow", Mode::Light, "yellow", false),
    ("light-pink", Mode::Light, "pink", false),
    ("dark-ocean", Mode::Dark, "blue", true),
    ("light-ocean", Mode::Light, "pink", true),
    ("dark-serif", Mode::Dark, "blue", false),
    ("light-serif", Mode::Light, "pink", false),
];
/// 画面の本文のフォントを、プラグインのフォントに替えて描く状態（フォントは Geist Serif を写したプラグインが出す）。ライトは日本語
/// で描画するため、Geist Serif に無い和文が組み込みのフォントで描画されることも確認できる。
const SERIF: [&str; 2] = ["dark-serif", "light-serif"];
const SERIF_FONT: &str = "com.example.look-font/serif";

/// 一時フォルダー（落とすと消す）。
struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Geist Serif（OFL）をフォントとして出すプラグインを、一時ディレクトリーに作成して読み込む。ディレクトリーは、返り値をドロップすると削除する。
fn load_serif_plugin(cx: &mut gpui::App) -> TempDir {
    // 名前に時刻も入れ、新しく作成できたディレクトリーだけを使う（他から先に置かれた内容を読み込まない）。
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!("nyaw-look-font-{}-{nanos}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir(&dir).expect("a fresh folder for the font plugin");
    std::fs::create_dir_all(dir.join("fonts/serif")).unwrap();
    let manifest =
        "id = \"com.example.look-font\"\nname = \"Look\"\nversion = \"1.0.0\"\napi = 1\n";
    std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
    let serif = include_bytes!("../../../../design/fonts/GeistSerif-Regular.ttf");
    std::fs::write(dir.join("fonts/serif/GeistSerif-Regular.ttf"), serif).unwrap();
    plugins::load_now(&dir, plugins::Source::Dev, cx);
    TempDir(dir)
}
/// 例のプラグインの色のテーマ。
const OCEAN: &str = "net.chanfoo.nyaw.example.ocean-theme/ocean";
const OCEAN_LIGHT: &str = "net.chanfoo.nyaw.example.ocean-theme/ocean-light";

fn preset(name: &str) -> Accent {
    let found = Accent::PRESETS.iter().find(|(n, _)| *n == name);
    found.expect("known preset").1
}

fn screen(
    category: Category,
    page: Option<Page>,
    cx: &mut gpui::App,
) -> gpui::WindowHandle<ui::PanelRoot> {
    open_panel_window(cx, settings::PX, move |_, cx| {
        let view = cx.new(|_| {
            let mut settings = Settings::new(0);
            settings.category = category;
            settings.pages.extend(page);
            settings
        });
        // 本番と同じ配置方法（影の余白の内側にパネルが収まり、コンテンツ幅も本番と同一になる）。
        cx.new(|_| ui::PanelRoot::new(view.into()))
    })
    .expect("cannot open panel window")
}

/// 同梱テーマの読み込みから実機のピクセルシェーダーまでを通す。
pub fn material() {
    if !crate::common::should_run("look_material") {
        return;
    }
    struct Probe;
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .bg(gpui::red())
                .child(
                    div()
                        .absolute()
                        .left(px(6.))
                        .top_0()
                        .right_0()
                        .h(px(48.))
                        .bg(gpui::blue()),
                )
                .child(div().absolute().inset_0().bg(gpui::material(
                    gpui::white(),
                    14,
                    0.0,
                    gpui::blue(),
                )))
        }
    }
    let shots = Rc::new(RefCell::new(None));
    let out = shots.clone();
    ui::application().run(move |cx| {
        ui::install(cx);
        design::font::install(cx);
        design::corner::install();
        cx.set_global(wrist::FACE_PREVIEW);
        cx.default_global::<preferences::State>().current.theme =
            preferences::ThemeChoice::plugin("net.chanfoo.nyaw.extras.theme/aqua-glass").unwrap();
        plugins::load_extras(cx);
        i18n::set_current(cx, i18n::Lang::JA);
        let probe = open_panel_window(cx, (128, 96), |_, cx| cx.new(|_| Probe)).unwrap();
        let window = screen(Category::Appearance, None, cx);
        let keyboard = screen(Category::Input, Some(Page::KeyboardLooks), cx);
        let watch = screen(Category::Appearance, Some(Page::Watch), cx);
        let summon: dashboard::Summon = |from, opened| {
            ui::PanelSpec::spawn(from, |id, _, cx| {
                opened(id, cx);
                Settings::new(id)
            })
        };
        let mut bar = None;
        let bar_window = open_panel_window(cx, (1024, 118), |window, cx| {
            let view = dashboard::spec(|_, _| {}, summon, summon, false).build(0, window, cx);
            bar = view.clone().downcast::<dashboard::Dashboard>().ok();
            cx.new(|_| ui::PanelRoot::new(view))
        });
        let search = screen(Category::Appearance, None, cx);
        let mut panels = vec![("bar", bar_window.unwrap()), ("search", search)];
        let quit = cx
            .update_window(window.into(), |_, w, cx| {
                ui::quit_dialog(w, cx, |_| {}, |build| ui::PanelSpec::spawn(1, build))
            })
            .unwrap();
        let dialog = open_panel_window(cx, quit.resolution(), move |w, cx| {
            let view = quit.build(3, w, cx);
            cx.new(|_| ui::PanelRoot::new(view))
        })
        .unwrap();
        panels.push(("dialog", dialog));
        let bar = bar.expect("the dashboard view");
        for (id, (page, name)) in [
            (dashboard::Page::QuickSettings, "quick"),
            (dashboard::Page::Launcher, "launcher"),
        ]
        .into_iter()
        .enumerate()
        {
            bar.update(cx, |bar, cx| bar.toggle(page, cx));
            let spec = cx.global_mut::<PanelControl>().spawns.pop();
            let spec = spec.expect("the dashboard opens the page");
            let window = open_panel_window(cx, settings::PX, move |window, cx| {
                let view = spec.build(id + 1, window, cx);
                cx.new(|_| ui::PanelRoot::new(view))
            });
            panels.push((name, window.unwrap()));
        }

        cx.spawn(async move |cx| {
            for _ in 0..8 {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if let Ok(frame) = cx
                    .update_window(window.into(), |_, w, cx| capture(w, cx))
                    .unwrap()
                    && let Ok(pattern) = cx
                        .update_window(probe.into(), |_, w, cx| capture(w, cx))
                        .unwrap()
                {
                    *out.borrow_mut() = Some((frame, pattern));
                }
            }
            design::drive::hold();
            cx.update_window(search.into(), |_, w, cx| capture(w, cx))
                .unwrap()
                .unwrap();
            crate::look_settings_search::click(cx, search, crate::look_settings_search::OPEN_X);
            design::drive::advance(Duration::from_secs(1));
            cx.update(|cx| {
                let accent = Accent::PRESETS[3].1;
                cx.default_global::<preferences::State>()
                    .current
                    .personal_color = Some(preferences::PersonalColor {
                    lightness: accent.lightness,
                    chroma: accent.chroma,
                    hue: accent.hue,
                });
                design::Theme::set_accent(accent, cx);
                cx.refresh_windows();
            });
            for _ in 0..6 {
                cx.update(|cx| cx.refresh_windows());
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            for (name, handle) in [("red", window), ("keyboard", keyboard), ("watch", watch)]
                .into_iter()
                .chain(panels)
            {
                let frame = cx
                    .update_window(handle.into(), |_, w, cx| capture(w, cx))
                    .unwrap()
                    .unwrap();
                save(&frame, &format!("target/tmp/look-material-{name}.bmp"));
                if name == "quick" || name == "launcher" {
                    // グラデーションが両端の付近で途切れていないこと。
                    let row = if name == "quick" { 360 } else { 63 };
                    let line = &frame.rgba.as_chunks::<4>().0[row * frame.width as usize..];
                    for (x, inner) in [(43, 47), (980, 976)] {
                        assert!(
                            line[x]
                                .iter()
                                .zip(line[inner])
                                .all(|(a, b)| a.abs_diff(b) <= 2),
                            "{name} at {x}"
                        );
                    }
                }
                if name == "dialog" {
                    let w = frame.width as usize;
                    let h = frame.height as usize;
                    let pixels = frame.rgba.as_chunks::<4>().0;
                    let top = pixels[32 * w + w / 2][0];
                    let bottom = pixels[(h - 32) * w + w / 2][0];
                    assert!(
                        top.saturating_sub(bottom) > 20,
                        "dialog gradient {top} -> {bottom}"
                    );
                    // 確認ボタンは赤いキーキャップで、白い文字を持つ。
                    let face = pixels[246 * w + 330];
                    let crease = pixels[267 * w + 330][0];
                    assert!(
                        face[0] > 160 && face[0].saturating_sub(face[1]) > 80,
                        "red keycap face {face:?}"
                    );
                    assert!(
                        crease < face[0].saturating_sub(10),
                        "keycap crease {crease} face {face:?}"
                    );
                    let label_g = (246..258)
                        .flat_map(|y| (375..420).map(move |x| pixels[y * w + x][1]))
                        .max()
                        .unwrap_or(0);
                    assert!(label_g > 220, "white label on red keycap {label_g}");
                }
                if name == "search" {
                    let back = frame.rgba.as_chunks::<4>().0[63 * frame.width as usize + 50];
                    assert!(back[0] < 120, "secondary back button {back:?}");
                }
                if name == "keyboard" {
                    let deck = frame.rgba.as_chunks::<4>().0[190 * frame.width as usize + 940];
                    assert!(deck[0] > deck[2], "red keyboard deck {deck:?}");
                }
                if name == "red" {
                    let pixels = frame.rgba.as_chunks::<4>().0;
                    let open_search = pixels[51 * frame.width as usize + 291][0];
                    let search_corner = pixels[38 * frame.width as usize + 280][0];
                    assert!(
                        open_search < 120 && search_corner > 200,
                        "rubber search button {open_search} / corner {search_corner}"
                    );
                    let row = 470 * frame.width as usize;
                    assert!(
                        pixels[row + 345][0] < pixels[row + 354][0],
                        "sidebar shadow"
                    );
                    assert!(
                        pixels[row + 40][0] > pixels[row + 334][0],
                        "sidebar shading"
                    );
                    let c = frame.rgba.as_chunks::<4>().0[50 * frame.width as usize + 670];
                    assert!(c[0] > c[2], "{c:?}");
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let (frame, pattern) = shots.take().expect("settings capture");
    save(&frame, "target/tmp/look-material.bmp");
    // どちらも赤より上の位置で、x >= 6の青い領域の色を屈折で取り込めるのは上端の縁だけ。
    let sample = |y: usize| pattern.rgba.as_chunks::<4>().0[y * pattern.width as usize + 2];
    let (blue, red) = (sample(30), sample(66));
    assert!(blue[2] > blue[0] && red[0] > red[2], "{blue:?} {red:?}");
    // 見出しの中央で、反射の境界を挟む上下が単色に戻っていないこと。
    let pixel = |y: usize| frame.rgba.as_chunks::<4>().0[y * frame.width as usize + 670];
    let (upper, lower) = (pixel(50), pixel(74));
    assert!(
        upper[2] > upper[0] && upper[0] > lower[0] + 5,
        "{upper:?} {lower:?}"
    );
}

pub fn main() {
    if !crate::common::should_run("look") {
        return;
    }
    let shots = Rc::new(RefCell::new(Vec::new()));
    let out = shots.clone();
    ui::application().run(move |cx| {
        // `PanelRoot` の包み方（フォントなど）は、本番と同じ nyaw の動作にする。
        ui::install(cx);
        design::font::install(cx);
        design::corner::install();
        // 本番では wrist が設定する、文字盤プレビューの描画方法。
        cx.set_global(wrist::FACE_PREVIEW);
        // テーマの一覧に並ぶよう、同梱のプラグインと例のプラグインを読み込む。
        plugins::load_extras(cx);
        let example = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../plugins/examples/ocean-theme"
        );
        plugins::load_now(std::path::Path::new(example), plugins::Source::Dev, cx);
        let font_dir = load_serif_plugin(cx);
        let (appearance, themes, watch, pointer, keyboard) = (
            screen(Category::Appearance, None, cx),
            screen(Category::Appearance, Some(Page::Theme), cx),
            screen(Category::Appearance, Some(Page::Watch), cx),
            screen(Category::Input, Some(Page::Pointer), cx),
            screen(Category::Input, Some(Page::KeyboardLooks), cx),
        );
        // 色作成ダイアログ（編集中の色は、現在のパーソナルカラーと異なる緑）。
        let dialog = open_panel_window(cx, ui::prefs::COLOR_DIALOG_PX, |_, cx| {
            cx.new(|_| ui::prefs::ColorDialog::new(0, preset("green")))
        })
        .expect("cannot open panel window");
        // 明るさのダイアログと、それを開くアクセシビリティの設定。
        let brightness = open_panel_window(cx, ui::prefs::BRIGHTNESS_DIALOG_PX, |_, cx| {
            cx.new(|cx| ui::prefs::BrightnessDialog::new(0, cx))
        })
        .expect("cannot open panel window");
        let accessibility = screen(Category::Accessibility, None, cx);
        // ダイアログ（概要が3行を超えてスクロールするもの）。本番と同様に影の余白の内側に配置する。
        let required = open_panel_window(cx, DIALOG_PX, |_, cx| {
            let view = cx.new(|_| {
                testing::Dialog::new(
                    0,
                    gpui::WeakEntity::new_invalid(),
                    &design::icons::WARNING,
                    "dialog.required_title",
                    "dialog.required_body",
                )
            });
            cx.new(|_| ui::PanelRoot::new(view.into()))
        })
        .expect("cannot open panel window");
        let faces = open_panel_window(cx, FACES_PX, |_, cx| cx.new(|_| Faces))
            .expect("cannot open panel window");
        // 描画するウィンドウ: 書き出す名前のプレフィックス、ウィンドウ、塗りの色で描画されているべきピクセル数の下限。
        let mut windows: Vec<(String, gpui::AnyWindowHandle, u32, usize)> = vec![
            (String::new(), appearance.into(), settings::PX.0, 1000),
            // 塗りはサンプルのボタン（パーソナルカラーを使うテーマのものだけ）。
            ("themes-".into(), themes.into(), settings::PX.0, 100),
            ("watch-".into(), watch.into(), settings::PX.0, 100),
            // 塗りはスライダーの充填部分とスイッチ。
            ("pointer-".into(), pointer.into(), settings::PX.0, 100),
            // キーボードのプレビューはレイアウトをバックグラウンドで読み込んでから表示する（前のウィンドウの描画中に読み込み完了する）。塗りはスイッチとスライダー。
            ("keyboard-".into(), keyboard.into(), settings::PX.0, 100),
            (
                "color-".into(),
                dialog.into(),
                ui::prefs::COLOR_DIALOG_PX.0,
                1000,
            ),
            // 塗りはスライダーの充填部分、スイッチと OK ボタン。
            (
                "brightness-".into(),
                brightness.into(),
                ui::prefs::BRIGHTNESS_DIALOG_PX.0,
                100,
            ),
            // 塗りはスライダーの充填部分とスイッチ。
            (
                "accessibility-".into(),
                accessibility.into(),
                settings::PX.0,
                100,
            ),
            // 塗りは OK ボタンとアイコン。
            ("dialog-".into(), required.into(), DIALOG_PX.0, 100),
            ("faces-".into(), faces.into(), FACES_PX.0, 100),
        ];
        // セットアップウィザードの画面を手順ごとに1枚ずつ描画する。最後に、1枚目で言語の選択肢を展開したものを追加する。
        let pages = (0..setup::STEPS.len()).map(|i| (i, false));
        for (i, languages) in pages.chain([(0, true)]) {
            let page = open_panel_window(cx, SETUP_PX, move |_, cx| {
                cx.new(|_| {
                    let mut wizard = setup::SetupWizard::new(0);
                    for _ in 0..i {
                        wizard.wizard.next();
                    }
                    wizard.language_open = languages;
                    wizard
                })
            })
            .expect("cannot open panel window");
            let step = format!("{:?}", setup::STEPS[i]).to_lowercase();
            let open = if languages { "-languages" } else { "" };
            let name = format!("setup-{i}-{step}{open}-");
            // 1枚目は、ロゴのイントロの間は「はじめる」（塗りの色）を隠す（イントロは `setup_intro` が確認する）。
            // 展開した選択肢も「はじめる」に重なるため、塗りの色が見えなくてよい。
            let min = if languages || i == 0 { 0 } else { 100 };
            windows.push((name, page.into(), SETUP_PX.0, min));
        }

        cx.spawn(async move |cx| {
            // フォントのプラグインのディレクトリーは、描画完了まで残し、完了後に削除する。
            let _font_dir = font_dir;
            for (i, (name, mode, color, ocean)) in STATES.into_iter().enumerate() {
                let accent = preset(color);
                cx.update(|cx| {
                    cx.set_global(design::Scheme::of(mode));
                    cx.set_global(accent);
                    let japanese = mode == Mode::Light;
                    i18n::set_current(
                        cx,
                        if japanese {
                            i18n::Lang::JA
                        } else {
                            i18n::Lang::EN
                        },
                    );
                    let current = &mut cx.default_global::<preferences::State>().current;
                    current.language = if japanese {
                        preferences::Language::JA
                    } else {
                        preferences::Language::EN
                    };
                    // キーボードのプレビューは状態ごとに種類も切り替えて全種類を描画する。
                    current.keyboard = kernel::subsystems::keyboard::KeyboardType::ALL[i % 3];
                    let ocean = ocean.then_some(match mode {
                        Mode::Dark => OCEAN,
                        Mode::Light => OCEAN_LIGHT,
                    });
                    current.theme = match (ocean, mode) {
                        (Some(name), _) => preferences::ThemeChoice::plugin(name).unwrap(),
                        (None, Mode::Dark) => preferences::ThemeChoice::Dark,
                        (None, Mode::Light) => preferences::ThemeChoice::Light,
                    };
                    current.personal_color = Some(preferences::PersonalColor {
                        lightness: accent.lightness,
                        chroma: accent.chroma,
                        hue: accent.hue,
                    });
                    current.plugin_font = if SERIF.contains(&name) {
                        preferences::FontChoice::plugin(SERIF_FONT).unwrap()
                    } else {
                        preferences::FontChoice::Standard
                    };
                    if let Some(name) = ocean {
                        let found = plugins::themes(cx).into_iter().find(|t| t.name == name);
                        let found = found.expect("the example theme is loaded");
                        found.scheme.set(cx);
                    }
                    // ウィザードの SteamVR 手順は OpenVR 使用時のみ表示されるため、OpenVR として描画する。
                    cx.default_global::<PanelControl>().settings.auto_launch = Some(false);
                    // 設定が変わったときにフレームループがするのと同じく、キャッシュしたビューも再描画させる。
                    cx.refresh_windows();
                });
                for (prefix, window, width, min) in windows.clone() {
                    // リードバックは1フレーム遅れのため、間隔を空けて複数回描画し、最後の画像を使用する。
                    let mut last = None;
                    for _ in 0..6 {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        let frame = cx
                            .update_window(window, |_, window, cx| capture(window, cx))
                            .expect("window is closed");
                        last = frame.ok().filter(|f| f.width == width);
                    }
                    let name = format!("{prefix}{name}");
                    out.borrow_mut()
                        .push((name, accent, min, last.expect("captured")));
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let shots = shots.take();
    assert_eq!(shots.len(), (11 + setup::STEPS.len()) * STATES.len());
    for (name, accent, min, frame) in shots {
        save(&frame, &format!("target/tmp/look-{name}.bmp"));
        let [r, g, b, _] = accent.color().to_be_bytes();
        let filled = frame.rgba.as_chunks::<4>().0.iter();
        let filled = filled.filter(|p| p[..3] == [r, g, b]).count();
        assert!(
            filled >= min,
            "{name}: only {filled} px of the picked color"
        );
        println!("look: {name} ok ({filled} px of the personal color)");
    }
}

pub fn save(frame: &ui::Frame, path: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(path);
    let mut bmp = vec![0u8; 54];
    bmp[..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&(54 + frame.rgba.len() as u32).to_le_bytes());
    bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&frame.width.to_le_bytes());
    bmp[22..26].copy_from_slice(&(-(frame.height as i32)).to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&32u16.to_le_bytes());
    for p in frame.rgba.as_chunks::<4>().0 {
        bmp.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bmp).unwrap();
}
