//! Layer 5画面: 設定画面。GNOME 設定風のツートーン構成で、左サイドバー（背景色 `sidebar`）にカテゴリー一覧、
//! 右側（背景色 `background`）に選択カテゴリーの設定を表示する。内容はカテゴリー・詳細画面ごとにファイル分割する
//! （[`general`] / [`appearance`] / [`input`] / [`display`] / [`pointer`] / [`keyboard`] / [`keyboards`] / [`update`] / [`plugins`] / [`about`] / [`reset`]）。設定の検索は [`search`]。
//! 本ファイルは画面の骨格（サイドバー・ナビゲーションスタック・遷移アニメーション）と共通コンポーネント（選択行・詳細画面遷移行）のみを持つ。

use design::components::{self, Variant};
use design::{Mode, Theme, font_size, radius, spacing};
use gpui::{
    App, Bounds, Context, Div, ScrollHandle, SharedString, Window, canvas, div, fill,
    linear_color_stop, linear_gradient, point, prelude::*, px, relative, rgba, size,
};
use kernel::PanelId;
use kernel::vr::Vec2;
use ui::prefs::Change;
use ui::{PanelSpec, PopoverAlign, PopoverItem, popover_button};

mod about;
mod agent;
mod appearance;
mod city;
mod confirm;
mod display;
pub mod engine;
mod general;
mod hero;
mod input;
mod keyboard;
pub mod keyboards;
mod plugins;
mod pointer;
pub mod reset;
mod search;
mod update;

/// 設定画面の大きさ（m）と解像度（px）。1px = 1mm。
pub const SIZE: Vec2 = Vec2::new(1.024, 0.768);
pub const PX: (u32, u32) = (1024, 768);
/// サイドバーの幅（px）。
const SIDEBAR_PX: f32 = 320.0;
/// 画面遷移時のスライド距離（画面サイズに対する割合）。全幅遷移は行わず、スライド＋フェードで遷移を表現する。
const PAGE_SHIFT: f32 = 0.5;
/// 本体の見出しの、内容をまったく見せない部分の高さ（px）。内容はこの下端から下でスクロールする。
const HEADER_SOLID: f32 = 54.0;
/// [`HEADER_SOLID`] の下で、内容が背景へフェードしていく部分の高さ（px）。
const HEADER_FADE: f32 = 54.0;
/// フェードが現れきるまでのスクロール量（px）。一番上では、内容の先頭を薄くしない。
const HEADER_FADE_IN: f32 = 32.0;
/// 大きなタイトル（[`hero`]）の文字の大きさと行の高さ、内容との間隔（px）。
const HERO_TEXT: f32 = 40.0;
const HERO_LINE: f32 = 56.0;
const HERO_GAP: f32 = 20.0;
/// フェードを描く帯の数。GPUI のグラデーションは2色の直線なので、曲線は短い帯をつないで描画する。
const HEADER_FADE_STRIPS: usize = 9;

/// 色は `design` のダークテーマのセマンティックトークンから取得する（`color_at` は 0xRRGGBB のためアルファを除去）。
const THEME: Theme = Theme::of(Mode::Dark);
/// サイドバー背景色。行は選択状態に関わらず同一色（背景が透過して見える）。
pub const SIDEBAR_BG: u32 = THEME.sidebar >> 8;
/// サイドバーの選択行左端インジケーターの色。
pub const SIDEBAR_INDICATOR: u32 = THEME.accent_solid >> 8;
pub use design::components::SIDEBAR_INDICATOR_INSET;

/// 設定のカテゴリー（サイドバーに表示、定義順に並ぶ）。段階的開示の原則に従い、頻用する設定のみ直接表示し、
/// 関連設定群は詳細画面（[`Page`]）に分離してリスト行から遷移する。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    /// 一般（アップデートはここから遷移。ダッシュボードのボタンからも直接遷移可能）。
    #[default]
    General,
    Appearance,
    Input,
    Display,
    Accessibility,
}

impl Category {
    pub const ALL: [Self; 5] = [
        Self::General,
        Self::Appearance,
        Self::Input,
        Self::Display,
        Self::Accessibility,
    ];

    /// サイドバー行の `debug_selector`・アイコン・i18n キー。
    fn row(self) -> (&'static str, &'static design::Icon, &'static str) {
        match self {
            Self::General => (
                "settings-general",
                &design::icons::GEAR,
                "settings.category.general",
            ),
            Self::Appearance => (
                "settings-appearance",
                &design::icons::PALETTE,
                "settings.category.appearance",
            ),
            Self::Input => (
                "settings-input",
                &design::icons::GAME_CONTROLLER,
                "settings.category.input",
            ),
            Self::Display => (
                "settings-display",
                &design::icons::MONITOR,
                "settings.category.display",
            ),
            Self::Accessibility => (
                "settings-accessibility",
                &design::icons::PERSON_ARMS_SPREAD,
                "settings.category.accessibility",
            ),
        }
    }
}

