use super::{
    InputRouting, KeyboardInput, catalog, ime,
    keycap::{Swaps, is_toggled, key_legend, toggled_color},
    send_key,
    sound::{KeySounds, jittered_pitch},
    swap, system_keyboard,
};
use design::{
    Theme,
    components::{self, Variant},
    font_size, spacing,
};
use gpui::{App, Context, Window, div, prelude::*, px, rgba, uniform_list};
use kernel::{
    PanelId,
    subsystems::{
        keyboard::{self, Database, KeyShape, Keyboard, KeyboardType, Keycap, Layout},
        os::keyboard::Settings,
    },
};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

pub(super) const KEY_UNIT: f32 = 64.;

/// 配列を構築するデータベース（アプリ全体で共有する [`keyboard::shared`]）。単体テストでは、ユーザーの設定ディレクトリーに
/// 書き込まないよう、同梱のデータを直接読む。
pub(super) fn database() -> &'static Result<Database, String> {
    #[cfg(not(test))]
    {
        keyboard::shared()
    }
    #[cfg(test)]
    {
        static DATABASE: std::sync::OnceLock<Result<Database, String>> = std::sync::OnceLock::new();
        DATABASE.get_or_init(|| Database::bundled().map_err(|e| e.to_string()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyAppearance {
    pub gap: f32,
    pub corner_radius: f32,
}
impl Default for KeyAppearance {
    fn default() -> Self {
        Self::for_type(KeyboardType::Full)
    }
}
impl KeyAppearance {
    pub fn for_type(kind: KeyboardType) -> Self {
        let (gap, corner_radius) = match kind {
            KeyboardType::Full => (
                design::keyboard::full::GAP,
                design::keyboard::full::CORNER_RADIUS,
            ),
            KeyboardType::Tenkeyless => (
                design::keyboard::tenkeyless::GAP,
                design::keyboard::tenkeyless::CORNER_RADIUS,
            ),
            KeyboardType::Compact => (
                design::keyboard::compact::GAP,
                design::keyboard::compact::CORNER_RADIUS,
            ),
        };
        Self { gap, corner_radius }
    }
    pub fn normalized(self) -> Self {
        Self {
            gap: if self.gap.is_finite() {
                self.gap.clamp(0., 16.)
            } else {
                Self::default().gap
            },
            corner_radius: if self.corner_radius.is_finite() {
                self.corner_radius.max(0.)
            } else {
                Self::default().corner_radius
            },
        }
    }
}

/// キーボードの配列の決め方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutSource {
    /// OS の配列に従う（OS キーボード）。
    System,
    /// nyaw のキーボードの一覧（[`super::keyboards`]）で選んでいるものにする（nyaw の入力欄）。
    Own,
    /// 選んだ配列のまま変えない。
    Fixed,
}

/// 地球儀のキーの名前と番号。配列には無いキーなので、どの配列のキーとも重ならない番号にする。
const GLOBE_KEY: &str = "GLOBE";
const GLOBE_CODE: u16 = u16::MAX;
/// 地球儀のキーの左端（F12 の右端。1u）。
pub(super) const GLOBE_U: f32 = 13.;

/// 描くキーの並び。配列のキーと、F12 と閉じるボタンの間の地球儀のキー。
fn keycaps(keyboard: &Keyboard, kind: KeyboardType, stretch: f32) -> Vec<Keycap> {
    let mut keys = keyboard.keycaps(kind, stretch);
    keys.push(Keycap {
        name: GLOBE_KEY.into(),
        code: GLOBE_CODE,
        x: GLOBE_U,
        y: 0.,
        width: 1.,
        height: 1.,
        shape: KeyShape::Rectangle,
    });
    keys
}

/// 任意の画面に配置可能なキーボード。配列は共有データベースからバックグラウンドスレッドで構築し、入力先の決定は UI に委ねる。
pub struct KeyboardView {
    /// このキーボードが配置されているパネル（キー音の再生先）。
    panel: PanelId,
    pub target: PanelId,
    /// プレビューモード: キー押下と音再生は可能だが、入力文字はどこにも送出しない（[`Self::preview`]）。
    pub preview: bool,
    /// キー 1u のサイズ（px。既定値は実寸の [`KEY_UNIT`]）。隙間・角丸・文字サイズもこれに比例する。
    pub unit: f32,
    pub appearance: Option<KeyAppearance>,
    pub show_settings: bool,
    pub keyboard: Option<Keyboard>,
    pub layouts: Vec<Layout>,
    /// 現在の種類。全体設定（`keyboard`）に従い、設定変更時に切り替わる。
    pub kind: KeyboardType,
    /// 最後に参照した全体設定の種類（変更時のみ [`Self::kind`] に反映する）。
    seen_kind: KeyboardType,
    pub source: LayoutSource,
    /// 召喚した OS キーボード。地球儀のキーで、OS の設定に合わせるか、nyaw のキーボードにするかを選べる。
    pub(super) for_os: bool,
    pub loading: bool,
    pub error: Option<String>,
    settings: Settings,
    requested: Layout,
    generation: u64,
    picker: bool,
    /// 地球儀のキーで出す、キーボードの一覧を開いている。
    list_open: bool,
    repeating: Option<(u16, KeyboardInput, u64, Option<usize>)>,
    repeat_id: u64,
    /// キーごとのキーラベルの字の入れ替えの動き（キー名ごと）。
    swaps: HashMap<String, swap::Swap>,
    /// 手ごと（左0・右1）に指しているキーと押しているキー。GPUI のマウスはウィンドウに1つなので、両手で打つときも
    /// それぞれのキーを照らせるよう、ここで手ごとに持つ。
    pointers: [Pointer; 2],
    /// マウスの移動を配送している間に、その手が指していると分かったキー（[`hover_tracker`]）。
    seen: [Option<u16>; 2],
    /// 刻印の層と手ごとのホバーの子のビュー（最初の描画で作る）。
    layers: Option<Layers>,
    /// キーごとの塗りの子のビュー（キー名ごと。描くときに作り、今の種類に無いキーの分は捨てる）。
    fills: HashMap<String, gpui::Entity<KeyFill>>,
    /// キーラベルの層を前回描いたときの条件。違えばその層をキャッシュから描画しない（`None` なら次は必ず再描画する）。
    drawn_looks: Option<Looks>,
    /// 前回描いたキーのセル（当たり判定）の並び（キーの番号と、面の中の位置と大きさ）。
    drawn_cells: Vec<(u16, [f32; 4])>,
    /// セルの並びが変わった描画の前に、パネルが描画し始めていた画像の数と、変わった時刻（[`Self::settling`]）。
    settling: Option<(u64, Instant)>,
}

/// セルの並びが変わってから、新しい並びの画像が届くのを待って押下を止める長さの上限。リードバックが失敗し続けても、キーボード
/// が打てなくなったままにはしない。
const SETTLE_LIMIT: Duration = Duration::from_secs(1);

/// 片手のレーザーが指しているキーと押しているキー。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pointer {
    hover: Option<u16>,
    press: Option<u16>,
}

/// 今配送している入力の手（左0・右1）。フレームループの外の入力（テスト）は右手とみなし、配送の後に GPUI が
/// 自分で出す移動（どの手の移動でもない）は `None`。
fn input_hand(window: &Window, cx: &mut App) -> Option<usize> {
    let source = cx.default_global::<components::InputSource>();
    match source.0 {
        Some(hand) => Some(usize::from(hand.min(1))),
        None if source.1.contains(&window.window_handle().window_id()) => None,
        None => Some(1),
    }
}

impl KeyboardView {
    /// キーの隙間と角丸（実寸 [`KEY_UNIT`] 基準）。種類の既定に、全体設定のキー間隔（`key_gap`）の倍率を掛ける。
    /// キーボードのパネルの閉じるボタンも、キーと同じ形にするためこれを使う。
    pub fn appearance(&self, cx: &App) -> KeyAppearance {
        self.appearance
            .unwrap_or_else(|| {
                let mut appearance = KeyAppearance::for_type(self.kind);
                appearance.gap *= preferences::get(cx).key_gap;
                appearance
            })
            .normalized()
    }

    pub fn new(panel: PanelId, cx: &mut Context<Self>) -> Self {
        let mut view = Self::unloaded(panel, cx);
        view.select_layout(Layout::new("us", ""), cx);
        view
    }

    /// [`Self::new`] の、最初の配列をまだ読み込んでいないキーボード。
    fn unloaded(panel: PanelId, cx: &mut Context<Self>) -> Self {
        let kind = preferences::get(cx).keyboard;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if this
                    .update(cx, |this, cx| {
                        if this.poll(cx) {
                            panels::notify(panel, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            panel,
            target: panel,
            preview: false,
            unit: KEY_UNIT,
            appearance: None,
            show_settings: true,
            keyboard: None,
            layouts: Vec::new(),
            kind,
            seen_kind: kind,
            source: LayoutSource::System,
            for_os: false,
            loading: true,
            error: None,
            settings: Settings::default(),
            requested: Layout::default(),
            generation: 0,
            picker: false,
            list_open: false,
            repeating: None,
            repeat_id: 0,
            swaps: HashMap::new(),
            pointers: Default::default(),
            seen: [None; 2],
            layers: None,
            fills: HashMap::new(),
            drawn_looks: None,
            drawn_cells: Vec::new(),
            settling: None,
        }
    }

    /// プレビュー用キーボード: `panel` 内に配置する。現在の設定（種類・OS 配列・キー音）に従い、キー押下と音再生は可能だが
    /// 入力文字は送出しない。キーサイズ（[`Self::unit`]）は配置側（[`super::preview`]）が表示領域に合わせて決定する。
    pub fn preview(panel: PanelId, cx: &mut Context<Self>) -> Self {
        Self {
            preview: true,
            show_settings: false,
            ..Self::new(panel, cx)
        }
    }

    /// [`Self::preview`] と同じプレビューを、構築済みの `keyboard` で作る。配列の読み込みも OS の配列への追従もしない
    /// （配列データをユーザーのディレクトリーへ展開しない。テスト向け）。
    pub fn preview_of(panel: PanelId, keyboard: Keyboard, cx: &mut Context<Self>) -> Self {
        Self {
            preview: true,
            show_settings: false,
            source: LayoutSource::Fixed,
            loading: false,
            requested: keyboard.layout.clone(),
            keyboard: Some(keyboard),
            ..Self::unloaded(panel, cx)
        }
    }

    /// 配列を選んだ回数（[`super::shown_generation`]）。
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// `layout` をバックグラウンドスレッドで構築し、完了時に（その間に他の配列を要求していなければ）即座に反映して再描画する。
    pub fn select_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        self.generation += 1;
        self.requested = layout.clone();
        self.loading = true;
        self.error = None;
        let generation = self.generation;
        let own = self.source == LayoutSource::Own;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let db = database().as_ref().map_err(Clone::clone)?;
                    db.keyboard(&layout).or_else(|error| {
                        if !own {
                            return Err(error);
                        }
                        // 一覧の項目が使えなくても、地球儀のキーでほかの項目を選べるように、US 配列を出す。
                        logger::warn!(
                            "cannot load the keyboard, showing US instead",
                            layout = layout.name,
                            variant = layout.variant,
                            error = error,
                        );
                        db.keyboard(&Layout::new("us", ""))
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| this.loaded(generation, result, cx));
        })
        .detach();
    }

    /// 要求した配列の構築が完了した。後続の別配列要求が存在する、または読み込み待ちでない（テストが直接設定した）場合は破棄する。
    fn loaded(
        &mut self,
        generation: u64,
        result: Result<Keyboard, String>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation || !self.loading {
            return;
        }
        self.loading = false;
        if self.layouts.is_empty()
            && let Ok(db) = database()
        {
            self.layouts = db.layouts.clone();
        }
        match result {
            Ok(mut keyboard) => {
                if self.source == LayoutSource::System {
                    keyboard.sync_locks(self.settings.caps_lock, self.settings.num_lock);
                }
                // 前の配列の刻印から動き出さない（押すと新しい配列の字が出るので、その字をすぐに見せる）。
                self.swaps.clear();
                // 長押ししているキーが、前の配列の字を打ち続けないようにする。
                self.let_go();
                self.keyboard = Some(keyboard);
            }
            Err(error) => self.error = Some(error),
        }
        panels::notify(self.panel, cx);
    }

    /// nyaw のキーボードの一覧で選んでいる配列にする（[`LayoutSource::Own`]）。
    pub(super) fn use_own_layouts(&mut self, cx: &mut Context<Self>) {
        self.source = LayoutSource::Own;
        self.follow_own(cx);
    }

    /// 一覧で選んでいる配列が変わっていたら、それを読み込む（変わっていれば `true`）。
    fn follow_own(&mut self, cx: &mut Context<Self>) -> bool {
        let keyboards = catalog::keyboards(cx);
        let Some(layout) = keyboards.current().map(catalog::layout) else {
            return false;
        };
        let changed =
            (&layout.name, &layout.variant) != (&self.requested.name, &self.requested.variant);
        if changed {
            self.select_layout(layout, cx);
        }
        changed
    }

    pub fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        // 選んだ後につながるか切れると、配列の決め方が変わる。
        if self.for_os && ime::os::active(cx) != (self.source == LayoutSource::Own) {
            if self.source == LayoutSource::Own {
                self.source = LayoutSource::System;
                self.settings = system_keyboard(cx);
                self.follow_system(cx);
            } else {
                self.use_own_layouts(cx);
            }
            return true;
        }
        if self.source == LayoutSource::Own {
            return self.follow_own(cx);
        }
        let settings = system_keyboard(cx);
        if self.settings == settings {
            return false;
        }
        self.settings = settings;
        if self.source == LayoutSource::System {
            self.follow_system(cx);
        }
        true
    }

    /// OS の配列に従う（[`LayoutSource::System`]）。前回の OS の値によらずロックを合わせ、選んだ配列で切り替えていたロックも
    /// OS に戻す。
    fn use_system_layout(&mut self, cx: &mut Context<Self>) {
        self.source = LayoutSource::System;
        self.follow_system(cx);
        if let Some(keyboard) = &mut self.keyboard {
            keyboard.adopt_locks(self.settings.caps_lock, self.settings.num_lock);
        }
    }

    /// 配列とロックキーを、OS のもの（`settings`）に合わせる。同じ配列なら読み直さないため、ロックはここで合わせる。
    fn follow_system(&mut self, cx: &mut Context<Self>) {
        if let Some(keyboard) = &mut self.keyboard {
            keyboard.sync_locks(self.settings.caps_lock, self.settings.num_lock);
        }
        let layout = self
            .settings
            .layout
            .as_ref()
            .map(|(name, variant)| Layout::new(name, variant))
            .or_else(|| {
                self.settings
                    .layout_description
                    .as_ref()
                    .and_then(|description| {
                        self.layouts
                            .iter()
                            .find(|l| l.description == *description)
                            .cloned()
                    })
            });
        if let Some(layout) = layout
            && (layout.name != self.requested.name || layout.variant != self.requested.variant)
        {
            self.select_layout(layout, cx);
        }
    }

    /// 種類（`kind`）のキーの並びの幅（1u）。6角形の Enter の配列では設定（`enter_stretch`）の分だけ右端を伸ばす。
    /// 配列を読み込む前は種類の標準の幅。
    pub fn width_for(&self, kind: KeyboardType, cx: &App) -> f32 {
        let stretch = preferences::get(cx).enter_stretch;
        self.keyboard
            .as_ref()
            .map_or(kind.width(), |k| k.width(kind, stretch))
    }

    /// 読み込んだ配列の Enter が6角形（ISO / JIS）か。右端を伸ばす設定はこのときだけ効く。
    pub fn stepped_enter(&self) -> bool {
        self.keyboard.as_ref().is_some_and(|k| k.stepped_enter())
    }

    /// 配列が読み込み済みでキー入力を受け付け可能。プレビューは送出先がないため、OS 配列が未取得でも押下可能。
    fn ready(&self) -> bool {
        let unmatched = self.source == LayoutSource::System && self.settings.layout.is_none();
        !self.loading && self.error.is_none() && (self.preview || !unmatched)
    }

    pub fn press(&mut self, code: u16, cx: &mut App) -> Option<KeyboardInput> {
        if !self.ready() || code == GLOBE_CODE {
            return None;
        }
        // 押している修飾キーをミラーリングのクリックに使っていたら、離すときに単独のキーとして送らない。修飾キーを変える前の
        // クリックは数えない（[`kernel::Kernel::click_modifiers_used`]）。
        let used = cx
            .try_global::<panels::PanelControl>()
            .is_some_and(|c| c.click_modifiers_used);
        if used && let Some(keyboard) = &mut self.keyboard {
            keyboard.use_held();
        }
        if let Some(keyboard) = &mut self.keyboard
            && let Some(stroke) = keyboard.click(code)
        {
            let input = KeyboardInput {
                stroke,
                layout: keyboard.layout.clone(),
            };
            if !self.preview {
                send_key(self.target, input.clone(), cx);
            }
            return Some(input);
        }
        None
    }

    /// 手（`hand`）が指しているキーを `code` にする（指していなければ `None`）。
    fn hover(&mut self, hand: usize, code: Option<u16>, cx: &mut Context<Self>) {
        if self.pointers[hand].hover != code {
            self.pointers[hand].hover = code;
            self.pointer_changed(cx);
        }
    }

    /// 手（`hand`）が押しているキーを `code` にする（離したら `None`）。
    fn hold(&mut self, hand: usize, code: Option<u16>, cx: &mut Context<Self>) {
        if self.pointers[hand].press != code {
            self.pointers[hand].press = code;
            self.pointer_changed(cx);
        }
    }

    /// 見えている画像と当たり判定の並びがまだ違う（新しい押下を受け付けない）。
    ///
    /// 当たり判定は描画したときに新しい並びになるが、パネルに出る画像はリードバックの分だけ後から届く（幅が変わるときは、
    /// 大きさの合う画像が届くまでさらに待つ）。その間に押すと、見えているキーとは別のキーが押される（JIS の Full で Enter
    /// の伸ばし方を変えた直後の Home が PgUp になるなど）。新しい並びを描画した後の画像が届けば（[`panels::PanelControl`]
    /// の `received`）解く。押しているキーを離すのは止めない。
    fn settling(&mut self, cx: &App) -> bool {
        let Some((drawn, since)) = self.settling else {
            return false;
        };
        let received = cx
            .try_global::<panels::PanelControl>()
            .and_then(|c| c.panels.get(&self.panel))
            .map_or(u64::MAX, |s| s.received);
        if received > drawn || since.elapsed() >= SETTLE_LIMIT {
            self.settling = None;
            return false;
        }
        true
    }

    /// キー（`code`）の上かどうかに関わらず、ボタンを離した。その手が押していたキーなら押下を解く。
    fn lift(&mut self, code: u16, window: &mut Window, cx: &mut Context<Self>) {
        let hand = input_hand(window, cx);
        self.release(code, hand);
        if let Some(hand) = hand
            && self.pointers[hand].press == Some(code)
        {
            self.hold(hand, None, cx);
        }
    }

    /// 押下中のキーを解放する（解放位置がキー外でも有効）。キーリピートを停止する。
    fn release(&mut self, code: u16, hand: Option<usize>) {
        if self
            .repeating
            .as_ref()
            .is_some_and(|(key, _, _, owner)| *key == code && *owner == hand)
        {
            self.repeating = None;
        }
    }

    /// 押したキー（`code`、名前は `name`）を打ち、その音を押した位置（`at`）から鳴らす。文字を打つキーなら長押しで繰り返す。
    fn press_down(
        &mut self,
        code: u16,
        hand: Option<usize>,
        name: &str,
        at: kernel::Vec2,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let globe = code == GLOBE_CODE;
        if globe && !self.preview {
            self.list_open = !self.list_open;
        }
        // 地球儀のキーも、文字を打たずに状態だけを変える。
        let toggle = globe || self.keyboard.as_ref().is_some_and(|k| k.is_toggle(code));
        let ready = self.ready();
        let input = self.press(code, cx);
        // Ctrl・Shift 等のトグルキーは文字を生成しない（状態変更のみ）が、押下フィードバックとして音を再生する。
        // 再生有無・音量は全体設定（`key_sound` / `key_sound_volume`）に従う。
        let preferences = preferences::get(cx);
        let struck = input.is_some() || (toggle && ready);
        if struck {
            design::cue::emit(design::cue::Cue::Touch, window, cx);
        }
        if preferences.key_sound && struck {
            let play = kernel::PanelCommand::PlayAt {
                sound: cx.default_global::<KeySounds>().of(name).clone(),
                at,
                pitch: jittered_pitch(),
                volume: preferences.key_sound_volume,
            };
            panels::command(self.panel, play, cx);
        }
        cx.notify();
        // プレビューは入力を送出しないため、長押ししてもリピートしない。
        let repeats = |i: &KeyboardInput| !toggle && !i.stroke.shortcut() && !i.stroke.composing;
        let Some(input) = input.filter(|i| !self.preview && repeats(i)) else {
            return;
        };
        self.start_repeat(code, input, hand, cx);
    }

    /// 長押ししたキー（`code`）の入力（`input`）を、離すまで繰り返し送る（0.5 秒後から 0.05 秒ごと）。
    fn start_repeat(
        &mut self,
        code: u16,
        input: KeyboardInput,
        hand: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.repeat_id = self.repeat_id.wrapping_add(1);
        let repeat_id = self.repeat_id;
        self.repeating = Some((code, input, repeat_id, hand));
        cx.spawn(async move |this, cx| {
            let mut delay = Duration::from_millis(500);
            loop {
                cx.background_executor().timer(delay).await;
                if !this
                    .update(cx, |this, cx| {
                        let Some((_, input, _, _)) = this
                            .repeating
                            .as_ref()
                            .filter(|(key, _, id, _)| *key == code && *id == repeat_id)
                        else {
                            return false;
                        };
                        send_key(this.target, input.clone(), cx);
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
                delay = Duration::from_millis(50);
            }
        })
        .detach();
    }
}

/// 種類の切り替えボタンの名前（`debug_selector`）と表示名のキー（i18n）。
fn kind_button(kind: KeyboardType) -> (&'static str, &'static str) {
    match kind {
        KeyboardType::Full => ("keyboard-full", "keyboard.full"),
        KeyboardType::Tenkeyless => ("keyboard-tkl", "keyboard.tkl"),
        KeyboardType::Compact => ("keyboard-compact", "keyboard.compact"),
    }
}

impl KeyboardView {
    /// 全体設定の種類が変わっていたら、それに切り替えて押している状態を解く。
    fn follow_kind(&mut self, cx: &App) {
        let want = cx
            .try_global::<preferences::State>()
            .map_or(self.seen_kind, |s| s.current.keyboard);
        if want != self.seen_kind {
            (self.seen_kind, self.kind) = (want, want);
            if let Some(keyboard) = &mut self.keyboard {
                keyboard.reset();
            }
            // 押していたキーが新しい種類にないと解放が届かない（そのキーのセルが消える）ため、手ごとの押下と
            // キーリピートもここで解く。
            self.let_go();
            // 種類を変えると押している状態を解くので、前の種類の刻印から動き出さない（大きさの同じキーでも、解いた後の
            // 字をすぐに見せる）。
            self.swaps.clear();
        }
    }

    /// 手ごとの押下とキーリピートを解く。
    fn let_go(&mut self) {
        for pointer in &mut self.pointers {
            pointer.press = None;
        }
        self.repeating = None;
    }

    /// 設定の操作の列: OS の配列に従う、配列を選ぶ、種類、押している状態を解く。
    fn controls(&self, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let selected = self
            .layouts
            .iter()
            .find(|l| l.name == self.requested.name && l.variant == self.requested.variant)
            .map(|l| l.description.clone())
            .unwrap_or_else(|| self.requested.description.clone());
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(spacing::SM))
            .child(
                components::button(
                    theme,
                    "keyboard-auto",
                    i18n::t(cx, "keyboard.follow"),
                    Variant::Default,
                )
                .selected(self.source == LayoutSource::System)
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.source == LayoutSource::System {
                        this.source = LayoutSource::Fixed;
                    } else {
                        this.use_system_layout(cx);
                    }
                    cx.notify();
                })),
            )
            .child(
                components::button(theme, "keyboard-layout", selected, Variant::Default)
                    .selected(self.picker)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.picker = !this.picker;
                        cx.notify();
                    })),
            )
            .children(KeyboardType::ALL.map(|kind| {
                let (id, label) = kind_button(kind);
                // 全体設定を変更する（フレームループが反映し、再描画時に [`Self::kind`] へ伝播する）。
                components::button(theme, id, i18n::t(cx, label), Variant::Default)
                    .selected(self.kind == kind)
                    .on_click(move |_, _, cx| {
                        preferences::set(preferences::Preference::Keyboard(kind), cx)
                    })
            }))
            .child(
                components::button(
                    theme,
                    "keyboard-reset",
                    i18n::t(cx, "keyboard.reset"),
                    Variant::Default,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(keyboard) = &mut this.keyboard {
                        keyboard.reset();
                    }
                    cx.notify();
                })),
            )
    }

    /// 配列の一覧。選ぶと OS の配列に従うのをやめ、その配列にする。
    fn layout_picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        uniform_list(
            "keyboard-layout-list",
            self.layouts.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let theme = Theme::current(cx);
                range
                    .map(|index| {
                        let layout = this.layouts[index].clone();
                        let id = format!("layout-{}-{}", layout.name, layout.variant);
                        let label = format!(
                            "{} · {}{}",
                            layout.description,
                            layout.name,
                            if layout.variant.is_empty() {
                                String::new()
                            } else {
                                format!(" / {}", layout.variant)
                            }
                        );
                        div().h(px(62.)).w_full().child(
                            components::button(&theme, id, label, Variant::Default)
                                .w_full()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.source = LayoutSource::Fixed;
                                    this.picker = false;
                                    this.select_layout(layout.clone(), cx);
                                    cx.notify();
                                })),
                        )
                    })
                    .collect()
            }),
        )
        .h(px(248.))
        .w_full()
    }

    /// 地球儀のキーの下に浮かべる、キーボードの一覧。選ぶとそのキーボードに切り替えて閉じる。nyaw の入力欄では nyaw の
    /// キーボードを、OS キーボードでは OS の設定に合わせる項目を出す。
    fn list(
        &self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let looks = self.looks(cx);
        let keys = keycaps(self.keyboard.as_ref()?, looks.kind, looks.stretch);
        let globe = keys.iter().find(|key| key.code == GLOBE_CODE)?;
        let (left, top, width, height) = key_rect(globe, looks.unit, looks.gap_and_radius().0);
        let mut items = Vec::new();
        if self.source != LayoutSource::Own || self.for_os {
            items.push(self.system_item(theme, cx));
        }
        if self.source == LayoutSource::Own || (self.for_os && ime::os::available(cx)) {
            items.extend(self.own_items(theme, cx));
        }
        let dismiss = cx.listener(|this, _, _, cx| {
            this.list_open = false;
            cx.notify();
        });
        let list = components::menu_popover(
            theme,
            window,
            cx,
            "keyboard-list",
            self.list_open,
            items,
            dismiss,
        );
        Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .child(list),
        )
    }

    /// 一覧の項目の頭のマーカー。選んでいなくても、名前の位置を揃えるために場所を取る。
    fn check(selected: bool) -> gpui::Div {
        div()
            .w(px(font_size::MD))
            .children(selected.then(|| design::icon(&design::icons::CHECK)))
            .text_size(px(font_size::MD))
    }

    /// OS の設定に合わせる項目（[`LayoutSource::System`]）。
    fn system_item(&self, theme: &Theme, cx: &mut Context<Self>) -> components::Button {
        components::menu_item_with(
            theme,
            "keyboard-list-system",
            Self::check(self.source == LayoutSource::System),
            i18n::t(cx, "keyboard.follow"),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.list_open = false;
            if this.for_os {
                ime::os::choose(false, cx);
                this.poll(cx);
            } else if this.source != LayoutSource::System {
                this.use_system_layout(cx);
            }
            cx.notify();
        }))
    }

    /// nyaw のキーボードの項目。
    fn own_items(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<components::Button> {
        let keyboards = catalog::keyboards(cx);
        keyboards
            .list()
            .iter()
            .enumerate()
            .map(|(i, keyboard)| {
                let form = div()
                    .flex_none()
                    .text_size(px(font_size::SM))
                    .text_color(rgba(theme.neutral_text_low))
                    .child(catalog::form_name(keyboard, cx));
                let selected = i == keyboards.selected() && self.source == LayoutSource::Own;
                components::menu_item_with(
                    theme,
                    format!("keyboard-list-{i}"),
                    Self::check(selected),
                    catalog::language_name(&keyboard.language, cx),
                )
                .child(form)
                .on_click(cx.listener(move |this, _, _, cx| {
                    catalog::edit_keyboards(cx, |k| k.select(i));
                    this.list_open = false;
                    if this.for_os {
                        ime::os::choose(true, cx);
                    }
                    if this.source == LayoutSource::Own {
                        this.follow_own(cx);
                    }
                    // 別の項目に替えたら、同じエンジンでも変換中の文字列を確定し、長押ししているキーを離す（同じ配列なら
                    // 読み込み直さないので、ここで離す）。選びなおしただけなら続ける。
                    match selected {
                        true => ime::follow(cx),
                        false => {
                            this.let_go();
                            ime::switched(cx);
                        }
                    }
                    cx.notify();
                }))
            })
            .collect()
    }

    /// キーを並べた面（横にはみ出せばスクロールする）。配列を読み込む前は無い。
    fn keys(&mut self, theme: &Theme, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        let looks = self.looks(cx);
        let keyboard = self.keyboard.as_ref()?;
        let Looks {
            theme: _,
            sign: _,
            letters: _,
            kind,
            stretch,
            unit,
            appearance: _,
        } = looks;
        let (gap, corner_radius) = looks.gap_and_radius();
        let size = (keyboard.width(kind, stretch) * unit, kind.height() * unit);
        let layers = self.layers.get_or_insert_with(|| Layers::new(cx)).clone();
        // キーラベルとセルの層はキャッシュから描く。見た目の条件が前回と違うフレームだけ、キャッシュを使わずに再描画する（条件は
        // 描くときに読むので、通知では伝わらない。キーボードの状態の変化は通知で伝わる。`StaticKeys::new`）。
        let fresh = self.drawn_looks.replace(looks) != Some(looks);
        let static_keys = if fresh {
            layers.keys.into_any_element()
        } else {
            layers
                .keys
                .cached(
                    gpui::StyleRefinement::default()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(px(size.0))
                        .h(px(size.1)),
                )
                .into_any_element()
        };
        // キーの塗りはキーごとの子のビュー（`KeyFill`）でキャッシュから描く。ホバーの色の遷移は、遷移しているキーだけを
        // 毎フレーム再構築する（再描画の要求はビューごと）。形と色の条件が変わったキーは、そのフレームはキャッシュを
        // 使わずに描画し、次のフレームも再構築させる（キャッシュには前の内容が残るため）。
        let view = cx.entity();
        let keycaps = keycaps(keyboard, kind, stretch);
        let mut entities = std::mem::take(&mut self.fills);
        entities.retain(|name, _| keycaps.iter().any(|key| key.name == *name));
        let mut fills = Vec::with_capacity(keycaps.len());
        for key in &keycaps {
            let spec = FillSpec {
                name: key.name.clone(),
                code: key.code,
                outline: key.outline(unit, gap),
                corner_radius,
                theme: *theme,
                character: keyboard.is_character(key.code),
            };
            let fill = entities
                .entry(key.name.clone())
                .or_insert_with(|| {
                    let spec = spec.clone();
                    cx.new(|cx| KeyFill::new(&view, spec, cx))
                })
                .clone();
            let changed = fill.update(cx, |f, cx| {
                let changed = f.spec != spec;
                if changed {
                    f.spec = spec;
                    cx.notify();
                }
                changed
            });
            let (left, top, width, height) = key_rect(key, unit, gap);
            fills.push(if changed {
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .child(fill)
                    .into_any_element()
            } else {
                fill.cached(
                    gpui::StyleRefinement::default()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .h(px(height)),
                )
                .into_any_element()
            });
        }
        self.fills = entities;
        let canvas = div()
            .id("virtual-keyboard")
            .debug_selector(|| "virtual-keyboard".into())
            .relative()
            .flex_shrink_0()
            .w(px(size.0))
            .h(px(size.1))
            // キーの文字サイズはキーサイズに合わせて決定済み（拡大するとはみ出す）。全域のフォントサイズ・太字設定には
            // 従わず、全体の拡大は UI スケールに委ねる。
            .text_exact()
            .child(layers.tracker)
            .children(fills)
            .child(static_keys);
        Some(
            div()
                .id("keyboard-scroll")
                .flex_shrink_0()
                .h(px(self.kind.height() * unit))
                .overflow_x_scroll()
                .w_full()
                .child(canvas),
        )
    }

    /// 刻印とキーのセルを描く条件のうち、描くときに読むもの。
    fn looks(&self, cx: &App) -> Looks {
        Looks {
            theme: Theme::current(cx),
            sign: (self.source == LayoutSource::Own)
                .then(|| super::ime::sign(cx))
                .flatten(),
            letters: match self.source {
                LayoutSource::Own => super::ime::letters(cx),
                _ => "",
            },
            kind: self.kind,
            stretch: preferences::get(cx).enter_stretch,
            unit: self.unit,
            // 既定の見た目はキーボード種類に基づき、隙間には全体設定のキー間隔（`key_gap`）倍率を適用する。
            appearance: self.appearance(cx),
        }
    }

    /// キーのキーラベルと押す場所（セル）の層（[`StaticKeys`]）の内容。ホバーでは変わらない。
    fn static_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        #[cfg(test)]
        STATIC_DRAWS.set(STATIC_DRAWS.get() + 1);
        let looks = self.looks(cx);
        if let Some(keyboard) = &mut self.keyboard {
            keyboard.set_letters(looks.letters);
        }
        let Some(keyboard) = self.keyboard.as_ref() else {
            return gpui::Empty.into_any_element();
        };
        let Looks {
            theme,
            sign,
            letters: _,
            kind,
            stretch,
            unit,
            appearance: _,
        } = looks;
        let k = unit / KEY_UNIT;
        let (gap, _) = looks.gap_and_radius();
        let keys = keycaps(keyboard, kind, stretch);
        let mut swaps = std::mem::take(&mut self.swaps);
        swaps.retain(|name, _| keys.iter().any(|key| key.name == *name));
        let mut motion = Swaps {
            swaps: &mut swaps,
            now: design::drive::now(),
            animated: design::drive::animated(cx),
            moving: false,
        };
        let legends: Vec<_> = keys
            .iter()
            .map(|key| {
                let (left, top, width, height) = key_rect(key, unit, gap);
                let legend = if key.code == GLOBE_CODE {
                    globe_legend(&theme, k)
                } else {
                    key_legend(
                        keyboard,
                        key,
                        sign,
                        width,
                        height,
                        k,
                        &theme,
                        window,
                        &mut motion,
                    )
                };
                // キーの中に置いていたときと同じ字の既定（`shaped_button` の地）で描く。
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .text_color(rgba(theme.neutral_text))
                    .text_size(px(font_size::MD))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(legend)
            })
            .collect();
        let moving = motion.moving;
        self.swaps = swaps;
        // 動いている間は、描くたびに次のフレームの再描画を要求する。要求するのは描画したときだけなので、動きの途中で描画されなく
        // なった（設定のプレビューのページを離れた）ときも、パネルを描き続けることはない。次のフレームはキャッシュを
        // 使わずに描く。
        if moving {
            self.drawn_looks = None;
            design::drive::keep_drawing(window, cx);
        }
        let cells: Vec<_> = keys
            .iter()
            .flat_map(|key| key_cells(key, unit, cx))
            .collect();
        // セルの並びが変わったら、この描画の前に描画し始めていた画像の数を保持し、その後の画像が届くまで新しい押下を止める
        // （[`Self::settling`]）。フレームループが画像を数えていない（まだ1枚も描画していない）ときは止めない。
        let placed: Vec<_> = keys
            .iter()
            .flat_map(|key| {
                key.regions()
                    .into_iter()
                    .map(move |(x, y, w, h)| (key.code, [x * unit, y * unit, w * unit, h * unit]))
            })
            .collect();
        if placed != self.drawn_cells {
            if !self.drawn_cells.is_empty()
                && let Some(drawn) = cx
                    .try_global::<panels::PanelControl>()
                    .and_then(|c| c.panels.get(&self.panel))
                    .map(|s| s.drawn)
                    .filter(|&d| d > 0)
            {
                self.settling = Some((drawn, Instant::now()));
            }
            self.drawn_cells = placed;
        }
        div()
            .absolute()
            .top_0()
            .left_0()
            .w(px(keyboard.width(kind, stretch) * unit))
            .h(px(kind.height() * unit))
            .text_exact()
            .children(legends)
            .children(cells)
            .into_any_element()
    }

    /// 指しているキー・押しているキーが変わった。塗りだけが変わるので、キーラベルの層（[`StaticKeys`]）は再描画しない。
    /// このビューを通知すると層も通知される（[`StaticKeys::new`]）ため、子のビュー（[`HoverTracker`]）を通知して、
    /// その祖先であるこのビューを再描画させる。
    fn pointer_changed(&mut self, cx: &mut Context<Self>) {
        if self.layers.is_none() {
            cx.notify();
            return;
        }
        // 指している・押している見た目が描画したときと変わったキーの塗りだけを再描画する（キーボードを通知すると、キーラベルの層と
        // すべてのキーの塗りを再構築する）。
        let changed: Vec<_> = self
            .fills
            .values()
            .filter(|fill| {
                let fill = fill.read(cx);
                fill.drawn != self.pointer_on(fill.spec.code)
            })
            .cloned()
            .collect();
        for fill in changed {
            fill.update(cx, |_, cx| cx.notify());
        }
    }

    /// キー `code` を、どちらかの手が指しているか・指したまま押しているか。
    fn pointer_on(&self, code: u16) -> (bool, bool) {
        let hovered = self.pointers.iter().any(|p| p.hover == Some(code));
        let pressed = self
            .pointers
            .iter()
            .any(|p| p.press == Some(code) && p.hover == Some(code));
        (hovered, pressed)
    }
}

