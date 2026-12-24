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
    /// 弧に入りきらないボタンの一覧（`true` なら上の弧の分）。
    More(bool),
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
    /// 見本の配信（モニター）のボタンを足す。撮影・テスト用。
    #[cfg(any(test, feature = "test-support"))]
    pub fn add_sample_stream(&mut self, panel: PanelId, name: &str, cx: &mut Context<Self>) {
        self.add_stream(
            panel,
            SourceKind::Screen,
            name.to_owned().into(),
            None,
            false,
            cx,
        );
    }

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

    /// コンポーズモードのボタン（パネル `from` の上の、位置 `at` のもの）を押した。
    fn act(&mut self, act: Act, from: PanelId, at: (f32, f32), cx: &mut Context<Self>) {
        match act {
            Act::Page(page) => self.toggle(page, cx),
            Act::Stream(key) => self.activate(&key, cx),
            Act::Menu => {
                // メニューはバーと同じ密度（1px = 1mm）で作る大きさを、このパネルの密度に合わせて縮める。
                let scale = M_PER_PX * 1000.0;
                let offset = popover_offset(at, menu_m() * scale, menu_px());
                self.toggle_menu_on(from, offset, scale, cx)
            }
            Act::Qr => self.start_qr(cx),
            Act::Update => self.open_update(cx),
            // 一覧はコンポーズモードのパネルが開く（[`Compose::toggle_more`]）。
            Act::More(_) => {}
        }
    }
}

/// 位置 `at`（文字盤の中心から見たボタンの中心、px）のボタンから開くポップオーバー（大きさ `size` m、解像度 `res`）の、
/// このパネルの中心からの相対位置。放射状の向きに、ボタンの外側へ開く（[`ring::popover_at`]）。
fn popover_offset(at: (f32, f32), size: Vec2, res: (u32, u32)) -> Pose {
    // 影の余白を除いた、見えている面の半分の大きさ（このパネルの px）。
    let margin = components::PANEL_MARGIN * size.x / res.0 as f32;
    let half = |m: f32| (m / 2.0 - margin) / M_PER_PX;
    let (x, y) = ring::popover_at(at, (half(size.x), half(size.y)), BUTTON / 2.0 + GAP);
    Pose::new(
        Vec3::new(x * M_PER_PX, -y * M_PER_PX, MENU_LIFT),
        Quat::IDENTITY,
    )
}

/// コンポーズモードの間か（コンパクトで呼び出している間。閉じると、ボタンが順に消えてからパネルが隠れる）。
pub(crate) fn composing(cx: &App) -> bool {
    compact(cx) && cx.try_global::<PanelControl>().is_some_and(|c| c.summoned)
}

/// コンポーズモードを終えてほしいという頼み（[`end_compose`]）の通し番号。コンポーズモードを持つ側（`app_shell`）が、
/// 前に見た番号から変わったら終える。
#[derive(Default)]
pub struct ComposeEnds(pub u64);

impl gpui::Global for ComposeEnds {}

/// コンポーズモードを終えるよう頼む（イマーシブでバーを隠すのに当たる。QR コードを読み始めたときなど）。
pub(crate) fn end_compose(cx: &mut App) {
    cx.default_global::<ComposeEnds>().0 += 1;
    // 状態の書き戻しと同じく、見張っている側に見直させる。
    cx.default_global::<PanelControl>();
}

/// 手首の文字盤 `wrist` の周りにボタンを並べるパネルの起動仕様。ダッシュボードの本体がまだ無ければ `None`。
/// `opened` は生成されたパネルの ID を受け取る。開くとき（再表示）は呼び出し側が行い、閉じるときはコンポーズモードが
/// 終わったのを見て、ボタンを順に消してから自分で隠れる。
pub fn compose_spec(
    wrist: PanelId,
    opened: impl FnOnce(PanelId, &mut App) + 'static,
    cx: &App,
) -> Option<PanelSpec> {
    let dashboard = cx.try_global::<Active>()?.0.clone();
    dashboard.upgrade()?;
    let spec = PanelSpec::over(wrist, AREA, move |id, _, cx: &mut Context<Compose>| {
        opened(id, cx);
        // 角には何も描かないので、レーザーは文字盤を囲む円の中だけで当てる。出入りの動きはボタンが描くので、パネルは
        // 不透明度だけで出入りする。
        ui::commands(
            id,
            [PanelCommand::Round(true), PanelCommand::FadeOnly(true)],
            cx,
        );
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
            seen: (false, Vec::new()),
            more: None,
            enter: Entering::new(!design::drive::driven(cx)).without_idle_replay(),
            prev: Vec::new(),
            open: false,
            sweep_until: None,
            hid: false,
        }
    });
    let side = RES as f32 * M_PER_PX;
    Some(spec.sized(Vec2::splat(side), (RES, RES)).without_resize())
}