/// カテゴリー内の詳細画面（サブカテゴリー）。ナビゲーションスタック（[`components::navigation`]）に右から積み、
/// 戻るボタン（`settings-back`）またはスワイプバックでポップする。サイドバーでカテゴリーを選択すると全画面をポップする。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    /// 外観 → テーマの一覧。
    Theme,
    /// 外観 → 時計の文字盤。
    Watch,
    /// 入力 → ポインター（カーソルとレーザー）。
    Pointer,
    /// 入力 → キーボード（外観と言語の画面への入り口）。
    Keyboard,
    /// キーボード → 外観（種類、大きさ、打鍵音など）。
    KeyboardLooks,
    /// キーボード → 言語（nyaw の入力欄で使うキーボードの一覧）。
    Keyboards,
    /// キーボードの一覧 → 足すキーボードの言語。
    AddKeyboard,
    /// 足すキーボードの言語 → その言語のキーボード。
    AddKeyboardForm,
    /// キーボードの一覧 → 変換エンジンの設定。
    Engine,
    /// 変換エンジンの設定 → ユーザー辞書。
    EngineWords,
    /// 一般 → バージョン情報 → アップデートの詳細。
    Update,
    /// 一般 → GNOME 拡張（GNOME の Wayland のセッションだけ）。
    Agent,
    /// 一般 → プラグイン。
    Plugins,
    /// 一般 → 情報。
    About,
    /// 情報 → ライセンス一覧。
    Licenses,
    /// 一般 → リセット。
    Reset,
}

impl Page {
    /// カテゴリーから順に開ける画面（途中の選択が要る、キーボードの追加と変換エンジンの画面を除く）。
    const ALL: [Self; 12] = [
        Self::Theme,
        Self::Watch,
        Self::Pointer,
        Self::Keyboard,
        Self::KeyboardLooks,
        Self::Keyboards,
        Self::Update,
        Self::Agent,
        Self::Plugins,
        Self::About,
        Self::Licenses,
        Self::Reset,
    ];

    /// 遷移行の `debug_selector`・アイコン・見出しの i18n キー。
    fn row(self) -> (&'static str, &'static design::Icon, &'static str) {
        match self {
            Self::Theme => (
                "settings-theme",
                &design::icons::PALETTE,
                "settings.appearance.theme",
            ),
            Self::Watch => (
                "settings-watch",
                &design::icons::WATCH,
                "settings.category.watch",
            ),
            Self::Pointer => (
                "settings-pointer",
                &design::icons::CURSOR,
                "settings.category.pointer",
            ),
            Self::Keyboard => (
                "settings-keyboard",
                &design::icons::KEYBOARD,
                "settings.category.keyboard",
            ),
            Self::KeyboardLooks => (
                "settings-keyboard-looks",
                &design::icons::PALETTE,
                "settings.category.keyboard_looks",
            ),
            Self::Keyboards => (
                "settings-keyboards",
                &design::icons::GLOBE,
                "settings.category.keyboards",
            ),
            // 追加の2画面は一覧から開く。種類の画面の見出しは、選んだ言語の名前にする（[`Settings::page_of`]）。
            Self::AddKeyboard | Self::AddKeyboardForm => (
                "keyboard-add",
                &design::icons::PLUS,
                "settings.keyboards.add",
            ),
            // エンジンの画面の見出しは、エンジンの名前にする（[`Settings::page_of`]）。
            Self::Engine | Self::EngineWords => (
                "engine-words",
                &design::icons::BOOK_BOOKMARK,
                "settings.engine.words",
            ),
            Self::Update => (
                "settings-update",
                &design::icons::ARROW_CIRCLE_UP,
                "settings.category.update",
            ),
            Self::Agent => (
                "settings-agent",
                &design::icons::PLUGS,
                "settings.category.agent",
            ),
            Self::Plugins => (
                "settings-plugins",
                &design::icons::PUZZLE_PIECE,
                "settings.category.plugins",
            ),
            Self::About => (
                "settings-about",
                &design::icons::INFO,
                "settings.category.about",
            ),
            Self::Licenses => (
                "setting-licenses",
                &design::icons::SCROLL,
                "settings.about.licenses",
            ),
            Self::Reset => (
                "settings-reset",
                &design::icons::ARROW_COUNTER_CLOCKWISE,
                "settings.category.reset",
            ),
        }
    }
}

/// 設定画面の起動仕様（ダッシュボードの設定ボタン用、main が渡す）。`opened` は生成されたパネル ID を受け取るコールバック。
pub fn spec(from: PanelId, opened: impl FnOnce(PanelId, &mut gpui::App) + 'static) -> PanelSpec {
    PanelSpec::spawn(from, |id, _, cx| {
        opened(id, cx);
        Settings::new(id)
    })
    .sized(SIZE, PX)
    .titled("settings.title")
}

/// 設定画面。サイドバー行（`components::sidebar_item`）は選択中のもののみテキストが濃く、左端にインジケーターが付く。
/// 本体はカードを縦に配置する。選択式設定は `components::select` 行で、クリックでポップオーバーを別のパネルで開き、
/// 選択するとグローバル設定（`Setting`）に即時反映する。外観と時計は `ui::prefs` の共通コンポーネントを使用。
/// 関連設定群は詳細画面（[`Page`]）として、カテゴリー内のリスト行（`components::list_item`）からスタックに積んで遷移する。
#[derive(Default)]
pub struct Settings {
    /// このパネルの ID（ダイアログとポップオーバーを子パネルとして開く際に使用）。
    panel: PanelId,
    /// 現在選択中のカテゴリー。
    pub category: Category,
    /// カテゴリー上に積んだ詳細画面のスタック（先頭が底）。空の場合はカテゴリー本体を表示する。
    pub pages: Vec<Page>,
    /// 外観・時計の共通コンポーネントの状態。
    pub watch: ui::prefs::WatchFaces,
    /// キーボードプレビュー（キーボード画面の初回遷移時に生成し、画面が閉じるまで保持する）。
    pub keyboard_preview: std::cell::OnceCell<gpui::Entity<ui::keyboard::KeyboardView>>,
    /// テーマの一覧で折りたたんでいる区分（最初はすべて展開している）。
    closed_themes: std::collections::HashSet<String>,
    /// キーボードを足す画面の状態。
    pub adding: keyboards::Adding,
    /// 設定を開いている変換エンジン。
    pub engine: engine::Opened,
    /// スクロールハンドル（スクロールバー用）: カテゴリー本体、詳細画面（プッシュごとに先頭にリセット）、ライセンス一覧。
    /// スタック遷移中は2画面を同時に描画するため、カテゴリーと詳細画面でハンドルを分離する。
    scroll: ScrollHandle,
    page_scroll: ScrollHandle,
    licenses_scroll: gpui::UniformListScrollHandle,
    /// 大きな見出しの開き具合（`None` はカテゴリー本体）。遷移中は2画面を同時に描くため、画面ごとに持つ。
    heroes: std::cell::RefCell<std::collections::HashMap<Option<Page>, hero::Hero>>,
    /// カテゴリー切替直後の遷移アニメーション: 切替前のカテゴリー、その見出しの開き具合（px）、進捗（0→1）。
    swap: Option<(Category, f32, design::animation::Transition)>,
    /// 設定の検索。
    search: search::Search,
    /// バージョンの行を続けて押した回数（[`city`] を出す）。
    version_taps: city::Taps,
    /// サイドバーと本体を描く子のビュー（[`Part`]。初めて描くときに作る）。
    parts: Option<[gpui::Entity<Part>; 2]>,
}

