//! 設定の検索。サイドバーの見出しの検索ボタン（`settings-search`）を押すと、サイドバーが本体を右へ押し出しながら全幅に広がり、
//! 検索ボタンが検索欄に伸びる。検索欄に入力すると、当てはまる設定項目を、アイコン、名前、項目までの
//! パスの行で並べる。検索欄が空の間と、当てはまるものが無いときは、アイコンと案内だけを出す。行を押すと検索を閉じ、その項目のある画面を開く。

use design::animation::{Motion, Transition};
use design::components::{self, Variant};
use design::{Theme, drive, font_size, icons, radius, spacing};
use gpui::{
    AnyElement, App, Context, Div, FocusHandle, ScrollHandle, SharedString, Window, div,
    prelude::*, px, rgba,
};
use kernel::desktop;
use preferences::{DashboardStyle, FontChoice, Haptics, PointerTuning};

use crate::{Category, HEADER_SOLID, Page, SIDEBAR_PX, Settings, header_fade, keyboards};

/// 検索結果の行の高さ（px）。名前とパスの2行が入る。
const ROW_HEIGHT: f32 = 72.0;
/// 検索結果の代わりに出すアイコン（[`message`]）の大きさ（px）。
const MESSAGE_ICON: f32 = 64.0;

/// 画面の下のほうにあり、開いたままでは隠れることのある項目。検索から選んだときは、一番下までスクロールして開く。
// ponytail: 標準の大きさの画面で隠れる項目の一覧（テストで確認する）。文字を大きくすると足りないことがある。
const LOW: [&str; 9] = [
    "setting-hour-format",
    "setting-tooltips",
    "setting-tap-sound",
    "setting-hover-sound",
    "setting-haptics",
    "setting-haptics-strength",
    "setting-lod-quality",
    "setting-mirror-fps",
    "setting-monitor-capture",
];

/// 広がり `t` での、サイドバーと検索画面の内容の不透明度。字が重ならないよう、片方が消えてからもう片方が現れる。
pub(crate) fn alphas(t: f32) -> (f32, f32) {
    ((1.0 - 2.0 * t).max(0.0), (2.0 * t - 1.0).max(0.0))
}

/// 検索の状態。
pub(crate) struct Search {
    pub(crate) query: String,
    /// 検索画面の広がり（0 = サイドバー、1 = 全幅）。
    shown: Transition,
    focus: std::cell::OnceCell<FocusHandle>,
    scroll: ScrollHandle,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            query: String::new(),
            shown: Transition::rest(0.0),
            focus: Default::default(),
            scroll: ScrollHandle::new(),
        }
    }
}

impl Search {
    /// 今の広がりと、動いているか。
    pub(crate) fn at(&self) -> (f32, bool) {
        self.shown.at(drive::now())
    }
}

/// 検索できる設定項目。
struct Item {
    /// 項目の行の `debug_selector`。
    id: &'static str,
    glyph: &'static design::Icon,
    /// 名前の i18n キー。
    key: &'static str,
    category: Category,
    /// 項目のある画面まで積む詳細画面。
    pages: Vec<Page>,
    /// 項目が詳細画面への行なら、その画面。検索から選ぶと画面まで開く。
    opens: Option<Page>,
}

impl Item {
    /// 項目のある画面までの見出しをつないだ文字列。
    fn path(&self, cx: &App) -> String {
        let pages = self.pages.iter().map(|page| page.row().2);
        let keys = std::iter::once(self.category.row().2).chain(pages);
        let names: Vec<_> = keys.map(|key| i18n::t(cx, key).to_string()).collect();
        names.join(" › ")
    }
}