#[cfg(test)]
thread_local! {
    /// キーラベルの層を組んだ回数（テストが、ホバーで再描画していないことを確認する）。
    static STATIC_DRAWS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// キーの塗りを組んだ回数（テストが、ホバーで見た目の変わるキーだけを再描画することを確認する）。
    static FILL_DRAWS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// キーの塗りの位置と大きさ（左・上・幅・高さ。隙間の半分ずつ内側）。
fn key_rect(key: &keyboard::Keycap, unit: f32, gap: f32) -> (f32, f32, f32, f32) {
    (
        key.x * unit + gap / 2.,
        key.y * unit + gap / 2.,
        key.width * unit - gap,
        key.height * unit - gap,
    )
}

/// 刻印とセルの層を描く条件（[`KeyboardView::looks`]）。
#[derive(Clone, Copy, PartialEq)]
struct Looks {
    theme: Theme,
    /// 全角/半角のキーに出すもの。
    sign: Option<super::ime::Sign>,
    /// 変換エンジンがキーから受け取る字母（[`kernel::subsystems::ime::Engine::letters`]）。
    letters: &'static str,
    kind: KeyboardType,
    stretch: f32,
    unit: f32,
    appearance: KeyAppearance,
}

impl Looks {
    /// 実際の大きさの隙間と角丸。見た目の値は実寸（[`KEY_UNIT`]）基準で定義されているため、キーサイズに比例させる。
    fn gap_and_radius(&self) -> (f32, f32) {
        let k = self.unit / KEY_UNIT;
        (self.appearance.gap * k, self.appearance.corner_radius * k)
    }
}

/// キーボードの子のビュー。最初の描画で作る。
#[derive(Clone)]
struct Layers {
    keys: gpui::Entity<StaticKeys>,
    tracker: gpui::Entity<HoverTracker>,
}

impl Layers {
    fn new(cx: &mut Context<KeyboardView>) -> Self {
        let view = cx.entity();
        Self {
            keys: cx.new(|cx| StaticKeys::new(&view, cx)),
            tracker: cx.new(|_| HoverTracker(view.downgrade())),
        }
    }
}

/// キーのキーラベルと押す場所（セル）の層（[`KeyboardView::static_keys`]）。ホバーの色の遷移はキーの塗りだけを毎フレーム
/// 再描画する。この層はキーの数だけ字を組むので重く、毎フレーム再描画するとフレームが落ちる。そこで GPUI のキャッシュ
/// から描画し、キーボードが通知されたときだけ再描画する。
struct StaticKeys(gpui::WeakEntity<KeyboardView>);

impl StaticKeys {
    fn new(view: &gpui::Entity<KeyboardView>, cx: &mut Context<Self>) -> Self {
        cx.observe(view, |_, _, cx| cx.notify()).detach();
        Self(view.downgrade())
    }
}

impl Render for StaticKeys {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0
            .update(cx, |view, cx| view.static_keys(window, cx))
            .unwrap_or_else(|_| gpui::Empty.into_any_element())
    }
}

