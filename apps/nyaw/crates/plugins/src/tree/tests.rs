use super::*;
use mlua::Lua;

/// `code` が返す描画木を検査する（`nyaw.ui` と同じ部品の関数を使う）。
fn parse(code: &str) -> Result<Node, String> {
    let lua = Lua::new();
    let ui: Table = lua.load(include_str!("../ui.luau")).eval().unwrap();
    lua.globals().set("ui", ui).unwrap();
    Node::parse(lua.load(code).eval::<Value>().unwrap())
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
    let Node::Stack { row, gap, children } = node else {
        panic!("{node:?}")
    };
    assert!(!row);
    assert_eq!(gap, spacing::LG);
    assert_eq!(children.len(), 4);
    assert!(matches!(
        &children[0],
        Node::Text { text, size, bold: true, color: Color::AccentText, .. } if text == "Hello" && *size == 32.0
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
        "button: label is required"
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
}

#[test]
fn limits_the_size_of_a_tree() {
    let wide = parse("local c = ui.column {} for i = 1, 3000 do c[i] = ui.text('x') end return c");
    assert_eq!(wide.unwrap_err(), "more than 2000 ui elements");
    let deep = parse("local n = ui.text('x') for i = 1, 40 do n = ui.column { n } end return n");
    assert_eq!(deep.unwrap_err(), "ui elements nested deeper than 32");
    let long = parse("return ui.text(string.rep('x', 5000))");
    assert_eq!(long.unwrap_err(), "text: text is longer than 4096 bytes");
    // 同じ文字列を使い回しても、合計で数える。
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