/// 今の環境と設定で画面に出ている設定項目（画面に並ぶ順）。
// ponytail: 手書きの一覧。画面に項目を足したらここにも足す（画面に無い項目が残っていないことはテストで確認する）。
fn items(s: &Settings, cx: &mut App) -> Vec<Item> {
    use Category::*;
    let mut items = Vec::new();
    let mut at = |category, pages: &[Page], rows: &[(&'static str, &'static design::Icon, _)]| {
        items.extend(rows.iter().map(|&(id, glyph, key)| Item {
            id,
            glyph,
            key,
            category,
            pages: pages.to_vec(),
            opens: Page::ALL.into_iter().find(|page| page.row().0 == id),
        }));
    };
    let now = ui::settings(cx);
    let saved = preferences::get(cx);

    at(
        General,
        &[],
        &[(
            "setting-language",
            &icons::TRANSLATE,
            "settings.general.language",
        )],
    );
    if now.auto_launch.is_some() {
        let row = (
            "setting-auto-launch",
            &icons::ROCKET_LAUNCH,
            "settings.general.auto_launch",
        );
        at(General, &[], &[row]);
    }
    at(General, &[], &[Page::Plugins.row()]);
    if crate::agent::applicable(cx) {
        at(General, &[], &[Page::Agent.row()]);
    }
    at(General, &[], &[Page::About.row()]);
    if updater::available(cx) {
        at(General, &[Page::About], &[Page::Update.row()]);
    }
    at(
        General,
        &[Page::About],
        &[("setting-version", &icons::INFO, "update.current")],
    );
    if updater::supported(cx) {
        let channel = (
            "setting-update-channel",
            &icons::GIT_BRANCH,
            "update.channel",
        );
        at(General, &[Page::About], &[channel]);
        if !updater::notify_only(cx) {
            let auto = (
                "setting-auto-download",
                &icons::ARROW_CIRCLE_UP,
                "update.auto_download",
            );
            at(General, &[Page::About], &[auto]);
        }
    }
    at(
        General,
        &[Page::About],
        &[
            Page::Licenses.row(),
            ("setting-source", &icons::CODE, "settings.about.source_code"),
        ],
    );
    at(General, &[], &[Page::Reset.row()]);
    at(General, &[Page::Reset], &crate::reset::ROWS);

    at(Appearance, &[], &[Page::Theme.row()]);
    if design::Scheme::current(cx).personal_color {
        let row = (
            "accent-custom",
            &icons::PALETTE,
            "settings.appearance.personal_color",
        );
        at(Appearance, &[], &[row]);
    }
    let mut fonts = plugins::fonts(cx).into_iter();
    if saved.plugin_font != FontChoice::Standard
        || fonts.any(|f| FontChoice::plugin(&f.name).is_some())
    {
        let row = (
            "setting-plugin-font",
            &icons::TEXT_AA,
            "settings.appearance.plugin_font",
        );
        at(Appearance, &[], &[row]);
    }
    at(Appearance, &[], &[Page::Watch.row()]);
    at(
        Appearance,
        &[Page::Watch],
        &[
            (
                "setting-gaze-angle",
                &icons::EYE,
                "settings.watch.gaze_angle",
            ),
            (
                "setting-hour-format",
                &icons::CLOCK,
                "settings.watch.hour_format",
            ),
        ],
    );

    at(
        Input,
        &[],
        &[
            (
                "setting-dominant-hand",
                &icons::HAND,
                "settings.input.dominant_hand",
            ),
            (
                "setting-block-input",
                &icons::PROHIBIT,
                "settings.input.block_input",
            ),
            Page::Pointer.row(),
        ],
    );
    let pointer = [Page::Pointer];
    at(
        Input,
        &pointer,
        &[(
            "setting-pointer-tuning",
            &icons::SLIDERS_HORIZONTAL,
            "settings.pointer.tuning",
        )],
    );
    let smoothing = "settings.pointer.smoothing";
    match saved.pointer_tuning {
        PointerTuning::Simple => at(
            Input,
            &pointer,
            &[("setting-steadiness", &icons::PERSON_SIMPLE_WALK, smoothing)],
        ),
        PointerTuning::Detailed => at(
            Input,
            &pointer,
            &[
                ("setting-smoothing", &icons::PERSON_SIMPLE_WALK, smoothing),
                (
                    "setting-release",
                    &icons::PERSON_SIMPLE_RUN,
                    "settings.pointer.release",
                ),
                (
                    "setting-laser-length",
                    &icons::CURSOR,
                    "settings.pointer.laser_length",
                ),
            ],
        ),
    }
    at(
        Input,
        &pointer,
        &[
            (
                "setting-cursor-size",
                &icons::CURSOR,
                "settings.pointer.cursor_size",
            ),
            (
                "setting-tooltips",
                &icons::CHAT_TEXT,
                "settings.pointer.tooltips",
            ),
            (
                "setting-tap-sound",
                &icons::HAND_TAP,
                "settings.pointer.tap_sound",
            ),
            (
                "setting-hover-sound",
                &icons::HAND_POINTING,
                "settings.pointer.hover_sound",
            ),
            (
                "setting-haptics",
                &icons::VIBRATE,
                "settings.pointer.haptics",
            ),
        ],
    );
    if saved.haptics != Haptics::Off {
        let row = (
            "setting-haptics-strength",
            &icons::WAVE_SINE,
            "settings.pointer.haptics_strength",
        );
        at(Input, &[Page::Pointer], &[row]);
    }
    at(Input, &[], &[Page::Keyboard.row()]);
    let keyboard = [Page::Keyboard];
    at(Input, &keyboard, &[Page::KeyboardLooks.row()]);
    let looks = [Page::Keyboard, Page::KeyboardLooks];
    at(
        Input,
        &looks,
        &[
            (
                "setting-keyboard",
                &icons::KEYBOARD,
                "settings.keyboard.layout",
            ),
            (
                "setting-keyboard-size",
                &icons::ARROWS_OUT,
                "settings.keyboard.size",
            ),
            (
                "setting-key-gap",
                &icons::SQUARES_FOUR,
                "settings.keyboard.key_gap",
            ),
        ],
    );
    if (s.keyboard_preview.get()).is_some_and(|keys| keys.read(cx).stepped_enter()) {
        let row = (
            "setting-enter-stretch",
            &icons::KEY_RETURN,
            "settings.keyboard.enter_stretch",
        );
        at(Input, &looks, &[row]);
    }
    at(
        Input,
        &looks,
        &[(
            "setting-key-sound",
            &icons::WAVEFORM,
            "settings.keyboard.key_sound",
        )],
    );
    if saved.key_sound {
        let rows = [
            (
                "setting-key-sound-kind",
                &icons::MUSIC_NOTE,
                "settings.keyboard.key_sound_kind",
            ),
            (
                "setting-key-volume",
                &icons::SPEAKER_HIGH,
                "settings.keyboard.key_sound_volume",
            ),
        ];
        at(Input, &looks, &rows);
    }
    at(Input, &keyboard, &[Page::Keyboards.row()]);
    let languages = [Page::Keyboard, Page::Keyboards];
    at(
        Input,
        &languages,
        &[("keyboard-add", &icons::PLUS, "settings.keyboards.add")],
    );
    if ui::keyboard::can_convert(cx) {
        let row = (
            "keyboard-forget",
            &icons::TRASH,
            "settings.keyboards.forget",
        );
        at(Input, &languages, &[row]);
    }
    if crate::keyboard::desktop_switch(&Theme::current(cx), cx).is_some() {
        let row = (
            "setting-desktop-ime",
            &icons::APP_WINDOW,
            "settings.keyboard.desktop_ime",
        );
        at(Input, &keyboard, &[row]);
    }

    at(
        Display,
        &[],
        &[(
            "setting-style-immersive",
            &icons::LAYOUT,
            "settings.dashboard.style",
        )],
    );
    if saved.dashboard_style == DashboardStyle::Immersive {
        let rows = [
            (
                "setting-dashboard-distance",
                &icons::PERSPECTIVE,
                "settings.dashboard.distance",
            ),
            (
                "setting-dashboard-height",
                &icons::ARROWS_VERTICAL,
                "settings.dashboard.height",
            ),
            (
                "setting-dashboard-dim",
                &icons::SUN_DIM,
                "settings.dashboard.dim",
            ),
        ];
        at(Display, &[], &rows);
    }
    at(
        Display,
        &[],
        &[
            (
                "setting-notification-anchor",
                &icons::BELL,
                "settings.notifications.position",
            ),
            (
                "setting-lod-quality",
                &icons::IMAGE,
                "settings.graphics.lod_quality",
            ),
            (
                "setting-mirror-fps",
                &icons::GAUGE,
                "settings.mirroring.frame_rate",
            ),
        ],
    );
    if desktop::capabilities().monitor_capture {
        let row = (
            "setting-monitor-capture",
            &icons::MONITOR,
            "settings.mirroring.monitor_capture",
        );
        at(Display, &[], &[row]);
    }

    at(
        Accessibility,
        &[],
        &[
            (
                "setting-text-size",
                &icons::TEXT_AA,
                "accessibility.text_size",
            ),
            (
                "setting-ui-scale",
                &icons::FRAME_CORNERS,
                "accessibility.ui_scale",
            ),
            (
                "setting-brightness",
                &icons::SUN,
                "accessibility.brightness",
            ),
            (
                "setting-bold-text",
                &icons::TEXT_B,
                "accessibility.bold_text",
            ),
            (
                "setting-reduce-motion",
                &icons::WAVE_SINE,
                "accessibility.reduce_motion",
            ),
        ],
    );
    items
}

