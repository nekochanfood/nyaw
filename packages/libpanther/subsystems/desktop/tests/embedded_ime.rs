//! ホストの fcitx5 が内蔵コンポジターのアプリの IME として働くことを、各言語のキーボードと IME の実際の使い方で確認する
//! スモークテスト。読みを入力し、変換し、文節や候補を選び直して確定する流れを繰り返し、アプリに入った文字列を比較する。
//!
//! fcitx5（`PANTHER_SMOKE_IME` の入力メソッドを入れたもの）を動かし、`XKB_DEFAULT_LAYOUT` をその言語の配列にして実行
//! する（`LANGUAGES`）。IME は選んだ候補を学習して次からの順を変えるので、学習したデータを消してから、1回の実行で
//! 1つのアプリ（`PANTHER_SMOKE_APP`、既定は `foot`）を確認する。端末（`foot`）では入力したコマンドの出力を、エディター
//! （GTK、Qt、Firefox）ではコピーした文字列（ホストの表示サーバーが必要）を確認する。`PANTHER_SMOKE_SCENARIOS`
//! （名前の一部、カンマ区切り）で場合を絞れ、`PANTHER_SMOKE_SHOTS` のディレクトリーには、変換中のアプリと変換候補ウィンドウの
//! 画像を残す。Firefox は強制終了が続くと起動時に確認画面を出すので、`MOZ_DISABLE_AUTO_SAFE_MODE=1` を付ける。
//! `cargo test -p desktop --test embedded_ime -- --ignored --nocapture`
#![cfg(target_os = "linux")]

mod common;

use std::{
    thread,
    time::{Duration, Instant},
};

use common::*;
use desktop::Stream;
use os::keyboard::Watcher;

/// 1つの使い方。`keys` は打つキー（[`steps`]）で、IME を入れた状態から始め、終わると IME を切る。
struct Scenario {
    name: &'static str,
    keys: &'static str,
    expected: &'static str,
}

struct Language {
    /// fcitx5 の入力メソッドの名前。
    im: &'static str,
    /// その言語のキーボードの配列。
    layout: &'static str,
    /// IME を入れたり切ったりするキー。
    toggle: &'static str,
    scenarios: &'static [Scenario],
}

const fn s(name: &'static str, keys: &'static str, expected: &'static str) -> Scenario {
    Scenario {
        name,
        keys,
        expected,
    }
}

/// 日本語（JIS 配列、Mozc）。半角/全角キーで入れ、ローマ字で読みを入力する。
const MOZC: &[Scenario] = &[
    s(
        "単語を変換して確定する",
        "nihongo<?><Space><Enter>",
        "日本語",
    ),
    s("変換キーで変換する", "nihongo<Henkan><Enter>", "日本語"),
    s(
        "次の読みを打つと前の変換が確定する",
        "watasiha<Space>gakuseidesu<Space><Enter>",
        "私は学生です",
    ),
    s(
        "変換と確定を繰り返す",
        "kyou<Space><Enter>ha<Enter>hare<Space><Enter>desu<Enter>.<Enter>",
        "今日は晴れです。",
    ),
    s(
        "複数の文節の文を変換する",
        "kyouhaharedesu<Space><Enter>",
        "今日は晴れです",
    ),
    s(
        "次の文節に移ってカタカナにする",
        "nihongonyuuryoku<Space><Right><F7><Enter>",
        "日本語ニュウリョク",
    ),
    // かえる の候補は「変える 帰る 買える カエル …」の順。2回目の変換で候補ウィンドウが出て、2つ目を選んだ状態になる。
    s(
        "候補の窓から矢印で選ぶ",
        "kaeru<Space><Space><?><Down><Enter>",
        "買える",
    ),
    s(
        "候補の窓から番号で選ぶ",
        "kaeru<Space><Space><?>4<Enter>",
        "カエル",
    ),
    s(
        "読みを BackSpace で直す",
        "nihongp<BS>o<Space><Enter>",
        "日本語",
    ),
    s(
        "変換を Esc で読みに戻す",
        "nihongo<Space><Esc><Enter>",
        "にほんご",
    ),
    s(
        "入力を Esc で取り消す",
        "nihongo<Esc>eigo<Space><Enter>",
        "英語",
    ),
    s(
        "読みの中のカーソルを戻して直す",
        "nihogo<Left>nn<Space><Enter>",
        "日本語",
    ),
    s(
        "F キーで文字の種類を変える",
        "tesuto<F7><Enter>tesuto<F8><Enter>tesuto<F9><Enter>tesuto<F10><Enter>",
        "テストﾃｽﾄｔｅｓｕｔｏtesuto",
    ),
    s("長音と句読点", "ko-hi-<F7><Enter>,.<Enter>", "コーヒー、。"),
    s(
        "IME の切り替えを挟む",
        "nihongo<Space><Enter><Zenkaku>abc<Zenkaku>eigo<Space><Enter>",
        "日本語abc英語",
    ),
    s(
        "同じ文を何度も入力する",
        "watasiha<Space>gakuseidesu<Space><Enter>watasiha<Space>gakuseidesu<Space><Enter>watasiha<Space>gakuseidesu<Space><Enter>",
        "私は学生です私は学生です私は学生です",
    ),
    // 選んだ区切りと候補は学習され、次からの最初の候補になるので、最後に置く。
    s(
        "文節を縮めて区切り直す",
        "nihongo<Space><S-Left><F7><Enter>",
        "ニホン語",
    ),
];

