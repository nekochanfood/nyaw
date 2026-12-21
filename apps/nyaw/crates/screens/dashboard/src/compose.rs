//! コンパクトのスタイルのコンポーズモード: 手首の文字盤の周りに、ダッシュボードのボタンを並べるパネル（[`Compose`]）。
//! 上の弧にランチャーと配信（モニターと開いているウィンドウ）、下の弧にそれ以外を置く。円から決まる並べ方は
//! [`ring`] に分ける。ボタンが使う状態と操作は、ダッシュボードの本体（[`Dashboard`]）のものを使う。

mod ring;

use super::*;

/// このパネルの 1px の大きさ（m）。腕の長さで見て、バーのボタン（1px = 1mm を 1.3m 先で見る）とほぼ同じ見かけの
/// 大きさになる密度にする。
const M_PER_PX: f32 = 1.0 / 3000.0;
/// 文字盤の直径（px。このパネルの密度で）。文字盤は直径 0.1m。
const FACE_PX: f32 = 0.1 / M_PER_PX;
/// ボタンの直径（px）と、隣のボタンとの隙間（px）。
const BUTTON: f32 = components::BUTTON_HEIGHT;
const GAP: f32 = 8.0;
/// 文字盤の縁とボタンの間（px）。
const RIM: f32 = 12.0;
/// ボタンの中心を置く円の半径（px）。
const RADIUS: f32 = FACE_PX / 2.0 + RIM + BUTTON / 2.0;
/// 面（影の余白を除く）の一辺（px）。外側のボタンが収まる正方形。
const SIDE: f32 = 2.0 * (RADIUS + BUTTON / 2.0 + GAP);
/// ウィンドウの一辺（px）。
pub const RES: u32 = SIDE as u32 + 2 * components::PANEL_MARGIN as u32;
/// 手首の文字盤の面（直径の正方形）を 1 とした、このパネルの面の範囲（[`kernel::Parent::over`]）。文字盤と中心を
/// そろえる。
const AREA: [f32; 4] = {
    let side = SIDE / FACE_PX;
    let start = (1.0 - side) / 2.0;
    [start, start, side, side]
};
/// メニューをこのパネルからどれだけ手前に浮かせるか（m）。
const MENU_LIFT: f32 = 0.01;

/// ボタンを押したときにすること。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Act {
    Page(Page),
    /// 配信のボタン（[`Stream::key`]）。
    Stream(SharedString),
    Menu,
    Qr,
    Update,
}

