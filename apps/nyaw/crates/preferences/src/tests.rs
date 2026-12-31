// テストが設定ファイルを読むため、ファイル操作の制限（clippy.toml）を外す。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::path::PathBuf;

use gpui::TestAppContext;
use kernel::config::Range;
use kernel::subsystems::keyboard::KeyboardType;
use kernel::vr;

use super::*;

fn parse(text: &str) -> Tables {
    Tables::read(&kernel::config::parse(text).unwrap().app)
}

fn load(text: &str) -> Preferences {
    Preferences::load(&kernel::config::parse(text).unwrap().app)
}

/// 読み込みに失敗するテーブルがあるか（そのテーブルは既定値になる）。
fn rejects(text: &str) -> bool {
    parse(text) == Tables::default()
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nyaw-preferences-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn saved(path: &std::path::Path) -> Tables {
    parse(&std::fs::read_to_string(path).unwrap())
}

/// テーブルの名前は、値を受け取って動作を変えるワークスペースのクレートの名前にする。カーネルのテーブルとは重ならない。
#[test]
fn every_table_is_a_crate_table() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let table = |v: serde_json::Value| match v {
        serde_json::Value::Object(o) => o,
        other => panic!("テーブル: {other}"),
    };
    let top = table(serde_json::to_value(Tables::default()).unwrap());
    let kernel = table(serde_json::to_value(kernel::config::Config::default()).unwrap());
    assert!(!top.is_empty());
    for (name, value) in top {
        assert!(value.is_object(), "{name}: 値はテーブルの構造体に入れる");
        let is_crate = [
            "crates",
            "crates/screens",
            "../../packages/libpanther/subsystems",
        ]
        .iter()
        .any(|dir| root.join(dir).join(&name).join("Cargo.toml").is_file());
        assert!(is_crate, "{name}: テーブルの名前はクレートの名前にする");
        assert!(
            !kernel.contains_key(&name),
            "{name}: カーネルのテーブルと重複"
        );
    }
}

#[test]
fn defaults_match_an_empty_file() {
    let d = Preferences::default();
    assert_eq!(load(""), d);
    assert_eq!(d.keyboard, KeyboardType::Tenkeyless);
    assert_eq!((d.keyboard_scale, d.key_gap), (1.0, 1.0));
    assert_eq!((d.key_sound, d.key_sound_volume), (true, 1.0));
    assert_eq!((d.tooltips, d.tap_sound, d.hover_sound), (true, true, true));
    assert_eq!((d.theme, d.language), (ThemeChoice::Dark, Language::EN));
    assert_eq!(
        (d.personal_color, d.text_scale, d.bold_text, d.reduce_motion),
        (None, 1.0, false, false)
    );
    assert_eq!((d.wrist_offset, d.wrist_scale), (None, 1.0));
    assert!(!d.wrist_hour12);
    assert!(load("[wrist]\nhour12 = true").wrist_hour12);
    assert_eq!((d.dashboard_distance, d.dashboard_height), (1.3, 0.0));
    assert_eq!(d.dashboard_style, DashboardStyle::Immersive);
    assert_eq!(d.notification_anchor, NotificationAnchor::Bottom);
    assert_eq!(d.pointer_tuning, PointerTuning::Simple);
    assert_eq!(d.wrist_design, WristChoice::bundled("chronometer"));
    assert!(d.auto_download);
    assert!(!load("updater.auto_download = false").auto_download);
    assert_eq!(d.update_channel, UpdateChannel::Stable);
    assert!(!d.setup_done);
    assert_eq!(d.color_history, [None; COLOR_HISTORY]);
}

/// 読み取れないテーブルは、そのテーブルだけが既定値になる。
#[test]
fn a_broken_table_falls_back_alone() {
    let p = load("design = \"light\"\n[setup]\ndone = true");
    assert!(p.setup_done);
    assert_eq!(p.theme, ThemeChoice::Dark);
}