/// 名前 `label` とパス `path` の項目が、空白で区切った `query` の語をすべて含むか。名前だけに当てはまれば `Some(0)`、
/// パスも合わせて当てはまれば `Some(1)`（並べる順）。
fn rank(query: &str, label: &str, path: &str) -> Option<u8> {
    let query = ui::keyboard::searchable(query);
    let label = ui::keyboard::searchable(label);
    let path = ui::keyboard::searchable(path);
    if query.split_whitespace().all(|word| label.contains(word)) {
        Some(0)
    } else if (query.split_whitespace()).all(|word| label.contains(word) || path.contains(word)) {
        Some(1)
    } else {
        None
    }
}

impl Settings {
    /// 検索画面を開き、検索欄に入力できるようにする。
    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.query.clear();
        self.search.scroll = ScrollHandle::new();
        // 環境によって出す項目（デスクトップの IME、Enter の幅）があるかを調べる。
        ui::keyboard::check_desktop(cx);
        self.keyboard_preview
            .get_or_init(|| ui::prefs::new_keyboard_preview(self.panel, cx));
        let animated = drive::animated(cx);
        (self.search.shown).go(1.0, Motion::Page, drive::now(), animated);
        let focus = self.search.focus.get_or_init(|| cx.focus_handle());
        ui::keyboard::focus_input(self.panel, focus, window, cx);
        cx.notify();
    }

    /// 検索画面を閉じて、サイドバーと本体に戻る。
    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let animated = drive::animated(cx);
        (self.search.shown).go(0.0, Motion::Page, drive::now(), animated);
        ui::keyboard::dismiss_keyboard(cx);
        window.blur(cx);
        cx.notify();
    }

    /// `item` のある画面の上に `opens` を積んだ画面を、切り替えの動きを付けずに開く。
    fn reveal(&mut self, item: &Item, opens: Option<Page>, cx: &mut Context<Self>) {
        (self.category, self.swap) = (item.category, None);
        self.heroes.get_mut().remove(&None);
        self.scroll = ScrollHandle::new();
        self.pages.clear();
        for &page in item.pages.iter().chain(&opens) {
            self.enter(page, cx);
        }
        if LOW.contains(&item.id) {
            let scroll = match self.pages.is_empty() {
                true => &self.scroll,
                false => &self.page_scroll,
            };
            scroll.scroll_to_bottom();
        }
    }

    /// サイドバーの見出し。検索画面の広がり `t` に合わせて、タイトルが戻るボタンに、検索ボタンが検索欄に替わる。
    pub(crate) fn search_heading(&self, theme: &Theme, t: f32, cx: &mut Context<Self>) -> Div {
        let (old, new) = alphas(t);
        let smooth = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let open_alpha = 1.0 - smooth(t / 0.5);
        let field_alpha = smooth((t - 0.15) / 0.55);
        let button = components::BUTTON_HEIGHT;
        let from = SIDEBAR_PX - 2.0 * spacing::MD - button;
        let left = from + (button + spacing::MD - from) * t;
        let title = (old > 0.0).then(|| {
            crate::heading(i18n::t(cx, "settings.title"), None)
                .absolute()
                .left_0()
                .top_0()
                .w(px(from))
                .opacity(old)
        });
        // 開くボタンは最初の位置から動かさず、検索欄が現れる前に滑らかにフェードさせる。
        let open = (open_alpha > 0.0).then(|| {
            let open = components::icon_button(
                theme,
                "settings-search",
                &icons::MAGNIFYING_GLASS,
                i18n::t(cx, "settings.search.open"),
                Variant::Ghost,
            )
            .surface(theme, theme.surfaces.search)
            .on_click(cx.listener(|this, _, window, cx| this.open_search(window, cx)));
            div()
                .absolute()
                .left(px(from))
                .top_0()
                .opacity(open_alpha)
                .child(open)
        });
        let back = (new > 0.0).then(|| {
            let back = components::icon_button(
                theme,
                "settings-search-back",
                &icons::CARET_LEFT,
                i18n::t(cx, "common.back"),
                Variant::Ghost,
            )
            .secondary(theme)
            .on_click(cx.listener(|this, _, window, cx| this.close_search(window, cx)));
            div().absolute().left_0().top_0().opacity(new).child(back)
        });
        // 検索欄の左端は、検索ボタンのあった所から戻るボタンの右まで動く。右端は、広がるサイドバーの右端に付いていく。
        let field = (field_alpha > 0.0).then(|| {
            // 検索欄はカードの外（サイドバーの上）に置くので、背景と区別できるカードの色で塗る。
            let on_background = Theme {
                control: theme.card,
                ..*theme
            };
            let field = keyboards::text_field(
                "settings-search-field",
                Some(&icons::MAGNIFYING_GLASS),
                &self.search.query,
                i18n::t(cx, "settings.search.hint"),
                self.search.focus.get_or_init(|| cx.focus_handle()),
                &on_background,
                |s| {
                    s.search.scroll = ScrollHandle::new();
                    &mut s.search.query
                },
                cx,
            );
            let clear = (!self.search.query.is_empty()).then(|| {
                components::field_clear_button(
                    theme,
                    "settings-search-clear",
                    i18n::t(cx, "dashboard.clear_search"),
                )
                .absolute()
                .top_0()
                .right_0()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.search.query.clear();
                    cx.notify();
                }))
            });
            div()
                .absolute()
                .left(px(left))
                .right_0()
                .opacity(field_alpha)
                .when(t < 1.0, |d| d.overflow_hidden())
                .text_size(px(font_size::MD))
                .child(field)
                .children(clear)
        });
        div()
            .relative()
            .w_full()
            .h(px(button))
            .children(title)
            .children(back)
            .children(field)
            .children(open)
    }

    /// 検索結果（見出しの下）。
    pub(crate) fn search_results(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.search.query.trim().is_empty() {
            return message(theme, "settings-search-idle", "settings.search.hint", cx);
        }
        let mut found: Vec<_> = items(self, cx)
            .into_iter()
            .filter_map(|item| {
                let (label, path) = (i18n::t(cx, item.key), item.path(cx));
                let rank = rank(&self.search.query, &label, &path)?;
                Some((rank, item, label, path))
            })
            .collect();
        if found.is_empty() {
            return message(theme, "settings-search-empty", "settings.search.empty", cx);
        }
        // 名前に当てはまるものを先に出す（それぞれの中は、画面に並ぶ順）。
        found.sort_by_key(|(rank, ..)| *rank);
        let rows = found.into_iter().map(|(_, item, label, path)| {
            result_row(theme, &item, label, path.into()).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.reveal(&item, item.opens, cx);
                    this.close_search(window, cx);
                },
            ))
        });
        let rows = components::list(theme, rows);
        let scroll = &self.search.scroll;
        let view = || {
            div()
                .absolute()
                .top(px(HEADER_SOLID))
                .bottom_0()
                .left_0()
                .w_full()
        };
        // 見出しの下で、内容を背景へフェードする（本体の画面と同じ）。
        let top = spacing::MD + components::BUTTON_HEIGHT + spacing::LG - HEADER_SOLID;
        div()
            .size_full()
            .child(
                view().child(
                    div()
                        .id("settings-search-results")
                        .debug_selector(|| "settings-search-results".into())
                        .size_full()
                        .p(px(spacing::MD))
                        .pt(px(top))
                        .pb(px(spacing::XL))
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .child(rows),
                ),
            )
            .child(header_fade(theme.sidebar, HEADER_SOLID, scroll))
            .child(
                view().child(
                    components::scrollbars(theme, "settings-search-bars", scroll)
                        .corner_radius(radius::XL),
                ),
            )
            .into_any_element()
    }
}

