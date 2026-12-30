use super::*;
use mlua::Lua;

/// `code` が返す UI ツリーを検査する（`nyaw.ui` と同じ要素生成関数を使う）。
fn parse(code: &str) -> Result<Node, String> {
    parse_with(code, Node::parse)
}

fn parse_with(code: &str, parse: fn(Value) -> Result<Node, String>) -> Result<Node, String> {
    let lua = Lua::new();
    let ui: Table = lua.load(include_str!("../ui.luau")).eval().unwrap();
    lua.globals().set("ui", ui).unwrap();
    parse(lua.load(code).eval::<Value>().unwrap())
}

/// 文字盤の図形は文字盤でのみ使用可能。省略値は既定（線は中心から縁まで、円弧は縁の1周、太さと半径は4px、不透明）。
#[test]
fn shapes_are_read_only_in_watch_faces() {
    let code = r#"return ui.layers {
        ui.hand { turn = 0.25, to = 0.7, width = 8, rounded = true, color = "accent_solid", opacity = 3 },
        ui.dot { turn = 0.5, reach = 0.2, radius = 6 },
        ui.arc { to = 0.5 },
    }"#;
    assert_eq!(
        parse(code).unwrap_err(),
        "hand can only be used in a watch face"
    );
    let Node::Layers { children, .. } = parse_with(code, Node::parse_face).unwrap() else {
        panic!()
    };
    let shapes: Vec<_> = (children.iter())
        .map(|c| match c {
            Node::Shape(d) => (d.shape.clone(), d.ink.of(&Theme::DARK), d.opacity),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        shapes,
        [
            (
                Shape::Hand {
                    turn: 0.25,
                    from: 0.0,
                    to: 0.7,
                    width: 8.0,
                    rounded: true
                },
                Theme::DARK.accent_solid,
                1.0
            ),
            (
                Shape::Dot {
                    turn: 0.5,
                    reach: 0.2,
                    radius: 6.0
                },
                Theme::DARK.neutral_text,
                1.0
            ),
            (
                Shape::Arc {
                    from: 0.0,
                    to: 0.5,
                    reach: 1.0,
                    width: 4.0,
                    rounded: false
                },
                Theme::DARK.neutral_text,
                1.0
            ),
        ]
    );
    let bad = parse_with(r#"return ui.hand { turn = 0/0 }"#, Node::parse_face).unwrap_err();
    assert!(bad.contains("finite"), "{bad}");
    // 図形は文字盤の一番外か `ui.layers` の直下に置く（`ui.column` の中では文字盤を覆えない）。
    let nested = r#"return ui.column { ui.dot { radius = 6 } }"#;
    let nested = parse_with(nested, Node::parse_face).unwrap_err();
    assert!(nested.contains("placed directly in ui.layers"), "{nested}");
    // 大きな値は、方向を1周内へ、距離を半径の4倍までに、円弧の長さを1周までに収める。
    let huge = r#"return ui.layers {
        ui.hand { turn = 1e300 + 0.25, from = -1e300, to = 1e300 },
        ui.arc { from = 2.25, to = 1e300 },
    }"#;
    let Node::Layers { children, .. } = parse_with(huge, Node::parse_face).unwrap() else {
        panic!()
    };
    let shape = |i: usize| match &children[i] {
        Node::Shape(d) => d.shape.clone(),
        other => panic!("{other:?}"),
    };
    let Shape::Hand { turn, from, to, .. } = shape(0) else {
        panic!()
    };
    assert!((0.0..1.0).contains(&turn), "{turn}");
    assert_eq!((from, to), (-4.0, 4.0));
    let Shape::Arc { from, to, .. } = shape(1) else {
        panic!()
    };
    assert_eq!((from, to), (0.25, 1.25));
    // 縮めて描くときは、太さと半径も縮める。
    let mut node = parse_with(r#"return ui.dot { radius = 6 }"#, Node::parse_face).unwrap();
    node.scale(0.5);
    assert!(matches!(node, Node::Shape(d) if d.scale == 0.5));
}

/// 文字盤の図形の色は、役割の名前、`on_accent`、`#rrggbb`、2色の混合で書ける。ほかの書き方は、どの属性の誤りかを示す。
#[test]
fn face_colors_accept_roles_hex_and_blends() {
    let ink = |color: &str| -> Result<u32, String> {
        let code = format!("return ui.dot {{ color = {color} }}");
        match parse_with(&code, Node::parse_face)? {
            Node::Shape(d) => Ok(d.ink.of(&Theme::DARK)),
            other => panic!("{other:?}"),
        }
    };
    let theme = Theme::DARK;
    assert_eq!(ink("nil"), Ok(theme.neutral_text));
    assert_eq!(ink(r#""on_accent""#), Ok(theme.on_accent));
    assert_eq!(ink(r##""#0a80FF""##), Ok(0x0a80ffff));
    let blend = |at: &str| format!(r##"{{ from = "#000000", to = "#204060", at = {at} }}"##);
    assert_eq!(ink(&blend("0.5")), Ok(0x102030ff));
    assert_eq!(ink(&blend("9")), Ok(0x204060ff));
    for bad in [
        r##""#fff""##,
        r##""#gggggg""##,
        r##""#+12345""##,
        r#""red""#,
        r##"{ from = "#000000" }"##,
        "3",
    ] {
        assert!(ink(bad).unwrap_err().starts_with("dot: "), "{bad}");
    }
    // ページの文字には、これまでどおりテーマの役割だけを使える。
    assert!(parse(r##"return ui.text("a", { color = "#ffffff" })"##).is_err());
}

/// 新しい図形の値を読み、誤りは属性の名前を添えて断る。点の数には、1つの木の全体で上限がある。
#[test]
fn face_shapes_check_their_values() {
    let shape = |code: &str| -> Result<Shape, String> {
        match parse_with(&format!("return {code}"), Node::parse_face)? {
            Node::Shape(d) => Ok(d.shape),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        shape("ui.path { contours = { { 0, 0.5, 9, -1 } } }"),
        Ok(Shape::Path(vec![vec![(0.0, 0.5), (4.0, -1.0)]]))
    );
    assert_eq!(
        shape("ui.digit { digit = 7, x = 0.25, height = 0.5 }"),
        Ok(Shape::Digit {
            digit: 7,
            at: (0.25, 0.0),
            height: 0.5
        })
    );
    let Ok(Shape::Label(label)) = shape(r#"ui.label("12", { x = 0, y = 0.5, anchor = "start" })"#)
    else {
        panic!()
    };
    assert!((label.turn - 0.5).abs() < 1e-6 && label.reach == 0.5 && label.start);
    for (bad, why) in [
        ("ui.path {}", "contours"),
        ("ui.path { contours = { 1 } }", "contours"),
        ("ui.path { contours = { { 1 } } }", "pairs"),
        ("ui.path { contours = { { 0/0, 1 } } }", "finite"),
        ("ui.pixels { rows = { 'x' } }", "rows"),
        ("ui.digit { digit = 10 }", "digit"),
        ("ui.digit { digit = 1.5 }", "digit"),
        ("ui.label('a', { font = 'comic' })", "font"),
        ("ui.backdrop { top = '#000000' }", "middle"),
    ] {
        let error = shape(bad).unwrap_err();
        assert!(error.contains(why), "{bad}: {error}");
    }
    let many = r#"(function()
        local contour = table.create(20000, 0)
        local path = ui.path { contours = { contour } }
        return ui.layers { path, path, path }
    end)()"#;
    assert!(shape(many).unwrap_err().contains("points"));
}

#[test]
fn reads_a_tree() {
    let node = parse(
        r#"return ui.column { gap = "lg",
            ui.text("Hello", { size = "xl", weight = "bold", color = "accent_text" }),
            ui.row { ui.icon("bell"), ui.button { id = "go", label = "Go", icon = "play", variant = "primary", on_press = function() end } },
            ui.switch { id = "s", on = true },
            ui.slider { id = "v", value = 2 },
        }"#,
    )
    .unwrap();
    let Node::Stack {
        row, gap, children, ..
    } = node
    else {
        panic!("{node:?}")
    };
    assert!(!row);
    assert_eq!(gap, spacing::LG);
    assert_eq!(children.len(), 4);
    assert!(matches!(
        &children[0],
        Node::Text { text, size, weight: FontWeight::BOLD, color, .. }
            if text == "Hello" && *size == 32.0 && *color == Ink::one(Base::Role(Color::AccentText))
    ));
    let Node::Stack {
        row: true,
        children: row_children,
        ..
    } = &children[1]
    else {
        panic!()
    };
    assert!(matches!(
        &row_children[1],
        Node::Button { id, variant: Variant::Primary, icon: Some(_), on_press: Some(_), disabled: false, .. } if id == "go"
    ));
    assert!(matches!(
        &children[2],
        Node::Switch {
            on: true,
            on_change: None,
            ..
        }
    ));
    assert!(
        matches!(&children[3], Node::Slider { value, .. } if *value == 1.0),
        "範囲外の値は 0〜1 に収める"
    );
}

/// 重ね、画像、進み具合、配置とテーマの属性を読む。
#[test]
fn reads_layout_and_media_elements() {
    let node = parse(
        r#"return ui.layers { theme = "dark",
            ui.image("media:backdrop", { dim = true, rounded = true }),
            ui.column { align = "center", justify = "between", fill = true, padding = "lg", width = 9999,
                ui.image("media:art", { size = 280, fallback = "music-note" }),
                ui.text("Song", { truncate = true, max_width = 560 }),
                ui.progress { id = "seek", value = 1.5, on_seek = function() end },
                ui.button { id = "app", image = "media:app-icon", icon = "x", variant = "glass", tooltip = "Open" },
            },
        }"#,
    )
    .unwrap();
    let Node::Layers { children, tone } = node else {
        panic!("{node:?}")
    };
    assert_eq!(tone, Some(Tone::Dark));
    assert!(matches!(
        children[0],
        Node::Image {
            src: ImageSource::Backdrop,
            size: None,
            dim: true,
            rounded: true,
            ..
        }
    ));
    let Node::Stack {
        align,
        justify,
        fill,
        padding,
        width,
        children,
        ..
    } = &children[1]
    else {
        panic!()
    };
    assert_eq!(
        (*align, *justify, *fill),
        (Some(Align::Center), Some(Align::Between), true)
    );
    assert_eq!(*padding, spacing::LG);
    assert_eq!(*width, Some(4096.0), "大きさは上限に収める");
    assert!(matches!(
        children[0],
        Node::Image {
            src: ImageSource::Art,
            size: Some(280.0),
            fallback: Some(_),
            ..
        }
    ));
    assert!(matches!(
        children[1],
        Node::Text {
            truncate: true,
            max_width: Some(560.0),
            ..
        }
    ));
    assert!(matches!(
        children[2],
        Node::Progress {
            value: 1.0,
            on_seek: Some(_),
            ..
        }
    ));
    assert!(matches!(
        &children[3],
        Node::Button { image: Some(ImageSource::AppIcon), glass: true, tooltip: Some(t), variant: Variant::Ghost, .. } if t == "Open"
    ));
}

/// 誤った木は、どの部品のどの属性かを示す文で拒む。
#[test]
fn rejects_bad_trees() {
    let err = |code: &str| parse(code).unwrap_err();
    assert_eq!(err("return 1"), "expected a ui element, got integer");
    assert_eq!(err("return {}"), "ui element without kind");
    assert_eq!(
        err("return { kind = 'video' }"),
        "unknown ui element kind \"video\""
    );
    assert_eq!(
        err("return ui.button { label = 'x' }"),
        "button: id is required"
    );
    assert_eq!(
        err("return ui.button { id = 'x' }"),
        "button: label or icon is required"
    );
    assert_eq!(
        err("return ui.text('x', { size = 'huge' })"),
        "text: unknown size \"huge\""
    );
    assert_eq!(
        err("return ui.text('x', { color = '#ff0000' })"),
        "text: unknown color \"#ff0000\"",
        "色は役割の名前だけ"
    );
    assert_eq!(err("return ui.icon('nope')"), "unknown icon \"nope\"");
    assert_eq!(
        err("return ui.switch { id = 's', on = 'yes' }"),
        "switch: on has the wrong type"
    );
    assert_eq!(
        err("return ui.slider { id = 's', value = 0/0 }"),
        "slider: value must be a finite number"
    );
    assert_eq!(
        err("return ui.button { id = string.rep('x', 65), label = 'x' }"),
        "button: id must be 1 to 64 bytes"
    );
    assert_eq!(
        err("return ui.image('https://example.com/a.png')"),
        "image: unknown src \"https://example.com/a.png\"",
        "画像は nyaw が持つものだけ"
    );
    assert_eq!(err("return ui.image()"), "image: src is required");
    assert_eq!(
        err("return ui.column { width = 'wide' }"),
        "column: width has the wrong type"
    );
    assert_eq!(
        err("return ui.row { theme = 'blue' }"),
        "row: unknown theme \"blue\""
    );
    assert_eq!(
        err("return ui.progress { value = 0.5 }"),
        "progress: id is required"
    );
}

#[test]
fn limits_the_size_of_a_tree() {
    let wide = parse("local c = ui.column {} for i = 1, 3000 do c[i] = ui.text('x') end return c");
    assert_eq!(wide.unwrap_err(), "more than 2000 ui elements");
    let deep = parse("local n = ui.text('x') for i = 1, 40 do n = ui.column { n } end return n");
    assert_eq!(deep.unwrap_err(), "ui elements nested deeper than 32");
    let long = parse("return ui.text(string.rep('x', 5000))");
    assert_eq!(long.unwrap_err(), "text: text is longer than 4096 bytes");
    // 同じ文字列を再利用しても、合計でカウントする。
    let shared = parse(
        "local s = string.rep('x', 4000) local c = ui.column {} for i = 1, 100 do c[i] = ui.text(s) end return c",
    );
    assert_eq!(
        shared.unwrap_err(),
        "the ui elements hold more than 262144 bytes of text"
    );
}

/// 検査はメタメソッドを呼ばない（呼ぶと、時間の上限の外でプラグインのコードが動く）。
#[test]
fn parsing_does_not_run_metamethods() {
    let trap = "setmetatable({}, { __index = function() while true do end end })";
    assert_eq!(
        parse(&format!("return {trap}")).unwrap_err(),
        "ui element without kind"
    );
    let node = parse(
        "local c = setmetatable(ui.column { ui.text('a') }, { __index = function() while true do end end }) return c",
    )
    .unwrap();
    assert!(matches!(node, Node::Stack { children, .. } if children.len() == 1));
}

/// プラグインが名前で選べるアイコンは、名前の順に並び、重複しない（一覧を文書と型定義に写すため）。
#[test]
fn icon_names_are_sorted_and_unique() {
    let names: Vec<_> = ICONS.iter().map(|(n, _)| *n).collect();
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(names, sorted);
}

/// 伏せた入力欄は、値の文字数だけの `•` を出し、値そのものは出さない。
#[test]
fn secret_inputs_show_dots() {
    assert_eq!(shown_text("pw", true), "••");
    assert_eq!(shown_text("パス", true), "••");
    assert_eq!(shown_text("pw", false), "pw");
    assert_eq!(shown_text("", true), "");
}

/// 広げた画像は、縦横比の異なる画像でもコンテナと同じ大きさで描画する。画像の縦横比のままコンテナより高く描画すると、はみ出した下の角が
/// コンテナで四角く切られ、角丸が下の角にだけ効かない。
#[gpui::test]
fn a_filling_image_fits_its_box_whatever_its_aspect(cx: &mut gpui::TestAppContext) {
    struct Page(Arc<RenderImage>);
    impl gpui::Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let node = parse(r#"return ui.layers { ui.image("media:backdrop", { rounded = true, dim = true }) }"#)
                .unwrap();
            let images = Images {
                backdrop: Some(self.0.clone()),
                ..Images::default()
            };
            div()
                .debug_selector(|| "page".into())
                .size_full()
                .child(element(node, &Theme::DARK, &crate::Inert, &images))
        }
    }
    // 横長のウィンドウに、正方形の画像を広げる。
    let square = ui::render_image(64, 64, vec![0; 64 * 64 * 4]).unwrap();
    let (_, cx) = cx.add_window_view(move |_, _| Page(square));
    cx.simulate_resize(gpui::size(px(400.0), px(200.0)));
    cx.run_until_parked();
    let page = cx.debug_bounds("page").unwrap();
    let picture = cx.debug_bounds("image-Backdrop").unwrap();
    assert_eq!(picture, page);
}