#[test]
fn values_parse_and_reject_unknown_names() {
    // 組み込みのテーマも、プラグインのテーマと同じ `<ID>/<名前>` の形で書く。
    for (name, theme) in [
        ("dark", ThemeChoice::Dark),
        ("light", ThemeChoice::Light),
        ("midnight", ThemeChoice::Midnight),
    ] {
        let id = format!("net.chanfoo.nyaw.theme/{name}");
        assert_eq!(theme.key(), id);
        assert_eq!(load(&format!("design.theme = \"{id}\"")).theme, theme);
    }
    // その形でない値は既定のテーマとして読み、同じ表のほかの値は残す。
    let old = load("[design]\ntheme = \"light\"\nbold_text = true");
    assert_eq!((old.theme, old.bold_text), (ThemeChoice::Dark, true));
    assert_eq!(parse("").i18n.language, None);
    assert_eq!(load("i18n.language = \"ja\"").language, Language::JA);
    assert_eq!(
        startup_language(&toml::from_str("i18n.language = \"ja\"").unwrap()),
        Language::JA
    );
    assert_eq!(Language::from_code("ja"), Some(Language::JA));
    assert_eq!(Language::from_code("no-such-language"), None);
    assert!(rejects("i18n.language = \"xx\""));
    for anchor in NotificationAnchor::ALL {
        let text = format!("toast.anchor = {}", kernel::config::value(anchor));
        assert_eq!(load(&text).notification_anchor, anchor);
    }
    for style in DashboardStyle::ALL {
        let text = format!("dashboard.style = {}", kernel::config::value(style));
        assert_eq!(load(&text).dashboard_style, style);
    }
    assert!(rejects("dashboard.style = \"floating\""));
    let corner = load("toast.anchor = \"bottom_right\"").notification_anchor;
    assert_eq!(corner.side(), (1.0, -1.0));
    assert!(rejects("toast.anchor = \"center\""));
    let ocean = load("design.theme = \"io.github.someone.themes/ocean\"").theme;
    assert_eq!(
        ocean,
        ThemeChoice::plugin("io.github.someone.themes/ocean").unwrap()
    );
    assert_eq!(ocean.key(), "io.github.someone.themes/ocean");
    let font = load("design.plugin_font = \"io.github.someone.fonts/round\"").plugin_font;
    assert_eq!(
        font,
        FontChoice::plugin("io.github.someone.fonts/round").unwrap()
    );
    assert_eq!(load("").plugin_font, FontChoice::Standard);
    // 打鍵音は、標準の音もプラグインの音と同じ形で書く。読めない値は標準の音にし、同じ表のほかの値は残す。
    for (value, sound) in [
        (KeySoundChoice::Standard.key(), KeySoundChoice::Standard),
        (
            "io.github.someone.keys/soft",
            KeySoundChoice::plugin("io.github.someone.keys/soft").unwrap(),
        ),
        ("soft", KeySoundChoice::Standard),
    ] {
        let table = load(&format!(
            "[keyboard]\nkey_sound_kind = \"{value}\"\nscale = 1.5"
        ));
        assert_eq!((table.key_sound_kind, table.keyboard_scale), (sound, 1.5));
    }
    // プラグインの文字盤は `<プラグインの ID>/<文字盤の ID>` で選ぶ（プラグインが無くても選んだまま残す）。
    let face = load("wrist.design = \"io.github.someone.faces/big\"").wrist_design;
    assert_eq!(
        face,
        WristChoice::plugin("io.github.someone.faces/big").unwrap()
    );
    assert_eq!(face.key(), "io.github.someone.faces/big");
    assert_eq!(face.builtin(), None);
    // `<ID>/<名前>` の形でない値は既定の文字盤として読み、同じ表のほかの値は残す。
    for bad in ["zoom", "a/", "/b", "A.b/c", "a.b/c.d", "a.b/c/d", "a b/c"] {
        let table = load(&format!("[wrist]\ndesign = \"{bad}\"\nscale = 1.25"));
        assert_eq!(
            (table.wrist_design, table.wrist_scale),
            (WristChoice::default(), 1.25),
            "{bad}"
        );
    }
    let nightly = load("updater.channel = \"nightly\"").update_channel;
    assert_eq!(nightly, UpdateChannel::Nightly);
    assert!(rejects("updater.channel = \"beta\""));
    assert_eq!(
        load("keyboard.kind = \"tenkeyless\"").keyboard,
        KeyboardType::Tenkeyless
    );
    assert!(rejects("keyboard.kind = \"split\""));
    assert!(rejects("keyboard.key_sound = \"off\""));
    assert!(rejects("design.bold_text = \"yes\""));
    assert!(rejects("design.reduce_motion = \"yes\""));
    assert!(rejects("settings.pointer_tuning = \"expert\""));
    assert!(load("[setup]\ndone = true").setup_done);
}

