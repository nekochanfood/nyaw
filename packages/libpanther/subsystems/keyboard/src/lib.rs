//! xkeyboard-config に基づくキー配列・文字マッピング・トグル状態。OS への入力送信先は UI が決定する。
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    thread,
};

use kbvm::{
    Components, Keycode, Keysym, ModifierMask,
    lookup::LookupTable,
    state_machine::{Direction, State, StateMachine},
    xkb::{
        Context, Keymap,
        diagnostic::{Diagnostic, DiagnosticKind, Severity},
        rmlvo::Group,
    },
};

pub mod geometry;
mod legend;
pub use geometry::{KeyShape, KeyboardType, Keycap};
pub use legend::{KeyIcon, Latch, Legend, Script, hiragana};

/// 6 角形の Enter の右端を伸ばせる上限（1u。[`Keyboard::stretch`]）。設定の上限（`preferences::ENTER_STRETCH_MAX`）と同じ。
pub const MAX_STRETCH: f32 = 1.;

include!(concat!(env!("OUT_DIR"), "/data.rs"));

/// プロセスで共有する配列データベース（最初の呼び出しで読み込む）。読み込みは XKB の数百ファイルのディスク I/O を伴い、
/// キーボードの初回表示時に始めるとディスク負荷が高い間はキーのないカードが数秒間表示されるため、起動時に [`preload`] で始めておく。
pub fn shared() -> &'static Result<Database, String> {
    DATABASE.get_or_init(|| Database::load().map_err(|e| e.to_string()))
}

static DATABASE: OnceLock<Result<Database, String>> = OnceLock::new();

/// 読み込み終えた [`shared`]。読み込みを待たないので、UI スレッドから呼べる。読み込む前と、読み込みに失敗したときは `None`。
pub fn loaded() -> Option<&'static Database> {
    DATABASE.get()?.as_ref().ok()
}

/// [`shared`] の読み込みを別スレッドで始める（UI の起動時に呼ぶ）。
pub fn preload() {
    thread::spawn(|| {
        shared();
    });
}