/// 設定画面のサイドバーか本体を描く子のビュー。GPUI のキャッシュから描くため、片方のホバーの色の遷移などで再描画するとき、
/// もう片方は再構築しない。内容は [`Settings`] が持ち、設定画面が通知されたら両方を再描画する（[`Part::new`]）。
pub struct Part {
    settings: gpui::WeakEntity<Settings>,
    body: bool,
}

impl Part {
    fn new(
        settings: &gpui::Entity<Settings>,
        panel: PanelId,
        body: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(settings, |_, _, cx| cx.notify()).detach();
        if body {
            cx.observe_global::<updater::Updater>(move |_, cx| ui::notify(panel, cx))
                .detach();
        }
        Self {
            settings: settings.downgrade(),
            body,
        }
    }
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.body;
        self.settings
            .update(cx, |s, cx| match body {
                true => s.body(window, cx),
                false => s.sidebar(window, cx),
            })
            .unwrap_or_else(|_| gpui::Empty.into_any_element())
    }
}

impl Settings {
    pub fn new(panel: PanelId) -> Self {
        Self {
            panel,
            ..Self::default()
        }
    }

    /// 詳細画面 `page` をスタックに積む。時計画面は遷移のたびに文字盤選択とフィルターをリセットし、使用中の文字盤を中央に戻す
    /// （退出画面はスライドアウト中も描画されるため、退出時ではなく進入時にリセットする）。ライセンス一覧下の情報画面は、
    /// 戻った際にスクロール位置を維持する（ライセンスが情報の上に積まれるため、詳細画面のスクロールはリセットしない）。
    pub fn push(&mut self, page: Page) {
        if page == Page::Watch {
            self.watch = Default::default();
        }
        if page == Page::Theme {
            self.closed_themes.clear();
        }
        if page != Page::Licenses {
            self.page_scroll = ScrollHandle::new();
        }
        // 画面は見出しを畳んだ状態で開く。
        self.heroes.get_mut().remove(&Some(page));
        self.pages.push(page);
    }

    /// 詳細画面 `page` に要る情報の読み込みを始めて、スタックに積む。
    fn enter(&mut self, page: Page, cx: &mut Context<Self>) {
        if page == Page::Keyboard {
            ui::keyboard::check_desktop(cx);
        }
        if page == Page::Keyboards {
            keyboards::redraw_when_loaded(cx);
            // 前に調べたときにエンジンを起動できなかったなら、調べなおす。
            ui::keyboard::recheck_engines(cx);
        }
        self.push(page);
    }

    /// 画面の大きな見出しの開き具合。
    fn hero(&self, page: Option<Page>) -> hero::Hero {
        self.heroes.borrow_mut().entry(page).or_default().clone()
    }

    /// クリックで詳細画面 `page` をスタックに積む行（右端に `>` アイコン）。
    fn page_row(&self, theme: &Theme, page: Page, cx: &mut Context<Self>) -> components::Button {
        let (id, glyph, key) = page.row();
        components::list_item(theme, id, glyph, i18n::t(cx, key)).on_click(cx.listener(
            move |this, _, _, cx| {
                this.enter(page, cx);
                cx.notify();
            },
        ))
    }

    /// 詳細画面への遷移行をまとめたカード。
    fn page_rows<const N: usize>(
        &self,
        theme: &Theme,
        pages: [Page; N],
        cx: &mut Context<Self>,
    ) -> Div {
        components::list(theme, pages.map(|p| self.page_row(theme, p, cx)))
    }