/// 手首の文字盤の周りに、ダッシュボードのボタンを並べるパネル（コンポーズモード）。開くとボタンが下の弧から上の弧へ
/// 時計回りに 1 つずつ滑り出て、閉じると同じ順に 1 つずつ文字盤へ戻る（動きはバーのボタンと同じ）。ボタンが足される・
/// 消えるときは、弧に沿って隣を押し広げ、詰める。
pub struct Compose {
    panel: PanelId,
    dashboard: WeakEntity<Dashboard>,
    /// 最後に描いたときのコンポーズモードの状態とボタンの中身（[`Entry::seen`]）。
    seen: (bool, Vec<(SharedString, SharedString, bool)>),
    /// 開いている「…」の一覧（[`More`]）。
    more: Option<PanelId>,
    /// ボタンの出入り。
    enter: Entering,
    /// 前のフレームに並べたボタン（消えていく途中のものも含む）。
    prev: Vec<Entry>,
    /// 前のフレームにコンポーズモードだったか。
    open: bool,
    /// 開いたときに、全部のボタンが出終わる時刻。それまでは並びを詰めず、出終わった位置に順に出す。
    sweep_until: Option<Instant>,
    /// 閉じ終えて隠したか。
    hid: bool,
}

impl Compose {
    fn entries(&self, cx: &App) -> Vec<Entry> {
        self.dashboard
            .upgrade()
            .map(|d| d.read(cx).entries(cx))
            .unwrap_or_default()
    }

    fn seen(&self, cx: &App) -> (bool, Vec<(SharedString, SharedString, bool)>) {
        let entries = self.entries(cx);
        (composing(cx), entries.iter().map(Entry::seen).collect())
    }

    /// 弧 `top` に並べるボタンと、入りきらずに「…」の一覧に回すボタン。
    fn arc(&self, top: bool, cx: &App) -> (Vec<Entry>, Vec<Entry>) {
        let list = self
            .entries(cx)
            .into_iter()
            .filter(|e| e.top == top)
            .collect();
        ring::fold(list, ring::capacity(RADIUS, BUTTON, GAP))
    }

    /// 並べるボタン（上の弧、下の弧の順に、それぞれ左から右）。入りきらない弧は、右端を「…」のボタンにする。
    fn layout(&self, cx: &App) -> Vec<Entry> {
        let more_open = open_popover(self.more, cx).is_some();
        let mut out = Vec::new();
        for top in [true, false] {
            let (shown, rest) = self.arc(top, cx);
            out.extend(shown);
            if !rest.is_empty() {
                let (key, label) = if top {
                    ("compose-more-top", i18n::t(cx, "dashboard.streams"))
                } else {
                    ("compose-more-bottom", i18n::t(cx, "common.more"))
                };
                out.push(Entry {
                    key: key.into(),
                    glyph: Glyph::Icon(&icons::DOTS_THREE),
                    label,
                    primary: more_open || rest.iter().any(|e| e.primary),
                    top,
                    act: Act::More(top),
                });
            }
        }
        out
    }