/// ボタンの絵。
#[derive(Clone)]
pub(crate) enum Glyph {
    Icon(&'static design::Icon),
    Image(Arc<RenderImage>),
}

/// コンポーズモードに並べるボタン 1 つ。
#[derive(Clone)]
pub(crate) struct Entry {
    pub(crate) key: SharedString,
    pub(crate) glyph: Glyph,
    pub(crate) label: SharedString,
    /// 強調する（開いている画面と配信、開いているメニュー、更新）。
    pub(crate) primary: bool,
    /// 上の弧に置く。
    pub(crate) top: bool,
    pub(crate) act: Act,
}

impl Entry {
    /// 描き直すかを決めるための中身（絵の画像は見ない。画像が替わるときは名前か識別子も替わる）。
    fn seen(&self) -> (SharedString, SharedString, bool) {
        (self.key.clone(), self.label.clone(), self.primary)
    }
}

impl Dashboard {
    /// コンポーズモードに並べるボタン。上の弧はランチャーと配信、下の弧はメニュー、クイック設定、再生中（メディアの
    /// 再生中だけ）、プラグイン、QR コードリーダー（写し取れるときだけ）、更新（新しいリリースがあるときだけ）。
    /// どちらも左から右の順。
    pub(crate) fn entries(&self, cx: &App) -> Vec<Entry> {
        let ctl = cx.global::<PanelControl>();
        // 状態がまだ無い（開いたばかりの）パネルは出ているものとする。
        let shown = |id: PanelId| {
            !(ctl.panels.get(&id)).is_some_and(|p| p.status.hidden || p.status.closed)
        };
        let page_open = |page: Page| self.page_panel(page, cx).is_some_and(shown);
        let page = |key: &'static str, icon, label: &'static str, page: Page, top| Entry {
            key: key.into(),
            glyph: Glyph::Icon(icon),
            label: i18n::t(cx, label),
            primary: page_open(page.clone()),
            top,
            act: Act::Page(page),
        };
        let mut out = vec![page(
            "dashboard-launcher",
            &icons::DOTS_NINE,
            "dashboard.launcher",
            Page::Launcher,
            true,
        )];
        let streams = self.streams.iter().map(|s| Entry {
            key: s.key.clone(),
            glyph: match (s.kind, &s.icon) {
                (SourceKind::Window, Some(icon)) => Glyph::Image(icon.clone()),
                (SourceKind::Window, None) => Glyph::Icon(&icons::APP_WINDOW),
                (SourceKind::Screen, _) => Glyph::Icon(&icons::MONITOR),
            },
            label: s.name.clone(),
            primary: !s.stashed && s.panel().is_some_and(shown),
            top: true,
            act: Act::Stream(s.key.clone()),
        });
        out.extend(streams);
        out.push(Entry {
            key: "dashboard-menu".into(),
            glyph: Glyph::Icon(&icons::LIST),
            label: i18n::t(cx, "dashboard.menu"),
            primary: self.open_menu(cx).is_some(),
            top: false,
            act: Act::Menu,
        });
        out.push(page(
            "dashboard-quick-settings",
            &icons::BELL,
            "dashboard.quick_settings",
            Page::QuickSettings,
            false,
        ));
        if ctl.media.is_some() {
            out.push(page(
                "dashboard-now-playing",
                &icons::PLAYLIST,
                "dashboard.now_playing",
                Page::NowPlaying,
                false,
            ));
        }
        for p in plugins::bar(cx) {
            let target = Page::Plugin {
                key: p.key.clone().into(),
                dir: p.dir.clone(),
            };
            out.push(Entry {
                key: plugin_button_id(&p.key),
                glyph: Glyph::Icon(
                    (p.icon.as_deref())
                        .and_then(plugins::icon)
                        .unwrap_or(&icons::PUZZLE_PIECE),
                ),
                label: p.page.clone().unwrap_or(p.name.clone()).into(),
                primary: page_open(target.clone()),
                top: false,
                act: Act::Page(target),
            });
        }
        if ctl.capture_available {
            out.push(Entry {
                key: "dashboard-qr".into(),
                glyph: Glyph::Icon(&icons::QR_CODE),
                label: i18n::t(cx, "dashboard.qr"),
                primary: false,
                top: false,
                act: Act::Qr,
            });
        }
        if updater::available(cx) {
            out.push(Entry {
                key: "dashboard-update".into(),
                glyph: Glyph::Icon(&icons::ARROW_CIRCLE_UP),
                label: i18n::t(cx, "dashboard.update"),
                primary: true,
                top: false,
                act: Act::Update,
            });
        }
        out
    }