    /// 選択行（`components::select`）。押すと選択肢を別のパネルで開き（[`popover_button`]）、選択すると `set` でグローバル設定に反映する。
    #[allow(clippy::too_many_arguments)]
    fn select<T: Copy + PartialEq + 'static, I: Into<SharedString>, C: Change>(
        &self,
        theme: &Theme,
        id: &'static str,
        glyph: &'static design::Icon,
        label: SharedString,
        now: T,
        options: Vec<(I, SharedString, T)>,
        set: fn(T) -> C,
    ) -> components::Button {
        let value = options
            .iter()
            .find(|(_, _, v)| *v == now)
            .map(|(_, l, _)| l.clone())
            .unwrap_or_default();
        let items = options
            .into_iter()
            .map(|(oid, l, v)| {
                PopoverItem::option(oid, l, v == now, move |_, _, cx| set(v).queue(cx))
            })
            .collect();
        let row = components::select(theme, id, glyph, label, value);
        popover_button(row, self.panel, PopoverAlign::End, items)
    }

    /// カテゴリー本体（グループの並び）。頻用する設定を直接配置し、関連設定群は詳細画面への遷移行とする。
    fn category_page(
        &self,
        theme: &Theme,
        category: Category,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        match category {
            Category::General => general::page(self, theme, cx),
            Category::Appearance => appearance::page(self, theme, cx),
            Category::Input => input::page(self, theme, cx),
            Category::Display => display::page(self, theme, window, cx),
            // テキストプレビュー・フォントサイズ・UI スケール・明るさ・太字・動きを減らす（セットアップウィザードと共通部品）。
            Category::Accessibility => vec![ui::prefs::accessibility(self.panel, window, cx)],
        }
    }

    /// 詳細画面の本体（グループの並び）。
    fn sub_page(
        &self,
        theme: &Theme,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        match page {
            Page::Theme => appearance::themes(self, theme, cx),
            Page::Watch => appearance::watch(self, cx),
            Page::Pointer => pointer::page(self, theme, cx),
            Page::Keyboard => {
                let rows = self.page_rows(theme, [Page::KeyboardLooks, Page::Keyboards], cx);
                std::iter::once(rows)
                    .chain(keyboard::desktop_switch(theme, cx))
                    .collect()
            }
            Page::KeyboardLooks => keyboard::page(self, theme, cx),
            Page::Keyboards => keyboards::page(self, theme, window, cx),
            Page::AddKeyboard => keyboards::languages_page(self, theme, cx),
            Page::AddKeyboardForm => keyboards::forms_page(self, theme, cx),
            Page::Engine => engine::page(self, theme, cx),
            Page::EngineWords => engine::words_page(self, theme, cx),
            Page::Update => update::page(theme, window, cx),
            Page::Agent => agent::page(self, theme, window, cx),
            Page::Plugins => plugins::page(self, theme, cx),
            Page::About => about::page(self, theme, window, cx),
            Page::Licenses => about::licenses(self, theme),
            Page::Reset => reset::page(theme, cx),
        }
    }
}

/// クリックでグローバル設定の変更を適用するハンドラー。
fn change<C: Change>(c: C) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| c.queue(cx)
}

/// 組み込みのもの（`standard`）と、プラグインのもの（`items`。名前と値）を並べた選択肢（[`Settings::select`]）。`key` は設定に書く値。
/// 同じ名前が並ぶときは、設定に書く値（どれも違う）を添える。選んだもの（`now`）のプラグインが無ければ、その値を選択肢に残す。
fn plugin_options<T: Copy + PartialEq>(
    id: &str,
    standard: T,
    now: T,
    items: Vec<(SharedString, T)>,
    key: fn(T) -> &'static str,
    cx: &App,
) -> Vec<(String, SharedString, T)> {
    let label = i18n::t(cx, "settings.appearance.plugin_standard");
    let labels: Vec<_> = (std::iter::once(&label))
        .chain(items.iter().map(|(l, _)| l))
        .cloned()
        .collect();
    let mut options = vec![(format!("{id}-standard"), label, standard)];
    for (label, value) in items {
        let shown = if labels.iter().filter(|l| **l == label).count() > 1 {
            format!("{label} ({})", key(value)).into()
        } else {
            label
        };
        options.push((format!("{id}-{}", key(value)), shown, value));
    }
    if !options.iter().any(|(_, _, v)| *v == now) {
        options.push((format!("{id}-{}", key(now)), key(now).into(), now));
    }
    options
}

/// 見出し行。サイドバーと本体で高さを揃え、リスト上端を整列させる。タイトルは左寄せで、`left` のボタン（戻る）があればその右に置く（閉じるはナビゲーションバーが担当）。
/// 高さはアイコンボタンと同一のため、ボタンには上下左右の追加余白を設けない（パネル内側の余白のみで四方が揃う）。
/// ナビゲーションスタックのテスト画面（`testing::NavTest`）も同一の見出しを使用する。
pub fn heading(title: impl IntoElement, left: Option<gpui::AnyElement>) -> Div {
    div()
        .h(px(components::BUTTON_HEIGHT))
        .flex()
        .items_center()
        .gap(px(spacing::MD))
        .text_size(px(font_size::LG))
        .font_weight(gpui::FontWeight::BOLD)
        .when(left.is_none(), |row| row.pl(px(spacing::MD)))
        .children(left)
        .child(div().flex_1().min_w_0().truncate().child(title))
}

/// 見出しのフェードの、上端から `t`（0〜1）の所の不透明度。両端がなだらかな曲線（sine の ease-in-out）。
fn header_fade_alpha(t: f32) -> f32 {
    (1.0 + (t * std::f32::consts::PI).cos()) / 2.0
}

/// 縦のスクロール位置 `offset`（負 = 進んだ）での、見出しのフェードの濃さ（0〜1）。
fn header_fade_strength(offset: f32) -> f32 {
    (-offset / HEADER_FADE_IN).clamp(0.0, 1.0)
}