/// キー1つの塗りを描く条件（形と色）。描くときに読む指す・押すの状態と、選ばれているか（修飾キーの点灯）は含めない。
#[derive(Clone, PartialEq)]
struct FillSpec {
    name: String,
    code: u16,
    outline: Vec<(f32, f32)>,
    corner_radius: f32,
    theme: Theme,
    character: bool,
}

/// キー1つの塗りを描く子のビュー。GPUI のキャッシュから描画し、ホバーの色が遷移しているキー・指す押すの見た目が
/// 変わったキー（[`KeyboardView::pointer_changed`]）・キーボードが通知されたとき（キーの状態の変化）だけ再構築する。
struct KeyFill {
    view: gpui::WeakEntity<KeyboardView>,
    spec: FillSpec,
    /// 前に描いたときの、指している・押しているか。
    drawn: (bool, bool),
    /// 前に描いたときに、点けていた（反転していた）か。
    toggled: bool,
}

impl KeyFill {
    fn new(view: &gpui::Entity<KeyboardView>, spec: FillSpec, cx: &mut Context<Self>) -> Self {
        cx.observe(view, |_, _, cx| cx.notify()).detach();
        Self {
            view: view.downgrade(),
            spec,
            drawn: (false, false),
            toggled: false,
        }
    }
}