    /// コンポーズモードのボタン（パネル `from` の上）を押した。
    fn act(&mut self, act: Act, from: PanelId, cx: &mut Context<Self>) {
        match act {
            Act::Page(page) => self.toggle(page, cx),
            Act::Stream(key) => self.activate(&key, cx),
            Act::Menu => {
                let offset = Pose::new(Vec3::Z * MENU_LIFT, Quat::IDENTITY);
                // メニューはバーと同じ密度（1px = 1mm）で作る大きさを、このパネルの密度に合わせて縮める。
                self.toggle_menu_on(from, offset, M_PER_PX * 1000.0, cx)
            }
            Act::Qr => self.start_qr(cx),
            Act::Update => self.open_update(cx),
        }
    }
}

/// 手首の文字盤 `wrist` の周りにボタンを並べるパネルの起動仕様。ダッシュボードの本体がまだ無ければ `None`。
/// `opened` は生成されたパネルの ID を受け取る。開閉（表示・非表示）は呼び出し側が行う。
pub fn compose_spec(
    wrist: PanelId,
    opened: impl FnOnce(PanelId, &mut App) + 'static,
    cx: &App,
) -> Option<PanelSpec> {
    let dashboard = cx.try_global::<Active>()?.0.clone();
    dashboard.upgrade()?;
    let spec = PanelSpec::over(wrist, AREA, move |id, _, cx: &mut Context<Compose>| {
        opened(id, cx);
        let _ = dashboard.update(cx, |d, _| d.compose = Some(id));
        // ボタンの並びや強調が変わったときだけ描き直す（状態はフレームループが書き戻すたびに見る）。
        cx.observe_global::<PanelControl>(|this: &mut Compose, cx| {
            let seen = this.seen(cx);
            if seen != this.seen {
                this.seen = seen;
                ui::notify(this.panel, cx);
            }
        })
        .detach();
        Compose {
            panel: id,
            dashboard,
            seen: Vec::new(),
        }
    });
    let side = RES as f32 * M_PER_PX;
    Some(spec.sized(Vec2::splat(side), (RES, RES)).without_resize())
}

/// 手首の文字盤の周りに、ダッシュボードのボタンを並べるパネル（コンポーズモード）。
pub struct Compose {
    panel: PanelId,
    dashboard: WeakEntity<Dashboard>,
    /// 最後に描いたボタンの中身（[`Entry::seen`]）。
    seen: Vec<(SharedString, SharedString, bool)>,
}

impl Compose {
    fn entries(&self, cx: &App) -> Vec<Entry> {
        self.dashboard
            .upgrade()
            .map(|d| d.read(cx).entries(cx))
            .unwrap_or_default()
    }

    fn seen(&self, cx: &App) -> Vec<(SharedString, SharedString, bool)> {
        self.entries(cx).iter().map(Entry::seen).collect()
    }
}

impl Render for Compose {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let entries = self.entries(cx);
        self.seen = entries.iter().map(Entry::seen).collect();
        let fits = ring::capacity(RADIUS, BUTTON, GAP);
        // ponytail: 弧に入りきらない配信は出さない。並べきれないほど開くようになったら、バーと同じく「…」の一覧にまとめる。
        let (top, bottom): (Vec<_>, Vec<_>) = entries.into_iter().partition(|e| e.top);
        let (top, bottom) = (
            top.into_iter().take(fits).collect::<Vec<_>>(),
            bottom.into_iter().take(fits).collect::<Vec<_>>(),
        );
        let center = RES as f32 / 2.0;
        let (panel, dashboard) = (self.panel, self.dashboard.clone());
        let place = |list: Vec<Entry>, top: bool| {
            let at = ring::place(list.len(), top, RADIUS, BUTTON, GAP);
            list.into_iter().zip(at).map(|(e, (x, y))| (e, x, y))
        };
        let buttons = place(top, true)
            .chain(place(bottom, false))
            .map(|(e, x, y)| {
                let variant = if e.primary {
                    Variant::Primary
                } else {
                    Variant::Default
                };
                let button = match e.glyph {
                    Glyph::Icon(icon) => {
                        components::icon_button(&theme, e.key, icon, e.label, variant)
                    }
                    Glyph::Image(image) => {
                        components::round_button(&theme, e.key, e.label, variant)
                            .child(img(image).size(px(font_size::LG)))
                    }
                };
                let (act, dashboard) = (e.act, dashboard.clone());
                let button = button.on_click(move |_, _, cx| {
                    let act = act.clone();
                    let _ = dashboard.update(cx, |d, cx| d.act(act, panel, cx));
                });
                div()
                    .absolute()
                    .left(px(center + x - BUTTON / 2.0))
                    .top(px(center + y - BUTTON / 2.0))
                    .child(button)
            });
        div()
            .debug_selector(|| "compose".into())
            .size_full()
            .relative()
            .children(buttons)
    }
}

#[cfg(test)]
mod tests;
