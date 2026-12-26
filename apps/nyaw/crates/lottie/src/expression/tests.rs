//! 式の結果を、数か文字列として確かめる。

use serde_json::json;

use super::*;
use crate::text::Fonts;

/// 100×50、10 fps、20 フレームの合成。式は、最初の層の値に付ける。
///
/// - `main`: シェイプの層。回転に 0〜10 フレームで 0 から 100 まで動くキーフレームがある。
/// - `child`: `main` の子の平面で、x と y を分けた位置を持つ。
/// - `inner`: 層を 2 つ持つプリコンポ。
/// - `words`: テキスト。
/// - `deep`: 3 次元のヌル。
fn file() -> Value {
    let shapes = json!([
        {"ty": "gr", "nm": "group", "it": [
            {"ty": "rc", "nm": "box", "p": {"k": [10, 5]}, "s": {"k": [20, 10]}, "r": {"k": 3}},
            {"ty": "el", "nm": "round", "p": {"k": [1, 2]}, "s": {"k": [4, 6]}},
            {"ty": "sr", "nm": "star", "p": {"k": [3, 4]}, "pt": {"k": 5}, "r": {"k": 15},
             "or": {"k": 8}, "os": {"k": 20}, "ir": {"k": 4}, "is": {"k": 10}},
            {"ty": "sh", "nm": "path", "ks": {"k": {"c": true, "v": [[0, 0], [10, 0], [10, 10]],
             "i": [[0, 0], [1, 0], [0, 0]], "o": [[0, 2], [0, 0], [0, 0]]}}},
            {"ty": "sh", "nm": "keyed", "ks": {"a": 1, "k": [
                {"t": 0, "s": [{"c": false, "v": [[0, 0], [2, 0]], "i": [[0, 0], [0, 0]], "o": [[0, 0], [0, 0]]}]},
                {"t": 10, "s": [{"c": false, "v": [[10, 0], [12, 0]], "i": [[0, 0], [0, 0]], "o": [[0, 0], [0, 0]]}]}
            ]}},
            {"ty": "fl", "nm": "fill", "c": {"k": [1, 0.5, 0, 1]}, "o": {"k": 80}},
            {"ty": "st", "nm": "line", "c": {"k": [0, 1, 0, 1]}, "o": {"k": 70}, "w": {"k": 2}},
            {"ty": "gf", "nm": "shade", "s": {"k": [1, 1]}, "e": {"k": [9, 9]}, "o": {"k": 60},
             "g": {"p": 2, "k": {"k": [0, 0, 0, 0, 1, 1, 1, 1]}}},
            {"ty": "tr", "p": {"k": [5, 6]}, "a": {"k": [1, 1]}, "s": {"k": [50, 50]}, "r": {"k": 30},
             "o": {"k": 90}, "sk": {"k": 11}, "sa": {"k": 12}}
        ]},
        {"ty": "tm", "nm": "trim", "s": {"k": 10}, "e": {"k": 90}, "o": {"k": 45}},
        {"ty": "rd", "nm": "corner", "r": {"k": 2}},
        {"ty": "pb", "nm": "pucker", "a": {"k": 25}},
        {"ty": "rp", "nm": "copy", "c": {"k": 2}, "o": {"k": 1},
         "tr": {"p": {"k": [30, 0]}, "a": {"k": [0, 0]}, "s": {"k": [100, 100]}, "r": {"k": 0},
                "so": {"k": 100}, "eo": {"k": 40}}}
    ]);
    json!({
        "w": 100, "h": 50, "fr": 10, "ip": 0, "op": 20, "nm": "root",
        "layers": [
            {"ty": 4, "nm": "main", "ind": 1, "ip": 0, "op": 20, "st": 5,
             "ks": {"p": {"k": [10, 20, 0]}, "a": {"k": [1, 2, 0]}, "s": {"k": [200, 100, 100]}, "o": {"k": 50},
                    "r": {"a": 1, "k": [{"t": 0, "s": [0]}, {"t": 10, "s": [100]}]}},
             "ef": [
                {"ty": 5, "nm": "slider", "mn": "ADBE Slider Control", "ef": [
                    {"ty": 0, "nm": "value", "mn": "ADBE Slider Control-0001", "v": {"k": 42}}]},
                {"ty": 5, "nm": "picker", "mn": "ADBE Layer Control", "ef": [{"ty": 10, "nm": "layer", "v": {"k": 2}}]}],
             "masksProperties": [{"nm": "cut", "mode": "n", "o": {"k": 65}, "x": {"k": 3},
                "pt": {"k": {"c": true, "v": [[0, 0], [7, 0], [7, 7]], "i": [[0, 0], [0, 0], [0, 0]], "o": [[0, 0], [0, 0], [0, 0]]}}}],
             "shapes": shapes},
            {"ty": 1, "nm": "child", "ind": 2, "parent": 1, "ip": 2, "op": 12, "st": 0, "sw": 30, "sh": 15, "sc": "#ffffff",
             "ks": {"p": {"s": true, "x": {"k": 3}, "y": {"k": 4}, "z": {"k": 5}}}},
            {"ty": 0, "nm": "inner", "ind": 3, "refId": "comp", "w": 60, "h": 40, "tm": {"k": 0.5}, "hd": true,
             "ks": {"p": {"k": [0, 0]}, "r": {"k": 90}}},
            {"ty": 5, "nm": "words", "ind": 4, "ks": {},
             "t": {"a": [], "m": {}, "d": {"k": [
                {"t": 0, "s": {"t": "first", "f": "F", "s": 10}}, {"t": 8, "s": {"t": "second", "f": "F", "s": 10}}]}}},
            {"ty": 3, "nm": "deep", "ind": 5, "ddd": 1,
             "ks": {"p": {"k": [1, 2, 3]}, "rx": {"k": 10}, "ry": {"k": 20}, "rz": {"k": 30}, "or": {"k": [1, 2, 3]}}}
        ],
        "assets": [{"id": "comp", "nm": "part", "w": 60, "h": 40, "layers": [
            {"ty": 3, "nm": "a", "ind": 1, "ks": {"p": {"k": [7, 8]}}}, {"ty": 3, "nm": "b", "ind": 2, "ks": {}}]}],
        "fonts": {"list": [{"fName": "F", "fFamily": "F", "fStyle": ""}]},
    })
}

fn doc(file: Value) -> Arc<Doc> {
    let rate = file["fr"].as_f64().unwrap();
    Arc::new(Doc::new(file, rate))
}

/// `doc` の `layer` 番目の層の、変形の値 `key` に式を付ける。
fn attach(doc: &Arc<Doc>, layer: usize, key: &str, x: &str) -> std::result::Result<Expr, Error> {
    let scope = Scope { comp: None, layer };
    let v = &doc.json["layers"][layer]["ks"][key];
    Expr::number(Cx { doc, scope }, v, x, Prop::raw(v).unwrap())
}

/// `frame` での、回転に付けた式の結果。
fn numbers(x: &str, frame: f64) -> Vec<f64> {
    let expr = attach(&doc(file()), 0, "r", x);
    expr.unwrap_or_else(|e| panic!("{x}: {e}")).numbers(frame)
}