impl Render for KeyFill {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        FILL_DRAWS.set(FILL_DRAWS.get() + 1);
        let Some(view) = self.view.upgrade() else {
            return gpui::Empty.into_any_element();
        };
        let code = self.spec.code;
        let view = view.read(cx);
        let (hovered, pressed) = view.pointer_on(code);
        let toggled = view.keyboard.as_ref().is_some_and(|k| is_toggled(k, code));
        let selected = toggled || (view.list_open && code == GLOBE_CODE);
        self.drawn = (hovered, pressed);
        // 反転を切り替えるときは、刻印の色と同時に塗りも即座に替える（遷移の途中で塗りと刻印が同じ色にならない）。
        let switched = std::mem::replace(&mut self.toggled, toggled) != toggled;
        let theme = self.spec.theme;
        components::shaped_button(
            &theme,
            format!("key-{}", self.spec.name),
            self.spec.outline.clone(),
            self.spec.corner_radius,
        )
        .colors(if toggled {
            [toggled_color(&theme); 3]
        } else {
            key_colors(&theme, self.spec.character)
        })
        .pointer(hovered, pressed)
        .selected(selected)
        .instant(switched)
        .size_full()
        .into_any_element()
    }
}

/// 地球儀のキーの刻印。ほかのアイコンの刻印と同じ濃さで、キーの中央に描く（縮尺 `k`）。
fn globe_legend(theme: &Theme, k: f32) -> gpui::AnyElement {
    div()
        .debug_selector(|| "globe-icon".into())
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            design::icon(&design::icons::GLOBE)
                .size(px(font_size::LG * k))
                .color(rgba(theme.neutral_text_low)),
        )
        .into_any_element()
}

/// [`hover_tracker`] を描く子のビュー。
struct HoverTracker(gpui::WeakEntity<KeyboardView>);

impl Render for HoverTracker {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        hover_tracker(self.0.clone())
    }
}

/// キー `key` を押す場所（キー 1u の大きさ `unit`）。
///
/// 押下判定はキーの見た目（隙間・角丸を除く）ではなく、隙間の半分を含むキーのセル全体で取る。レーザーは手ブレするため、
/// 隙間や角への当たりによる押下失敗を防止する。ホバー音もセル単位で鳴らす（セルは隙間なく並ぶため、隙間付近の手ブレで
/// 鳴り直さない）。
fn key_cells(
    key: &keyboard::Keycap,
    unit: f32,
    cx: &mut Context<KeyboardView>,
) -> Vec<gpui::AnyElement> {
    let code = key.code;
    let name: gpui::SharedString = key.name.clone().into();
    let hover: gpui::SharedString = format!("key-{name}").into();
    key.regions()
        .into_iter()
        .map(|(x, y, w, h)| {
            let (name, hover) = (name.clone(), hover.clone());
            div()
                .absolute()
                .left(px(x * unit))
                .top(px(y * unit))
                .w(px(w * unit))
                .h(px(h * unit))
                .on_mouse_move(cx.listener(move |this, _, window, cx| {
                    if let Some(hand) = input_hand(window, cx) {
                        this.seen[hand] = Some(code);
                    }
                    design::cue::hover(&hover, window, cx);
                }))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        if this.settling(cx) {
                            return;
                        }
                        let hand = input_hand(window, cx);
                        if let Some(hand) = hand {
                            this.hold(hand, Some(code), cx);
                        }
                        let at = event.position;
                        this.press_down(
                            code,
                            hand,
                            &name,
                            kernel::Vec2::new(f32::from(at.x), f32::from(at.y)),
                            window,
                            cx,
                        );
                    }),
                )
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, window, cx| this.lift(code, window, cx)),
                )
                .on_mouse_up_out(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, window, cx| this.lift(code, window, cx)),
                )
                .into_any_element()
        })
        .collect()
}

/// 塗りの色（ふだん・ホバー・押下）。字を入れるキー（`character`）以外は一段暗い色にする。
fn key_colors(theme: &Theme, character: bool) -> [u32; 3] {
    if character {
        [theme.key, theme.key_hover, theme.key_active]
    } else {
        [theme.key_mod, theme.key_mod_hover, theme.key_mod_active]
    }
}

/// 手ごとのホバーを決める見えない要素。マウスの移動ごとに、捕捉段階でその手の「今指しているキー」を空にし、キーの
/// セルが指されていれば入れ（[`key_cells`]）、最後（バブル段階の末尾）に確定させる。変わったときだけ再描画する。
fn hover_tracker(view: gpui::WeakEntity<KeyboardView>) -> gpui::AnyElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let moved = view.clone();
            window.on_mouse_event(move |_: &gpui::MouseMoveEvent, phase, window, cx| {
                let Some(hand) = input_hand(window, cx) else {
                    return;
                };
                moved
                    .update(cx, |this, cx| match phase {
                        gpui::DispatchPhase::Capture => this.seen[hand] = None,
                        gpui::DispatchPhase::Bubble => {
                            let code = this.seen[hand];
                            this.hover(hand, code, cx);
                        }
                    })
                    .ok();
            });
            let left = view.clone();
            window.on_mouse_event(move |_: &gpui::MouseExitEvent, phase, window, cx| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                // 押したまま外れた（コントローラーの切断など）ときは解放が届かないため、その手の押下も解く。もう一方の
                // 手の状態は残す。
                if let Some(hand) = input_hand(window, cx) {
                    left.update(cx, |this, cx| {
                        if let Some(code) = this.pointers[hand].press {
                            this.release(code, Some(hand));
                        }
                        this.hold(hand, None, cx);
                        this.hover(hand, None, cx);
                    })
                    .ok();
                }
            });
        },
    )
    .absolute()
    .size_0()
    .into_any_element()
}