fn check_diagnostics(diagnostics: Vec<Diagnostic>) -> Result<(), String> {
    let errors: Vec<_> = diagnostics
        .into_iter()
        .filter(|d| {
            d.kind().severity() == Severity::Error || d.kind() == DiagnosticKind::FileNotFound
        })
        .map(|d| d.with_code().to_string())
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

fn compile(context: &Context, layout: &Layout, model: &str) -> Result<Keymap, String> {
    let mut diagnostics = Vec::new();
    let keymap = context.keymap_from_names(
        &mut diagnostics,
        Some("evdev"),
        Some(model),
        Some(&[Group {
            layout: &layout.name,
            variant: &layout.variant,
        }]),
        Some(&[]),
    );
    // 機種固有の追加キーは pc 配列に存在しない場合があるため、XKB と同様にその定義のみ除外する。
    diagnostics.retain(|d| d.kind() != DiagnosticKind::UnknownKey);
    check_diagnostics(diagnostics)?;
    if keymap.keys().next().is_none() {
        return Err(format!(
            "Cannot compile XKB layout: {}/{}",
            layout.name, layout.variant
        ));
    }
    Ok(keymap)
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Layout {
    pub name: String,
    pub variant: String,
    pub description: String,
    /// この配列で書く言語（XKB の一覧の ISO 639-3 のコード。主な言語が先頭）。[`Layout::new`] で作ったものは空。
    pub languages: Vec<String>,
}

impl Layout {
    pub fn new(name: &str, variant: &str) -> Self {
        Self {
            name: name.into(),
            variant: variant.into(),
            description: format!("{name} ({variant})"),
            languages: Vec::new(),
        }
    }

    /// かなを直に入力する配列（`jp(kana)` と、それを取り込む `jp(mac)`）。刻印は主をかな、補助を英字にする。
    pub fn kana_input(&self) -> bool {
        self.name == "jp" && matches!(self.variant.as_str(), "kana" | "mac")
    }

    pub fn model(&self) -> &'static str {
        match self.name.as_str() {
            "jp" => "jp106",
            "kr" => "kr106",
            "us" => "pc104",
            _ => "pc105",
        }
    }
}

/// 初回の展開とコンパイルは呼び出し側のワーカースレッド上で実行する。
pub struct Database {
    context: Context,
    physical_keys: BTreeMap<String, Keycode>,
    compose: Arc<kbvm::xkb::compose::ComposeTable>,
    pub layouts: Vec<Layout>,
}

impl Database {
    pub fn load() -> io::Result<Self> {
        static ROOT: OnceLock<Result<PathBuf, String>> = OnceLock::new();
        let root = ROOT
            .get_or_init(|| Self::unpack().map_err(|e| e.to_string()))
            .as_ref()
            .map_err(|e| io::Error::other(e.clone()))?;
        Self::at(root.clone())
    }

    fn unpack() -> io::Result<PathBuf> {
        let root = os::config_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("xkeyboard-config-2.48");
        for (name, bytes) in DATA {
            let path = root.join(name);
            if fs::read(&path).is_ok_and(|old| old == *bytes) {
                continue;
            }
            fs::create_dir_all(path.parent().unwrap())?;
            // 別のプロセス（同時に起動したアプリやテスト）が書きかけのファイルを読まないよう、別名に書いてから置き換える。
            let partial = Self::write_partial(&path, bytes)?;
            if let Err(error) = fs::rename(&partial, &path) {
                let _ = fs::remove_file(&partial);
                // 置き換えられなくても（Windows で読み中など）、別のプロセスが同じ内容を書き終えていればよい。
                if !fs::read(&path).is_ok_and(|now| now == *bytes) {
                    return Err(error);
                }
            }
        }
        Ok(root)
    }

    /// `path` と同じディレクトリに、まだ無い名前の別名のファイルを作って `bytes` を書き、その名前を返す。PID が同じ
    /// 別のプロセス（別の PID 名前空間から同じ設定ディレクトリを使う場合）とも同じファイルを共有しないよう、作るときに
    /// 既にあれば別の名前で作り直す。書けなければ、途中まで書いたファイルを消して元のエラーを返す。
    fn write_partial(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        Self::write_partial_at(path, bytes, nanos)
    }

    /// [`Self::write_partial`] の、名前に入れる時刻 `nanos` を決めた版。
    fn write_partial_at(path: &Path, bytes: &[u8], nanos: u32) -> io::Result<PathBuf> {
        let name = path.file_name().unwrap().to_string_lossy();
        for attempt in 0u32.. {
            let partial = path.with_file_name(format!(
                ".{name}.{}.{nanos}.{attempt}.partial",
                std::process::id()
            ));
            let mut file = match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&partial)
            {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => {
                    continue;
                }
                Err(error) => return Err(error),
            };
            return match file.write_all(bytes) {
                Ok(()) => Ok(partial),
                Err(error) => {
                    drop(file);
                    let _ = fs::remove_file(&partial);
                    Err(error)
                }
            };
        }
        unreachable!()
    }

    /// テスト用。同梱の配列データ（`data`）をそのまま読み、ユーザーの設定ディレクトリへ展開しない。
    #[cfg(any(test, feature = "test-support"))]
    pub fn bundled() -> io::Result<Self> {
        Self::at(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data"))
    }

    fn at(root: PathBuf) -> io::Result<Self> {
        let mut builder = Context::builder();
        builder.enable_default_includes(false);
        builder.enable_environment(false);
        builder.append_path(&root);
        builder.load_extra_rules(true);
        let context = builder.build();
        let mut diagnostics = Vec::new();
        let registry = context.registry(&mut diagnostics, "evdev");
        check_diagnostics(diagnostics).map_err(io::Error::other)?;
        let mut layouts = Vec::new();
        for entry in registry.layouts {
            // custom はユーザーが独自に symbols/custom を配置するための項目であり、配布元には配列定義がない。
            if entry.name == "custom" {
                continue;
            }
            layouts.push(Layout {
                name: entry.name.clone(),
                variant: String::new(),
                description: entry.description.unwrap_or_else(|| entry.name.clone()),
                languages: entry.languages.clone(),
            });
            layouts.extend(entry.variants.into_iter().map(|variant| {
                Layout {
                    name: entry.name.clone(),
                    // 言語を書いていない変種は、元の配列と同じ言語で使う。
                    languages: if variant.languages.is_empty() {
                        entry.languages.clone()
                    } else {
                        variant.languages
                    },
                    description: variant
                        .description
                        .unwrap_or_else(|| format!("{} ({})", entry.name, variant.name)),
                    variant: variant.name,
                }
            }));
        }
        layouts.sort_by(|a, b| a.description.cmp(&b.description));
        layouts.dedup_by(|a, b| a.name == b.name && a.variant == b.variant);
        if layouts.is_empty() {
            return Err(io::Error::other("empty XKB registry"));
        }
        let mut compose = context.compose_table_builder();
        compose.buffer(include_bytes!("../data/Compose"));
        let mut diagnostics = Vec::new();
        let compose = compose.build(&mut diagnostics);
        check_diagnostics(diagnostics).map_err(io::Error::other)?;
        let compose =
            Arc::new(compose.ok_or_else(|| io::Error::other("Cannot load Compose table"))?);
        let mut physical_keys = BTreeMap::new();
        for (layout, model) in [("us", "pc105"), ("jp", "jp106"), ("kr", "kr106")] {
            let keymap =
                compile(&context, &Layout::new(layout, ""), model).map_err(io::Error::other)?;
            physical_keys.extend(
                keymap
                    .keys()
                    .map(|key| (key.name().to_owned(), key.keycode())),
            );
        }
        // evdev の MENU は COMP の別名であり、コンパイル済み keymap には正規名のみ残る。
        if let Some(&code) = physical_keys.get("COMP") {
            physical_keys.insert("MENU".into(), code);
        }
        Ok(Self {
            context,
            physical_keys,
            layouts,
            compose,
        })
    }

    pub fn keyboard(&self, layout: &Layout) -> Result<Keyboard, String> {
        if !self
            .layouts
            .iter()
            .any(|l| l.name == layout.name && l.variant == layout.variant)
        {
            return Err(format!(
                "Unknown XKB layout: {}/{}",
                layout.name, layout.variant
            ));
        }
        let keymap = compile(&self.context, layout, layout.model())?;
        let source_keys: BTreeMap<_, _> = keymap
            .keys()
            .map(|k| (k.name().to_owned(), k.keycode()))
            .collect();
        let mut keys = self.physical_keys.clone();
        keys.extend(source_keys);
        let builder = keymap.to_builder();
        let lookup = builder.build_lookup_table();
        let script = self.script(layout, &lookup, &keys)?;
        let machine = builder.build_state_machine();
        let state = machine.create_state();
        Ok(Keyboard {
            layout: layout.clone(),
            lookup,
            machine,
            state,
            components: Components::default(),
            held: Vec::new(),
            held_as_caps: Vec::new(),
            shift_once: false,
            keys,
            compose: self.compose.clone(),
            compose_state: self.compose.create_state(),
            system_locks: (false, false),
            script,
            letters: "",
        })
    }

    /// 配列 `layout` に併記する文字体系（[`Script`]）。日本語の配列はかな（かな入力の配列は英字）、ラテン文字以外の
    /// 配列は US 配列の英字。
    fn script(
        &self,
        layout: &Layout,
        lookup: &LookupTable,
        keys: &BTreeMap<String, Keycode>,
    ) -> Result<Option<legend::ScriptTable>, String> {
        if layout.name == "kr" {
            let hangul = legend::LETTER_KEYS
                .iter()
                .zip(legend::HANGUL)
                .filter_map(|(name, jamo)| Some((keys.get(*name)?.to_evdev(), jamo)))
                .collect();
            return Ok(Some(legend::ScriptTable {
                table: None,
                hangul,
                script: Script::Hangul,
            }));
        }
        let (other, model, script) = if layout.name == "jp" {
            if layout.kana_input() {
                (Layout::new("jp", ""), "jp106", Script::Latin)
            } else {
                (Layout::new("jp", "kana"), "jp106", Script::Kana)
            }
        } else if legend::non_latin(
            lookup,
            legend::LETTER_KEYS
                .iter()
                .filter_map(|name| keys.get(*name).copied()),
        ) {
            (Layout::new("us", ""), "pc105", Script::Latin)
        } else {
            return Ok(None);
        };
        Ok(Some(legend::ScriptTable {
            table: Some(
                compile(&self.context, &other, model)?
                    .to_builder()
                    .build_lookup_table(),
            ),
            hangul: BTreeMap::new(),
            script,
        }))
    }
}

/// 1 回のキー操作。物理キー番号は evdev（XKB の +8 を含まない）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stroke {
    pub code: u16,
    pub held: Vec<u16>,
    pub symbols: Vec<Keysym>,
    pub text: String,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
    pub shift: bool,
    pub composing: bool,
}