/// 設定ファイルの値は、読み込み時にも範囲に収める。
#[test]
fn file_values_are_clamped_on_load() {
    let p = load(
        "[keyboard]\nscale = 7.0\nkey_gap = -3.0\nenter_stretch = 3.0\nkey_sound = false\nkey_sound_volume = 3.0\n\
         [design]\ntext_scale = 7.0\nbold_text = true\nreduce_motion = true\n\
         [dashboard]\ndistance = -1.0\nheight = 3.0\n[ui]\nhover_sound = false",
    );
    assert_eq!(
        (p.keyboard_scale, p.key_gap),
        (KEYBOARD_SCALE_MAX, KEY_GAP_MIN)
    );
    assert_eq!((p.key_sound, p.key_sound_volume), (false, 1.0));
    assert_eq!(p.enter_stretch, ENTER_STRETCH_MAX);
    assert_eq!((p.text_scale, p.bold_text), (TEXT_SCALE_MAX, true));
    assert!(p.reduce_motion);
    assert_eq!(
        (p.dashboard_distance, p.dashboard_height),
        (DASHBOARD_DISTANCE_MIN, DASHBOARD_HEIGHT_MAX)
    );
    assert!(!p.hover_sound);
}

#[test]
fn changes_stay_in_range() {
    let mut p = Preferences::default();
    p.apply(Preference::KeyboardScale(1.26));
    p.apply(Preference::KeyGap(0.44));
    assert!((p.keyboard_scale - 1.3).abs() < 1e-6 && (p.key_gap - 0.4).abs() < 1e-6);
    for (given, scale, gap) in [
        (9.0, KEYBOARD_SCALE_MAX, KEY_GAP_MAX),
        (-1.0, KEYBOARD_SCALE_MIN, KEY_GAP_MIN),
        (f32::NAN, 1.0, 1.0),
    ] {
        p.apply(Preference::KeyboardScale(given));
        p.apply(Preference::KeyGap(given));
        assert_eq!((p.keyboard_scale, p.key_gap), (scale, gap), "{given}");
    }
    assert_eq!(Preferences::default().enter_stretch, 0.0);
    for (given, stretch) in [
        (0.3, 0.25),
        (0.4, 0.5),
        (9.0, ENTER_STRETCH_MAX),
        (-1.0, 0.0),
        (f32::NAN, 0.0),
    ] {
        let writes = p.apply(Preference::EnterStretch(given));
        assert_eq!(p.enter_stretch, stretch, "{given}");
        // 保存するのも補正した値。
        assert_eq!(
            writes,
            vec![(
                "keyboard",
                "enter_stretch",
                toml::Value::Float(stretch.into())
            )],
            "{given}"
        );
    }
    p.apply(Preference::KeySoundVolume(0.44));
    assert!((p.key_sound_volume - 0.4).abs() < 1e-6 && p.key_sound);
    for (given, kept) in [(9.0, 1.0), (-2.0, 0.0), (f32::NAN, 1.0)] {
        p.apply(Preference::KeySoundVolume(given));
        assert_eq!(p.key_sound_volume, kept, "{given}");
    }
    p.apply(Preference::WristScale(1.37));
    assert_eq!(p.wrist_scale, 1.37, "掴んで変えた大きさは刻まない");
    for (given, scale) in [
        (9.0, WRIST_SCALE_MAX),
        (0.0, WRIST_SCALE_MIN),
        (f32::NAN, 1.0),
    ] {
        p.apply(Preference::WristScale(given));
        assert_eq!(p.wrist_scale, scale, "{given}");
    }
    p.apply(Preference::DashboardDistance(1.52));
    p.apply(Preference::DashboardHeight(-0.18));
    assert!((p.dashboard_distance - 1.5).abs() < 1e-6);
    assert!((p.dashboard_height + 0.2).abs() < 1e-6);
    for (given, kept) in [(9.0, DASHBOARD_DISTANCE_MAX), (0.0, DASHBOARD_DISTANCE_MIN)] {
        p.apply(Preference::DashboardDistance(given));
        assert_eq!(p.dashboard_distance, kept, "{given}");
    }
    p.apply(Preference::DashboardHeight(f32::NAN));
    assert_eq!(p.dashboard_height, 0.0);
    // どんな値でも範囲の中。
    let wild = [
        f32::NEG_INFINITY,
        -1.0,
        0.0,
        0.05,
        1.0,
        99.0,
        f32::INFINITY,
        f32::NAN,
    ];
    for text in wild {
        p.apply(Preference::TextScale(text));
        assert!(
            (TEXT_SCALE_MIN..=TEXT_SCALE_MAX).contains(&p.text_scale),
            "{text}"
        );
    }
}