/// 中国語（US 配列、ピンイン）。Ctrl+Space で入れる。候補は横に並び、数字で選び、上下の矢印でページを送り、
/// 左右の矢印で選ぶ候補を動かす。選んだ候補は学習されるので、候補を選ぶ場合は、ほかで使わない読みにする。
const PINYIN: &[Scenario] = &[
    s("単語を選ぶ", "nihao<?><Space>", "你好"),
    s("続けて入力する", "nihao<Space>pengyou<Space>", "你好朋友"),
    s("文を入力する", "womenshizhongguoren<Space>", "我们是中国人"),
    s(
        "繰り返し入力する",
        "jintian<Space>tianqi<Space>henhao<Space>.",
        "今天天气很好。",
    ),
    s("読みを BackSpace で直す", "nihaop<BS><Space>", "你好"),
    s("入力を Esc で取り消す", "nihao<Esc>shijie<Space>", "世界"),
    s("Enter で英字のまま確定する", "nihao<Enter>", "nihao"),
    s("句読点", "nihao<Space>,.", "你好，。"),
    s(
        "読みの中のカーソルを戻して直す",
        "nhao<Left><Left><Left>i<End><Space>",
        "你好",
    ),
    s(
        "IME の切り替えを挟む",
        "nihao<Space><C-Space>abc<C-Space>pengyou<Space>",
        "你好abc朋友",
    ),
    // 候補は「吗 ma 马 …」の順（変換候補ウィンドウの画像で確認した）。
    s("番号で候補を選ぶ", "ma<?>3", "马"),
    s("候補のページを送って選ぶ", "yi<?><Down><?>1", "宜"),
    // 候補は「他 ta 她 …」の順。Tab で選ぶ候補を次へ動かす（左右の矢印は読みの中のカーソルを動かす）。
    s("Tab で候補を移って選ぶ", "ta<?><Tab><Tab><Space>", "她"),
    s(
        "一部を選んで残りを続ける",
        "xiexielaoshi<?>2<Space>",
        "谢谢老师",
    ),
];

/// 中国語（台湾の配列、注音。chewing）。Ctrl+Space で入れる。読みは確定するまで変換中の文字列に溜まり、
/// 下の矢印でカーソルの位置の字の候補を出す。選んだ候補は学習されるので、候補を選ぶ場合は最後に置く。
const CHEWING: &[Scenario] = &[
    s("単語を確定する", "5j/ jp6<Enter>", "中文"),
    s("続けて入力する", "5j/ jp6<Enter>su3cl3<Enter>", "中文你好"),
    s("語として変換される", "w96j0 <Enter>", "台灣"),
    s("BackSpace で字を消す", "5j/ jp6<BS><Enter>", "中"),
    s("読みの途中で BackSpace で直す", "5j<BS>j/ <Enter>", "中"),
    s("Esc で取り消す", "5j/ <Esc>jp6<Enter>", "文"),
    s(
        "IME の切り替えを挟む",
        "5j/ jp6<Enter><C-Space>abc<C-Space>su3cl3<Enter>",
        "中文abc你好",
    ),
    // ㄓㄨㄥ の候補は「中 鐘 終 …」、ㄨㄣˊ は「文 聞 紋 …」の順。
    s("候補を選ぶ", "5j/ <Down><?>2<Enter>", "鐘"),
    s(
        "カーソルを戻して選び直す",
        "jp6su3<Left><Left><Down><?>3<Enter>",
        "紋你",
    ),
];