impl Stroke {
    pub fn shortcut(&self) -> bool {
        self.control || self.alt || self.super_key
    }
}

/// Caps Lock と Num Lock のキーの evdev のキーコード。
/// 押すたびに状態を切り替えるロックキーの記号（`Caps_Lock`・`Num_Lock`・`ISO_Level3_Lock` など）。押している間だけ効く
/// 修飾キーとは扱いを分ける。
fn is_lock(sym: Keysym) -> bool {
    sym.name()
        .is_some_and(|name| name.ends_with("_Lock") || name == "Eisu_toggle")
}

const CAPS_LOCK: u16 = 58;
const NUM_LOCK: u16 = 69;

pub struct Keyboard {
    pub layout: Layout,
    lookup: LookupTable,
    machine: StateMachine,
    state: State,
    components: Components,
    held: Vec<(Keycode, bool)>,
    /// 押した時点で `Caps_Lock` だった Shift（de(neo) の両 Shift）。押している間の役割は、この記録で決める。
    held_as_caps: Vec<Keycode>,
    shift_once: bool,
    keys: BTreeMap<String, Keycode>,
    compose: Arc<kbvm::xkb::compose::ComposeTable>,
    compose_state: kbvm::xkb::compose::State,
    system_locks: (bool, bool),
    script: Option<legend::ScriptTable>,
    letters: &'static str,
}

impl Keyboard {
    /// 打った字を受け取る変換エンジンが、その字から読む字母（`<打つ字>=<字母>` を空白で区切る）。配列が併記する
    /// 文字体系の代わりに併記する。空なら、配列のものを併記する。
    pub fn set_letters(&mut self, letters: &'static str) {
        self.letters = letters;
    }

    /// OS のロック（Caps Lock・Num Lock）が変わったとき、そのロックだけを OS に合わせる。
    pub fn sync_locks(&mut self, caps: bool, num: bool) {
        // 合わせるのは、OS で値が変わったロックだけ。OS の別の設定（配列や別のロック）が変わっただけで、仮想
        // キーボードで切り替えたロックを OS の値に戻さないため。打つかどうかは、前回の OS の値ではなく今のロックの
        // 状態と比べて決める。仮想キーボードで先にロックしていたキーを、OS が後から追い付いたときに打って解除しないため。
        let (was_caps, was_num) = self.system_locks;
        for (code, changed, mask, after, lock) in [
            (
                CAPS_LOCK,
                was_caps != caps,
                ModifierMask::LOCK,
                caps,
                "Caps_Lock",
            ),
            (
                NUM_LOCK,
                was_num != num,
                ModifierMask::MOD2,
                num,
                "Num_Lock",
            ),
        ] {
            let differs = |k: &Self| (k.components.mods_locked.0 & mask.0 != 0) != after;
            if changed && differs(self) {
                // JIS 配列のこのキーは英数で、Shift を押しているときだけ Caps Lock になる。今の状態でロックを
                // 切り替えないキーなら、Shift を押した状態で打つ。どちらでもロックにならない配列（Caps のキーが
                // 別の働きをする配列）では打たない。
                let plain = self.toggles(code, self.components.mods, lock);
                let shifted = !plain
                    && self.toggles(
                        code,
                        ModifierMask(self.components.mods.0 | ModifierMask::SHIFT.0),
                        lock,
                    );
                if !plain && !shifted {
                    continue;
                }
                let key = Keycode::from_evdev(u32::from(code));
                let shift = shifted.then(|| self.keys.get("LFSH").copied()).flatten();
                // 仮想キーボードで押したままのロックキーは、離してから打ち直す。押したまま打つと、ロックの解除は次に
                // 離すまで起きない。押した時点でロックしていたキーは離すだけで解除されるので、離した後のロックが
                // OS と同じなら打たない。
                if let Some(index) = self.held.iter().position(|(k, _)| *k == key) {
                    self.held.remove(index);
                    self.event(key, Direction::Up);
                    if !differs(self) {
                        continue;
                    }
                }
                if let Some(shift) = shift {
                    self.event(shift, Direction::Down);
                }
                self.event(key, Direction::Down);
                self.event(key, Direction::Up);
                if let Some(shift) = shift {
                    self.event(shift, Direction::Up);
                }
            }
        }
        self.system_locks = (caps, num);
    }

    /// OS のロックに、前回の OS の値によらず今のロックの状態を合わせる（OS の配列に従い直すとき。それまでに仮想キーボードで
    /// 切り替えたロックも OS に戻す）。
    pub fn adopt_locks(&mut self, caps: bool, num: bool) {
        self.system_locks = (!caps, !num);
        self.sync_locks(caps, num);
    }

    /// 修飾キーの状態 `mods` でキー `code` を打つと、ロックキー `lock`（`Caps_Lock` など）として働くか。
    fn toggles(&self, code: u16, mods: ModifierMask, lock: &str) -> bool {
        self.lookup
            .lookup(
                self.components.group,
                mods,
                Keycode::from_evdev(u32::from(code)),
            )
            .into_iter()
            .any(|s| s.keysym().name() == Some(lock))
    }
    pub fn code(&self, name: &str) -> Option<u16> {
        self.keys.get(name).map(|k| k.to_evdev() as u16)
    }