    /// 弧 `top` に入りきらないボタンの一覧を、位置 `at` の「…」のボタンの外側に開く（開いていれば閉じる）。
    fn toggle_more(&mut self, top: bool, at: (f32, f32), cx: &mut Context<Self>) {
        if let Some(id) = open_popover(self.more.take(), cx) {
            close(id, cx);
        } else {
            let rest = self.arc(top, cx).1;
            let (from, dashboard, this) = (self.panel, self.dashboard.clone(), cx.weak_entity());
            let (size, res) = overflow_size(rest.len());
            // 一覧はバーと同じ密度（1px = 1mm）で作る大きさを、このパネルの密度に合わせて縮める。
            let size = size * M_PER_PX * 1000.0;
            let spec = PanelSpec::popover(from, move |id, _, cx: &mut Context<More>| {
                let _ = this.update(cx, |c, _| c.more = Some(id));
                More {
                    panel: id,
                    from,
                    at,
                    dashboard,
                    entries: rest,
                }
            })
            .sized(size, res)
            .offset(popover_offset(at, size, res))
            .without_resize();
            cx.default_global::<PanelControl>().spawns.push(spec);
        }
        ui::notify(self.panel, cx);
    }
}

impl Render for Compose {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let now = design::drive::now();
        let open = composing(cx);
        let hidden =
            (cx.global::<PanelControl>().panels.get(&self.panel)).is_some_and(|p| p.status.hidden);
        let mut enter = std::mem::take(&mut self.enter);
        let stagger = design::animation::scaled_duration(design::components::slide::STAGGER);
        if open && !self.open {
            // 開いた: 全部のボタンを、時計回りに 1 つずつ出し直す。
            enter.replay();
            self.hid = false;
            let n = self.layout(cx).len() as u32;
            let slide = Duration::from_millis(design::animation::Motion::SlideIn.duration_ms());
            self.sweep_until = Some(now + design::animation::scaled_duration(slide) + stagger * n);
        }
        enter.begin(hidden, now);
        let items: Vec<(Entry, bool)> = if open {
            with_leaving(
                self.layout(cx),
                &self.prev,
                |e| e.key.clone(),
                &mut enter,
                now,
            )
        } else {
            if self.open {
                // 閉じた: 開いている一覧とメニューは、戻る動きを待たずに閉じる（戻る間に押せないように）。
                if let Some(id) = open_popover(self.more.take(), cx) {
                    close(id, cx);
                }
                let _ = self.dashboard.update(cx, |d, cx| {
                    if let Some(id) = d.open_menu(cx) {
                        close(id, cx);
                        d.menu = None;
                    }
                });
                // 開いたときと同じ時計回りの順に、1 つずつ文字盤へ戻す。
                let (top, bottom) = (
                    self.prev.iter().filter(|e| e.top).count(),
                    self.prev.iter().filter(|e| !e.top).count(),
                );
                let (mut i, mut j) = (0, 0);
                for e in &self.prev {
                    let rank = if e.top {
                        i += 1;
                        ring::clockwise(i - 1, top, true, bottom)
                    } else {
                        j += 1;
                        ring::clockwise(j - 1, bottom, false, 0)
                    };
                    enter.start_exit_after(
                        &e.key,
                        design::components::slide::STAGGER * rank as u32,
                        now,
                    );
                }
            }
            self.prev.iter().cloned().map(|e| (e, true)).collect()
        };
        self.prev = items.iter().map(|(e, _)| e.clone()).collect();
        // 開き終わるまでと閉じている間は、ボタンが出入りの途中でも並びを詰めない（出終わった位置で順に出入りする）。
        let fixed = !open || self.sweep_until.is_some_and(|t| now < t);
        let center = RES as f32 / 2.0;
        let (panel, dashboard) = (self.panel, self.dashboard.clone());
        let mut buttons = Vec::new();
        let bottoms = items.iter().filter(|(e, _)| !e.top).count();
        for top in [true, false] {
            let arc: Vec<_> = items.iter().filter(|(e, _)| e.top == top).collect();
            let n = arc.len();
            let slides: Vec<Slide> = arc
                .iter()
                .enumerate()
                .map(|(i, (e, leaving))| {
                    if *leaving {
                        enter.progress_out(&e.key, now)
                    } else {
                        let rank = ring::clockwise(i, n, top, if top { bottoms } else { 0 });
                        enter.progress(&e.key, rank, now)
                    }
                })
                .collect();
            let widths: Vec<f32> = slides
                .iter()
                .map(|s| if fixed { 1.0 } else { s.grow.clamp(0.0, 1.0) })
                .collect();
            let at = ring::place(&widths, top, RADIUS, BUTTON, GAP);
            for (((e, leaving), s), (x, y)) in arc.into_iter().zip(slides).zip(at) {
                let variant = if e.primary {
                    Variant::Primary
                } else {
                    Variant::Default
                };
                let button = match &e.glyph {
                    Glyph::Icon(icon) => components::icon_button(
                        &theme,
                        e.key.clone(),
                        icon,
                        e.label.clone(),
                        variant,
                    ),
                    Glyph::Image(image) => {
                        components::round_button(&theme, e.key.clone(), e.label.clone(), variant)
                            .child(img(image.clone()).size(px(font_size::LG)))
                    }
                };
                let button = match e.act.clone() {
                    // 消えていく間のボタンは押せない（閉じた後や、無くなったものを開かないように。バーと同じ）。
                    _ if *leaving => button,
                    Act::More(top) => button.on_click(
                        cx.listener(move |this, _, _, cx| this.toggle_more(top, (x, y), cx)),
                    ),
                    act => {
                        let dashboard = dashboard.clone();
                        button.on_click(move |_, _, cx| {
                            let act = act.clone();
                            let _ = dashboard.update(cx, |d, cx| d.act(act, panel, (x, y), cx));
                        })
                    }
                };
                // 文字盤の縁から放射状に滑り出る（バーのボタンが下から滑り込むのと同じ動き）。
                let depth = (1.0 - s.rise) * BUTTON / RADIUS;
                let (bx, by) = (x * (1.0 - depth), y * (1.0 - depth));
                let w = s.grow.clamp(0.0, 1.0);
                buttons.push(
                    div()
                        .absolute()
                        .left(px(center + bx - BUTTON / 2.0))
                        .top(px(center + by - BUTTON / 2.0))
                        .opacity_group()
                        // 透明度はバーと同じく、滑る動きと幅の開き具合で決める。
                        .opacity(s.rise.clamp(0.0, 1.0) * ((w - 0.4) / 0.6).clamp(0.0, 1.0))
                        .child(button),
                );
            }
        }
        self.enter = enter;
        let moving = self.enter.finish();
        if moving || self.sweep_until.is_some_and(|t| now < t) {
            components::keep_drawing(window, cx);
        }
        // 閉じて、全部のボタンが戻り終えたら隠れる。
        if !open && !moving && !self.hid {
            self.hid = true;
            ui::command(self.panel, PanelCommand::Hide(true), cx);
        }
        self.open = open;
        div()
            .debug_selector(|| "compose".into())
            .size_full()
            .relative()
            .children(buttons)
    }
}