/// 韓国語（韓国の配列、2ボル式）。한/영 キーで入れる。IME を切ると、組み立て中の音節も確定する。
const HANGUL: &[Scenario] = &[
    s("単語を入力する", "gksrmf", "한글"),
    s("空白を挟んで続ける", "dkssudgktpdy tprP", "안녕하세요 세계"),
    s("繰り返し入力する", "gksrmf rmfwk dlqfur", "한글 글자 입력"),
    s("二重の終声", "ekfr", "닭"),
    s("BackSpace で字母を消す", "ekfr<BS>", "달"),
    s("濃音（Shift）", "Tkf Ehr", "쌀 똑"),
    s("終声が次の音節へ移る", "gksrmfl", "한그리"),
    s("漢字に変換する", "gks<Hanja><?>1", "韓"),
    s(
        "IME の切り替えを挟む",
        "dkssud<Hangul>abc<Hangul>gks",
        "안녕abc한",
    ),
];

const LANGUAGES: &[Language] = &[
    Language {
        im: "mozc",
        layout: "jp",
        toggle: "<Zenkaku>",
        scenarios: MOZC,
    },
    Language {
        im: "pinyin",
        layout: "us",
        toggle: "<C-Space>",
        scenarios: PINYIN,
    },
    Language {
        im: "chewing",
        layout: "tw",
        toggle: "<C-Space>",
        scenarios: CHEWING,
    },
    Language {
        im: "hangul",
        layout: "kr",
        toggle: "<Hangul>",
        scenarios: HANGUL,
    },
];

/// 入力手順の1つ。
#[derive(Debug, PartialEq)]
enum Step {
    /// 修飾キーを押したままキーを押す（evdev のキーコード）。
    Key(Vec<u16>, u16),
    /// 変換候補ウィンドウが出るのを待つ。
    Candidates,
}

/// キーの書き方を手順にする。文字は US 配列の位置のキー（大文字は Shift と一緒に）。`<名前>` は名前のキーで、
/// `C-`（Ctrl）と `S-`（Shift）を前に付けられる。`<?>` は変換候補ウィンドウが出るのを待つ。
fn steps(keys: &str) -> Vec<Step> {
    let mut out = Vec::new();
    let mut rest = keys;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            let end = rest.find('>').expect("a closing >");
            let mut name = &rest[1..end];
            rest = &rest[end + 1..];
            if name == "?" {
                out.push(Step::Candidates);
                continue;
            }
            let mut held = Vec::new();
            loop {
                if let Some(n) = name.strip_prefix("C-") {
                    held.push(CTRL);
                    name = n;
                } else if let Some(n) = name.strip_prefix("S-") {
                    held.push(SHIFT);
                    name = n;
                } else {
                    break;
                }
            }
            let code = match name {
                "Space" => 57,
                "Enter" => ENTER,
                "BS" => 14,
                "Esc" => 1,
                "Tab" => 15,
                "Left" => 105,
                "Right" => 106,
                "Up" => 103,
                "Down" => 108,
                "Home" => 102,
                "End" => 107,
                "PgUp" => 104,
                "PgDn" => 109,
                "F6" => 64,
                "F7" => 65,
                "F8" => 66,
                "F9" => 67,
                "F10" => 68,
                // JIS の変換・無変換・半角/全角、韓国の한/영・漢字。
                "Henkan" => 92,
                "Muhenkan" => 94,
                "Zenkaku" => 41,
                "Hangul" => 122,
                "Hanja" => 123,
                other => panic!("unknown key <{other}>"),
            };
            out.push(Step::Key(held, code));
            continue;
        }
        rest = &rest[c.len_utf8()..];
        let held = if c.is_ascii_uppercase() {
            vec![SHIFT]
        } else {
            vec![]
        };
        let code = match c.to_ascii_lowercase() {
            'a' => 30,
            'b' => 48,
            'c' => 46,
            'd' => 32,
            'e' => 18,
            'f' => 33,
            'g' => 34,
            'h' => 35,
            'i' => 23,
            'j' => 36,
            'k' => 37,
            'l' => 38,
            'm' => 50,
            'n' => 49,
            'o' => 24,
            'p' => 25,
            'q' => 16,
            'r' => 19,
            's' => 31,
            't' => 20,
            'u' => 22,
            'v' => 47,
            'w' => 17,
            'x' => 45,
            'y' => 21,
            'z' => 44,
            '1'..='9' => c as u16 - '1' as u16 + 2,
            '0' => 11,
            '-' => 12,
            '=' => 13,
            ';' => 39,
            ',' => 51,
            '.' => 52,
            '/' => 53,
            ' ' => 57,
            other => panic!("no key for {other:?}"),
        };
        out.push(Step::Key(held, code));
    }
    out
}