    /// 種類（`kind`）のキーの並び。Enter が 6 角形（ISO / JIS）なら、右端を `stretch`（1u）だけ伸ばす
    /// （[`Keyboard::stretch`]）。
    pub fn keycaps(&self, kind: KeyboardType, stretch: f32) -> Vec<Keycap> {
        geometry::keycaps(self, kind, stretch)
    }

    /// Enter が 6 角形（ISO / JIS の 2 段の Enter）か。
    pub fn stepped_enter(&self) -> bool {
        geometry::stepped_enter(self)
    }

    /// 右端を伸ばす量（1u）。Enter が 6 角形のときだけ `stretch` を 0〜[`MAX_STRETCH`] に収めた値（数でない値は 0）、
    /// 長方形の Enter（ANSI）では 0。伸ばすと Enter の右側と、同じ右端に並ぶキー（Backspace・右 Shift・右 Ctrl）が
    /// 伸び、その右のキー（矢印・ナビゲーション・テンキー）はその分右へずれる。
    pub fn stretch(&self, stretch: f32) -> f32 {
        if self.stepped_enter() && stretch.is_finite() {
            stretch.clamp(0., MAX_STRETCH)
        } else {
            0.
        }
    }

    /// 種類（`kind`）で右端を `stretch` 伸ばした、キーの並びの幅（1u）。
    pub fn width(&self, kind: KeyboardType, stretch: f32) -> f32 {
        kind.width() + self.stretch(stretch)
    }

    pub fn is_on(&self, code: u16) -> bool {
        self.held
            .iter()
            .any(|(k, _)| k.to_evdev() == u32::from(code))
    }

    /// 押している修飾キー（Caps Lock などのロックキーは除く）。マウスの操作に修飾を付けるときに OS で押す。
    /// ロックキーかは、キーの位置ではなく今の役割（記号）で見分ける（de(neo) の Caps Lock の位置は AltGr）。
    pub fn held_modifiers(&self) -> Vec<u16> {
        self.held
            .iter()
            .filter(|(key, _)| !self.held_as_caps.contains(key))
            .map(|(key, _)| key.to_evdev() as u16)
            .filter(|&code| {
                // Shift として押した Shift は、Shift 中の記号がロックキーでも付ける（de(neo) の左 Shift は `Caps_Lock`）。
                self.is_shift(code)
                    || self
                        .symbols(code)
                        .iter()
                        .any(|s| s.is_modifier() && !is_lock(*s))
            })
            .collect()
    }

    /// 押している修飾キー（[`Self::held_modifiers`]）を、キー以外の操作（クリックなど）と組み合わせた。離すときに
    /// キー単独のストロークを送らない。操作に付けないロックキーは、ふだんどおり離すときに送る。
    pub fn use_held(&mut self) {
        let used = self.held_modifiers();
        for (key, done) in &mut self.held {
            if used.contains(&(key.to_evdev() as u16)) {
                *done = true;
            }
        }
    }

    fn symbols(&self, code: u16) -> Vec<Keysym> {
        self.lookup
            .lookup(
                self.components.group,
                self.components.mods,
                Keycode::from_evdev(u32::from(code)),
            )
            .into_iter()
            .map(|s| s.keysym())
            .collect()
    }

    /// キーの名前（今の状態で入力される文字）。長い名前は、キーに収まるよう一般的な刻印の略称にする。
    pub fn label(&self, code: u16) -> String {
        self.symbols(code)
            .into_iter()
            .map(Self::symbol_label)
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(crate) fn symbol_label(sym: Keysym) -> String {
        match sym.name().unwrap_or("") {
            // 割り当ての無いキーは何も刻印しない。
            "VoidSymbol" | "NoSymbol" => String::new(),
            "space" => "Space".into(),
            "Tab" | "ISO_Left_Tab" => "Tab".into(),
            "Return" | "ISO_Enter" => "Enter".into(),
            "BackSpace" => "⌫".into(),
            "Shift_L" | "Shift_R" => "Shift".into(),
            "Control_L" | "Control_R" => "Ctrl".into(),
            "Super_L" | "Super_R" => "Super".into(),
            "Hyper_L" | "Hyper_R" => "Hyper".into(),
            "Meta_L" | "Meta_R" => "Meta".into(),
            "Alt_L" | "Alt_R" => "Alt".into(),
            "ISO_Level3_Shift" | "ISO_Level3_Latch" | "ISO_Level3_Lock" | "Mode_switch" => {
                "AltGr".into()
            }
            "ISO_Level5_Shift" | "ISO_Level5_Latch" | "ISO_Level5_Lock" => "Lv5".into(),
            "ISO_Group_Shift" | "ISO_Group_Latch" | "ISO_Group_Lock" | "ISO_Next_Group"
            | "ISO_Prev_Group" | "ISO_First_Group" | "ISO_Last_Group" => "Grp".into(),
            "Kana_Lock" | "Kana_Shift" => "かな".into(),
            // X サーバーの操作（画面モードの切り替えと入力の掴みの解除）。
            "XF86Prev_VMode" => "VM−".into(),
            "XF86Next_VMode" => "VM+".into(),
            "XF86Ungrab" | "XF86ClearGrab" => "Grab".into(),
            "Caps_Lock" => "Caps Lock".into(),
            "Shift_Lock" => "Lock".into(),
            "Num_Lock" => "NumLk".into(),
            "Scroll_Lock" => "ScrLk".into(),
            "Zenkaku_Hankaku" | "Kanji" => "Han/Zen".into(),
            "Muhenkan" => "無変換".into(),
            "Henkan_Mode" => "変換".into(),
            "Hiragana_Katakana" => "かな".into(),
            "Eisu_toggle" => "英数".into(),
            "Hangul" => "한/영".into(),
            "Hangul_Hanja" => "한자".into(),
            "Escape" => "Esc".into(),
            "Multi_key" => "Cmps".into(),
            "Print" => "PrtSc".into(),
            "Sys_Req" => "SysRq".into(),
            "Break" => "Brk".into(),
            "Insert" | "KP_Insert" => "Ins".into(),
            "Delete" | "KP_Delete" => "Del".into(),
            "KP_Home" => "Home".into(),
            "KP_End" => "End".into(),
            "Prior" | "Page_Up" | "KP_Prior" | "KP_Page_Up" => "PgUp".into(),
            "Next" | "Page_Down" | "KP_Next" | "KP_Page_Down" => "PgDn".into(),
            "KP_Begin" => "Clear".into(),
            "Left" | "KP_Left" => "←".into(),
            "Right" | "KP_Right" => "→".into(),
            "Up" | "KP_Up" => "↑".into(),
            "Down" | "KP_Down" => "↓".into(),
            "KP_Enter" => "Enter".into(),
            "KP_Divide" => "/".into(),
            "KP_Multiply" => "*".into(),
            "KP_Add" => "+".into(),
            "KP_Subtract" => "−".into(),
            // 点字の配列（braille）の点のキー。点の番号を刻印する。
            name if name.starts_with("braille_dot_") => {
                format!("Dot {}", name.trim_start_matches("braille_dot_"))
            }
            name => legend::glyph(sym).unwrap_or_else(|| {
                // 見えない字のうち、略号の無いもの（ふつうの空白など）は刻印しない。
                if sym.char().is_some_and(|c| !c.is_control()) {
                    return String::new();
                }
                name.trim_start_matches("KP_")
                    .trim_start_matches("XF86")
                    .replace('_', " ")
            }),
        }
    }

    pub fn symbol_name(&self, code: u16) -> Option<&'static str> {
        self.symbols(code).first().and_then(|s| s.name())
    }