/// スナップは範囲と刻みに収め、刻みの上の値は誤差なくそのまま（1.3 が 1.3000001 にならない）。
#[test]
fn dashboard_height_snaps_without_negative_zero() {
    let (min, max) = (DASHBOARD_HEIGHT_MIN, DASHBOARD_HEIGHT_MAX);
    let height = |v| DASHBOARD_HEIGHT_RANGE.snap(v, 0.0);
    assert_eq!(
        [height(-9.0), height(9.0), height(f32::NAN)],
        [min, max, 0.0]
    );
    assert!((height(0.12) - 0.1).abs() < 1e-6);
    assert_eq!(Range::new(0.6, 2.0, 0.05).snap(1.3, 1.0), 1.3);
    assert!(height(-0.01).is_sign_positive());
    const { assert!(TEXT_SCALE_MIN < 1.0 && 1.0 < TEXT_SCALE_MAX) };
}

#[test]
fn personal_color_parses_and_clamps() {
    assert_eq!(parse("").design.personal_color, None);
    let c = parse("design.personal_color = { lightness = 0.66, chroma = 0.21, hue = 350.0 }");
    let pink = PersonalColor {
        lightness: 0.66,
        chroma: 0.21,
        hue: 350.0,
    };
    assert_eq!(c.design.personal_color, Some(pink));
    assert!(
        rejects("design.personal_color = { hue = 350.0 }"),
        "3 つとも要る"
    );
    let wild = PersonalColor {
        lightness: 2.0,
        chroma: 7.0,
        hue: -30.0,
    };
    let tame = wild.clamped();
    assert_eq!((tame.lightness, tame.chroma, tame.hue), (1.0, 0.4, 330.0));
    let nan = load("design.personal_color = { lightness = nan, chroma = nan, hue = nan }");
    let sane = nan.personal_color.unwrap();
    assert_eq!((sane.lightness, sane.chroma, sane.hue), (0.0, 0.0, 0.0));
}

/// 組み込みの文字盤も、プラグインの文字盤と同じ `<ID>/<名前>` の形で読み書きでき、どれも自分の種類の一覧に1度だけ載っている。
#[test]
fn wrist_designs_round_trip_and_belong_to_one_face() {
    let mut seen = Vec::new();
    for &face in WristFace::ALL {
        for &design in face.designs() {
            assert_eq!(design.face(), face);
            let choice = WristChoice::from(design);
            let id = format!("net.chanfoo.nyaw.watch/{}", design.key());
            assert_eq!(kernel::config::value(choice).as_str(), Some(id.as_str()));
            let text = format!("wrist.design = \"{id}\"");
            assert_eq!(load(&text).wrist_design, choice);
            assert!(!seen.contains(&design.key()), "{} が重複", design.key());
            seen.push(design.key());
        }
    }
    assert_eq!(WristChoice::default(), WristChoice::bundled("chronometer"));
}

/// `wrist` の姿勢は `wrist.offset` で読み書きでき、向きは長さ1に直す。壊れた値は姿勢にしない。
#[test]
fn wrist_offset_round_trips_and_rejects_broken_values() {
    assert_eq!(parse("").wrist.offset, None);
    let pose = vr::Pose::new(
        vr::Vec3::new(-0.1, 0.02, 0.15),
        vr::Quat::from_rotation_y(0.5),
    );
    let text = format!(
        "wrist.offset = {}",
        kernel::config::value(WristOffset::from(pose))
    );
    let back = load(&text).wrist_offset.unwrap();
    assert_eq!(back.position, pose.position);
    assert!(back.orientation.abs_diff_eq(pose.orientation, 1e-6));
    let read = |text| load(text).wrist_offset;
    let scaled = read("wrist.offset = { position = [0, 0, 0], orientation = [0, 0, 0, 2] }");
    assert_eq!(scaled, Some(vr::Pose::IDENTITY));
    for broken in [
        "wrist.offset = { position = [0, 0, 0], orientation = [0, 0, 0, 0] }",
        "wrist.offset = { position = [nan, 0, 0], orientation = [0, 0, 0, 1] }",
    ] {
        assert_eq!(read(broken), None, "{broken}");
    }
    assert!(rejects(
        "wrist.offset = { position = [0, 0], orientation = [0, 0, 0, 1] }"
    ));
}