/// コンポーズモードの弧に入りきらないボタンの一覧（「…」から開くポップオーバー）。選ぶと閉じて、そのボタンを押したのと
/// 同じことをする。
pub struct More {
    panel: PanelId,
    /// 開いた元のコンポーズモードのパネルと、その上の「…」のボタンの位置。
    from: PanelId,
    at: (f32, f32),
    dashboard: WeakEntity<Dashboard>,
    entries: Vec<Entry>,
}

impl Render for More {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let items = self.entries.iter().map(|e| {
            let glyph = match &e.glyph {
                Glyph::Icon(icon) => design::icon(icon)
                    .size(px(font_size::LG))
                    .into_any_element(),
                Glyph::Image(image) => img(image.clone())
                    .size(px(font_size::LG))
                    .into_any_element(),
            };
            let (panel, from, at, dashboard, act) = (
                self.panel,
                self.from,
                self.at,
                self.dashboard.clone(),
                e.act.clone(),
            );
            components::menu_item_with(&theme, e.key.clone(), glyph, e.label.clone())
                .flex_shrink_0()
                .children(
                    e.primary
                        .then(|| design::icon(&icons::CHECK).size(px(font_size::MD))),
                )
                .on_click(move |_, _, cx| {
                    close(panel, cx);
                    let act = act.clone();
                    let _ = dashboard.update(cx, |d, cx| d.act(act, from, at, cx));
                })
        });
        components::card_panel(&theme)
            .rounded(px(components::MENU_RADIUS))
            .child(
                components::menu(&theme, items)
                    .id("compose-more")
                    .max_h_full()
                    .overflow_y_scroll(),
            )
    }
}

#[cfg(test)]
mod tests;