impl Render for KeyboardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_kind(cx);
        let theme = Theme::current(cx);
        let mut root = div().flex().flex_col().gap(px(spacing::SM));
        if self.show_settings {
            let target = i18n::tf(cx, "keyboard.target", &[("panel", &self.target)]);
            root = root
                .child(self.controls(&theme, cx))
                .child(
                    div()
                        .debug_selector(|| "keyboard-target".into())
                        .child(target),
                )
                .child(
                    div()
                        .debug_selector(|| "keyboard-ime".into())
                        .text_size(px(font_size::SM))
                        .child(self.settings.input_method.clone()),
                );
        }
        if self.picker {
            root = root.child(self.layout_picker(cx));
        }
        if self.show_settings && self.loading {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(spacing::SM))
                    .child(components::spinner(&theme, 16.0))
                    .child(i18n::t(cx, "keyboard.loading")),
            );
        }
        let error = self
            .error
            .clone()
            .or_else(|| self.settings.error.clone())
            .or_else(|| cx.default_global::<InputRouting>().error.clone());
        if let Some(error) = error.filter(|_| self.show_settings) {
            root = root.child(
                div()
                    .debug_selector(|| "keyboard-error".into())
                    .child(error),
            );
        }
        if self.show_settings
            && self.source == LayoutSource::System
            && self.settings.layout.is_none()
        {
            root = root.child(div().child(i18n::t(cx, "keyboard.unmatched")));
        }
        if let Some(keys) = self.keys(&theme, cx) {
            let list = self.list(&theme, window, cx);
            root = root.child(div().relative().child(keys).children(list));
        }
        root.text_color(rgba(theme.neutral_text))
            .when(self.show_settings, |root| {
                root.child(
                    div()
                        .text_size(px(font_size::SM))
                        .child(i18n::t(cx, "keyboard.toggle_hint")),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            legend::{self, Mark, Role},
            sound::{PITCH_JITTER, SPACEBAR_SOUND, TAP_SOUND},
        },
        *,
    };
    use gpui::TestAppContext;
    use kernel::subsystems::keyboard::Latch;
    use kernel::subsystems::keyboard::{Database, Keycap};
    use std::{cell::Cell, rc::Rc};

    fn ready(db: &Database, layout: &str, kind: KeyboardType) -> KeyboardView {
        let layout = Layout::new(layout, "");
        KeyboardView {
            panel: 0,
            target: 0,
            preview: false,
            for_os: false,
            unit: KEY_UNIT,
            appearance: None,
            show_settings: true,
            keyboard: Some(db.keyboard(&layout).unwrap()),
            layouts: db.layouts.clone(),
            kind,
            seen_kind: KeyboardType::default(),
            source: LayoutSource::Fixed,
            loading: false,
            error: None,
            settings: Settings::default(),
            requested: layout,
            generation: 0,
            picker: false,
            list_open: false,
            repeating: None,
            repeat_id: 0,
            swaps: HashMap::new(),
            pointers: Default::default(),
            seen: [None; 2],
            layers: None,
            fills: HashMap::new(),
            drawn_looks: None,
            drawn_cells: Vec::new(),
            settling: None,
        }
    }

    #[gpui::test]
    fn rendered_ansi_iso_and_jis_keys_have_the_expected_bounds(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        for layout in ["us", "de", "jp"] {
            for kind in KeyboardType::ALL {
                let view = ready(&db, layout, kind);
                let (_, cx) = cx.add_window_view(|_, _| view);
                cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
                cx.run_until_parked();
                let origin = cx.debug_bounds("virtual-keyboard").unwrap().origin;
                let y = 64.;
                // キーのセル（隙間を含む）。見た目はセルから種類固有の隙間を除いた領域。
                let expected = [
                    ("key-TLDE", 0., y, 64., 64.),
                    ("key-AC01", 112., y + 128., 64., 64.),
                    (
                        "key-SPCE",
                        if layout == "jp" { 304. } else { 240. },
                        y + 256.,
                        if layout == "jp" { 224. } else { 400. },
                        64.,
                    ),
                    (
                        "key-RTRN",
                        if layout == "us" { 816. } else { 864. },
                        y + if layout == "us" { 128. } else { 64. },
                        if layout == "us" { 144. } else { 96. },
                        if layout == "us" { 64. } else { 128. },
                    ),
                    (
                        "key-LFSH",
                        0.,
                        y + 192.,
                        if layout == "de" { 80. } else { 144. },
                        64.,
                    ),
                ];
                let gap = KeyAppearance::for_type(kind).gap;
                for (name, x, y, width, height) in expected {
                    let bounds = cx.debug_bounds(name).unwrap();
                    assert_eq!(
                        (
                            f32::from(bounds.origin.x - origin.x),
                            f32::from(bounds.origin.y - origin.y),
                            f32::from(bounds.size.width),
                            f32::from(bounds.size.height)
                        ),
                        (x + gap / 2., y + gap / 2., width - gap, height - gap),
                        "{layout}: {kind:?}: {name}"
                    );
                }
                assert_eq!(
                    cx.debug_bounds("key-KP7").is_some(),
                    kind == KeyboardType::Full
                );
                assert!(cx.debug_bounds("key-FK12").is_some());
                assert_eq!(
                    cx.debug_bounds("key-PRSC").is_some(),
                    kind != KeyboardType::Compact
                );
                assert_eq!(cx.debug_bounds("key-LSGT").is_some(), layout == "de");
                assert_eq!(cx.debug_bounds("key-HENK").is_some(), layout == "jp");
            }
        }
    }

    /// キー押下時に、配置先パネルに対して該当キーの位置から音を再生する要求を発行する。
    #[gpui::test]
    fn pressing_a_key_plays_its_sound_from_the_key(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let view = ready(&db, "us", KeyboardType::Compact);
        let (_, cx) = cx.add_window_view(|_, _| view);
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let key = cx.debug_bounds("key-SPCE").unwrap().center();
        cx.simulate_click(key, gpui::Modifiers::none());
        let commands = cx.update(|_, cx| {
            cx.global::<panels::PanelControl>().panels[&0]
                .commands
                .clone()
        });
        let Some(kernel::PanelCommand::PlayAt {
            sound,
            at,
            pitch,
            volume,
        }) = commands.first()
        else {
            panic!("{commands:?}");
        };
        assert_eq!(*sound, kernel::audio::Sound::Wav(SPACEBAR_SOUND));
        assert_eq!(*at, kernel::Vec2::new(f32::from(key.x), f32::from(key.y)));
        assert!((pitch - 1.).abs() <= PITCH_JITTER);
        assert_eq!(*volume, 1., "既定音量");
    }

    /// キー音は全体設定に従う: 音量はそのまま適用され、オフ時は音を再生しない（キー押下は有効）。
    #[gpui::test]
    fn key_sound_follows_the_setting_and_its_volume(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let (_, cx) = cx.add_window_view(|_, _| ready(&db, "us", KeyboardType::Compact));
        let sent = Rc::new(Cell::new(0));
        let count = sent.clone();
        cx.update(|_, cx| {
            crate::register_input(
                0,
                move |_, _| {
                    count.set(count.get() + 1);
                    Ok(())
                },
                cx,
            )
        });
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let key = cx.debug_bounds("key-AC01").unwrap().center();
        // 設定を変更してキーを押下し、音再生要求を取得する。
        fn press(
            cx: &mut gpui::VisualTestContext,
            key: gpui::Point<gpui::Pixels>,
            (on, volume): (bool, f32),
        ) -> Vec<kernel::PanelCommand> {
            cx.update(|_, cx| {
                let current = &mut cx.default_global::<preferences::State>().current;
                (current.key_sound, current.key_sound_volume) = (on, volume);
            });
            cx.simulate_click(key, gpui::Modifiers::none());
            cx.run_until_parked();
            cx.update(|_, cx| {
                let ctl = cx.global_mut::<panels::PanelControl>();
                std::mem::take(&mut ctl.panels.entry(0).or_default().commands)
            })
        }
        let played = press(cx, key, (true, 0.3));
        assert!(
            matches!(&played[..], [kernel::PanelCommand::PlayAt { volume, .. }] if *volume == 0.3),
            "{played:?}"
        );
        let played = press(cx, key, (false, 0.3));
        assert!(played.is_empty(), "オフ時は再生しない: {played:?}");
        assert_eq!(sent.get(), 2, "音を再生しなくてもキー入力は送出される");
    }

    /// 「OS の設定に合わせる」に戻すと、配列が同じで読み直さなくても、刻印と打つキーのロックを OS に合わせる。
    #[gpui::test]
    fn following_the_system_again_syncs_the_locks(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let (view, cx) = cx.add_window_view(|_, _| KeyboardView {
            // 選んだ配列に固定している間に、OS で Caps Lock を入れた（`poll` は設定だけを更新する）。
            settings: Settings {
                layout: Some(("us".into(), String::new())),
                caps_lock: true,
                ..Settings::default()
            },
            ..ready(&db, "us", KeyboardType::Full)
        });
        let caps = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |view, _| {
                let keyboard = view.keyboard.as_ref().unwrap();
                keyboard.latch(keyboard.code("CAPS").unwrap()) == Latch::Locked
            })
        };
        assert!(!caps(cx));
        view.update(cx, |view, cx| view.use_system_layout(cx));
        assert!(
            view.read_with(cx, |view, _| !view.loading),
            "同じ配列は読み直さない"
        );
        assert!(caps(cx));
        // 固定している間に仮想キーボードだけで Caps Lock を外しても、OS の値は変わらないまま戻ると OS に合わせ直す。
        view.update(cx, |view, cx| {
            view.source = LayoutSource::Fixed;
            let keyboard = view.keyboard.as_mut().unwrap();
            keyboard.click(keyboard.code("CAPS").unwrap());
            view.use_system_layout(cx);
        });
        assert!(caps(cx));
    }

    /// キー間隔は全体設定（`key_gap`）の倍率で種類の既定隙間に乗算される（0でキー同士が接する）。
    #[gpui::test]
    fn the_key_gap_setting_scales_the_gap_between_keys(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let (_, cx) = cx.add_window_view(|_, _| KeyboardView {
            show_settings: false,
            ..ready(&db, "us", KeyboardType::Full)
        });
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        let base = KeyAppearance::for_type(KeyboardType::Full).gap;
        for scale in [1., 2., 0.] {
            cx.update(|window, cx| {
                cx.default_global::<preferences::State>().current.key_gap = scale;
                window.refresh();
            });
            cx.run_until_parked();
            let a = cx.debug_bounds("key-AC01").unwrap();
            let gap = f32::from(cx.debug_bounds("key-AC02").unwrap().left() - a.right());
            assert!((gap - base * scale).abs() < 1e-3, "{scale}: {gap}");
        }
    }

    /// プレビューは実物と同じ配列を `unit` に比例して縮小描画し、押下時に音は再生するが入力文字は送出せず、リピートもしない。
    #[gpui::test]
    fn a_preview_is_scaled_plays_sounds_and_sends_nothing(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let unit = KEY_UNIT / 2.;
        let (view, cx) = cx.add_window_view(|_, _| KeyboardView {
            preview: true,
            unit,
            show_settings: false,
            // OS 配列が未取得でも押下可能。
            source: LayoutSource::System,
            ..ready(&db, "jp", KeyboardType::Full)
        });
        let sent = Rc::new(Cell::new(0));
        let count = sent.clone();
        cx.update(|_, cx| {
            crate::register_input(
                0,
                move |_, _| {
                    count.set(count.get() + 1);
                    Ok(())
                },
                cx,
            )
        });
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        // 配列全体・キー・隙間すべて半分。
        let keys = cx.debug_bounds("virtual-keyboard").unwrap();
        assert_eq!(
            (f32::from(keys.size.width), f32::from(keys.size.height)),
            (
                KeyboardType::Full.width() * unit,
                KeyboardType::Full.height() * unit
            )
        );
        let a = cx.debug_bounds("key-AC01").unwrap();
        let gap = KeyAppearance::for_type(KeyboardType::Full).gap / 2.;
        assert_eq!(
            (f32::from(a.size.width), f32::from(a.size.height)),
            (unit - gap, unit - gap)
        );
        assert_eq!(
            f32::from(cx.debug_bounds("key-AC02").unwrap().left() - a.right()),
            gap
        );
        // 全キーが配列領域内に収まる。
        for key in db
            .keyboard(&Layout::new("jp", ""))
            .unwrap()
            .keycaps(KeyboardType::Full, 0.)
        {
            let name = Box::leak(format!("key-{}", key.name).into_boxed_str());
            let b = cx.debug_bounds(name).unwrap();
            assert!(b.left() >= keys.left() && b.top() >= keys.top(), "{name}");
            assert!(
                b.right() <= keys.right() && b.bottom() <= keys.bottom(),
                "{name}"
            );
        }
        // 押下時に音は再生される。入力文字は送出せず、長押しでもリピートしない。エラー（宛先なし）も発生しない。
        cx.simulate_mouse_down(a.center(), gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        let commands = cx.update(|_, cx| {
            cx.global::<panels::PanelControl>().panels[&0]
                .commands
                .clone()
        });
        assert!(
            matches!(&commands[..], [kernel::PanelCommand::PlayAt { sound, .. }]
                if *sound == kernel::audio::Sound::Wav(TAP_SOUND)),
            "{commands:?}"
        );
        assert!(view.read_with(cx, |view, _| view.repeating.is_none()));
        cx.executor().advance_clock(Duration::from_millis(700));
        cx.run_until_parked();
        cx.simulate_mouse_up(a.center(), gpui::MouseButton::Left, gpui::Modifiers::none());
        assert_eq!(sent.get(), 0);
        assert_eq!(
            cx.update(|_, cx| cx.global::<InputRouting>().error.clone()),
            None
        );
    }

    /// キーへの進入時にホバー音を要求する。同一キーの隙間への手ブレでは再発音せず、隣のキーへ移動すると発音する。
    #[gpui::test]
    fn hovering_a_key_requests_the_hover_sound_once_per_key(cx: &mut TestAppContext) {
        // 同じ移動で重ねて届く要求は最小間隔でまとめるため、描画の所要時間で時計が進まないように止める。
        design::drive::hold();
        let db = Database::bundled().unwrap();
        let view = ready(&db, "us", KeyboardType::Compact);
        let (_, cx) = cx.add_window_view(|_, _| view);
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let a = cx.debug_bounds("key-AC01").unwrap();
        let s = cx.debug_bounds("key-AC02").unwrap();
        // 開いた直後のポインター（左上）が指すボタンの要求を捨て、最短間隔を過ぎさせる。残すと、実行の速さで数が変わる。
        cx.update(|window, cx| design::cue::take(window, cx));
        design::drive::advance(Duration::from_millis(100));
        let mut hovers = |at| {
            cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
            design::drive::advance(Duration::from_millis(100));
            cx.update(|window, cx| design::cue::take(window, cx))
                .into_iter()
                .filter(|(cue, _)| *cue == design::cue::Cue::Hover)
                .count()
        };
        assert_eq!(hovers(a.center()), 1);
        // 隣接キーとの隙間の、このキー側（隙間の 1/4 の位置）。
        let gap = KeyAppearance::for_type(KeyboardType::Compact).gap;
        assert_eq!(hovers(a.top_right() + gpui::point(px(gap / 4.), px(4.))), 0);
        assert_eq!(hovers(a.center()), 0);
        assert_eq!(hovers(s.center()), 1);
    }

    /// 両手で指すと、GPUI のマウスは1つでも、手ごとに指したキーを照らす。手を離れた移動（GPUI が自分で出す移動）は
    /// どちらの手のホバーも変えない。
    #[gpui::test]
    fn each_hand_hovers_its_own_key(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let view = ready(&db, "us", KeyboardType::Compact);
        let (view, cx) = cx.add_window_view(|_, _| view);
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let a = cx.debug_bounds("key-AC01").unwrap().center();
        let l = cx.debug_bounds("key-AC09").unwrap().center();
        let point = |hand: Option<u8>, at, cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| {
                let id = window.window_handle().window_id();
                cx.set_global(components::InputSource(hand, [id].into()));
            });
            cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
            cx.run_until_parked();
        };
        let hovers = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| view.read(cx).pointers.map(|p| p.hover))
        };
        let (code_a, code_l) = (30, 38);
        point(Some(0), a, cx);
        point(Some(1), l, cx);
        assert_eq!(hovers(cx), [Some(code_a), Some(code_l)]);
        // 右手の配送の後に GPUI が出す移動は、左手のキーを消さない。
        point(None, l, cx);
        assert_eq!(hovers(cx), [Some(code_a), Some(code_l)]);
        // キーの外へ出た手だけが消える。
        point(Some(0), gpui::point(px(1690.), px(990.)), cx);
        assert_eq!(hovers(cx), [None, Some(code_l)]);
    }

    /// 指すキーが変わってもキーラベルの層は再描画せず（塗りだけを再描画する）、キーを押して状態が変わると再描画する。
    #[gpui::test]
    fn hovering_redraws_only_the_fills(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let view = ready(&db, "us", KeyboardType::Compact);
        let (view, cx) = cx.add_window_view(|_, _| view);
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let a = cx.debug_bounds("key-AC01").unwrap().center();
        let s = cx.debug_bounds("key-AC02").unwrap().center();
        cx.simulate_mouse_move(a, None, gpui::Modifiers::none());
        cx.run_until_parked();
        let drawn = STATIC_DRAWS.get();
        let fills = FILL_DRAWS.get();
        cx.simulate_mouse_move(s, None, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(cx.update(|_, cx| view.read(cx).pointers[1].hover), Some(31));
        assert_eq!(STATIC_DRAWS.get(), drawn);
        // 塗りも、離れたキーと指したキーの2つだけを再描画する。
        assert_eq!(FILL_DRAWS.get() - fills, 2);
        cx.simulate_mouse_down(s, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(STATIC_DRAWS.get() > drawn);
    }

    /// 押したまま外れた手（コントローラーの切断など、解放が届かない）は、ホバーと押下の両方を解く。もう一方の手は残す。
    #[gpui::test]
    fn a_hand_that_leaves_while_pressing_lets_go_of_its_key(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let view = ready(&db, "us", KeyboardType::Compact);
        let (view, cx) = cx.add_window_view(|_, _| view);
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let l = cx.debug_bounds("key-AC09").unwrap().center();
        let hand = |hand: Option<u8>, cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| {
                let id = window.window_handle().window_id();
                cx.set_global(components::InputSource(hand, [id].into()));
            });
        };
        let pointers = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| view.read(cx).pointers.map(|p| (p.hover, p.press)))
        };
        let (code_a, code_l) = (30, 38);
        hand(Some(1), cx);
        cx.simulate_mouse_move(l, None, gpui::Modifiers::none());
        cx.simulate_mouse_down(l, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        // 打った字で並びが動くことがあるため、押した後の位置で測る。
        let a = cx.debug_bounds("key-AC01").unwrap().center();
        hand(Some(0), cx);
        cx.simulate_mouse_move(a, None, gpui::Modifiers::none());
        cx.simulate_mouse_down(a, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(
            pointers(cx),
            [(Some(code_a), Some(code_a)), (Some(code_l), Some(code_l))]
        );
        cx.simulate_event(gpui::MouseExitEvent {
            position: a,
            pressed_button: Some(gpui::MouseButton::Left),
            modifiers: gpui::Modifiers::none(),
        });
        cx.run_until_parked();
        assert_eq!(pointers(cx), [(None, None), (Some(code_l), Some(code_l))]);
    }

    /// 押したまま種類を切り替えると、押していたキーが新しい種類になくても押下とリピートが残らない。
    #[gpui::test]
    fn switching_the_kind_lets_go_of_pressed_keys(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let view = ready(&db, "us", KeyboardType::Full);
        let (view, cx) = cx.add_window_view(|_, _| view);
        cx.update(|_, cx| crate::register_input(0, |_, _| Ok(()), cx));
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            let id = window.window_handle().window_id();
            cx.set_global(components::InputSource(Some(0), [id].into()));
        });
        let kp1 = cx.debug_bounds("key-KP1").unwrap().center();
        cx.simulate_mouse_move(kp1, None, gpui::Modifiers::none());
        cx.simulate_mouse_down(kp1, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        let pressed =
            |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| view.read(cx).pointers[0].press);
        assert!(pressed(cx).is_some());
        cx.update(|_, cx| {
            cx.default_global::<preferences::State>().current.keyboard = KeyboardType::Compact;
        });
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!(cx.debug_bounds("key-KP1").is_none());
        assert_eq!(pressed(cx), None);
        assert!(cx.update(|_, cx| view.read(cx).repeating.is_none()));
    }

    /// Enter の伸ばし方を変えてキーの並びが動いたら、新しい並びの画像が届くまで新しい押下を受け付けない（まだ見えている
    /// 前の並びの Home を押して PgUp が送られないように）。押しているキーを離すのは止めない。
    #[gpui::test]
    fn presses_wait_for_the_picture_of_a_moved_layout(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let view = ready(&db, "jp", KeyboardType::Full);
        let (view, cx) = cx.add_window_view(|_, _| view);
        cx.update(|_, cx| {
            crate::register_input(0, |_, _| Ok(()), cx);
            cx.default_global::<preferences::State>()
                .current
                .enter_stretch = 1.;
        });
        cx.simulate_resize(gpui::size(px(1800.), px(1000.)));
        cx.run_until_parked();
        let counts = |drawn: u64, received: u64, cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| {
                let state = cx
                    .default_global::<panels::PanelControl>()
                    .panels
                    .entry(0)
                    .or_default();
                state.drawn = drawn;
                state.received = received;
            });
        };
        let pressed =
            |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| view.read(cx).pointers[1].press);
        let home = cx.debug_bounds("key-HOME").unwrap().center();
        // 一つ押して離しておく（押しているキーを離すのは並びが動いても届く）。
        cx.simulate_mouse_move(home, None, gpui::Modifiers::none());
        cx.simulate_mouse_down(home, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        let code = pressed(cx);
        assert!(code.is_some());
        // フレームループが5枚描き、5枚目まで受け取っている。そこで Enter を伸ばすのをやめると並びが左へ詰まる。
        counts(5, 5, cx);
        cx.update(|_, cx| {
            cx.default_global::<preferences::State>()
                .current
                .enter_stretch = 0.;
        });
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_ne!(cx.debug_bounds("key-HOME").unwrap().center(), home);
        cx.simulate_mouse_up(home, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(pressed(cx), None);
        // 前の並びの画像が見えている間は、もとの Home の位置（今は別のキー）を押しても押されない。
        cx.simulate_mouse_down(home, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(pressed(cx), None);
        cx.simulate_mouse_up(home, gpui::MouseButton::Left, gpui::Modifiers::none());
        // 新しい並びで描いた画像（6枚目）が届いたら押せる。
        counts(6, 6, cx);
        let moved = cx.debug_bounds("key-HOME").unwrap().center();
        cx.simulate_mouse_move(moved, None, gpui::Modifiers::none());
        cx.simulate_mouse_down(moved, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(pressed(cx), code);
    }

    /// キーの見た目の外でも、隙間（半分まで）や角丸の外に当たればそのキーが押下される（レーザーの手ブレによる押下失敗を防止する）。
    #[gpui::test]
    fn pressing_the_gap_or_corner_next_to_a_key_presses_it(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let view = ready(&db, "us", KeyboardType::Compact);
        let (_, cx) = cx.add_window_view(|_, _| view);
        // 宛先未登録だと押下ごとにエラー行が表示されてキーが下方にずれ、次の押下位置が別のキーに当たる。
        cx.update(|_, cx| crate::register_input(0, |_, _| Ok(()), cx));
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let key = cx.debug_bounds("key-SPCE").unwrap();
        // 下側隙間のこのキー側（隙間の 1/4 の位置）と、角丸により欠けた角。
        let gap = KeyAppearance::for_type(KeyboardType::Compact).gap;
        for at in [
            key.bottom_left() + gpui::point(key.size.width / 2., px(gap / 4.)),
            key.origin + gpui::point(px(1.), px(1.)),
        ] {
            cx.simulate_click(at, gpui::Modifiers::none());
            let commands = cx.update(|_, cx| {
                let ctl = cx.global_mut::<panels::PanelControl>();
                std::mem::take(&mut ctl.panels.get_mut(&0).unwrap().commands)
            });
            assert!(
                matches!(
                    commands.first(),
                    Some(kernel::PanelCommand::PlayAt { sound, .. })
                        if *sound == kernel::audio::Sound::Wav(SPACEBAR_SOUND)
                ),
                "{at:?}: {commands:?}"
            );
        }
    }

    fn layout_of(view: &gpui::Entity<KeyboardView>, cx: &mut TestAppContext) -> Option<Layout> {
        view.read_with(cx, |view, _| {
            view.keyboard.as_ref().map(|k| {
                let l = &k.layout;
                Layout::new(&l.name, &l.variant)
            })
        })
    }

    #[gpui::test]
    fn os_layout_and_ime_changes_request_the_corresponding_variant(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let view = cx.new(|_| ready(&db, "us", KeyboardType::Full));
        let follow = |os: (&str, &str), cx: &mut TestAppContext| {
            view.update(cx, |view, cx| {
                view.settings.layout = Some((os.0.into(), os.1.into()));
                view.follow_system(cx);
                (view.requested.clone(), view.generation, view.loading)
            })
        };
        let (requested, generation, loading) = follow(("jp", "kana"), cx);
        assert_eq!((requested, loading), (Layout::new("jp", "kana"), true));
        // 要求済みの配列と同一であれば再要求しない。
        assert_eq!(follow(("jp", "kana"), cx).1, generation);
        // 前の配列が構築完了する前に変更された場合、後の配列のみが反映される。
        let (requested, ..) = follow(("us", "dvorak"), cx);
        assert_eq!(requested, Layout::new("us", "dvorak"));
        cx.run_until_parked();
        assert_eq!(layout_of(&view, cx), Some(Layout::new("us", "dvorak")));
    }

    /// 新規キーボードのキーは共有データベースから構築でき次第即座に反映される（OS 状態のポーリング周期を待たない）。
    /// 以前はビューごとに読み込みを開始していたため、初回表示時にディスク I/O 待ちでキーのないカードが表示されていた。
    #[gpui::test]
    fn a_new_keyboard_gets_its_keys_without_waiting_for_the_poll(cx: &mut TestAppContext) {
        // 起動時の先読み（`keyboard::preload`）と同じく、データベースを読み込み済みにしておく。
        assert!(database().is_ok());
        let view = cx.new(|cx| KeyboardView::new(0, cx));
        // 時計を進めない（100ms ごとのポーリングは実行されない）。
        cx.run_until_parked();
        assert_eq!(layout_of(&view, cx), Some(Layout::new("us", "")));
        view.read_with(cx, |view, _| {
            assert!(!view.loading && !view.layouts.is_empty());
        });
    }

    #[gpui::test]
    fn shift_updates_rendered_letters_symbols_and_kana_legends(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        for layout in ["us", "de", "jp"] {
            let mut view = ready(&db, layout, KeyboardType::Compact);
            if layout == "jp" {
                view.keyboard = Some(db.keyboard(&Layout::new("jp", "kana")).unwrap());
            }
            let (_, cx) = cx.add_window_view(|_, _| view);
            cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
            cx.run_until_parked();
            if layout == "jp" {
                // かな入力の配列: かな（ひらがなの刻印）が主、Shift のかなを上、英字を下に併記する。
                assert!(cx.debug_bounds("legend-AD03-い").is_some());
                assert!(cx.debug_bounds("shift-AD03-ぃ").is_some());
                assert!(cx.debug_bounds("script-AD03-e").is_some());
            } else {
                assert!(cx.debug_bounds("legend-AC01-a").is_some());
                // Shift で打つ記号を、主字の下に薄く添える。
                assert!(cx.debug_bounds("shift-AE01-!").is_some());
            }
            assert!(cx.debug_bounds("icon-LFSH-regular").is_some());
            // 点のあるキーは、消灯中も暗い点を出す。
            assert!(cx.debug_bounds("latch-off-LFSH").is_some());
            assert!(cx.debug_bounds("latch-LFSH").is_none());
            let at = cx.debug_bounds("key-LFSH").unwrap().center();
            cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.run_until_parked();
            // 単押しの Shift（次の1打だけ）: アイコンが塗りになり、固定の点は消灯のまま。
            assert!(cx.debug_bounds("icon-LFSH-fill").is_some());
            assert!(cx.debug_bounds("latch-LFSH").is_none());
            assert!(cx.debug_bounds("latch-off-LFSH").is_some());
            if layout == "jp" {
                assert!(cx.debug_bounds("legend-AD03-ぃ").is_some());
                assert!(cx.debug_bounds("script-AD03-E").is_some());
            } else {
                assert!(cx.debug_bounds("legend-AC01-A").is_some());
                assert!(cx.debug_bounds("legend-AE01-!").is_some());
                assert!(cx.debug_bounds("shift-AE01-1").is_some());
                assert!(
                    cx.debug_bounds(if layout == "us" {
                        "legend-AE02-@"
                    } else {
                        "legend-AE02-\""
                    })
                    .is_some()
                );
            }
            // 二度押しで固定: 塗りのまま、上の角に点（左 Shift は左上、右 Shift は右上）。
            cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(cx.debug_bounds("icon-LFSH-fill").is_some());
            assert!(cx.debug_bounds("latch-off-LFSH").is_none());
            let dot = cx.debug_bounds("latch-LFSH").unwrap();
            let key = cx.debug_bounds("key-LFSH").unwrap();
            assert!(dot.center().x < key.center().x && dot.center().y < key.center().y);
            let dot = cx
                .debug_bounds("latch-RTSH")
                .or_else(|| cx.debug_bounds("latch-off-RTSH"))
                .unwrap();
            let key = cx.debug_bounds("key-RTSH").unwrap();
            assert!(dot.center().x > key.center().x && dot.center().y < key.center().y);
            // 三度押しで解除。
            cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(cx.debug_bounds("icon-LFSH-regular").is_some());
            assert!(cx.debug_bounds("latch-LFSH").is_none());
            assert!(cx.debug_bounds("latch-off-LFSH").is_some());
        }
    }

    #[gpui::test]
    fn icons_sit_in_the_bottom_corner_on_their_side_of_the_keyboard(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        // アイコンと、角に寄せる名前（Esc・修飾キー・Num Lock・テンキーの移動の機能）。
        // JIS の英数キーも、Shift で Caps Lock になるため Caps Lock のアイコンで刻印する。
        let common = [
            ("TAB", "icon-TAB-regular", true),
            ("CAPS", "icon-CAPS-regular", true),
            ("LFSH", "icon-LFSH-regular", true),
            ("RTSH", "icon-RTSH-regular", false),
            ("BKSP", "icon-BKSP-regular", false),
            ("RTRN", "icon-RTRN-regular", false),
            ("ESC", "corner-ESC-Esc", true),
            ("LCTL", "corner-LCTL-Ctrl", true),
            ("RCTL", "corner-RCTL-Ctrl", false),
            ("LALT", "corner-LALT-Alt", true),
            ("LWIN", "corner-LWIN-Super", true),
            ("NMLK", "corner-NMLK-NumLk", false),
            ("KP7", "corner-KP7-Home", false),
            ("KP3", "corner-KP3-PgDn", false),
            ("KPDL", "corner-KPDL-Del", false),
            // フルサイズでも、スペースの右の Alt は右下。
            ("RALT", "corner-RALT-Alt", false),
        ];
        for (layout, extra) in [
            ("us", vec![("MENU", "icon-MENU-regular", false)]),
            (
                "jp",
                vec![
                    ("TLDE", "icon-TLDE-regular", true),
                    // 無変換・変換・かなは字のまま角に寄せる。
                    ("MUHE", "corner-MUHE-無変換", true),
                    ("HENK", "corner-HENK-変換", false),
                    ("HKTG", "corner-HKTG-かな", false),
                ],
            ),
        ] {
            let (_, cx) = cx.add_window_view(|_, _| ready(&db, layout, KeyboardType::Full));
            cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
            cx.run_until_parked();
            for (name, mark, left) in common.into_iter().chain(extra) {
                let key = cx
                    .debug_bounds(KEY_SELECTORS.iter().find(|s| s[4..] == *name).unwrap())
                    .unwrap_or_else(|| panic!("{layout}: no key {name}"));
                let mark = cx
                    .debug_bounds(mark)
                    .unwrap_or_else(|| panic!("{layout}: {name} has no {mark}"));
                assert!(mark.center().y > key.center().y, "{layout}: {name}");
                assert_eq!(mark.center().x < key.center().x, left, "{layout}: {name}");
                assert!(
                    mark.origin.x >= key.origin.x
                        && mark.origin.y >= key.origin.y
                        && mark.bottom_right().x <= key.bottom_right().x
                        && mark.bottom_right().y <= key.bottom_right().y,
                    "{layout}: {name}"
                );
            }
            // ファンクションキーと矢印キーの上の9キーの名前は下の中央（アイコンは置かない）。
            for (name, mark) in [
                ("key-FK01", "corner-FK01-F1"),
                ("key-FK12", "corner-FK12-F12"),
                ("key-PRSC", "corner-PRSC-PrtSc"),
                ("key-SCLK", "corner-SCLK-ScrLk"),
                ("key-PAUS", "corner-PAUS-Pause"),
                ("key-INS", "corner-INS-Ins"),
                ("key-HOME", "corner-HOME-Home"),
                ("key-PGUP", "corner-PGUP-PgUp"),
                ("key-DELE", "corner-DELE-Del"),
                ("key-END", "corner-END-End"),
                ("key-PGDN", "corner-PGDN-PgDn"),
            ] {
                let key = cx.debug_bounds(name).unwrap();
                let mark = cx
                    .debug_bounds(mark)
                    .unwrap_or_else(|| panic!("{layout}: {name} has no {mark}"));
                assert!(mark.center().y > key.center().y, "{layout}: {name}");
                assert!(
                    (mark.center().x - key.center().x).abs() < px(1.),
                    "{layout}: {name}"
                );
            }
            // テンキーは Num Lock の状態によらず数字が主字。スペースキーは無地。
            assert!(cx.debug_bounds("legend-KP7-7").is_some(), "{layout}");
            assert!(cx.debug_bounds("legend-SPCE-Space").is_none(), "{layout}");
        }
    }

    const KEY_SELECTORS: [&str; 22] = [
        "key-TAB", "key-CAPS", "key-LFSH", "key-RTSH", "key-BKSP", "key-RTRN", "key-ESC",
        "key-LCTL", "key-RCTL", "key-LALT", "key-LWIN", "key-NMLK", "key-KP7", "key-KP3",
        "key-KPDL", "key-MENU", "key-TLDE", "key-SPCE", "key-RALT", "key-MUHE", "key-HENK",
        "key-HKTG",
    ];

    /// キャレットで描くのは移動の機能の矢印だけ。字として入力する矢印（de の `AD06` の AltGr の `←`、AltGr を固定した
    /// ときの主字）は字として測って描く。
    #[test]
    fn arrows_typed_as_characters_stay_characters() {
        let db = Database::bundled().unwrap();
        let glyphs = |keyboard: &Keyboard, name: &str| {
            let keys = keyboard.keycaps(KeyboardType::Full, 1.);
            let key = keys.iter().find(|k| k.name == name).unwrap();
            let mut measure = |text: &str, size: f32, _| text.chars().count() as f32 * size * 0.6;
            legend::decorate(keyboard, key, None, 60., 60., 1., &mut measure)
                .into_iter()
                .filter_map(|p| p.glyph().cloned())
                .map(|g| (g.text, g.role, g.caret))
                .collect::<Vec<_>>()
        };
        let mut de = db.keyboard(&Layout::new("de", "")).unwrap();
        assert!(glyphs(&de, "AD06").contains(&("←".into(), Role::AltGr, false)));
        assert!(glyphs(&de, "LEFT").contains(&("←".into(), Role::Main, true)));
        assert!(glyphs(&de, "KP4").contains(&("←".into(), Role::Corner, true)));
        de.click(de.code("RALT").unwrap());
        assert!(glyphs(&de, "AD06").contains(&("←".into(), Role::Main, false)));
    }

    /// 矢印キーとテンキーの移動の機能の矢印は、字ではなくキャレットのアイコン（正方形）で、キーの内側に描く。
    /// 矢印キーは中央。
    #[gpui::test]
    fn arrows_are_drawn_as_carets(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let (_, cx) = cx.add_window_view(|_, _| ready(&db, "us", KeyboardType::Full));
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        for (key, glyph, centred) in [
            ("UP", "legend-UP-↑", true),
            ("DOWN", "legend-DOWN-↓", true),
            ("LEFT", "legend-LEFT-←", true),
            ("RGHT", "legend-RGHT-→", true),
            ("KP8", "corner-KP8-↑", false),
            ("KP4", "corner-KP4-←", false),
        ] {
            let bounds = cx.debug_bounds(glyph).unwrap_or_else(|| panic!("{glyph}"));
            let cap = cx
                .debug_bounds(Box::leak(format!("key-{key}").into_boxed_str()))
                .unwrap();
            assert!(
                (f32::from(bounds.size.width) - f32::from(bounds.size.height)).abs() < 0.01,
                "{glyph}: {bounds:?}"
            );
            assert!(bounds.size.width > px(4.), "{glyph}");
            assert!(
                bounds.left() >= cap.left()
                    && bounds.right() <= cap.right()
                    && bounds.top() >= cap.top()
                    && bounds.bottom() <= cap.bottom(),
                "{glyph}: {bounds:?} in {cap:?}"
            );
            if centred {
                let off = bounds.center() - cap.center();
                assert!(
                    f32::from(off.x).abs() < 0.5 && f32::from(off.y).abs() < 0.5,
                    "{glyph}: {off:?}"
                );
            }
        }
    }

    /// 1つのキーのキーラベル（[`legend::decorate`] の置き方）の決まりを確認し、外れたものを返す。`width`×`height` は
    /// 見た目の大きさ（縮尺1）。
    fn decoration_failures(
        keyboard: &Keyboard,
        key: &Keycap,
        marks: &[legend::Placed],
        width: f32,
        height: f32,
        gap: f32,
    ) -> Vec<String> {
        use legend::{DOT_INSET, DOT_SIZE, ICON_INSET, ICON_SIZE, MAIN_MIN, Role, SUB_MIN};
        let mut failures = Vec::new();
        let mut fail = |what: String| failures.push(what);
        let code = key.code;
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        let on_left = legend::icon_on_left(key.x + key.width / 2.);
        let texts: Vec<_> = marks.iter().filter_map(|m| m.glyph()).collect();
        let icons = marks
            .iter()
            .filter(|m| matches!(m.mark, Mark::Icon { .. }))
            .count();
        let dots: Vec<_> = marks
            .iter()
            .filter_map(|m| match m.mark {
                Mark::Dot { lit } => Some((m, lit)),
                _ => None,
            })
            .collect();
        for (i, m) in marks.iter().enumerate() {
            if !legend::inside(key, m, width, height, 1., gap) {
                fail(format!("{m:?} is outside the key"));
            }
            for other in &marks[i + 1..] {
                if m.overlaps(other) {
                    fail(format!("{m:?} overlaps {other:?}"));
                }
            }
        }
        for g in &texts {
            let floor = if g.role == Role::Main {
                MAIN_MIN
            } else {
                SUB_MIN
            };
            if g.size < floor {
                fail(format!("{g:?} is smaller than {floor}"));
            }
            // 角の名前は、固定を示す右上の点の帯に掛からない（点のないキーでも、点の位置は空けておく）。
            if g.role == Role::Corner && g.top < DOT_INSET + DOT_SIZE {
                fail(format!("{g:?} reaches the lock dot's band"));
            }
            // 移動の機能の矢印はキャレットのアイコン（字の大きさの正方形）。
            if g.caret && !near(g.width, g.size) {
                fail(format!("{g:?} is not a square caret"));
            }
        }
        // 点: 点のあるキーには上の角（左半分のキーは左上、右半分のキーと移動キー・テンキーは右上）に1つ（固定して
        // いる間だけ点灯）、それ以外のキーにはない。
        match (keyboard.has_lock_indicator(code), &dots[..]) {
            (false, []) => {}
            (true, [(dot, lit)]) => {
                let locked = keyboard.latch(code) == Latch::Locked;
                let side = if on_left {
                    near(dot.left, DOT_INSET)
                } else {
                    near(dot.right(), width - DOT_INSET)
                };
                if *lit != locked
                    || !side
                    || !near(dot.top, DOT_INSET)
                    || !near(dot.width, DOT_SIZE)
                {
                    fail(format!("lock dot {dot:?} (locked: {locked})"));
                }
            }
            (want, dots) => fail(format!("lock dot expected: {want}, found {}", dots.len())),
        }
        // 下の角の位置（左半分のキーは左下、右半分のキーと移動キー・テンキーは右下）。
        let in_corner = |left: f32, right: f32, bottom: f32| {
            near(bottom, height - ICON_INSET)
                && if on_left {
                    near(left, ICON_INSET)
                } else {
                    near(right, width - ICON_INSET)
                }
        };
        if key.name == "SPCE" {
            if !marks.is_empty() {
                fail(format!("space shows {marks:?}"));
            }
        } else if keyboard.icon(code).is_some() {
            // アイコンのキー: アイコンだけを下の角に。
            let icon = marks.iter().find(|m| matches!(m.mark, Mark::Icon { .. }));
            match icon {
                Some(icon) if icons == 1 && texts.is_empty() => {
                    if !in_corner(icon.left, icon.right(), icon.bottom())
                        || !near(icon.width, ICON_SIZE)
                    {
                        fail(format!("icon {icon:?} is not in its corner"));
                    }
                }
                _ => fail(format!("icon key shows {marks:?}")),
            }
        } else if keyboard.corner_label(code).is_some() {
            // 角の名前: 名前だけを下の角に。
            match &texts[..] {
                [g] if icons == 0 && g.role == Role::Corner => {
                    if !in_corner(g.left, g.right(), g.bottom()) {
                        fail(format!("corner label {g:?} is not in its corner"));
                    }
                }
                _ => fail(format!("corner-label key shows {marks:?}")),
            }
        } else if keyboard.bottom_label(code).is_some() {
            // ファンクションキーと矢印キーの上の9キー: 名前だけを下の中央に。
            match &texts[..] {
                [g] if icons == 0 => {
                    if (g.left + g.right() - width).abs() > 0.5
                        || !near(g.bottom(), height - ICON_INSET)
                    {
                        fail(format!("bottom label {g:?} is not centred at the bottom"));
                    }
                }
                _ => fail(format!("bottom-label key shows {marks:?}")),
            }
        } else {
            // 文字のキー: 主字が1つだけ（補助の字はいくつでも。今の水準に字の無いキーは主字なし）。アイコンはない。
            let mains = texts.iter().filter(|g| g.role == Role::Main).count();
            let want = usize::from(!keyboard.legend(code).main.is_empty());
            if icons > 0 || mains != want {
                fail(format!("character key shows {marks:?}"));
            }
            // 主字はキーの中央（角の名前のあるテンキーでは、その上に上げるので横だけ）。
            let corner = keyboard.legend(code).corner.is_some();
            for g in texts.iter().filter(|g| g.role == Role::Main) {
                if (g.left + g.right() - width).abs() > 0.5
                    || (!corner && (g.top + g.bottom() - height).abs() > 0.5)
                {
                    fail(format!("main {g:?} is not centred"));
                }
            }
        }
        failures
    }

    /// 全配列・全種類（6角形の Enter は右端をいちばん伸ばした並びも）・Shift の有無と固定で、キーのキーラベルのすべて
    /// （主字・補助の字・かな・AltGr、角と下の中央の名前、アイコン、固定の点、キャレット）が決まりどおりに置かれる
    /// （[`decoration_failures`]）。字は実際のフォントの字幅で測る。
    #[test]
    fn legends_fit_inside_their_keys_on_every_layout() {
        // headless のプラットフォームの文字処理は字幅を一律にする代替のため、パネルの描画と同じ文字処理で測る。
        let text_system = kernel::rendering::gpui::text_system();
        let mut app =
            TestAppContext::build_with_text_system(gpui::TestDispatcher::new(0), None, text_system);
        app.update(design::font::install);
        let db = Database::bundled().unwrap();
        let cx = app.add_empty_window();
        let failures = cx.update(|window, _| {
            let mut measure = |text: &str, size: f32, bold: bool| {
                let weight = if bold {
                    gpui::FontWeight::BOLD
                } else {
                    gpui::FontWeight::NORMAL
                };
                f32::from(gpui::with_text_exact(true, || {
                    design::font::width(text.to_string(), size, weight, window)
                }))
            };
            // 実際のフォントで測っている（字ごとに幅が違う）ことを確認する。
            assert!(
                measure("W", 19., true) > measure("i", 19., true) * 1.5,
                "the text system does not measure real fonts"
            );
            let mut failures = Vec::new();
            let (mut checked, mut lit, mut stretched_layouts) = (0, 0, 0);
            for layout in &db.layouts {
                let place = format!("{}({})", layout.name, layout.variant);
                let mut keyboard = match db.keyboard(layout) {
                    Ok(keyboard) => keyboard,
                    Err(error) => {
                        failures.push(format!("{place}: the layout does not build: {error}"));
                        continue;
                    }
                };
                let stretches: &[f32] = if keyboard.stepped_enter() {
                    stretched_layouts += 1;
                    &[0., preferences::ENTER_STRETCH_MAX]
                } else {
                    &[0.]
                };
                let Some(shift) = keyboard.code("LFSH") else {
                    failures.push(format!("{place}: no left Shift"));
                    continue;
                };
                // そのまま・Shift（次の1打だけ）・Shift の固定。押すたびに、その状態に変わったことを確認する。
                for (state, want) in [
                    ("", Latch::Off),
                    (" +Shift", Latch::Once),
                    (" +Shift locked", Latch::Locked),
                ] {
                    if !state.is_empty() {
                        keyboard.click(shift);
                    }
                    if keyboard.latch(shift) != want {
                        failures.push(format!(
                            "{place}{state}: the left Shift is {:?}",
                            keyboard.latch(shift)
                        ));
                    }
                    // キー間隔はふだんの倍率で調べ、Shift を押していない状態では、キーがいちばん小さくなる最大の倍率
                    // （`KEY_GAP_MAX`）でも調べる（全部の状態を最大の倍率でも調べると時間が掛かりすぎる）。
                    let gaps: &[f32] = if state.is_empty() {
                        &[1., preferences::KEY_GAP_MAX]
                    } else {
                        &[1.]
                    };
                    for (kind, &scale) in KeyboardType::ALL
                        .into_iter()
                        .flat_map(|kind| gaps.iter().map(move |scale| (kind, scale)))
                    {
                        let gap = KeyAppearance::for_type(kind).gap * scale;
                        for &stretch in stretches {
                            for key in keyboard.keycaps(kind, stretch) {
                                let (width, height) =
                                    (key.width * KEY_UNIT - gap, key.height * KEY_UNIT - gap);
                                let marks = legend::decorate(
                                    &keyboard,
                                    &key,
                                    None,
                                    width,
                                    height,
                                    1.,
                                    &mut measure,
                                );
                                checked += marks.len();
                                lit += marks
                                    .iter()
                                    .filter(|m| m.mark == Mark::Dot { lit: true })
                                    .count();
                                let place = format!(
                                    "{place} {kind:?}+{stretch}u gap×{scale} {}{state}",
                                    key.name
                                );
                                failures.extend(
                                    decoration_failures(
                                        &keyboard, &key, &marks, width, height, gap,
                                    )
                                    .into_iter()
                                    .map(|failure| format!("{place}: {failure}")),
                                );
                                // 文字のキーの補助の字は、読める大きさで収まるなら抜けない。
                                if keyboard.icon(key.code).is_none()
                                    && keyboard.corner_label(key.code).is_none()
                                    && keyboard.bottom_label(key.code).is_none()
                                {
                                    let glyphs: Vec<_> =
                                        marks.iter().filter_map(|m| m.glyph()).collect();
                                    failures.extend(
                                        legend::readable_subs_left_out(
                                            &keyboard.legend(key.code),
                                            &glyphs,
                                            width,
                                            height,
                                            1.,
                                            &mut measure,
                                        )
                                        .into_iter()
                                        .map(|failure| format!("{place}: {failure}")),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            assert!(checked > 300_000, "only {checked} marks were checked");
            assert!(lit > 1000, "the locked Shift lit only {lit} dots");
            assert!(
                stretched_layouts > 50,
                "only {stretched_layouts} layouts have a stepped Enter"
            );
            failures
        });
        assert!(
            failures.is_empty(),
            "{} marks are misplaced:\n{}",
            failures.len(),
            failures[..failures.len().min(200)].join("\n")
        );
    }

    /// 描画は置き方（[`legend::decorate`]）のとおり: 代表的な配列（ANSI・JIS・ISO・韓国・キリル）と3種類、Shift の有無で、
    /// 刻印のすべてが計画した場所に描かれ、計画にない刻印は描かれない。
    #[gpui::test]
    fn the_drawn_legends_follow_the_plan(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        for (name, variant) in [
            ("us", ""),
            ("jp", ""),
            ("de", ""),
            ("kr", "kr104"),
            ("ru", ""),
        ] {
            for kind in KeyboardType::ALL {
                let layout = Layout::new(name, variant);
                let view = KeyboardView {
                    keyboard: Some(db.keyboard(&layout).unwrap()),
                    requested: layout,
                    ..ready(&db, "us", kind)
                };
                let (view, cx) = cx.add_window_view(|_, _| view);
                cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
                cx.run_until_parked();
                // Shift を押す前の計画にあった刻印（押した後の計画にないものは、押した後に残っていてはいけない）。
                let mut before = std::collections::HashSet::new();
                for shifted in [false, true] {
                    if shifted {
                        let at = cx.debug_bounds("key-LFSH").unwrap().center();
                        cx.simulate_click(at, gpui::Modifiers::none());
                        cx.run_until_parked();
                        // クリックが届いて Shift が掛かったこと（届かないと、押す前と同じ計画と描画で通ってしまう）。
                        let latch = view.read_with(cx, |view, _| {
                            let keyboard = view.keyboard.as_ref().unwrap();
                            keyboard.latch(keyboard.code("LFSH").unwrap())
                        });
                        assert_eq!(latch, Latch::Once, "{name} {kind:?}");
                    }
                    let keys = view.read_with(cx, |view, _| {
                        view.keyboard.as_ref().unwrap().keycaps(kind, 0.)
                    });
                    let caps: Vec<_> = keys
                        .iter()
                        .map(|key| {
                            cx.debug_bounds(Box::leak(format!("key-{}", key.name).into_boxed_str()))
                                .unwrap_or_else(|| panic!("{name} {kind:?} {}", key.name))
                        })
                        .collect();
                    // 刻印ごとの名前（`debug_selector`）と計画した位置。
                    let plans = cx.update(|window, cx| {
                        let keyboard = view.read(cx).keyboard.as_ref().unwrap();
                        let mut measure = |text: &str, size: f32, bold: bool| {
                            let weight = if bold {
                                gpui::FontWeight::BOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            };
                            f32::from(gpui::with_text_exact(true, || {
                                design::font::width(text.to_string(), size, weight, window)
                            }))
                        };
                        keys.iter()
                            .zip(&caps)
                            .map(|(key, cap)| {
                                let (width, height) =
                                    (f32::from(cap.size.width), f32::from(cap.size.height));
                                legend::decorate(
                                    keyboard,
                                    key,
                                    None,
                                    width,
                                    height,
                                    1.,
                                    &mut measure,
                                )
                                .into_iter()
                                .map(|m| {
                                    let selector = match &m.mark {
                                        Mark::Icon { .. } => format!(
                                            "legend-{}-{}",
                                            key.name,
                                            keyboard.label(key.code)
                                        ),
                                        Mark::Text { glyph, .. } => format!(
                                            "{}-{}-{}",
                                            glyph.role.selector(),
                                            key.name,
                                            glyph.text
                                        ),
                                        Mark::Lock => format!("lock-{}", key.name),
                                        Mark::Dot { lit: true } => {
                                            format!("latch-{}", key.name)
                                        }
                                        Mark::Dot { lit: false } => {
                                            format!("latch-off-{}", key.name)
                                        }
                                    };
                                    (selector, m)
                                })
                                .collect::<Vec<_>>()
                            })
                            .collect::<Vec<_>>()
                    });
                    // アイコンは、効いているか（`on`）で塗りと線を描き分ける。その内側の名前も計画に入れる。
                    let icon_state = |key: &str, on: bool| {
                        format!("icon-{key}-{}", if on { "fill" } else { "regular" })
                    };
                    let planned: std::collections::HashSet<String> = keys
                        .iter()
                        .zip(&plans)
                        .flat_map(|(key, marks)| {
                            marks.iter().flat_map(|(selector, m)| {
                                let state = match m.mark {
                                    Mark::Icon { on, .. } => Some(icon_state(&key.name, on)),
                                    _ => None,
                                };
                                std::iter::once(selector.clone()).chain(state)
                            })
                        })
                        .collect();
                    for ((key, cap), marks) in keys.iter().zip(&caps).zip(plans) {
                        let place =
                            format!("{name}({variant}) {kind:?} {} shifted: {shifted}", key.name);
                        // 名前ごとに、描いた数と位置を計画と照合する（同じ名前で余分に描いた刻印も見つける）。
                        let mut by_selector: Vec<(String, Vec<legend::Placed>)> = Vec::new();
                        for (selector, m) in marks {
                            if let Mark::Icon { on, .. } = m.mark {
                                let state = icon_state(&key.name, on);
                                assert_eq!(
                                    cx.debug_bounds_all(&state).len(),
                                    1,
                                    "{place}: {state} is not drawn exactly once"
                                );
                            }
                            match by_selector.iter_mut().find(|(s, _)| *s == selector) {
                                Some((_, planned)) => planned.push(m),
                                None => by_selector.push((selector, vec![m])),
                            }
                        }
                        for (selector, planned) in by_selector {
                            let drawn = cx.debug_bounds_all(&selector);
                            assert_eq!(
                                drawn.len(),
                                planned.len(),
                                "{place}: {selector} is drawn {} times, planned {}",
                                drawn.len(),
                                planned.len()
                            );
                            // 大きさは描画でピクセルに丸められるので 1px まで許す。
                            for m in &planned {
                                assert!(
                                    drawn.iter().any(|d| {
                                        let at = d.origin - cap.origin;
                                        (f32::from(at.x) - m.left).abs() < 0.5
                                            && (f32::from(at.y) - m.top).abs() < 0.5
                                            && (f32::from(d.size.width) - m.width).abs() < 1.
                                            && (f32::from(d.size.height) - m.height).abs() < 1.
                                    }),
                                    "{place}: {selector} is drawn at {drawn:?}, planned {m:?}"
                                );
                            }
                        }
                    }
                    // 描かれた刻印は計画のとおりで、計画にない刻印（Shift を押す前の字や、計画に一度もない字）は無い。
                    let drawn: std::collections::HashSet<String> = cx
                        .debug_selectors()
                        .into_iter()
                        .filter(|selector| {
                            // 刻印の名前の接頭辞で選ぶ（今の種類に無いキーの刻印が残っていても見つける）。
                            [
                                legend::Role::Main,
                                legend::Role::Shift,
                                legend::Role::AltGr,
                                legend::Role::Script,
                                legend::Role::ScriptShift,
                                legend::Role::Corner,
                            ]
                            .into_iter()
                            .map(legend::Role::selector)
                            .chain(["latch", "latch-off", "icon"])
                            .any(|prefix| selector.starts_with(&format!("{prefix}-")))
                        })
                        .collect();
                    assert_eq!(
                        drawn.difference(&planned).collect::<Vec<_>>(),
                        Vec::<&String>::new(),
                        "{name}({variant}) {kind:?} shifted: {shifted}: legends drawn but not planned"
                    );
                    if shifted && name == "us" {
                        assert!(before.contains("legend-AE01-1"));
                        assert!(!planned.contains("legend-AE01-1"));
                    }
                    before = planned;
                }
            }
        }
    }

    /// Shift で主字と補助の字が入れ替わるとき、字は元の場所から新しい場所へ、大きさを変えながら ease-in-out で動く
    /// （かなのキーのように3字以上あるキーも、動き終えると計画どおりに収まる）。
    #[gpui::test]
    fn shift_swaps_the_main_and_sub_glyphs_with_a_morph(cx: &mut TestAppContext) {
        design::drive::hold();
        let db = Database::bundled().unwrap();
        for layout in ["us", "jp"] {
            let (_, cx) = cx.add_window_view(|_, _| ready(&db, layout, KeyboardType::Compact));
            cx.update(|_, cx| cx.set_global(design::Motion::default()));
            cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
            cx.run_until_parked();
            let bounds = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
                cx.debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{layout}: {selector}"))
            };
            let redraw = |cx: &mut gpui::VisualTestContext, by: u64| {
                design::drive::advance(Duration::from_millis(by));
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            };
            let (main, sub) = (bounds(cx, "legend-AE01-1"), bounds(cx, "shift-AE01-!"));
            // 日本語の配列は、かなも添えた3字のキー。
            let kana = (layout == "jp").then(|| bounds(cx, "script-AE01-ぬ"));
            let at = bounds(cx, "key-LFSH").center();
            cx.simulate_click(at, gpui::Modifiers::none());
            cx.run_until_parked();
            let half = design::animation::Motion::Morph.duration_ms() / 2;
            redraw(cx, half);
            // 途中: 補助の字だった字は、補助の字の場所と主字の場所の間にあり、大きさも間。
            let rising = bounds(cx, "legend-AE01-!");
            let between = |v: gpui::Pixels, a: gpui::Pixels, b: gpui::Pixels| {
                v > a.min(b) + px(0.5) && v < a.max(b) - px(0.5)
            };
            assert!(
                between(rising.top(), sub.top(), main.top())
                    && between(rising.size.height, sub.size.height, main.size.height),
                "{layout}: {rising:?} is not between {sub:?} and {main:?}"
            );
            redraw(cx, half + 50);
            // 動き終えると、新しい主字は前の主字と同じ大きさで、前の主字は補助の字になる。
            assert_eq!(bounds(cx, "legend-AE01-!").size.height, main.size.height);
            assert_eq!(bounds(cx, "shift-AE01-1").size.height, sub.size.height);
            assert!(cx.debug_bounds("legend-AE01-1").is_none());
            if let Some(kana) = kana {
                assert_eq!(
                    bounds(cx, "script-AE01-ぬ"),
                    kana,
                    "入れ替わらない字は動かない"
                );
            }
        }
    }

    #[gpui::test]
    fn holding_a_letter_starts_and_releasing_it_stops_repeat(cx: &mut TestAppContext) {
        let db = Database::bundled().unwrap();
        let (view, cx) = cx.add_window_view(|_, _| ready(&db, "us", KeyboardType::Compact));
        let sent = Rc::new(Cell::new(0));
        let count = sent.clone();
        cx.update(|_, cx| {
            crate::register_input(
                0,
                move |_, _| {
                    count.set(count.get() + 1);
                    Ok(())
                },
                cx,
            )
        });
        cx.simulate_resize(gpui::size(px(1700.), px(1000.)));
        cx.run_until_parked();
        let at = cx.debug_bounds("key-AC01").unwrap().center();
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
        assert_eq!(
            view.read_with(cx, |view, _| view
                .repeating
                .as_ref()
                .map(|(_, input, _, _)| input.stroke.text.clone())),
            Some("a".into())
        );
        cx.run_until_parked();
        assert_eq!(sent.get(), 1);
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
        assert!(view.read_with(cx, |view, _| view.repeating.is_none()));
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(sent.get(), 2);
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        assert_eq!(sent.get(), 2, "the previous hold must not repeat");
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert_eq!(sent.get(), 3, "the new hold should repeat");
        // 長押しのまま配列が替わると、前の配列の字を打ち続けない。
        view.update(cx, |view, cx| {
            view.loading = true;
            let dvorak = db.keyboard(&Layout::new("us", "dvorak"));
            view.loaded(view.generation, dvorak, cx);
        });
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert_eq!(sent.get(), 3, "switching the layout ends the hold");
        cx.simulate_mouse_up(
            at + gpui::point(px(100.), px(0.)),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        assert!(view.read_with(cx, |view, _| view.repeating.is_none()));
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert_eq!(sent.get(), 3);
    }

    /// 伏せる欄では南京錠だけを、打った字を覚えない欄では入力モードの字の右下に、重ならないように出す。
    #[test]
    fn the_zenkaku_key_shows_a_lock() {
        let db = kernel::subsystems::keyboard::Database::bundled().unwrap();
        let keyboard = db
            .keyboard(&kernel::subsystems::keyboard::Layout::new("jp", ""))
            .unwrap();
        let keys = keycaps(&keyboard, KeyboardType::Compact, 0.);
        let key = keys
            .iter()
            .find(|k| {
                keyboard.icon(k.code) == Some(kernel::subsystems::keyboard::KeyIcon::ZenkakuHankaku)
            })
            .unwrap();
        let mut measure = |text: &str, size: f32, _: bool| text.chars().count() as f32 * size;
        let mut marks =
            |sign| legend::decorate(&keyboard, key, Some(sign), 60., 60., 1., &mut measure);
        let secret = marks(super::super::ime::Sign::Secret);
        assert!(matches!(
            secret[..],
            [legend::Placed {
                mark: Mark::Lock,
                ..
            }]
        ));
        for direct in [false, true] {
            let mode = kernel::subsystems::ime::Mode {
                script: 'あ',
                direct,
            };
            let private = marks(super::super::ime::Sign::Private(mode));
            let (lock, letters) = private.split_last().unwrap();
            assert_eq!(lock.mark, Mark::Lock);
            assert_eq!(letters, marks(super::super::ime::Sign::Mode(mode)));
            assert!(lock.right() <= 60. && lock.bottom() <= 60.);
            assert!(letters.iter().all(|l| !l.overlaps(lock)), "{private:?}");
        }
    }
}