/// 検索結果の代わりに中央に出す、アイコンと文字（i18n キー `key`）。
fn message(theme: &Theme, id: &'static str, key: &str, cx: &App) -> AnyElement {
    div()
        .debug_selector(move || id.into())
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(spacing::LG))
        .text_size(px(font_size::MD))
        .text_color(rgba(theme.neutral_text_low))
        .child(components::status_icon(
            &icons::MAGNIFYING_GLASS,
            MESSAGE_ICON,
        ))
        .child(i18n::t(cx, key))
        .into_any_element()
}

/// 検索結果の行: アイコン、名前、その下に項目までのパス。
fn result_row(
    theme: &Theme,
    item: &Item,
    label: SharedString,
    path: SharedString,
) -> components::Button {
    let text = div().child(div().truncate().child(label)).child(
        div()
            .truncate()
            .text_size(px(font_size::SM))
            .text_color(rgba(theme.neutral_text_low))
            .child(path),
    );
    let glyph = design::icon(item.glyph).size(px(font_size::LG));
    components::menu_item_with(theme, format!("search-{}", item.id), glyph, text)
        .h(px(ROW_HEIGHT))
        .child(
            design::icon(&icons::CARET_RIGHT)
                .size(px(font_size::MD))
                .color(rgba(theme.neutral_text_low)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PX;
    use gpui::{Modifiers, TestAppContext, VisualTestContext, size};

    fn open(cx: &mut TestAppContext) -> (gpui::Entity<Settings>, &mut VisualTestContext) {
        cx.update(ui::install);
        let mut settings = None;
        let (_, cx) = cx.add_window_view(|_, cx| {
            let view = cx.new(|_| Settings::new(0));
            settings = Some(view.clone());
            ui::PanelRoot::new(view.into())
        });
        cx.simulate_resize(size(px(PX.0 as f32), px(PX.1 as f32)));
        cx.run_until_parked();
        (settings.unwrap(), cx)
    }

    fn click(cx: &mut VisualTestContext, id: &'static str) {
        let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
        cx.simulate_click(at.center(), Modifiers::none());
        settle(cx);
    }

    /// 遷移を終わらせる。
    fn settle(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        drive::advance(std::time::Duration::from_secs(1));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    #[test]
    fn every_word_must_match_the_name_or_the_path() {
        let rank = |query| rank(query, "ポインタサイズ", "入力 › ポインタ・操作");
        assert_eq!(rank(""), Some(0));
        assert_eq!(rank(" ぽいんた "), Some(0), "hiragana finds katakana");
        assert_eq!(rank("入力　サイズ"), Some(1), "a full-width space");
        assert_eq!(rank("入力 音"), None);
    }

    /// 検索ボタンは見出しの右端にあり、押すとサイドバーが全幅に広がって本体が消える。戻るボタンで元に戻る。
    #[gpui::test]
    fn the_search_takes_the_whole_screen_and_goes_back(cx: &mut TestAppContext) {
        let (settings, cx) = open(cx);
        let body = cx.debug_bounds("settings-content").unwrap();
        let sidebar = cx.debug_bounds("settings-sidebar-area").unwrap();
        let button = cx.debug_bounds("settings-search").unwrap();
        assert_eq!(button.right(), sidebar.right() - px(spacing::MD));

        click(cx, "settings-search");
        assert!(cx.debug_bounds("settings-content").is_none());
        let wide = cx.debug_bounds("settings-sidebar-area").unwrap();
        assert_eq!((wide.left(), wide.right()), (sidebar.left(), body.right()));
        let field = cx.debug_bounds("settings-search-field").unwrap();
        let back = cx.debug_bounds("settings-search-back").unwrap();
        assert_eq!(field.left(), back.right() + px(spacing::MD));
        assert_eq!(field.right(), wide.right() - px(spacing::MD));

        assert!(cx.debug_bounds("settings-search-idle").is_some());
        assert!(cx.debug_bounds("settings-search-results").is_none());

        cx.simulate_input("zzz");
        cx.run_until_parked();
        assert_eq!(settings.read_with(cx, |s, _| s.search.query.clone()), "zzz");
        assert!(cx.debug_bounds("settings-search-empty").is_some());
        assert!(cx.debug_bounds("settings-search-results").is_none());
        click(cx, "settings-search-clear");
        assert!(cx.debug_bounds("settings-search-idle").is_some());

        click(cx, "settings-search-back");
        assert_eq!(cx.debug_bounds("settings-content").unwrap(), body);
        assert_eq!(cx.debug_bounds("settings-sidebar-area").unwrap(), sidebar);
    }

    /// 検索ボタンを押した直後の途中フレームで、ボタンが別の場所に跳ばず、検索欄が滑らかに広がる。
    #[gpui::test]
    fn the_search_button_stays_in_place_while_the_field_expands(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);
        drive::hold();
        cx.update(|_, app| app.set_global(design::drive::Motion::driven()));
        let open_rest = cx.debug_bounds("settings-search").unwrap();
        let at = open_rest.center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
        let mut previous_field_width = None;
        let mut mid_button_frames = 0;
        let mut field_widths = Vec::new();
        for _ in 0..30 {
            drive::advance(std::time::Duration::from_millis(5));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            if let Some(open) = cx.debug_bounds("settings-search") {
                assert_eq!(open.origin, open_rest.origin, "search button jumped");
                mid_button_frames += 1;
            }
            if let Some(field) = cx.debug_bounds("settings-search-field") {
                assert!(
                    field.left() <= open_rest.left() + px(0.5),
                    "field jumped right: {field:?}"
                );
                if let Some(w) = previous_field_width {
                    assert!(field.size.width >= w, "field shrank mid-transition");
                }
                previous_field_width = Some(field.size.width);
                field_widths.push(field.size.width);
            }
        }
        settle(cx);
        assert!(cx.debug_bounds("settings-search").is_none());
        let field = cx.debug_bounds("settings-search-field").expect("field");
        assert!(mid_button_frames > 0, "expected mid-transition frames");
        assert!(
            field_widths.iter().any(|w| *w < field.size.width),
            "expected to observe the field narrower than its final width: {field_widths:?}"
        );
    }

    /// どの項目も、開いた画面に行がある（詳細画面への行は、その画面が開く）。更新の設定は、更新できるビルドにだけある。
    #[gpui::test]
    fn every_item_leads_to_its_row(cx: &mut TestAppContext) {
        let (settings, cx) = open(cx);
        for (tuning, style, updates) in [
            (PointerTuning::Simple, DashboardStyle::Immersive, true),
            (PointerTuning::Detailed, DashboardStyle::Compact, false),
        ] {
            cx.update(|_, cx| {
                cx.set_global(updater::Updater {
                    feed: updates.then(|| update::fake::feed("http://127.0.0.1:1")),
                    ..Default::default()
                });
                let now = &mut cx.default_global::<preferences::State>().current;
                (now.pointer_tuning, now.dashboard_style) = (tuning, style);
            });
            let items = settings.update(cx, |s, cx| items(s, cx));
            assert!(items.len() > 30);
            let dashboard = items.iter().any(|i| i.id == "setting-dashboard-distance");
            assert_eq!(dashboard, style == DashboardStyle::Immersive);
            for id in ["setting-update-channel", "setting-auto-download"] {
                assert_eq!(items.iter().any(|i| i.id == id), updates, "{id}");
            }
            for item in items {
                settings.update(cx, |s, cx| {
                    s.reveal(&item, None, cx);
                    cx.notify();
                });
                settle(cx);
                let row = cx.debug_bounds(item.id);
                let row = row.unwrap_or_else(|| panic!("{} is not on its screen", item.id));
                let view = cx.debug_bounds("settings-content").unwrap();
                let shown = row.top() >= view.top() && row.bottom() <= view.bottom();
                assert!(shown, "{} is out of view: {row:?} in {view:?}", item.id);
                let text = cx.update(|_, cx| i18n::t(cx, item.key));
                assert_ne!(text, item.key, "missing translation");
            }
        }
    }

    /// 行を押すと検索が閉じ、項目のある画面が開く。
    #[gpui::test]
    fn choosing_a_result_opens_its_page(cx: &mut TestAppContext) {
        let (settings, cx) = open(cx);
        let find = |cx: &mut VisualTestContext, query: &str, id| {
            click(cx, "settings-search");
            settings.update(cx, |s, cx| {
                s.search.query = query.into();
                cx.notify();
            });
            cx.run_until_parked();
            click(cx, id);
            assert!(cx.debug_bounds("settings-search").is_some(), "closed");
            settings.read_with(cx, |s, _| (s.category, s.pages.clone()))
        };
        let size = cx.update(|_, cx| i18n::t(cx, "settings.pointer.cursor_size"));
        assert_eq!(
            find(cx, &size, "search-setting-cursor-size"),
            (Category::Input, vec![Page::Pointer])
        );
        assert!(cx.debug_bounds("setting-cursor-size").is_some());
        let theme = cx.update(|_, cx| i18n::t(cx, "settings.appearance.theme"));
        assert_eq!(
            find(cx, &theme, "search-settings-theme"),
            (Category::Appearance, vec![Page::Theme])
        );
    }
}