#[test]
fn keys_are_written_as_characters_and_names() {
    assert_eq!(
        steps("aZ1<Space><C-Space><S-Left><?>"),
        [
            Step::Key(vec![], 30),
            Step::Key(vec![SHIFT], 44),
            Step::Key(vec![], 2),
            Step::Key(vec![], 57),
            Step::Key(vec![CTRL], 57),
            Step::Key(vec![SHIFT], 105),
            Step::Candidates,
        ]
    );
}

/// `PANTHER_SMOKE_SHOTS` のディレクトリーがあれば、画像を PNG で残す（目視で確認するため）。
fn shot(name: &str, width: u32, height: u32, rgba: &[u8]) {
    let Some(dir) = std::env::var_os("PANTHER_SMOKE_SHOTS") else {
        return;
    };
    let path = std::path::Path::new(&dir).join(format!("{}.png", name.replace(['/', ' '], "_")));
    let _ = image::save_buffer(path, rgba, width, height, image::ExtendedColorType::Rgba8);
}

/// 届いている最新の画像（無ければ、次に届くまで少し待つ）。
fn latest_frame(stream: &Stream) -> Option<(u32, u32, Vec<u8>)> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut latest = None;
    while Instant::now() < deadline {
        match stream.poll() {
            Some(update) => {
                if let Some(frame) = update.frame
                    && let desktop::Pixels::Rgba(rgba) = &frame.pixels
                {
                    latest = Some((frame.width, frame.height, rgba.clone()));
                }
            }
            None if latest.is_some() => break,
            None => thread::sleep(Duration::from_millis(20)),
        }
    }
    latest
}

/// アプリに入った文字列を取り出す方法。
#[derive(PartialEq)]
enum Readback {
    /// 端末で `echo '…' > ファイル` を実行させ、ファイルを読む。
    Terminal,
    /// 全選択してコピーし、ホストのクリップボードを読む。
    Clipboard,
}

/// 打ち終えたアプリの欄から文字列を取り出し、`expected` になるのを待つ。ならなければ最後の値を返す。
fn read_back(
    keyboard: &Watcher,
    stream: &Stream,
    readback: &Readback,
    marker: &std::path::Path,
    expected: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut seen = None;
    if *readback == Readback::Terminal {
        type_into(
            keyboard,
            stream,
            &format!("' > {} 2>&1", marker.display()),
            &[ENTER],
        );
    }
    loop {
        if seen.as_deref() == Some(expected) {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(format!("{seen:?}"));
        }
        thread::sleep(Duration::from_millis(200));
        seen = match readback {
            Readback::Terminal => std::fs::read_to_string(marker)
                .ok()
                .map(|t| t.trim_end_matches('\n').to_owned()),
            Readback::Clipboard => {
                press(keyboard, stream, &[CTRL], KEY_A);
                press(keyboard, stream, &[CTRL], KEY_C);
                thread::sleep(Duration::from_millis(200));
                host_clipboard()
            }
        };
    }
}