/// 内容の上端 `top`（px）で、内容を背景色 `color` へフェードする。濃さは描画するときの `scroll` の位置で決める。
fn header_fade(color: u32, top: f32, scroll: &ScrollHandle) -> impl IntoElement {
    let scroll = scroll.clone();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let strength = header_fade_strength(scroll.offset().y.into());
            if strength == 0.0 {
                return;
            }
            let height = bounds.size.height / HEADER_FADE_STRIPS as f32;
            let at = |i: usize| {
                let t = i as f32 / HEADER_FADE_STRIPS as f32;
                gpui::Hsla::from(rgba(color)).opacity(header_fade_alpha(t) * strength)
            };
            for i in 0..HEADER_FADE_STRIPS {
                let strip = Bounds::new(
                    bounds.origin + point(px(0.0), height * i as f32),
                    size(bounds.size.width, height),
                );
                let (from, to) = (
                    linear_color_stop(at(i), 0.0),
                    linear_color_stop(at(i + 1), 1.0),
                );
                window.paint_quad(fill(strip, linear_gradient(180.0, from, to)));
            }
        },
    )
    .absolute()
    .top(px(top))
    .left_0()
    .w_full()
    .h(px(HEADER_FADE))
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // ダッシュボードのアップデートボタンから開いた（または開いていた）場合、アップデート画面を表示する。
        let revealed = updater::take_reveal(cx);
        if revealed {
            (self.category, self.swap) = (Category::General, None);
            self.pages.clear();
            self.search = Default::default();
            self.push(Page::About);
            if updater::available(cx) {
                self.push(Page::Update);
            }
        }
        let this = cx.entity();
        let panel = self.panel;
        let [sidebar, body] = self
            .parts
            .get_or_insert_with(|| {
                [false, true].map(|body| cx.new(|cx| Part::new(&this, panel, body, cx)))
            })
            .clone();
        // 描いている途中に状態を変えたフレームは、通知では伝わらないので子をキャッシュから描かない。キャッシュには前の
        // 内容が残るため、次に描画するときも再構築させる。
        if revealed {
            for part in [&sidebar, &body] {
                part.update(cx, |_, cx| cx.notify());
            }
        }
        // 検索画面の広がり。サイドバーの幅が全幅まで広がり、本体は幅を変えずに右へ押し出される。
        let (t, moving) = self.search.at();
        if moving {
            components::keep_drawing(window, cx);
        }
        let part = |view: gpui::Entity<Part>, moving: bool| {
            let style = gpui::StyleRefinement::default().size_full();
            match revealed {
                true => div().size_full().child(view).into_any_element(),
                false if moving => view.layer(style, true).into_any_element(),
                false => view.cached(style).into_any_element(),
            }
        };
        let theme = Theme::current(cx);
        // 境目の位置は「全幅 × t + サイドバーの幅 × (1 − t)」。割合と px は1つの長さに足せないので、割合でずらした全幅の枠の中に
        // px で置く。
        let frame = |left: f32| div().absolute().top_0().size_full().left(relative(left));
        let sidebar = frame(t - 1.0).child(
            div()
                .debug_selector(|| "settings-sidebar-area".into())
                .absolute()
                .top_0()
                .h_full()
                .left(relative(1.0 - t))
                .right(px(-SIDEBAR_PX * (1.0 - t)))
                // 幅が変わるので、動いている間も再構築する。
                .child(part(sidebar, false)),
        );
        let body = (t < 1.0).then(|| {
            frame(t).child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .left(px(SIDEBAR_PX * (1.0 - t)))
                    .right(px(SIDEBAR_PX * t))
                    .child(part(body, moving)),
            )
        });
        // パネル背景は本体側（`background`）。本体はその内容幅で膨張せず、パネルの残り幅に収める（長いテキストは行内で
        // 省略表示する）。
        components::panel(&theme)
            .p(px(0.0))
            // 押し出した本体を、パネルの角丸で切り抜く。
            .when(moving || theme.surfaces.sidebar.shadow.is_some(), |panel| {
                panel.overflow_hidden().clip_rounded()
            })
            .children(body)
            .child(sidebar)
            // 動いている間は、消えていく側のボタンを押せないようにする。
            .when(moving, |panel| {
                panel.child(div().absolute().top_0().left_0().size_full().occlude())
            })
    }
}