/// 既定に戻した wrist の姿勢は、次の起動でも「再配置していない」と読む。`[wrist]` のほかの値は保つ。
#[test]
fn a_reset_wrist_offset_stays_unset() {
    let mut p = load("wrist.offset = { position = [0, 0, 0], orientation = [0, 0, 0, 1] }");
    assert!(p.wrist_offset.is_some());
    let writes = p.apply(Preference::WristOffset(None));
    assert_eq!(p.wrist_offset, None);
    let [("wrist", "offset", value)] = &writes[..] else {
        panic!("{writes:?}")
    };
    let read = load(&format!("wrist.hour12 = true\nwrist.offset = {value}"));
    assert_eq!((read.wrist_offset, read.wrist_hour12), (None, true));
}

/// 自分で作った色は選ばれ、履歴の先頭に残る（同じ色は1つ、古いものから落ちる）。選ぶだけなら履歴は変わらない。
#[test]
fn custom_colors_are_selected_and_remembered_newest_first() {
    let mut p = Preferences::default();
    let color = |hue: f32| PersonalColor {
        lightness: 0.6,
        chroma: 0.2,
        hue,
    };
    p.apply(Preference::PersonalColor(color(1.0)));
    assert_eq!(p.color_history[0], None, "選ぶだけでは覚えない");
    for hue in [10.0, 20.0, 10.0] {
        p.apply(Preference::CustomColor(color(hue)));
    }
    assert_eq!(p.personal_color, Some(color(10.0)));
    assert_eq!(
        p.color_history[..3],
        [Some(color(10.0)), Some(color(20.0)), None]
    );
    for n in 0..COLOR_HISTORY + 2 {
        p.apply(Preference::CustomColor(color(100.0 + n as f32)));
    }
    assert_eq!(
        p.color_history[0],
        Some(color(101.0 + COLOR_HISTORY as f32))
    );
    let oldest = Some(color(102.0));
    assert_eq!(
        p.color_history[COLOR_HISTORY - 1],
        oldest,
        "古いものから落ちる"
    );
}

/// 変更は次の [`sync`] で反映され、設定ファイルの該当するキーだけを書き換える。他のキーとテーブルは残る。
#[gpui::test]
fn sync_applies_queued_changes_and_writes_them_back(cx: &mut TestAppContext) {
    let dir = temp("sync");
    let path = dir.join("config.toml");
    let text = "[logger]\nlevel = \"debug\"\n[design]\ntheme = \"net.chanfoo.nyaw.theme/light\"\nbold_text = true\n";
    kernel::config::save_at(&path, "logger", "level", "debug").unwrap();
    kernel::config::save_at(&path, "design", "bold_text", true).unwrap();
    let store = kernel::config::Store::new(path.clone());
    let app = kernel::config::parse(text).unwrap().app;
    cx.update(|cx| {
        assert!(sync(&app, None, cx), "初回の読み込み");
        assert_eq!(get(cx).theme, ThemeChoice::Light);
        assert!(!sync(&app, None, cx), "変更がなければ false");
        set(Preference::Language(Language::JA), cx);
        assert_eq!(get(cx).language, Language::EN, "反映は次の sync");
        assert!(sync(&app, Some(&store), cx));
        assert_eq!(get(cx).language, Language::JA);
        set(
            Preference::CustomColor(PersonalColor {
                lightness: 0.6493,
                chroma: 0.193,
                hue: 251.78,
            }),
            cx,
        );
        set(Preference::DashboardDistance(0.8), cx);
        assert!(sync(&app, Some(&store), cx));
    });
    assert!(store.flush());
    let back = saved(&path);
    assert_eq!(back.i18n.language, Some(Language::JA));
    assert_eq!(back.design.color_history.len(), 1);
    assert_eq!(
        back.design.personal_color,
        back.design.color_history.first().copied()
    );
    assert_eq!(back.dashboard.distance, Some(0.8));
    assert_eq!(
        back.design.bold_text,
        Some(true),
        "同じテーブルの他のキーは残る"
    );
    let config = kernel::config::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(config.logger.level.as_deref(), Some("debug"));
    let _ = std::fs::remove_dir_all(dir);
}