#[test]
#[ignore = "starts real apps with fcitx5"]
fn input_methods_are_used_as_on_the_desktop() {
    let Ok(im) = std::env::var("PANTHER_SMOKE_IME") else {
        eprintln!("skip: PANTHER_SMOKE_IME is not set");
        return;
    };
    let language = LANGUAGES
        .iter()
        .find(|l| l.im == im)
        .unwrap_or_else(|| panic!("no scenarios for {im}"));
    assert_eq!(
        std::env::var("XKB_DEFAULT_LAYOUT").as_deref(),
        Ok(language.layout),
        "run with the keyboard of the language"
    );
    let only: Vec<String> = std::env::var("PANTHER_SMOKE_SCENARIOS")
        .map(|s| s.split(',').map(str::to_owned).collect())
        .unwrap_or_default();
    let scenarios: Vec<&Scenario> = language
        .scenarios
        .iter()
        .filter(|s| only.is_empty() || only.iter().any(|o| s.name.contains(o.as_str())))
        .collect();
    let host = host_clipboard().is_some();
    let id = std::env::var("PANTHER_SMOKE_APP").unwrap_or_else(|_| "foot".into());
    let keyboard = desktop::os_keyboard();
    let toggle = steps(language.toggle);
    let marker = std::env::temp_dir().join(format!("test-ime-{}", std::process::id()));
    let mut failures = Vec::new();
    let id = id.as_str();
    let app = desktop::installed_app(id).unwrap_or_else(|| panic!("{id} is installed"));
    let readback = if id == "foot" || id == "xterm" {
        Readback::Terminal
    } else {
        assert!(host, "{id} needs the host clipboard");
        Readback::Clipboard
    };
    let known = windows();
    launch(&app, &known);
    // 起動直後に最初のウィンドウを閉じて別のウィンドウを開くアプリ（Firefox で起きた）があるので、安定して
    // から最後に開いたウィンドウを使う。
    thread::sleep(Duration::from_secs(3));
    let source = windows()
        .into_iter()
        .rfind(|s| s.owned_by(&app) && !known.iter().any(|k| k.same_target(s)))
        .unwrap_or_else(|| panic!("{id} has a window"));
    let stream = Stream::start(source).unwrap();
    next_frame(&stream, &format!("the first frame of {id}"));
    for scenario in &scenarios {
        // IME を切った状態で欄を空にし、端末ではコマンドを打ち始める。
        type_into(&keyboard, &stream, "", &[]);
        match (&readback, id) {
            (Readback::Terminal, _) => {
                let _ = std::fs::remove_file(&marker);
                type_into(&keyboard, &stream, "echo '", &[]);
            }
            // ブラウザーはアドレスバーに打つ（Ctrl+L で全選択され、打つと置き換わる）。
            (Readback::Clipboard, "firefox" | "chromium") => {
                press(&keyboard, &stream, &[CTRL], KEY_L)
            }
            (Readback::Clipboard, _) => {
                press(&keyboard, &stream, &[CTRL], KEY_A);
                press(&keyboard, &stream, &[], 14);
            }
        }
        // 欄にフォーカスが移ってから、アプリが文字入力欄を有効にして IME がキーを受け取るまで待つ（Firefox は
        // Ctrl+L の後に有効にし直すので、すぐに IME を入れるキーを押すと、そのキーはアプリに届いてしまう）。
        thread::sleep(Duration::from_millis(500));
        let mut result = Ok(());
        for step in toggle.iter().chain(&steps(scenario.keys)).chain(&toggle) {
            match step {
                Step::Key(held, code) => press(&keyboard, &stream, held, *code),
                Step::Candidates => {
                    let deadline = Instant::now() + Duration::from_secs(10);
                    while stream.popups().is_empty() {
                        if Instant::now() > deadline {
                            result = Err("no candidate window".to_owned());
                            break;
                        }
                        thread::sleep(Duration::from_millis(20));
                    }
                    // 変換候補ウィンドウが描画完了するのを待って、画像を残す。
                    thread::sleep(Duration::from_millis(300));
                    if let Some((w, h, rgba)) = latest_frame(&stream) {
                        shot(
                            &format!("{im}-{id}-{}-converting", scenario.name),
                            w,
                            h,
                            &rgba,
                        );
                    }
                    for (i, popup) in stream.popups().iter().enumerate() {
                        shot(
                            &format!("{im}-{id}-{}-popup{i}", scenario.name),
                            popup.image.width,
                            popup.image.height,
                            &popup.image.rgba,
                        );
                    }
                }
            }
            // 人のキー入力より速い間隔で入力する。30ms では、IME を切って入力した文字（キーで届く）と変換した文字列
            // （文字入力欄に届く）の順が、Firefox で入れ替わることがあった（コンポジターは届いた順にアプリへ送る）。
            thread::sleep(Duration::from_millis(60));
        }
        thread::sleep(Duration::from_millis(300));
        if let Some((w, h, rgba)) = latest_frame(&stream) {
            shot(&format!("{im}-{id}-{}", scenario.name), w, h, &rgba);
        }
        let result = result
            .and_then(|()| read_back(&keyboard, &stream, &readback, &marker, scenario.expected));
        match result {
            Ok(()) => eprintln!("ok   {im} / {id} / {}", scenario.name),
            Err(seen) => {
                eprintln!(
                    "FAIL {im} / {id} / {}: {seen} instead of {:?}",
                    scenario.name, scenario.expected
                );
                failures.push(format!("{id} / {}", scenario.name));
            }
        }
    }
    kill(id);
    let _ = std::fs::remove_file(&marker);
    assert!(failures.is_empty(), "{im}: {failures:#?}");
}