impl Settings {
    /// サイドバー（[`Part`]）の内容。
    fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = Theme::current(cx);
        let categories = Category::ALL
            .into_iter()
            .map(|category| {
                let (id, glyph, key) = category.row();
                components::sidebar_item(
                    &theme,
                    id,
                    glyph,
                    i18n::t(cx, key),
                    category == self.category,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    // 選択したカテゴリーの本体に戻る（現在のカテゴリーでも、積まれた詳細画面をすべてポップする）。
                    if category != this.category {
                        let mut t = design::animation::Transition::rest(0.0);
                        let animated = design::drive::animated(cx);
                        let now = design::drive::now();
                        t.go(1.0, design::animation::Motion::Page, now, animated);
                        // 切り替えた先は、見出しを畳んだ状態で開く。
                        let open = this.heroes.get_mut().remove(&None);
                        this.swap = Some((this.category, open.map_or(0.0, |h| h.open()), t));
                    }
                    this.category = category;
                    this.pages.clear();
                    cx.notify();
                }))
            })
            .collect::<Vec<_>>();
        let (t, moving) = self.search.at();
        if moving {
            components::keep_drawing(window, cx);
        }
        let (old, new) = search::alphas(t);
        let list = (t < 1.0).then(|| {
            let count = categories.len();
            components::sidebar(
                &theme,
                window,
                cx,
                "settings-sidebar",
                self.category as usize,
                categories,
            )
            // 検索画面へ広がる間も、幅を変えない。
            .w(px(SIDEBAR_PX - 2.0 * spacing::MD))
            .when(theme.surfaces.sidebar_divider.material.is_some(), |list| {
                list.children((0..=count).map(|i| {
                    let y = i as f32 * (components::BUTTON_HEIGHT + spacing::XS);
                    let line = div()
                        .absolute()
                        .left(px(-spacing::MD))
                        .w(px(SIDEBAR_PX))
                        .top(px(y - spacing::XS / 2.0 - 1.0))
                        .h(px(2.0));
                    theme
                        .surfaces
                        .sidebar_divider
                        .apply(line, theme.neutral_border_subtle, 0.0)
                }))
            })
            .opacity(old)
        });
        let results = (t > 0.0).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .opacity(new)
                .child(self.search_results(&theme, cx))
        });
        // `sidebar` の角丸を指定したテーマだけ、内側の角を検索欄の展開に合わせてパネルの角まで広げる。
        // 省略時は従来の角丸と塗りを使い、検索画面が広がりきったときだけ右角を丸める。
        let panel_radius = theme.surfaces.panel_radius();
        let side = theme.surfaces.sidebar;
        let mut sidebar = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(px(spacing::MD))
            .p(px(spacing::MD))
            .rounded_l(px(panel_radius));
        if let Some(inner) = theme.surfaces.sidebar.radius {
            let mut face = theme.surfaces.sidebar;
            face.radius = None;
            if t == 1.0 {
                face.shadow = None;
            }
            let inner = f32::from(inner);
            let right = inner + (panel_radius - inner) * t;
            sidebar = face.apply(
                sidebar
                    .rounded_r(px(right))
                    .when(right > 0.0, |d| d.clip_rounded()),
                theme.sidebar,
                0.0,
            );
        } else {
            sidebar = sidebar.when(t == 1.0, |d| d.rounded_r(px(panel_radius)).clip_rounded());
            if side.material.is_some() || side.shadow.is_some() {
                sidebar = side.apply(sidebar, theme.sidebar, 0.0);
            } else {
                sidebar = sidebar.bg(rgba(theme.sidebar));
            }
        }
        sidebar // 検索結果は見出しの下を通って背景へフェードするので、見出しより先に描く。
            .children(results)
            .child(self.search_heading(&theme, t, cx))
            .children(list)
            .into_any_element()
    }

    /// 本体（[`Part`]）の内容。
    fn body(&mut self, _: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        engine::settle_added(self, cx);
        // 再確認やシミュレーションの終了で対象がなくなったら、バージョン情報に戻る。
        if self.pages.last() == Some(&Page::Update) && !updater::available(cx) {
            self.pages.pop();
        }
        let theme = Theme::current(cx);
        // ナビゲーションスタック: 最下層がカテゴリー本体（`None`）、その上に詳細画面を積むと右からスライドインする。
        let this = cx.entity();
        let stack: Vec<Option<Page>> = std::iter::once(None)
            .chain(self.pages.iter().copied().map(Some))
            .collect();
        let page = {
            let this = this.clone();
            move |&page: &Option<Page>, window: &mut Window, cx: &mut App| {
                this.update(cx, |s, cx| s.page(page, window, cx))
                    .into_any_element()
            }
        };
        let swipe_back = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |s, cx| {
                s.pages.pop();
                cx.notify();
            })
        };
        // 検索画面に押し出されている間は、右角がパネルの外にあるので丸めない（パネルの角丸で切り抜く）。
        let corner = if self.search.at().1 {
            0.0
        } else {
            theme.surfaces.panel_radius()
        };
        div()
            .relative()
            .size_full()
            .child(
                components::navigation(&theme, "settings-nav", &stack, page, swipe_back)
                    // パネルにマテリアルを指定したテーマだけ、左右2列の背景を親パネルにまとめて描かせる。
                    .when(theme.surfaces.panel.material.is_some(), |n| n.background(0))
                    // ページ背景がパネル右側の角丸を覆わないようにする。
                    .rounded_right(corner)
                    .fading(PAGE_SHIFT),
            )
            .into_any_element()
    }

    /// スタック内の1画面: 見出し下にカテゴリー本体（`None`）または詳細画面を表示する。
    /// カテゴリー切替直後は前カテゴリーの画面と上下スライドで遷移する（サイドバーで下の行を選ぶと上へ、上の行なら下へ）。
    fn page(&self, page: Option<Page>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if page.is_some() {
            return self.page_of(page, self.category, None, window, cx);
        }
        let now = design::drive::now();
        let swap = self.swap.map(|(from, open, tr)| (from, open, tr.at(now)));
        let swap = swap.filter(|&(_, _, (_, moving))| moving);
        let mut layer = |category: Category, leaving: Option<f32>| {
            let this = cx.entity();
            components::layer(
                ("settings-category", category as usize),
                swap.is_some(),
                move |window, cx| {
                    this.update(cx, |s, cx| s.page_of(None, category, leaving, window, cx))
                        .into_any_element()
                },
                window,
                cx,
            )
        };
        let frame = div().relative().size_full();
        let new = layer(self.category, None);
        let Some((from, open, (t, _))) = swap else {
            return frame.child(new);
        };
        let old = layer(from, Some(open));
        components::keep_drawing(window, cx);
        let dir = if self.category > from { 1.0 } else { -1.0 };
        // 退出側・進入側ともスライド量は小さく、透明度のクロスフェードで遷移を表現する。
        let slot = |top: f32, alpha: f32, page: gpui::AnyElement| {
            div()
                .absolute()
                .size_full()
                .top(relative(top * PAGE_SHIFT))
                .opacity(alpha)
                .child(page)
        };
        frame
            .overflow_hidden()
            .child(slot(-dir * t, 1.0 - t, old))
            .child(slot(dir * (1.0 - t), t, new))
    }

    /// 画面1枚の描画。`leaving` は遷移アニメーションで退出中の側の、見出しの開き具合（退出中はスクロール追跡とスクロールバーを持たない）。
    /// 詳細画面は見出しの左に戻るボタン（`settings-back`）を配置する。ライセンス一覧は独自のスクロールを持つ。
    /// 見出しは上に固定し、内容はその下でスクロールして、見出しの手前で背景へフェードする（[`header_fade`]）。内容の先頭からさらに
    /// 引くと、内容が下がって大きなタイトルが現れる（[`hero`]）。
    fn page_of(
        &self,
        page: Option<Page>,
        category: Category,
        leaving: Option<f32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = Theme::current(cx);
        let hero = self.hero(page);
        let open = leaving.unwrap_or_else(|| hero.tick(window, cx));
        let (small, big) = hero::title_alphas(open);
        let (title, back) = match page {
            Some(p) => {
                let back = components::icon_button(
                    &theme,
                    "settings-back",
                    &design::icons::CARET_LEFT,
                    i18n::t(cx, "common.back"),
                    Variant::Ghost,
                )
                .secondary(&theme)
                .when(
                    theme.surfaces.secondary.material.is_some()
                        && theme.surfaces.heading.material.is_some(),
                    |b| b.size(px(components::BUTTON_HEIGHT + spacing::MD)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pages.pop();
                    cx.notify();
                }));
                let title = match p {
                    Page::AddKeyboardForm => self.adding.title(cx),
                    Page::Engine => self.engine.name.clone(),
                    Page::Update => updater::latest(cx)
                        .map(|release| SharedString::from(release.version))
                        .unwrap_or_else(|| i18n::t(cx, p.row().2)),
                    p => i18n::t(cx, p.row().2),
                };
                (title, Some(back.into_any_element()))
            }
            None => (i18n::t(cx, category.row().2), None),
        };
        // 数百行の一覧は、画面ではなく一覧の中でスクロールする（[`keyboards::long_list`]）。
        let own_scroll = match page {
            Some(Page::Licenses) => Some("settings-licenses"),
            Some(Page::AddKeyboard) => Some("settings-add-keyboard"),
            Some(Page::EngineWords) => Some("settings-engine-words"),
            _ => None,
        };
        let content = div()
            .id(if let Some(id) = own_scroll {
                id
            } else if leaving.is_some() {
                "settings-leaving"
            } else {
                "settings-content"
            })
            .size_full()
            .flex()
            .flex_col()
            .gap(px(spacing::LG))
            .p(px(spacing::MD))
            .pb(px(spacing::XL))
            .overflow_y_scroll()
            .children(match page {
                Some(p) => self.sub_page(&theme, p, window, cx),
                None => self.category_page(&theme, category, window, cx),
            });
        // 見出しは内容と一緒にスクロールしない。見出しに重なった内容は押せないようにする（スクロールは通す）。
        let header = div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .p(px(spacing::MD))
            .pb(px(0.0))
            .block_mouse_except_scroll()
            .child(
                heading(div().truncate().opacity(small).child(title.clone()), back)
                    .children(match page {
                        Some(Page::About) => {
                            updater::supported(cx).then(|| update::check(&theme, cx))
                        }
                        Some(Page::Update) => update::action(&theme, self.panel, window, cx),
                        _ => None,
                    })
                    .when(theme.surfaces.heading != design::Surface::default(), |d| {
                        let h = theme.surfaces.heading;
                        if h.material.is_some() {
                            h.apply(d, theme.accent_solid, 0.0)
                                .px(px(spacing::MD))
                                .text_color(rgba(theme.on_accent))
                        } else {
                            h.apply_shape(d)
                        }
                    })
                    .debug_selector(|| "settings-heading".into()),
            );
        // 内容の先頭は、見出しの下に `LG` を空けた所。大きなタイトルはそのすぐ上に付いて動く。
        let top = spacing::MD + components::BUTTON_HEIGHT + spacing::LG;
        let big_title = (big > 0.0).then(|| {
            div()
                .debug_selector(|| "settings-hero".into())
                .absolute()
                .top(px(top + open - HERO_GAP - HERO_LINE))
                .left_0()
                .w_full()
                .px(px(spacing::XL))
                .text_size(px(HERO_TEXT))
                .line_height(px(HERO_LINE))
                .font_weight(gpui::FontWeight::BOLD)
                .truncate()
                .opacity(big)
                .child(title)
        });
        let frame = div().relative().size_full();
        if leaving.is_some() {
            return frame
                .child(content.pt(px(top + open)))
                .children(big_title)
                .child(header);
        }
        let scroll = match page {
            Some(Page::Licenses) => &self.licenses_scroll.0.borrow().base_handle.clone(),
            Some(Page::AddKeyboard) => &self.adding.scroll.0.borrow().base_handle.clone(),
            Some(Page::EngineWords) => &self.engine.scroll.0.borrow().base_handle.clone(),
            Some(_) => &self.page_scroll,
            None => &self.scroll,
        };
        let frame = frame.child(hero.receiver(scroll, false).size_full());
        if own_scroll.is_some() {
            return frame
                .child(content.pt(px(top + open)))
                .children(big_title)
                .child(header);
        }
        // スクロールする範囲は、見出しの塗りの下端（大きな見出しが開いていれば、その分だけ下）から始める。塗りの裏に内容が無いので、遷移で画面が透けても見出しに重ならない。
        let view = || {
            div()
                .absolute()
                .top(px(HEADER_SOLID + open))
                .bottom_0()
                .left_0()
                .w_full()
        };
        frame
            .child(
                view().child(
                    content
                        .pt(px(top - HEADER_SOLID))
                        .debug_selector(|| "settings-content".into())
                        .track_scroll(scroll)
                        .child(hero.receiver(scroll, true)),
                ),
            )
            .child(header_fade(theme.background, HEADER_SOLID + open, scroll))
            .children(big_title)
            .child(header)
            .child(view().child(
                components::scrollbars(&theme, "settings-bars", scroll).corner_radius(radius::XL),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_fade_runs_from_opaque_to_clear_and_only_once_scrolled() {
        assert_eq!(header_fade_alpha(0.0), 1.0);
        assert!((header_fade_alpha(0.5) - 0.5).abs() < 1e-6);
        assert!(header_fade_alpha(1.0).abs() < 1e-6);
        assert_eq!(header_fade_strength(0.0), 0.0, "at the top");
        assert_eq!(header_fade_strength(20.0), 0.0, "pulled past the top");
        assert_eq!(header_fade_strength(-HEADER_FADE_IN / 2.0), 0.5);
        assert_eq!(header_fade_strength(-500.0), 1.0);
    }

    /// 内容をスクロールしても見出しは動かず、内容は見出しの塗りの下端より上に出ない。見出しに隠れた行は押せない。
    #[gpui::test]
    fn the_header_stays_while_the_content_scrolls(cx: &mut gpui::TestAppContext) {
        cx.update(ui::install);
        let (_, cx) = cx.add_window_view(|_, cx| {
            let settings = Settings {
                category: Category::Appearance,
                pages: vec![Page::Theme],
                ..Settings::new(0)
            };
            ui::PanelRoot::new(cx.new(|_| settings).into())
        });
        // 内容があふれる高さにする。
        cx.simulate_resize(size(px(PX.0 as f32), px(240.0)));
        cx.run_until_parked();
        let heading = cx.debug_bounds("settings-heading").unwrap();
        let back = cx.debug_bounds("settings-back").unwrap();
        let view = cx.debug_bounds("settings-content").unwrap();
        let row = cx.debug_bounds("theme-section-default").unwrap();
        // パネルの外側の余白があるので、見出しからの位置で比べる。
        assert_eq!(view.top(), heading.top() + px(HEADER_SOLID - spacing::MD));
        assert_eq!(row.top(), heading.bottom() + px(spacing::LG), "at the top");

        cx.simulate_event(gpui::ScrollEvent {
            position: view.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-60.0))),
            ..Default::default()
        });
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("settings-heading").unwrap(), heading);
        assert_eq!(cx.debug_bounds("settings-back").unwrap(), back);
        let moved = cx.debug_bounds("theme-section-default").unwrap();
        assert_eq!(moved.top(), row.top() - px(60.0), "the content scrolled");

        // 見出しの裏へ回った区分の見出しは、見出しの上から押しても折りたたまれない。
        let hidden = point(heading.center().x, heading.bottom() - px(4.0));
        assert!(moved.contains(&hidden));
        cx.simulate_click(hidden, gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("setting-theme-net.chanfoo.nyaw.theme/dark")
                .is_some()
        );
    }

    /// 一番上でさらに引くと大きな見出しが開いて内容が下がり、止まると近いほうへ寄る。戻すときは見出しが先に畳まれ、余りで
    /// 内容がスクロールする。カードの中でスクロールする一覧の画面（ライセンス）でも、見出しの上を指していても同じように動く。
    #[gpui::test]
    fn pulling_at_the_top_opens_the_hero(cx: &mut gpui::TestAppContext) {
        cx.update(ui::install);
        for (page, first) in [
            (Page::Theme, "theme-section-default"),
            (Page::Licenses, "long-list-card"),
        ] {
            let (root, cx) = cx.add_window_view(|_, cx| {
                let settings = Settings {
                    pages: vec![page],
                    ..Settings::new(0)
                };
                ui::PanelRoot::new(cx.new(|_| settings).into())
            });
            cx.simulate_resize(size(px(PX.0 as f32), px(400.0)));
            cx.run_until_parked();
            let heading = cx.debug_bounds("settings-heading").unwrap();
            let closed = cx.debug_bounds(first).unwrap().top();
            let top = |cx: &mut gpui::VisualTestContext| {
                f32::from(cx.debug_bounds(first).unwrap().top() - closed)
            };
            let wheel = |cx: &mut gpui::VisualTestContext, at, dy: f32| {
                cx.simulate_event(gpui::ScrollEvent {
                    position: at,
                    delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(dy))),
                    ..Default::default()
                });
                cx.run_until_parked();
            };
            let stop = |cx: &mut gpui::VisualTestContext| {
                design::drive::advance(std::time::Duration::from_millis(200));
                root.update_in(cx, |_, window, _| window.refresh());
                cx.run_until_parked();
            };
            let body = point(heading.center().x, closed + px(150.0));
            assert!(cx.debug_bounds("settings-hero").is_none(), "opens closed");

            wheel(cx, body, 40.0);
            assert_eq!(top(cx), 40.0, "{page:?}");
            stop(cx);
            assert_eq!(top(cx), 0.0, "{page:?}: less than half closes again");

            wheel(cx, body, 80.0);
            stop(cx);
            assert_eq!(top(cx), hero::HEIGHT, "{page:?}: more than half opens");
            assert!(cx.debug_bounds("settings-hero").is_some());
            assert_eq!(cx.debug_bounds("settings-heading").unwrap(), heading);

            // 見出しの上を指していても畳める。
            wheel(cx, heading.center(), -hero::HEIGHT);
            assert_eq!(top(cx), 0.0, "{page:?}");
            // 畳みきった余りは内容のスクロールになり、内容が先頭に戻るまで見出しは開かない。
            wheel(cx, body, 20.0);
            wheel(cx, body, -50.0);
            assert!(cx.debug_bounds("settings-hero").is_none());
            wheel(cx, body, 30.0);
            assert!(cx.debug_bounds("settings-hero").is_none());
            wheel(cx, body, hero::HEIGHT);
            assert_eq!(top(cx), hero::HEIGHT, "{page:?}");
        }
    }
}