/// 文字列に付けた式の結果。
fn evaluated(x: &str) -> std::result::Result<String, Error> {
    let doc = doc(file());
    let scope = Scope {
        comp: None,
        layer: 0,
    };
    let cx = Cx { doc: &doc, scope };
    Ok(Expr::text(cx, &doc.json["nm"], x, "base".into())?.string(0.))
}

fn string(x: &str) -> String {
    evaluated(x).unwrap_or_else(|e| panic!("{x}: {e}"))
}

/// 断った理由。
fn refused(x: &str) -> String {
    match attach(&doc(file()), 0, "r", x) {
        Err(Error::Unsupported(why)) => why,
        Err(other) => other.to_string(),
        Ok(expr) => format!("読めた: {:?}", expr.numbers(0.)),
    }
}

/// `frame` での結果が `want` と違えば、その内容。
fn differs(x: &str, frame: f64, want: &[f64]) -> Option<String> {
    let got = match attach(&doc(file()), 0, "r", x) {
        Ok(expr) => expr.numbers(frame),
        Err(e) => return Some(format!("{x}: {e}")),
    };
    let same = got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3);
    (!same).then(|| format!("{x}（フレーム {frame}）: {got:?} ≠ {want:?}"))
}

/// 表の行の違いを、まとめて報告する。
#[track_caller]
fn all_match(wrong: impl Iterator<Item = Option<String>>) {
    let wrong: Vec<String> = wrong.flatten().collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[track_caller]
fn near(x: &str, frame: f64, want: &[f64]) {
    all_match([differs(x, frame, want)].into_iter());
}

/// JavaScript の式と、`String()` で文字列にした結果。どの行も、Node.js 24 で実行した結果と同じになる。
const SCRIPTS: &[(&str, &str)] = &[
    // 演算と、その順
    ("1 + 2 * 3 - 4 / 2", "5"),
    ("(1 + 2) * 3", "9"),
    ("2 ** 3 ** 2", "512"),
    ("7 % 3 + -7 % 3", "0"),
    ("-2 + +'3'", "1"),
    ("1 + '2' + 3", "123"),
    ("'5' * '2'", "10"),
    ("1 < 2 && 2 <= 2 && 3 > 2 && 3 >= 3", "true"),
    ("'a' < 'b' && 'b' > 'a'", "true"),
    ("1 == '1' && 1 != 2", "true"),
    ("1 === '1'", "false"),
    ("1 !== '1' && 1 === 1 && 'a' === 'a'", "true"),
    ("undefined == null && undefined != 0", "true"),
    ("true == 1", "true"),
    ("true === 1", "false"),
    ("!0 && !'' && !null && !NaN && !![]", "true"),
    ("0 || 'x'", "x"),
    ("1 && 'y'", "y"),
    ("0 && f()", "0"),
    ("(1, 2)", "2"),
    ("1 > 2 ? 'a' : 2 > 1 ? 'b' : 'c'", "b"),
    (
        "typeof 1 + typeof '' + typeof true + typeof undefined + typeof [] + typeof Math.abs",
        "numberstringbooleanundefinedobjectfunction",
    ),
    // 数の書き方と、文字列にした形
    (".5 + 1.25e2 + 1E-1", "125.6"),
    ("1e21", "1e+21"),
    ("-1.5e-7", "-1.5e-7"),
    ("123456789012", "123456789012"),
    ("0.1 + 0.2", "0.30000000000000004"),
    ("-0", "0"),
    ("1 / 0", "Infinity"),
    ("-1 / 0", "-Infinity"),
    ("0 / 0", "NaN"),
    // 文字列の書き方
    (r#""a\"b" + 'c\'d'"#, r#"a"bc'd"#),
    (r"'\x41\u0042\u{43}\uD83D\uDE00'", "ABC😀"),
    (
        r"'a\tb\nc\rd\be\ff\vg\0h\q'",
        "a\tb\nc\rd\u{8}e\u{C}f\u{B}g\0hq",
    ),
    ("'a\\\nb'", "ab"),
    // 変数と代入
    ("var a = 1, b; b = a + 1; b", "2"),
    ("var a = 5; var a; a", "5"),
    (
        "let a = 2; a += 3; a -= 1; a *= 6; a /= 4; a %= 4; a **= 3; a",
        "8",
    ),
    ("const a = [1, 2]; a[1] = 5; a[3] = 7; a", "1,5,,7"),
    (
        "var o = {a: 1, 'b': 2,}; o.a = 5; o.c = 6; o.a + o.b + o.c + o['b']",
        "15",
    ),
    ("var o = {}; o.none", "undefined"),
    ("var i = 1; i++ + i++ + ++i + i-- + --i", "13"),
    ("c = 3; c", "3"),
    // 分岐と繰り返し
    ("if (0) { 'a' } else if (1) { 'b' } else { 'c' }", "b"),
    (
        "var s = 0; for (var i = 0; i < 5; i++) { if (i == 1) continue; if (i == 4) break; s += i; } s",
        "5",
    ),
    (
        "var s = 0, i = 0; for (;;) { if (i++ > 3) break; s += i } s",
        "10",
    ),
    (
        "var i; var s = ''; for (i = 0; i < 3; i++) s += i; s",
        "012",
    ),
    ("var n = 0; while (n < 3) n++; n", "3"),
    ("var n = 9; do { n++ } while (n < 5); n", "10"),
    (
        "var r = 1; try { r = missing.thing; } catch (e) { r = 'caught' } r",
        "caught",
    ),
    ("var r = 1; try { r = 2 } catch { r = 3 } r", "2"),
    (
        "var r = 1; try { r = missing } catch (e) { r = 'caught' } r + typeof missing",
        "caughtundefined",
    ),
    ("{ var inside = 4 } inside", "4"),
    ("; ; 1 // 注\n/* 注 */", "1"),
    // 関数
    ("function f(a, b) { return a - b } f(5, 3)", "2"),
    ("f(4); function f(a) { return a * 2 }", "8"),
    ("function f(a) { return a + 1 } f(1)", "2"),
    ("function f(a) { return b } var b = 7; f()", "7"),
    (
        "function f() { if (1) { return g() } function g() { return 'in' } } f()",
        "in",
    ),
    ("function f() { } f()", "undefined"),
    ("function f() { return; } f()", "undefined"),
    (
        "function f(n) { return n < 2 ? n : f(n - 1) + f(n - 2) } f(10)",
        "55",
    ),
    (
        "function f() { for (var i = 0; ; i++) { if (i > 2) { return i } } } f()",
        "3",
    ),
    ("var f = function (a) { return a * a }; f(3)", "9"),
    ("var f = function named(a) { return a }; f(3)", "3"),
    ("var f = (a, b) => a + b; f(1, 2)", "3"),
    ("var f = a => { return a + 'z' }; f('a')", "az"),
    ("var f = () => 5; f()", "5"),
    // 配列
    ("[1, [2, 3], 4]", "1,2,3,4"),
    ("[1, 2, 3].length + [].length", "3"),
    ("var a = [1, 2]; a.push(3, 4) + a.length", "8"),
    ("[1, 2, 3][1]", "2"),
    ("[1, 2, 3][5]", "undefined"),
    ("[1, 2, 3][-1]", "undefined"),
    ("var a = [[1, 2], [3, 4]]; a[1][0]", "3"),
    ("[1, 2, 3].join('-') + [4, 5].join()", "1-2-34,5"),
    ("[1, 2, 3, 4].slice(1, -1)", "2,3"),
    ("[1, 2, 3, 4].slice(-2)", "3,4"),
    ("[1].concat([2, 3], 4)", "1,2,3,4"),
    ("[1, 2, 3].reverse()", "3,2,1"),
    ("[5, 6].indexOf(6) + [5, 6].indexOf(7)", "0"),
    (
        "[[5, 6, 5].indexOf(5, 1), [5, 6].indexOf(5, -1), [5].indexOf('5')]",
        "2,-1,-1",
    ),
    ("[1, undefined, 2].join('-')", "1--2"),
    ("[1, 2, 3].map(function (v, i) { return v * i })", "0,2,6"),
    ("[1, 2, 3].filter(v => v % 2 == 1)", "1,3"),
    ("[1, 2, 3].reduce((a, b) => a + b)", "6"),
    ("[1, 2, 3].reduce((a, b) => a + b, 10)", "16"),
    ("var s = 0; [1, 2].forEach(function (v) { s += v }); s", "3"),
    // 文字列
    ("'abc'.length + 'abc'[1] + 'abc'.charAt(2)", "3bc"),
    ("'abc'.charAt(9) + 'abc'[9]", "undefined"),
    ("'Ab'.toUpperCase() + 'Ab'.toLowerCase()", "ABab"),
    ("'  a '.trim() + 'b'.toString()", "ab"),
    ("'A'.charCodeAt(0)", "65"),
    ("'A'.charCodeAt(5)", "NaN"),
    ("'abcdef'.substr(1, 2) + 'abcdef'.substr(-2)", "bcef"),
    ("'abcdef'.substring(4, 1) + 'abcdef'.substring(4)", "bcdef"),
    ("'abcdef'.slice(1, 3) + 'abcdef'.slice(-1)", "bcf"),
    ("'abcabc'.indexOf('c') + 'abc'.indexOf('z')", "1"),
    (
        "['abcabc'.indexOf('c', 3), 'abc'.indexOf('a', 1), 'あいあ'.indexOf('あ', 1), 'ab'.indexOf('b', 9)]",
        "5,-1,2,-1",
    ),
    // 負の番号は、関数によって意味が違う
    (
        "['abc'.charAt(-1), 'abc'.charCodeAt(-1), 'abc'.substring(-1, 2), 'abc'.substring(2, -1), 'abc'.substr(1, -1)]",
        ",NaN,ab,ab,",
    ),
    (
        "['abc'.slice(-2, -1), 'abc'.substr(-9, 2), 'abc'.substring(1, 99), 'abc'[-1]]",
        "b,ab,bc,",
    ),
    ("'abc'.includes('bc')", "true"),
    ("'aXbX'.replace('X', '-')", "a-bX"),
    ("'a,b'.split(',').length + 'ab'.split('').join('.')", "2a.b"),
    ("'7'.padStart(3, '0') + '7'.padStart(3)", "007  7"),
    // 数
    (
        "(1.005).toFixed(1) + (2).toFixed(2) + (3.7).toFixed()",
        "1.02.004",
    ),
    (
        "[(2.5).toFixed(0), (0.5).toFixed(), (1.5).toFixed(), (-2.5).toFixed(), (1.125).toFixed(2), (1.005).toFixed(2)]",
        "3,1,2,-3,1.13,1.00",
    ),
    (
        "[(-0).toFixed(1), (-0.01).toFixed(1), (1e21).toFixed(2), (NaN).toFixed(1), (-1 / 0).toFixed(1)]",
        "0.0,-0.0,1e+21,NaN,-Infinity",
    ),
    (
        "[(255).toString(16), (-5).toString(2), (0).toString(3), (35).toString(36), (12).toString(10)]",
        "ff,-101,0,z,12",
    ),
    (
        "[Number(' 7 '), Number('0x1F'), Number('1e3'), Number('-Infinity'), Number('inf'), Number('nan'), Number('1 2')]",
        "7,31,1000,-Infinity,NaN,NaN,NaN",
    ),
    (
        "[parseFloat('1e3x'), parseFloat('-2.5e-1'), parseFloat('3e'), parseFloat('4e+'), parseFloat('+.5'), parseFloat('5.')]",
        "1000,-0.25,3,4,0.5,5",
    ),
    (
        "[parseInt('1e3'), parseInt('12.9'), parseInt('08', 10), parseInt(7.9), parseInt('x')]",
        "1,12,8,7,NaN",
    ),
    ("(5).valueOf() + 1", "6"),
    ("(12).toString() + String(3) + String([1, 2])", "1231,2"),
    ("Number('12.5') + Number('') + Number(true)", "13.5"),
    ("Number('x')", "NaN"),
    (
        "parseFloat('3.5px') + parseInt('42.9abc') + parseInt('-7')",
        "38.5",
    ),
    ("parseFloat('px')", "NaN"),
    ("parseFloat('1.2.3')", "1.2"),
    ("Boolean(1) + '' + Boolean('')", "truefalse"),
    ("isNaN(NaN) + '' + isNaN(1)", "truefalse"),
    // Math
    (
        "Math.round(2.5) + Math.round(-2.5) + Math.floor(-1.5) + Math.ceil(1.2) + Math.trunc(-1.7)",
        "0",
    ),
    (
        "Math.abs(-3) + Math.sign(-2) + Math.sign(0) + Math.sign(5)",
        "3",
    ),
    (
        "Math.sqrt(16) + Math.cbrt(27) + Math.pow(2, 5) + Math.hypot(3, 4)",
        "44",
    ),
    ("Math.max(1, 5, 3) + Math.min(4, 2)", "7"),
    ("Math.max()", "-Infinity"),
    ("Math.min()", "Infinity"),
    (
        "Math.log(Math.E) + Math.log2(8) + Math.log10(1000) + Math.exp(0)",
        "8",
    ),
    (
        "Math.sin(0) + Math.cos(0) + Math.tan(0) + Math.asin(0) + Math.acos(1) + Math.atan(0)",
        "1",
    ),
    (
        "Math.sinh(0) + Math.cosh(0) + Math.tanh(0) + Math.atan2(0, 1)",
        "1",
    ),
    (
        "Math.PI.toFixed(4) + Math.SQRT2.toFixed(4) + Math.LN2.toFixed(4) + Math.LN10.toFixed(4)",
        "3.14161.41420.69312.3026",
    ),
    ("Math.random() >= 0 && Math.random() < 1", "true"),
];

#[test]
fn scripts_match_javascript() {
    all_match(SCRIPTS.iter().map(|(x, want)| match evaluated(x) {
        Ok(got) if got == *want => None,
        got => Some(format!("{x}: {got:?} ≠ {want:?}")),
    }));
}

/// After Effects の、配列の計算と、値を求める関数。
#[test]
fn vector_and_interpolation_functions() {
    let cases = [
        ("$bm_sum([1, 2], [3, 4, 5])", &[4., 6., 5.][..]),
        ("add([1, 2], 3)", &[4., 2.]),
        ("$bm_sub([5, 5], [1, 2])", &[4., 3.]),
        ("sub(5, 2)", &[3.]),
        ("$bm_mul([1, 2], 3)", &[3., 6.]),
        ("mul(3, [1, 2])", &[3., 6.]),
        ("$bm_div([4, 6], 2)", &[2., 3.]),
        ("div(9, 3)", &[3.]),
        ("$bm_mod(7, 4)", &[3.]),
        ("mod(9, 5)", &[4.]),
        ("$bm_neg([1, -2])", &[-1., 2.]),
        ("-[1, 2]", &[-1., -2.]),
        (
            "$bm_isInstanceOfArray([1]) - $bm_isInstanceOfArray(1)",
            &[1.],
        ),
        ("clamp(12, 0, 10)", &[10.]),
        ("clamp([-5, 5, 15], 10, 0)", &[0., 5., 10.]),
        ("linear(0.5, 10, 20)", &[15.]),
        ("linear(5, 0, 10, [0, 100], [10, 200])", &[5., 150.]),
        ("linear(20, 10, 0, 1, 2)", &[1.]),
        ("linear(5, 5, 5, 1, 2)", &[1.]),
        ("linear(6, 5, 5, 1, 2)", &[2.]),
        // 制御点が (0.33, 0) と (0.667, 1) なので、真ん中は 5 より少し進む
        ("ease(0.5, 0, 1, 0, 10)", &[5.017]),
        ("easeIn(0, 0, 1, 3, 10)", &[3.]),
        ("easeOut(1, 0, 1, 3, 10)", &[10.]),
        (
            "easeIn(0.5, 0, 1, 0, 1) < 0.5 && easeOut(0.5, 0, 1, 0, 1) > 0.5 ? 1 : 0",
            &[1.],
        ),
        ("length([3, 4])", &[5.]),
        ("length([1, 1], [4, 5])", &[5.]),
        ("normalize([3, 4])", &[0.6, 0.8]),
        ("dot([1, 2, 3], [4, 5, 6])", &[32.]),
        ("cross([1, 0, 0], [0, 1, 0])", &[0., 0., 1.]),
        ("lookAt([0, 0, 0], [0, 0, 10])", &[0., 0., 0.]),
        ("lookAt([0, 0, 0], [10, 0, 10])", &[0., 45., 0.]),
        ("lookAt([0, 0, 0], [0, -10, 10])", &[45., 0., 0.]),
        ("degreesToRadians(180) - Math.PI", &[0.]),
        ("radians_to_degrees(Math.PI)", &[180.]),
        ("timeToFrames(1.5)", &[15.]),
        ("framesToTime(5) + framesToTime(24, 24)", &[1.5]),
        ("rgbToHsl([1, 0, 0, 0.5])", &[0., 1., 0.5, 0.5]),
        ("hslToRgb([1 / 3, 1, 0.5, 1])", &[0., 1., 0., 1.]),
        (
            "hslToRgb(rgbToHsl([0.2, 0.4, 0.6, 1]))",
            &[0.2, 0.4, 0.6, 1.],
        ),
        ("hslToRgb(rgbToHsl([0.9, 0.7, 0.8]))", &[0.9, 0.7, 0.8, 1.]),
    ];
    all_match(cases.iter().map(|(x, want)| differs(x, 0., want)));
}

/// 時刻と、値そのものを読む項目。
#[test]
fn values_are_read_over_time() {
    let cases = [
        ("time", 5., 0.5),
        ("value + 1", 5., 51.),
        ("thisProperty + 0", 5., 50.),
        ("thisProperty.value", 5., 50.),
        ("valueAtTime(0.3)", 5., 30.),
        ("valueAtTime()", 5., 50.),
        ("velocity", 5., 100.),
        ("speed", 5., 100.),
        ("velocityAtTime(0.5)", 0., 100.),
        ("speedAtTime(0.5)", 0., 100.),
        ("numKeys", 0., 2.),
        ("key(2).value + key(2).time + key(1).index", 0., 102.),
        ("nearestKey(0.8).index + nearestKey(0.8).time", 0., 3.),
        ("smooth(0.4, 5)", 5., 50.),
        ("smooth(0.4, 1)", 5., 50.),
        // 前後 0.2 秒の 5 回の平均。キーフレームの前は、最初の値になる
        ("smooth()", 0., 6.),
        ("thisProperty.length", 5., 1.),
        ("thisLayer.transform.scale.length", 0., 3.),
        ("thisLayer.transform.scale.toString().length", 0., 11.),
        // 半分の時刻に寄せる
        ("posterizeTime(5); time", 5., 0.4),
        ("posterizeTime(0); time", 5., 0.5),
    ];
    all_match(
        cases
            .iter()
            .map(|(x, frame, want)| differs(x, *frame, &[*want])),
    );
}

/// `keys` で動く回転に付けた繰り返しの、`frame` での値。
fn looped(keys: &[(f64, f64)], x: &str, frame: f64) -> f64 {
    let mut file = file();
    let keys: Vec<Value> = keys
        .iter()
        .map(|(t, s)| json!({"t": t, "s": [s]}))
        .collect();
    file["layers"][0]["ks"]["r"] = json!({"a": 1, "k": keys});
    attach(&doc(file), 0, "r", x).unwrap().numbers(frame)[0]
}

#[test]
fn loops_continue_beyond_the_keys() {
    let after = [(0., 0.), (5., 0.), (10., 100.)];
    let line = [(0., 0.), (10., 100.)];
    let before = [(10., 0.), (20., 100.)];
    let cases = [
        (&line[..], "loopOut()", 15., 50.),
        (&line, "loopOut('cycle')", 4., 40.),
        (&line, "loop_out('cycle')", 15., 50.),
        (&line, "loopOut('pingpong')", 13., 70.),
        (&line, "loopOut('pingpong')", 23., 30.),
        (&line, "loopOut('offset')", 13., 130.),
        (&line, "loopOut('continue')", 13., 130.),
        (&after, "loopOut('cycle', 1)", 12., 40.),
        (&after, "loopOut('cycle', 9)", 17., 40.),
        (&line, "loopOutDuration('cycle', 0.5)", 12., 70.),
        (&line, "loopOutDuration('cycle')", 12., 20.),
        (&before, "loopIn()", 5., 50.),
        (&before, "loopIn('cycle')", 14., 40.),
        (&before, "loop_in('pingpong')", 3., 70.),
        (&before, "loopIn('offset')", 5., -50.),
        (&before, "loopIn('continue')", 5., -50.),
        (&before, "loopInDuration('cycle', 0.5)", 8., 30.),
        (&before, "loopInDuration('cycle')", 8., 80.),
    ];
    all_match(cases.iter().map(|(keys, x, frame, want)| {
        let got = looped(keys, x, *frame);
        ((got - want).abs() > 0.1).then(|| format!("{x}（フレーム {frame}）: {got} ≠ {want}"))
    }));
    // キーフレームのない値は、そのまま
    near("transform.opacity.loopOut()", 30., &[50.]);
}

/// 層と合成の項目。
#[test]
fn layers_and_compositions_are_reachable() {
    let cases = [
        ("thisComp.width + thisComp.height", 150.),
        ("thisComp.duration + thisComp.frameDuration", 2.1),
        (
            "thisComp.numLayers + thisComp.pixelAspect + thisComp.displayStartTime",
            6.,
        ),
        ("thisComp.name.length", 4.),
        (
            "comp('root').width + comp('part').width + comp('comp').height",
            200.,
        ),
        ("comp('part').numLayers", 2.),
        ("comp('part').layer('a').position[1]", 8.),
        ("comp('part').duration", 2.),
        (
            "index + thisLayer.index + thisComp.layer('child').index",
            4.,
        ),
        ("name.length + thisLayer.name.length", 8.),
        ("inPoint + outPoint + startTime", 2.5),
        (
            "thisComp.layer(2).width + thisComp.layer('child').height",
            45.,
        ),
        ("thisComp.layer('inner').width", 60.),
        ("thisComp.layer('main', 1).index", 2.),
        ("thisComp.layer(thisLayer, 2).index", 3.),
        ("thisComp.layer('child').parent.index", 1.),
        ("thisComp.layer('child').hasParent - hasParent", 1.),
        ("parent == undefined ? 1 : 0", 1.),
        (
            "(active ? 1 : 0) + (thisComp.layer('child').active ? 10 : 0)",
            1.,
        ),
        ("enabled - thisComp.layer('inner').enabled", 1.),
        ("thisComp.layer('inner').timeRemap", 0.5),
        (
            "thisComp.layer('inner').source.layer('a').transform.position[0]",
            7.,
        ),
        ("transform.position[1] + position[0] + anchorPoint[1]", 32.),
        (
            "transform.xPosition + transform.yPosition + transform.zPosition",
            30.,
        ),
        ("opacity + scale[0]", 250.),
        ("$bm_transform.scale[1]", 100.),
        ("transform('Opacity')", 50.),
        ("thisLayer('ADBE Transform Group')('ADBE Opacity')", 50.),
        ("thisComp.layer('child').transform.xPosition", 3.),
        ("thisComp.layer('child').transform.yPosition", 4.),
        ("thisComp.layer('child').transform.zPosition", 5.),
        ("thisComp.layer('child').transform.position[1]", 4.),
        (
            "thisComp.layer('deep').rotation + thisComp.layer('deep').zRotation",
            60.,
        ),
        (
            "thisComp.layer('deep').xRotation + thisComp.layer('deep').yRotation",
            30.,
        ),
        ("thisComp.layer('deep').orientation[2]", 3.),
        ("thisComp.layer('main') == thisLayer ? 1 : 0", 1.),
    ];
    all_match(cases.iter().map(|(x, want)| differs(x, 0., &[*want])));
    assert_eq!(string("thisComp.layer('words').text.sourceText"), "first");
    assert_eq!(
        string("thisComp.layer('words').text.sourceText.toUpperCase()"),
        "FIRST"
    );
    assert_eq!(
        string("thisComp.layer('words').text.sourceText.value + '!'"),
        "first!"
    );
    assert_eq!(string("thisComp.layer('words').text"), "first");
    near("thisComp.layer('words').text.sourceText.length", 9., &[6.]);
}

/// エフェクト、マスク、シェイプの項目。
#[test]
fn effects_masks_and_shapes_are_reachable() {
    let cases = [
        ("effect('slider')('value')", 42.),
        ("effect(1)(1)", 42.),
        (
            "effect('ADBE Slider Control')('ADBE Slider Control-0001')",
            42.,
        ),
        ("effect('slider').name.length", 6.),
        ("effect.numProperties", 2.),
        ("effect('picker')('layer').index", 2.),
        ("mask('cut').maskOpacity + mask(1).maskExpansion", 68.),
        ("mask('cut').maskPath.points()[1][0]", 7.),
        ("content('group').content('box').size[0]", 20.),
        ("content('group')('Contents')('box').position[1]", 5.),
        ("content(1).content(1).roundness", 3.),
        ("content('group')('box').name.length", 3.),
        (
            "content('group').content('round').size[1] + content('group').content('round').position[0]",
            7.,
        ),
        (
            "content('group').content('star').points + content('group').content('star').rotation",
            20.,
        ),
        (
            "content('group').content('star').outerRadius + content('group').content('star').innerRadius",
            12.,
        ),
        (
            "content('group').content('star').outerRoundness + content('group').content('star').innerRoundness",
            30.,
        ),
        ("content('group').content('star').position[1]", 4.),
        (
            "content('group').content('fill').color[1] + content('group').content('fill').opacity",
            80.5,
        ),
        (
            "content('group').content('line').strokeWidth + content('group').content('line').opacity",
            72.,
        ),
        (
            "content('group').content('shade').startPoint[0] + content('group').content('shade').endPoint[1]",
            10.,
        ),
        (
            "content('group').transform.rotation + content('group').transform.opacity",
            120.,
        ),
        (
            "content('group').transform.skew + content('group').transform.skewAxis",
            23.,
        ),
        ("content('group').transform.anchorPoint[0]", 1.),
        (
            "content('trim').start + content('trim').end + content('trim').offset",
            145.,
        ),
        ("content('corner').radius + content('pucker').amount", 27.),
        ("content('copy').copies + content('copy').offset", 3.),
        (
            "content('copy').transform.startOpacity + content('copy').transform.endOpacity",
            140.,
        ),
        ("content.numProperties", 5.),
        ("content('group').content('path').path.points().length", 3.),
        (
            "content('group').content('path').path.outTangents()[0][1]",
            2.,
        ),
        (
            "content('group').content('path').path.inTangents()[1][0]",
            1.,
        ),
        (
            "content('group').content('path').path.isClosed() - content('group').content('keyed').path.isClosed()",
            1.,
        ),
        (
            "content('group').content('keyed').path.points(0.5)[0][0]",
            5.,
        ),
        ("content('group').content('keyed').path.numKeys", 2.),
        ("content('group').content('keyed').path.key(2).time", 1.),
        (
            "content('group').content('keyed').path.nearestKey(0.9).index",
            2.,
        ),
    ];
    all_match(cases.iter().map(|(x, want)| differs(x, 0., &[*want])));
}

/// 層の座標と合成の座標の変換。位置 (10, 20)、中心 (1, 2)、拡大率 (200, 100) の層で確かめる。
#[test]
fn coordinates_convert_between_layers_and_the_composition() {
    let cases = [
        ("toComp([1, 2])", &[10., 20.][..]),
        ("toComp([2, 2])", &[12., 20.]),
        ("toWorld([2, 3, 0])", &[12., 21., 0.]),
        ("fromComp([12, 21])", &[2., 3.]),
        ("fromWorld(toWorld([4, 5]))", &[4., 5.]),
        ("fromCompToSurface([10, 20])", &[1., 2.]),
        // 親の変形も掛かる。親の中での位置は (3, 4)
        ("thisComp.layer('child').toComp([0, 0])", &[14., 22.]),
        ("thisComp.layer('child').fromComp([14, 22])", &[0., 0.]),
        // 1 秒後には、親の回転が 100 度になっている
        ("length(toComp([2, 2], 1), position)", &[2.]),
        ("thisComp.layer('inner').toComp([1, 0])", &[0., 1.]),
    ];
    all_match(cases.iter().map(|(x, want)| differs(x, 0., want)));
}

#[test]
fn source_rects_measure_the_contents() {
    for (x, want) in [
        (
            "var r = thisComp.layer('child').sourceRectAtTime(); [r.left, r.top, r.width, r.height]",
            [0., 0., 30., 15.],
        ),
        (
            "var r = thisComp.layer('inner').sourceRectAtTime(0); [r.left, r.top, r.width, r.height]",
            [0., 0., 60., 40.],
        ),
    ] {
        near(x, 0., &want);
    }
    let mut file = file();
    file["layers"][0]["shapes"] = json!([{"ty": "rc", "p": {"k": [10, 5]}, "s": {"k": [20, 10]}}]);
    file["chars"] = json!([{"ch": "A", "fFamily": "F", "style": "", "w": 60, "data": {"shapes": [
        {"ty": "rc", "p": {"k": [25, -40]}, "s": {"k": [50, 80]}}]}}]);
    file["layers"][3]["t"]["d"]["k"] = json!([{"t": 0, "s": {"t": "AA", "f": "F", "s": 10}}]);
    let doc = doc(file);
    let scope = Scope {
        comp: None,
        layer: 0,
    };
    let fonts = Fonts::read(Cx { doc: &doc, scope }, &|_| None).unwrap();
    doc.fonts.set(Arc::new(fonts)).unwrap();
    for (layer, want) in [("main", [0., 0., 20., 10.]), ("words", [0., -8., 11., 8.])] {
        let x = format!(
            "var r = thisComp.layer('{layer}').sourceRectAtTime(); [r.left, r.top, r.width, r.height]"
        );
        let got = attach(&doc, 0, "r", &x).unwrap().numbers(0.);
        assert!(
            got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3),
            "{layer}: {got:?}"
        );
    }
}

/// パスに付けた式の、`frame` での形。
fn path(x: &str, frame: f64) -> std::result::Result<Shape, Error> {
    let doc = doc(file());
    let scope = Scope {
        comp: None,
        layer: 0,
    };
    let v = &doc.json["layers"][0]["shapes"][0]["it"][4]["ks"];
    let expr = Expr::path(Cx { doc: &doc, scope }, v, x, ShapeProp::raw(v).unwrap())?;
    Ok(expr.shape(frame))
}

#[test]
fn paths_can_be_built_and_borrowed() {
    let first = |x: &str, frame: f64| path(x, frame).unwrap().v[0];
    assert_eq!(first("content('group').content('path').path", 0.), [0., 0.]);
    assert_eq!(first("thisProperty", 5.), [5., 0.]);
    assert_eq!(first("value", 5.), [5., 0.]);
    assert_eq!(first("valueAtTime(0.2)", 5.), [2., 0.]);
    assert_eq!(
        first(
            "content('group').content('keyed').path.valueAtTime(0.2)",
            5.
        ),
        [2., 0.]
    );
    assert_eq!(first("loopOut()", 15.), [5., 0.]);
    assert_eq!(first("mask('cut').maskPath", 0.), [0., 0.]);
    let made = path("createPath([[1, 2], [3, 4]], [[5, 6]], [], false)", 0.).unwrap();
    assert_eq!(
        (made.v, made.i, made.o),
        (
            vec![[1., 2.], [3., 4.]],
            vec![[5., 6.], [0., 0.]],
            vec![[0., 0.], [0., 0.]]
        )
    );
    assert!(!made.closed && path("createPath([[0, 0]])", 0.).unwrap().closed);
    assert!(path("createPath(1)", 0.).unwrap().v.is_empty());
    assert!(path("1", 0.).is_err());
}

/// 乱数は、同じフレームでは同じ値になり、フレームと値ごとに変わる。
#[test]
fn random_values_change_by_frame_but_not_by_run() {
    let all = |x: &str| -> Vec<Vec<f64>> { (0..8).map(|n| numbers(x, f64::from(n))).collect() };
    let changes = |x: &str| all(x).windows(2).all(|w| w[0] != w[1]);
    assert!(changes("random()") && changes("seedRandom(3); random()") && changes("gaussRandom()"));
    assert_eq!(all("random()"), all("random()"));
    assert_ne!(
        all("seedRandom(1); random()"),
        all("seedRandom(2); random()")
    );
    // 2 つ目の引数が真なら、時刻によらない
    let still = all("seedRandom(3, true); [random(), random()]");
    assert!(
        still.windows(2).all(|w| w[0] == w[1]) && still[0][0] != still[0][1],
        "{still:?}"
    );
    // 時刻を粗くすると、その間は変わらない
    let coarse = all("posterizeTime(5); random()");
    assert!(
        coarse[0] == coarse[1] && coarse[1] != coarse[2],
        "{coarse:?}"
    );
    let within = |x: &str, low: f64, high: f64| {
        assert!(
            all(x).iter().flatten().all(|v| (low..=high).contains(v)),
            "{x}: {:?}",
            all(x)
        );
    };
    within("random(5)", 0., 5.);
    within("random(5, 6)", 5., 6.);
    within("random([1, 1], [2, 2])", 1., 2.);
    within("noise(time) + noise([time, 3])", -2., 2.);
    assert_eq!(numbers("random([1, 2, 3])", 0.).len(), 3);
}

/// 揺れはなめらかに続き、振れ幅を超えない。種を決めても、値ごとに揺れ方は変わる。
#[test]
fn wiggles_are_smooth_and_independent() {
    for x in [
        "wiggle(1, 40)",
        "seedRandom(3); wiggle(1, 40)",
        "seedRandom(3, true); wiggle(1, 40)",
    ] {
        let base = |n: i32| f64::from(n.min(10)) * 10.;
        let sway: Vec<f64> = (0..20)
            .map(|n| numbers(x, f64::from(n))[0] - base(n))
            .collect();
        assert!(sway.iter().all(|v| v.abs() <= 40.), "{x}: {sway:?}");
        // 1 秒に 1 回の揺れの、0.1 秒の間の動き
        assert!(
            sway.windows(2).all(|w| (w[0] - w[1]).abs() < 15.),
            "{x}: {sway:?}"
        );
        assert!(
            sway.windows(2).any(|w| (w[0] - w[1]).abs() > 1.),
            "{x}: {sway:?}"
        );
    }
    let mut file = file();
    file["layers"][0]["ks"]["o"]["x"] = "wiggle(1, 40)".into();
    file["layers"][0]["ks"]["r"] = json!({"k": 50, "x": "wiggle(1, 40)"});
    let doc = doc(file);
    let of = |key: &str| attach(&doc, 0, key, "wiggle(1, 40)").unwrap().numbers(7.);
    assert_ne!(of("o"), of("r"));
    // ほかの値から読んでも、同じ揺れになる
    let read = attach(&doc, 4, "p", "[thisComp.layer(1).opacity, 0]");
    assert_eq!(read.map(|e| e.numbers(7.)[0]).ok(), Some(of("o")[0]));
    let wander = numbers("temporalWiggle(1, 1)", 5.);
    assert!(wander == numbers("temporalWiggle(1, 1)", 5.) && (0. ..=100.).contains(&wander[0]));
    near("wiggle(1, 0, 3, 0.5, 0.2)", 5., &[50.]);
}

/// 互いを参照する値は、書き出したときの値で読む。
#[test]
fn circular_references_read_the_exported_value() {
    let mut file = file();
    file["layers"][0]["ks"]["o"]["x"] = "thisComp.layer(1).rotation + 1".into();
    file["layers"][0]["ks"]["r"] = json!({"k": 10, "x": "opacity + 5"});
    let doc = doc(file);
    assert_eq!(
        attach(&doc, 0, "r", "opacity + 5").unwrap().numbers(0.),
        [16.]
    );
}

/// 結果の成分が足りなければ、書き出したときの値で補う。
#[test]
fn short_results_are_filled_from_the_exported_value() {
    let doc = doc(file());
    assert_eq!(
        attach(&doc, 0, "p", "[7]").unwrap().numbers(0.),
        [7., 20., 0.]
    );
    assert_eq!(
        attach(&doc, 0, "p", "7").unwrap().numbers(0.),
        [7., 20., 0.]
    );
}

/// 読み込みの試しでは見つからない失敗は、そのフレームだけ、書き出したときの値になる。
#[test]
fn a_failure_during_playback_falls_back_to_the_exported_value() {
    let x = "timeToFrames(time) == 3 ? missing : 7";
    assert_eq!(numbers(x, 2.), [7.]);
    assert_eq!(numbers(x, 3.), [30.]);
    assert_eq!(numbers("time < 0.3 || time > 0.3 ? 7 : missing", 3.), [30.]);
    let broken = "Math.round(time * 10) == 3 ? 1 : createPath([[9, 9]])";
    assert_eq!(path(broken, 2.).unwrap().v[0], [9., 9.]);
    assert_eq!(path(broken, 3.).unwrap().v[0], [3., 0.]);
}

/// 計算できない式は、理由を付けて断る。
#[test]
fn impossible_expressions_are_refused() {
    let cases = [
        ("missing", "名前 missing"),
        ("missing()", "名前 missing"),
        ("Math.nothing(1)", "関数 Math.nothing"),
        ("(5).nothing()", "関数 nothing"),
        ("'a'.nothing()", "関数 nothing"),
        ("[1].nothing()", "関数 nothing"),
        ("(true).nothing()", "関数 nothing"),
        ("undefined.x", "ない値の項目 x"),
        ("0 / 0", "数にならない結果"),
        ("'text'", "数にならない結果"),
        ("thisComp.layer('none').index", "参照する層がない"),
        ("thisComp.layer(1, 9).index", "参照する層がない"),
        ("thisComp.nothing", "項目 nothing"),
        ("comp('none').width", "参照する合成「none」がない"),
        ("thisLayer.nothing()", "層の関数 nothing"),
        ("thisLayer.timeRemap", "層に timeRemap がない"),
        ("thisLayer.source", "層に source がない"),
        (
            "thisComp.layer('child').content('a')",
            "層に content がない",
        ),
        (
            "thisComp.layer('deep').sourceRectAtTime().width",
            "この種類の層の sourceRectAtTime",
        ),
        ("transform.nothing", "変形の項目 nothing"),
        ("content('none')", "参照する項目「none」がない"),
        ("content(99)", "参照する項目がない"),
        (
            "content('group').content('box').nothing",
            "シェイプの項目 nothing",
        ),
        ("mask('cut').nothing", "マスクの項目 nothing"),
        ("effect('slider').nothing", "項目 nothing"),
        ("mask('cut').maskPath.nothing()", "パスの関数 nothing"),
        (
            "mask('cut').maskPath.key(1).time",
            "参照するキーフレームがない",
        ),
        ("mask('cut').maskPath + 1", "数でない値の計算"),
        ("key(9).time", "参照するキーフレームがない"),
        ("(1)(2)", "呼び出せない値"),
        ("var a = 1; a.push(2)", "配列でないものへの追加"),
        ("var a = 1; a[0] = 2", "配列でないものへの代入"),
        ("var a = []; a[-1] = 2", "配列の外への代入"),
        ("var a = [[1]]; a[0][0] = 2", "入れ子の配列への代入"),
        ("var a = 1; a.b = 2", "オブジェクトでないものへの代入"),
        ("var a = {b: {}}; a.b.c = 2", "入れ子のオブジェクトへの代入"),
        ("true[0]", "配列でないものの成分"),
        ("'' + {}", "文字列にならない値"),
        ("sourceRectAtTime.x", "数でない値の計算"),
        ("Math", "数でない値の計算"),
        ("(0.5).toString(2)", "10 進でない文字列"),
        ("(5).toString(1)", "10 進でない文字列"),
        ("parseInt('10', 2)", "10 進でない parseInt"),
        ("'a,b'.split(',', 1).length", "引数が 1 つでない split"),
        ("class A {}", "構文 class"),
        ("switch (1) {}", "構文 switch"),
        ("new Date()", "構文 new"),
        ("try {} finally {}", "finally"),
        ("do {} 1", "do に while がない"),
        ("1 = 2", "代入できない式"),
        ("1 2", "文の区切りがない"),
        ("(1", "「)」がない"),
        ("{ 1", "「}」がない"),
        ("var 1", "名前がない"),
        ("1 +", "途中で終わっている"),
        ("1 + *", "ここに書けない「*」"),
        ("({1: 2})", "読めないオブジェクト"),
        ("1.2.3", "読めない数"),
        ("'abc", "閉じていない文字列"),
        ("'abc\\", "閉じていない文字列"),
        ("'\\uZZZZ'", "invalid digit"),
        ("'\\u{FFFFFF}'", "読めない文字の番号"),
        ("/* abc", "閉じていないコメント"),
        ("あ§", "読めない文字「§」"),
    ];
    all_match(cases.iter().map(|(x, why)| {
        let got = refused(x);
        (!got.contains(why)).then(|| format!("{x}: {got} に「{why}」がない"))
    }));
}

/// どれだけ計算しても終わらない式と、メモリやスタックを使い切る式は、断る。
#[test]
fn endless_and_growing_expressions_are_refused() {
    for (x, why) in [
        ("while (true) {}".into(), "計算が長すぎる"),
        ("for (;;) {}".into(), "計算が長すぎる"),
        (
            "try { while (true) {} } catch (e) { 1 }".into(),
            "計算が長すぎる",
        ),
        (
            "function f() { return f(); } f()".into(),
            "入れ子が深すぎる",
        ),
        (
            "function f() { return [1].map(f)[0]; } f()".into(),
            "入れ子が深すぎる",
        ),
        // 倍々に増える値
        (
            "var a = [1]; for (;;) { a = [a, a]; }".into(),
            "配列が長すぎる",
        ),
        (
            "var a = [1]; for (;;) { a = a.concat(a); }".into(),
            "配列が長すぎる",
        ),
        (
            "var a = 'ab'; for (;;) { a = a + a; }".into(),
            "文字列が長すぎる",
        ),
        (
            "var a = 'xx'; for (;;) { a = a.replace('x', a); }".into(),
            "文字列が長すぎる",
        ),
        // 1 段ずつ深くなる値
        (
            "var a = [1]; for (;;) { a = [a]; }".into(),
            "配列の入れ子が深すぎる",
        ),
        (
            "var a = {}; for (;;) { a = {b: a}; }".into(),
            "配列の入れ子が深すぎる",
        ),
        (
            "var a = [1]; for (;;) { a = a.b; }".into(),
            "配列の入れ子が深すぎる",
        ),
        (
            "var a = [1]; for (;;) { a[0] = a; }".into(),
            "配列の入れ子が深すぎる",
        ),
        // 大きい値を作り続ける
        (
            "for (;;) { var a = []; a[99999] = 1; }".into(),
            "計算が長すぎる",
        ),
        (
            "var s = 'a'.padStart(90000); var a = []; for (;;) { a.push(s); }".into(),
            "計算が長すぎる",
        ),
        (
            "var s = 'a'.padStart(90000); var a = []; a[50] = 1; a.join(s)".into(),
            "文字列が長すぎる",
        ),
        ("var a = []; a[100000] = 1".into(), "配列の外への代入"),
        (
            "var a = []; for (;;) { a.push(1); }".into(),
            "計算が長すぎる",
        ),
        // 長い式と深い式
        (vec!["1"; 200_000].join("+"), "式が長すぎる"),
        (vec!["1"; 200_000].join(","), "式が長すぎる"),
        (format!("a{}", ".b".repeat(200_000)), "式が長すぎる"),
        (
            format!("{}1{}", "(".repeat(5_000), ")".repeat(5_000)),
            "入れ子が深すぎる",
        ),
        (vec!["1"; 1_900].join("+"), "入れ子が深すぎる"),
        // 層を何度も調べる
        ("for (;;) { sourceRectAtTime(); }".into(), "計算が長すぎる"),
    ] {
        let short: String = x.chars().take(60).collect();
        let got = refused(&x);
        assert!(got.contains(why), "{short}: {got} に「{why}」がない");
    }
}

/// 上限は、ふつうの式を断らない。
#[test]
fn ordinary_loads_are_accepted() {
    // 1,000 個の配列を作って、足し合わせる
    let sum = "var a = []; for (var i = 0; i < 1000; i++) { a.push(i); }
        var s = 0; for (var i = 0; i < a.length; i++) { s += a[i]; } s";
    near(sum, 0., &[499_500.]);
    // 離れた文の長さは、足し合わせない
    let long = format!("var a = 0;\n{}a", "a = a + 1 + 1 + 1;\n".repeat(2_000));
    near(&long, 0., &[6_000.]);
    near(
        &format!("[{}].length", vec!["-1"; 5_000].join(",")),
        0.,
        &[5_000.],
    );
}

/// 前の層を、少し遅れて追う層の列。
fn chain(count: usize, x: &str) -> std::result::Result<Vec<f64>, Error> {
    let layers: Vec<Value> = (1..=count)
        .map(|n| match n {
            1 => json!({"ty": 3, "ind": 1, "ks": {"p": {"a": 1, "k": [{"t": 0, "s": [0, 0]}, {"t": 100, "s": [100, 0]}]}}}),
            _ => json!({"ty": 3, "ind": n, "ks": {"p": {"k": [0, 0], "x": x}}}),
        })
        .collect();
    let doc = doc(json!({"w": 10, "h": 10, "fr": 10, "ip": 99, "op": 100, "layers": layers}));
    Ok(attach(&doc, count - 1, "p", x)?.numbers(99.))
}

#[test]
fn long_chains_of_followers_are_evaluated() {
    let delayed = "thisComp.layer(index - 1).transform.position.valueAtTime(time - 0.1)";
    let got = chain(80, delayed).unwrap();
    assert!((got[0] - 20.).abs() < 1e-3, "{got:?}");
    // 計算の量は、層の数に比例する（1 段ごとに倍になると、計算の上限を超える）
    let summed = "thisComp.layer(index - 1).transform.position + [1, 0]";
    let got = chain(60, summed).unwrap();
    assert!((got[0] - 158.).abs() < 1e-3, "{got:?}");
    assert!(matches!(chain(1_000, delayed), Err(Error::Unsupported(_))));
}

/// 文字列とパスの式も、再生中に失敗したフレームでは、書き出したときの値になる。
#[test]
fn strings_and_paths_fall_back_too() {
    let doc = doc(file());
    let scope = Scope {
        comp: None,
        layer: 0,
    };
    let x = "timeToFrames(time) == 3 ? missing : 'now ' + value";
    let expr = Expr::text(Cx { doc: &doc, scope }, &doc.json["nm"], x, "base".into()).unwrap();
    assert_eq!(
        (expr.string(2.), expr.string(3.)),
        ("now base".into(), "base".into())
    );
    assert_eq!(evaluated("thisProperty.length").unwrap(), "4");
}

/// ほかのパスを読むときは、そのパスに付いた式も評価する。
#[test]
fn paths_are_read_through_their_expressions() {
    let mut file = file();
    file["layers"][0]["shapes"][0]["it"][3]["ks"]["x"] = "createPath([[time * 10, 1]])".into();
    let doc = doc(file);
    let scope = Scope {
        comp: None,
        layer: 0,
    };
    let v = &doc.json["layers"][0]["shapes"][0]["it"][4]["ks"];
    let x = "content('group').content('path').path";
    let expr = Expr::path(Cx { doc: &doc, scope }, v, x, ShapeProp::raw(v).unwrap()).unwrap();
    assert_eq!(expr.shape(5.).v, [[5., 1.]]);
}

/// 添字、名前、真偽の、値の種類ごとの読み方。
#[test]
fn values_convert_between_kinds() {
    let cases = [
        // 値を写した変数への代入は、元の値を変えない
        (
            "var p = transform.position; p[0] = 99; p[0] + transform.position[0]",
            109.,
        ),
        ("rotation[0] - rotation", 0.),
        ("5[0] + (5[1] == undefined ? 1 : 0)", 6.),
        ("[7] * 1 + [] * 1", 7.),
        ("transform.opacity ? 1 : 2", 1.),
        ("transform.opacity && 3", 3.),
        ("undefined * 1 == undefined * 1 ? 1 : 0", 0.),
        ("thisComp.layer('inner').height", 40.),
        (
            "'text' == thisComp.layer('words').text.sourceText ? 1 : 0",
            0.,
        ),
    ];
    all_match(cases.iter().map(|(x, want)| differs(x, 0., &[*want])));
    let refusals = [
        (
            "thisComp.layer('words').text.sourceText.nothing()",
            "関数 nothing",
        ),
        ("mask('cut').maskPath.x.y", "数でない値の計算"),
        ("var f = 1; f() = 2", "代入できない式"),
    ];
    all_match(refusals.iter().map(|(x, why)| {
        let got = refused(x);
        (!got.contains(why)).then(|| format!("{x}: {got} に「{why}」がない"))
    }));
}

/// 使えない機能は、層の始まり、真ん中、最後のフレームのどれで使っていても、読み込むときに断る。
#[test]
fn unsupported_features_are_found_at_three_frames() {
    let used_at = |frame: i64| {
        let x = format!("timeToFrames(time) == {frame} ? missing : 1");
        attach(&doc(file()), 0, "r", &x).is_err()
    };
    // 層は 0 から 20 まで
    assert_eq!([0, 10, 19].map(used_at), [true; 3]);
    assert_eq!([5, 20, 21].map(used_at), [false; 3]);
}