    /// 修飾を除いた状態の記号の名前。Alt などで記号が変わるキー（jp の PrtSc は Alt と押すと `Execute`）も、
    /// キーの種類はこれで見分ける。
    pub(crate) fn base_symbol_name(&self, code: u16) -> Option<&'static str> {
        self.lookup
            .lookup(
                self.components.group,
                ModifierMask::NONE,
                Keycode::from_evdev(u32::from(code)),
            )
            .into_iter()
            .next()
            .and_then(|s| s.keysym().name())
    }

    /// Shift のキーか。Shift を押している間は別の記号になるキーもある（de(neo) の左 Shift は、Shift と押すと
    /// `Caps_Lock`）ため、Shift を除いた状態の記号で見分ける。押している Shift を離す・固定する判定がこれに従う。
    pub fn is_shift(&self, code: u16) -> bool {
        let mods = ModifierMask(self.components.mods.0 & !ModifierMask::SHIFT.0);
        self.lookup
            .lookup(
                self.components.group,
                mods,
                Keycode::from_evdev(u32::from(code)),
            )
            .into_iter()
            .next()
            .and_then(|s| s.keysym().name())
            .is_some_and(|name| matches!(name, "Shift_L" | "Shift_R"))
    }

    /// Caps Lock として押したまま保持している Shift か（de(neo) で、反対側の Shift を押した状態で押した Shift）。
    pub(crate) fn is_held_as_caps(&self, code: u16) -> bool {
        let key = Keycode::from_evdev(u32::from(code));
        self.held_as_caps.contains(&key) && self.held.iter().any(|(k, _)| *k == key)
    }

    /// 字を入れるキー（英字・数字・記号。テンキーの数字と演算子も含み、スペースは含まない）か。修飾なし・Shift・
    /// Num Lock のいずれかで見える字かデッドキー（de の `^` など）が出れば字のキーとする。
    pub fn is_character(&self, code: u16) -> bool {
        // スペースは字を出す配列もある（bt は修飾なしで U+0F0B）が、字のキーにしない。
        if self.code("SPCE") == Some(code) {
            return false;
        }
        let key = Keycode::from_evdev(u32::from(code));
        [ModifierMask::NONE, ModifierMask::SHIFT, ModifierMask::MOD2]
            .into_iter()
            .any(|mods| {
                self.lookup
                    .lookup(self.components.group, mods, key)
                    .into_iter()
                    .map(|s| s.keysym())
                    .any(|s| {
                        s.char()
                            .is_some_and(|c| !c.is_control() && !c.is_whitespace())
                            || s.name().is_some_and(|name| name.starts_with("dead_"))
                    })
            })
    }

    pub fn is_toggle(&self, code: u16) -> bool {
        self.symbols(code).iter().any(|s| {
            s.is_modifier() || matches!(s.name(), Some("Num_Lock" | "Scroll_Lock" | "Multi_key"))
        })
    }

    fn event(&mut self, code: Keycode, direction: Direction) {
        let mut events = Vec::new();
        self.machine
            .handle_key(&mut self.state, &mut events, code, direction);
        for event in events {
            self.components.apply_event(event);
        }
    }

    fn stroke(&mut self, code: u16) -> Stroke {
        let symbols = self.symbols(code);
        let mods = self.components.mods;
        let has = |mask: ModifierMask| mods.0 & mask.0 != 0;
        let mut stroke = Stroke {
            code,
            held: self
                .held
                .iter()
                .map(|(k, _)| k.to_evdev() as u16)
                .filter(|k| *k != code)
                .collect(),
            symbols,
            control: has(ModifierMask::CONTROL),
            alt: has(ModifierMask::MOD1),
            super_key: has(ModifierMask::MOD4),
            shift: has(ModifierMask::SHIFT),
            ..Stroke::default()
        };
        if !stroke.shortcut() {
            use kbvm::xkb::compose::FeedResult;
            for &symbol in &stroke.symbols {
                match self.compose.feed(&mut self.compose_state, symbol) {
                    Some(FeedResult::Pending) => stroke.composing = true,
                    Some(FeedResult::Composed { string, keysym }) => {
                        if let Some(text) = string {
                            stroke.text.push_str(text);
                        } else if let Some(c) = keysym.and_then(|s| s.char()) {
                            stroke.text.push(c);
                        }
                    }
                    Some(FeedResult::Aborted) => {}
                    None => {
                        if let Some(c) = symbol.char() {
                            stroke.text.push(c);
                        }
                    }
                }
            }
        }
        stroke
    }

    /// 修飾キーは組み合わせに使用する。Shift の単押しは次のキーのみに適用され、二度押しで固定される。
    /// 単独入力は on → off、組み合わせに使用した解除はストロークを生成しない。
    pub fn click(&mut self, code: u16) -> Option<Stroke> {
        let key = Keycode::from_evdev(u32::from(code));
        // 押していない反対側の Shift が今 `Caps_Lock` なら（de(neo) の両 Shift）、Shift の固定ではなく Caps Lock の
        // 操作として XKB に渡す。押している Shift の再押下は、押した時点の役割に従う（Shift として押したキーは、
        // 今 `Caps_Lock` でも固定の操作。Caps Lock として押したキーは、Caps Lock キーとして離す）。
        let caps = if self.held.iter().any(|(k, _)| *k == key) {
            self.held_as_caps.contains(&key)
        } else {
            self.symbols(code)
                .iter()
                .any(|s| s.name() == Some("Caps_Lock"))
        };
        let shift = self.is_shift(code) && !caps;
        // Shift として押している Shift があれば、単押し → 固定 → 解除と進める（Caps Lock として押した Shift は数えない）。
        if shift
            && self.held.iter().any(|(held, _)| {
                !self.held_as_caps.contains(held) && self.is_shift(held.to_evdev() as u16)
            })
        {
            if self.shift_once {
                self.shift_once = false;
            } else {
                self.release_toggles(true);
            }
            return None;
        }
        if let Some(index) = self.held.iter().position(|(k, _)| *k == key) {
            let (_, used) = self.held.remove(index);
            let stroke = (!used).then(|| self.stroke(code));
            let locks = self
                .symbols(code)
                .iter()
                .any(|s| matches!(s.name(), Some("Caps_Lock" | "Num_Lock" | "Scroll_Lock")));
            self.event(key, Direction::Up);
            if locks {
                self.event(key, Direction::Down);
                self.event(key, Direction::Up);
            }
            if stroke.is_some() {
                for (_, used) in &mut self.held {
                    *used = true;
                }
            }
            return stroke;
        }
        if self.is_toggle(code) {
            self.event(key, Direction::Down);
            self.held.push((key, false));
            self.held_as_caps.retain(|k| *k != key);
            if caps {
                self.held_as_caps.push(key);
            }
            if shift {
                self.shift_once = true;
            }
            None
        } else {
            let stroke = self.stroke(code);
            for (_, used) in &mut self.held {
                *used = true;
            }
            self.event(key, Direction::Down);
            self.event(key, Direction::Up);
            if stroke.shortcut() {
                self.release_toggles(false);
            } else if self.shift_once {
                self.release_toggles(true);
            }
            Some(stroke)
        }
    }

    fn release_toggles(&mut self, shift_only: bool) {
        let mut retained = Vec::new();
        for (key, used) in std::mem::take(&mut self.held) {
            let code = key.to_evdev() as u16;
            // Caps Lock として押した Shift（de(neo)）は、ほかのロックキーと同じく押したまま残す。
            let release = if self.held_as_caps.contains(&key) {
                false
            } else if shift_only {
                self.is_shift(code)
            } else {
                self.is_shift(code)
                    || !matches!(
                        self.symbol_name(code),
                        Some("Caps_Lock" | "Num_Lock" | "Scroll_Lock")
                    )
            };
            if release {
                self.event(key, Direction::Up);
            } else {
                retained.push((key, used));
            }
        }
        self.held = retained;
        self.shift_once = false;
    }

    pub fn reset(&mut self) {
        let locks = self.system_locks;
        self.state = self.machine.create_state();
        self.components = Components::default();
        self.held.clear();
        self.held_as_caps.clear();
        self.shift_once = false;
        self.compose_state = self.compose.create_state();
        self.system_locks = (false, false);
        self.sync_locks(locks.0, locks.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_partial_file_gets_its_own_name_even_when_one_is_already_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rules");
        // 同じ PID の別のプロセスが、同じ時刻の最初の名前に書きかけているファイルの代わり。
        let taken = path.with_file_name(format!(".rules.{}.7.0.partial", std::process::id()));
        fs::write(&taken, b"theirs").unwrap();
        let partial = Database::write_partial_at(&path, b"ours", 7).unwrap();
        assert_eq!(
            partial,
            path.with_file_name(format!(".rules.{}.7.1.partial", std::process::id()))
        );
        assert_eq!(fs::read(&taken).unwrap(), b"theirs");
        assert_eq!(fs::read(&partial).unwrap(), b"ours");
    }

    #[test]
    fn bundled_compose_loads_without_errors_and_keeps_rules_after_comments() {
        use kbvm::{
            syms,
            xkb::{compose::FeedResult, diagnostic::Severity},
        };
        let context = Context::builder().build();
        let mut builder = context.compose_table_builder();
        builder.buffer(include_bytes!("../data/Compose"));
        let mut diagnostics = Vec::new();
        let compose = builder.build(&mut diagnostics).unwrap();
        let errors: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.kind().severity() == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{errors:#?}");
        for (sequence, expected) in [
            (
                vec![syms::Multi_key, syms::minus, syms::period, syms::E],
                "Ė̄",
            ),
            (vec![syms::Multi_key, syms::v, syms::slash], "√"),
            (vec![syms::dead_grave, syms::ENG], "Ŋ̀"),
        ] {
            let mut state = compose.create_state();
            for symbol in &sequence[..sequence.len() - 1] {
                assert_eq!(compose.feed(&mut state, *symbol), Some(FeedResult::Pending));
            }
            assert!(
                matches!(compose.feed(&mut state, *sequence.last().unwrap()),
                Some(FeedResult::Composed { string: Some(text), .. }) if text == expected)
            );
        }
    }

    #[test]
    fn jis_conversion_keys_keep_their_evdev_codes_and_symbols() {
        let database = Database::bundled().unwrap();
        for variant in ["", "kana", "OADG109A"] {
            let mut diagnostics = Vec::new();
            database.context.keymap_from_names(
                &mut diagnostics,
                Some("evdev"),
                Some("jp106"),
                Some(&[Group {
                    layout: "jp",
                    variant,
                }]),
                Some(&[]),
            );
            check_diagnostics(diagnostics).unwrap();
            let mut keyboard = database.keyboard(&Layout::new("jp", variant)).unwrap();
            for (name, code, symbol) in [
                ("MUHE", 94, kbvm::syms::Muhenkan),
                ("HENK", 92, kbvm::syms::Henkan_Mode),
            ] {
                assert_eq!(keyboard.code(name), Some(code));
                for kind in KeyboardType::ALL {
                    assert!(
                        keyboard
                            .keycaps(kind, 0.)
                            .iter()
                            .any(|k| k.name == name && k.code == code)
                    );
                }
                assert_eq!(
                    keyboard.click(code).unwrap().symbols,
                    [symbol],
                    "jp/{variant}: {name}"
                );
            }
            keyboard.click(56);
            assert_eq!(
                keyboard.symbols(92),
                [kbvm::syms::Mode_switch],
                "jp/{variant}: Alt+Henkan"
            );
        }
    }

    #[test]
    fn character_keys_are_letters_digits_and_symbols_only() {
        let database = Database::bundled().unwrap();
        for (layout, characters, others) in [
            (
                "us",
                &[
                    "TLDE", "AE01", "AE12", "AD01", "AC10", "AB10", "BKSL", "KP1", "KPAD", "KPDL",
                ][..],
                &[
                    "SPCE", "TAB", "CAPS", "LFSH", "LCTL", "LWIN", "LALT", "RTRN", "BKSP", "ESC",
                    "FK01", "UP", "INS", "KPEN", "NMLK",
                ][..],
            ),
            // de のデッドキー（`^` と `´`）と ISO の追加のキー、jp の `¥` と `ろ` も字のキー。
            ("de", &["TLDE", "AE12", "LSGT"][..], &["RALT"][..]),
            ("jp", &["AE13", "AB11"][..], &["MUHE", "HENK", "HKTG"][..]),
            // bt のスペースは修飾なしで字（U+0F0B）を出すが、スペースは字のキーにしない。
            ("bt", &["AC01"][..], &["SPCE"][..]),
        ] {
            let keyboard = database.keyboard(&Layout::new(layout, "")).unwrap();
            let code = |name: &str| {
                keyboard
                    .code(name)
                    .unwrap_or_else(|| panic!("{layout}: {name}"))
            };
            for name in characters {
                let code = code(name);
                assert!(keyboard.is_character(code), "{layout}: {name}");
            }
            for name in others {
                let code = code(name);
                assert!(!keyboard.is_character(code), "{layout}: {name}");
            }
        }
    }

    #[test]
    fn missing_include_is_reported_instead_of_using_a_partial_keymap() {
        let mut builder = Context::builder();
        builder.enable_default_includes(false);
        builder.enable_environment(false);
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        builder.append_path(&root.join("tests/fixtures/xkb"));
        builder.append_path(&root.join("data"));
        let result = compile(&builder.build(), &Layout::new("broken", ""), "pc105");
        let error = result.expect_err("missing include must not produce a usable partial keymap");
        assert!(error.contains("test-missing-layout"), "{error}");
    }

    #[test]
    fn layouts_and_sticky_chords() {
        let database = Database::bundled().unwrap();
        assert!(database.layouts.len() > 700);
        for (layout, variant, expected) in [
            ("us", "", "a"),
            ("fr", "", "q"),
            ("us", "dvorak", "a"),
            ("ru", "", "ф"),
            ("jp", "", "a"),
        ] {
            let mut keyboard = database.keyboard(&Layout::new(layout, variant)).unwrap();
            let a = keyboard.code("AC01").unwrap();
            assert_eq!(keyboard.click(a).unwrap().text, expected);
        }
        let mut keyboard = database.keyboard(&Layout::new("us", "")).unwrap();
        let (shift, ctrl, a, tab) = (42, 29, 30, 15);
        assert!(keyboard.click(shift).is_none());
        assert_eq!(keyboard.label(a), "A");
        assert_eq!(keyboard.click(a).unwrap().text, "A");
        assert_eq!(keyboard.label(a), "a");
        assert!(keyboard.click(shift).is_none());
        assert!(keyboard.click(shift).is_none());
        assert_eq!(keyboard.click(a).unwrap().text, "A");
        assert!(keyboard.is_on(shift));
        assert!(keyboard.click(shift).is_none());
        assert_eq!(keyboard.label(a), "a");
        keyboard.click(ctrl);
        keyboard.click(shift);
        let stroke = keyboard.click(a).unwrap();
        assert_eq!(stroke.held, [ctrl, shift]);
        assert!(stroke.control && stroke.shift && stroke.text.is_empty());
        assert!(!keyboard.is_on(ctrl) && !keyboard.is_on(shift));
        keyboard.click(ctrl);
        keyboard.click(58);
        assert_eq!(keyboard.held_modifiers(), [ctrl]);
        keyboard.use_held();
        assert!(
            keyboard.click(ctrl).is_none(),
            "クリックに使った修飾キーは単独で送らない"
        );
        keyboard.reset();
        assert_eq!(keyboard.click(tab).unwrap().code, tab);
        assert!(!keyboard.is_on(tab));
        assert!(keyboard.click(58).is_none());
        assert_eq!(keyboard.label(a), "A");
        keyboard.click(58);
        assert_eq!(keyboard.label(a), "a");
        let mut german = database.keyboard(&Layout::new("de", "")).unwrap();
        german.click(100);
        assert_eq!(german.click(16).unwrap().text, "@");
        let mut intl = database.keyboard(&Layout::new("us", "intl")).unwrap();
        assert!(intl.click(40).unwrap().composing);
        assert_eq!(intl.click(18).unwrap().text, "é");
        keyboard.reset();
        keyboard.sync_locks(true, false);
        assert_eq!(keyboard.click(a).unwrap().text, "A");
        keyboard.click(shift);
        assert_eq!(keyboard.click(a).unwrap().text, "a");
        keyboard.reset();
        assert_eq!(keyboard.click(a).unwrap().text, "A");
        // ロックしている Caps Lock を仮想キーボードで押したまま、OS で外したら、離すだけで外れる（打ち直さない）。
        keyboard.click(58);
        assert!(keyboard.is_on(58));
        keyboard.sync_locks(false, false);
        assert!(!keyboard.is_on(58));
        assert_eq!(keyboard.click(a).unwrap().text, "a");
    }

    #[test]
    fn a_shift_key_that_turns_into_another_symbol_while_shifted_still_latches() {
        // de(neo) の左 Shift は、Shift と押すと `Caps_Lock`。それでも単押しは次の 1 打だけ、二度押しは固定にする。
        let database = Database::bundled().unwrap();
        for (variant, small, capital) in [("neo", "u", "U"), ("bone", "c", "C")] {
            let mut neo = database.keyboard(&Layout::new("de", variant)).unwrap();
            let (shift, a) = (neo.code("LFSH").unwrap(), neo.code("AC01").unwrap());
            assert!(neo.click(shift).is_none());
            assert_eq!(neo.latch(shift), Latch::Once);
            assert_eq!(neo.icon(shift), Some(KeyIcon::Shift));
            assert!(neo.has_lock_indicator(shift));
            assert_eq!(neo.click(a).unwrap().text, capital);
            assert!(!neo.is_on(shift));
            assert_eq!(neo.click(a).unwrap().text, small);
            neo.click(shift);
            assert!(neo.click(shift).is_none());
            assert_eq!(neo.latch(shift), Latch::Locked);
            assert_eq!(neo.click(a).unwrap().text, capital);
            assert_eq!(neo.click(a).unwrap().text, capital);
            assert!(neo.click(shift).is_none());
            assert_eq!(neo.latch(shift), Latch::Off);
            assert_eq!(neo.click(a).unwrap().text, small);
        }
        // de(neo) は、片方の Shift を押した状態で反対側の Shift を押すと Caps Lock を切り替える。
        let mut neo = database.keyboard(&Layout::new("de", "neo")).unwrap();
        let (left, right) = (neo.code("LFSH").unwrap(), neo.code("RTSH").unwrap());
        neo.click(left);
        neo.click(right);
        assert_ne!(neo.components.mods.0 & ModifierMask::LOCK.0, 0);
        assert_ne!(neo.latch(left), Latch::Locked);
        // Caps Lock として押した右 Shift の再押下は、左 Shift を固定せず、Caps Lock キーとして離す。
        neo.click(right);
        assert_eq!(neo.latch(left), Latch::Once);
        assert!(!neo.is_on(right));
        neo.click(right);
        assert_ne!(neo.components.mods.0 & ModifierMask::LOCK.0, 0);
        assert_eq!(neo.latch(right), Latch::Locked);
        // 次の 1 打で Shift の単押しが外れた後も、Caps Lock は残る。
        let a = neo.code("AC01").unwrap();
        neo.click(a);
        assert_eq!(neo.click(a).unwrap().text, "U");

        // 左 Shift の単押しを文字で使い切っても、Caps Lock として押した右 Shift は押したまま残る。
        let mut neo = database.keyboard(&Layout::new("de", "neo")).unwrap();
        let a = neo.code("AC01").unwrap();
        neo.click(left);
        neo.click(right);
        assert!(neo.is_on(right));
        neo.click(a);
        assert!(!neo.is_on(left));
        assert!(neo.is_on(right));
        assert_eq!(neo.latch(right), Latch::Locked);
        // 右 Shift を押したままでも、左 Shift は単押しから始まる。
        neo.click(left);
        assert_eq!(neo.latch(left), Latch::Once);
        neo.click(a);
        assert!(!neo.is_on(left));
        assert!(neo.is_on(right));
        // 右 Shift の再押下は、Caps Lock キーとして離す（Caps Lock は残る）。
        neo.click(right);
        assert!(!neo.is_on(right));
        assert_ne!(neo.components.mods.0 & ModifierMask::LOCK.0, 0);
    }

    #[test]
    fn a_modifier_on_the_caps_lock_position_still_modifies_a_click() {
        // de(neo) の Caps Lock の位置は AltGr（`ISO_Level3_Shift`）。押していればクリックに付ける。
        let database = Database::bundled().unwrap();
        let mut neo = database.keyboard(&Layout::new("de", "neo")).unwrap();
        let caps = neo.code("CAPS").unwrap();
        neo.click(caps);
        assert!(neo.is_on(caps));
        assert_eq!(neo.held_modifiers(), [caps]);
        // Shift と押すと `Caps_Lock` になる左 Shift も、Shift として押していれば付ける。
        let shift = neo.code("LFSH").unwrap();
        neo.click(shift);
        assert_eq!(neo.held_modifiers(), [caps, shift]);
        // US 配列の Caps Lock はロックキーなので付けない。
        let mut us = database.keyboard(&Layout::new("us", "")).unwrap();
        us.click(caps);
        assert!(us.is_on(caps));
        assert!(us.held_modifiers().is_empty());
    }

    #[test]
    fn every_registered_layout_compiles_for_all_three_types() {
        let database = Database::bundled().unwrap();
        let mut failures = Vec::new();
        for layout in &database.layouts {
            let keyboard = match database.keyboard(layout) {
                Ok(keyboard) => keyboard,
                Err(error) => {
                    failures.push(format!("{}/{}: {error}", layout.name, layout.variant));
                    continue;
                }
            };
            for kind in KeyboardType::ALL {
                let keys = keyboard.keycaps(kind, 0.);
                assert!(
                    keys.len() >= 50,
                    "{} / {}: {kind:?}",
                    layout.name,
                    layout.variant
                );
                // NoSymbol の空白キーも有効な配列であるため、文字割り当てではなく物理領域で検証する。
                for key in keys {
                    assert!(
                        key.x >= 0.
                            && key.y >= 0.
                            && key.x + key.width <= kind.width()
                            && key.y + key.height <= kind.height(),
                        "{} / {}: {}",
                        layout.name,
                        layout.variant,
                        key.name
                    );
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