/// 同じテストのバイナリでも、設定ファイルを使わないカーネルは OS の表示言語を使わない。
#[gpui::test]
fn without_a_config_file_the_language_stays_english(cx: &mut TestAppContext) {
    cx.update(|cx| {
        sync(&toml::Table::new(), None, cx);
        assert_eq!(get(cx).language, Language::EN);
    });
}

fn xkb(language: &str, layout: &str, variant: &str) -> LanguageKeyboard {
    LanguageKeyboard {
        language: language.into(),
        engine: None,
        form: KeyboardForm::Xkb {
            layout: layout.into(),
            variant: variant.into(),
        },
    }
}

/// 一覧の編集。選んでいる項目は、ほかの項目を外しても並べ替えても変わらない。
#[test]
fn editing_the_keyboards_keeps_the_selected_one() {
    let [en, ja, de] = [
        xkb("en", "us", ""),
        xkb("ja", "jp", ""),
        xkb("de", "de", ""),
    ];
    let mut k = Keyboards::default().with([en.clone(), ja.clone(), en.clone(), de.clone()]);
    assert_eq!(k.list(), [en.clone(), ja.clone(), de.clone()]);
    k.select(1);
    k.move_to(0, 1);
    assert_eq!((k.selected(), k.current()), (0, Some(&ja)));
    // 離れた所へ移すと、間の項目が詰まる。
    k.move_to(2, 0);
    assert_eq!(k.list(), [de.clone(), ja.clone(), en.clone()]);
    assert_eq!((k.selected(), k.current()), (1, Some(&ja)));
    k.move_to(0, 2);
    assert_eq!((k.selected(), k.current()), (0, Some(&ja)));
    k.move_to(0, 3);
    assert_eq!(k.list(), [ja.clone(), en.clone(), de.clone()]);
    k.select(2);
    k.remove(1);
    assert_eq!((k.selected(), k.current()), (1, Some(&de)));
    k.remove(1);
    assert_eq!(k.current(), Some(&ja));
    k.remove(0);
    assert_eq!(k.list(), [ja]);
}

/// 一覧は設定ファイルに保存され、読みなおしても同じになる。知らない種類の項目は、使わないが消えない。
#[gpui::test]
fn keyboards_are_saved_and_unknown_forms_survive(cx: &mut TestAppContext) {
    let path = temp("keyboards").join("config.toml");
    let text = r#"
        [keyboard]
        kind = "compact"
        selected = 2
        list = [
            { language = "en", form = "xkb", layout = "us" },
            { language = "ja", form = "from_the_future", rows = 4 },
            { language = "ja", form = "xkb", layout = "jp", variant = "kana" },
            { language = "fr", form = "xkb", layout = "fr" },
        ]
    "#;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    let app = kernel::config::parse(text).unwrap().app;
    let store = config::Store::new(path.clone());
    cx.update(|cx| {
        assert!(sync(&app, Some(&store), cx));
        assert_eq!(get(cx).keyboard, KeyboardType::Compact);
        let k = keyboards(cx);
        let known = [
            xkb("en", "us", ""),
            xkb("ja", "jp", "kana"),
            xkb("fr", "fr", ""),
        ];
        assert_eq!(k.list(), known);
        assert_eq!(k.current(), Some(&xkb("ja", "jp", "kana")));
        edit_keyboards(cx, |k| k.select(1));
        assert!(!sync(&app, Some(&store), cx), "変わっていない");
        edit_keyboards(cx, |k| k.add(xkb("de", "de", "")));
        assert!(sync(&app, Some(&store), cx));
        assert!(!sync(&app, Some(&store), cx));
    });
    drop(store);
    let saved = saved(&path).keyboard;
    assert_eq!(saved.list.len(), 5);
    let again = Keyboards::read(saved.list, saved.selected);
    assert_eq!(again, cx.update(|cx| keyboards(cx)));
    assert_eq!(again.unknown[0]["rows"].as_integer(), Some(4));
}
