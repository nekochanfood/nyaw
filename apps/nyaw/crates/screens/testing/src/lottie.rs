//! Lottie をループ再生して並べ、描画の負荷を測る画面（[`LottieTest`]）。奥に、Noto Animated Emoji の全件の一覧を重ねる。

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use super::*;
use design::drive;
use design::lottie::{Animation, to_image};
use gpui::{RenderImage, UniformListScrollHandle, WindowId, img, uniform_list};

mod noto;
use noto::Entry;

/// 並べられる数の上限。
pub const LOTTIE_LIMIT: usize = 400;
/// 並べる大きさ（px）と、その切り替えのボタン。
const SIZES: [(f32, &str); 3] = [
    (96.0, "lottie-size-96"),
    (160.0, "lottie-size-160"),
    (256.0, "lottie-size-256"),
];
/// 一覧の列の数、1 件の絵の大きさ（px）と、行の高さ（px）。
const COLUMNS: usize = 10;
const THUMB: f32 = 80.0;
const ROW: f32 = 128.0;
/// 並べて再生する画面と一覧の、絵を差し替える頻度（1 秒あたり）。一覧は小さい絵が 70 個ほど並ぶので、半分に抑える。
const FRAME_RATE: f64 = 60.0;
const CATALOG_RATE: f64 = 30.0;
/// 同時に読み込む数。通信はスレッドを止めるので、絵を描くスレッドが残るように抑える。
const LOADS: usize = 4;
/// この時間描かれなかったら、見えていないとみなして再生を止める。
const UNSEEN: Duration = Duration::from_millis(500);

/// 重ねる画面。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LottiePage {
    /// 並べて再生する画面。
    Stage,
    /// 全件の一覧。
    Catalog,
}

enum Load<T> {
    Loading,
    Ready(T),
    Failed(SharedString),
}

/// 並べた 1 つ。
struct Sprite {
    code: SharedString,
    /// 再生を始めるときのずれ（秒）。同じ絵を並べても、同じフレームばかりにならないようにする。
    phase: f64,
}

/// 絵を出す場所。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Slot {
    Stage(usize),
    Catalog(SharedString),
}

/// 1 秒ごとに測り直す、再生の実績。
#[derive(Clone, Copy, Default)]
struct Rate {
    fps: f64,
    /// 1 フレーム分の絵を全部描くのにかかった時間（ミリ秒）。
    draw_ms: f64,
}

/// Lottie の検証画面（`lottie-test`）。
///
/// 1 フレームごとに、見える絵を全部バックグラウンドスレッドで並列に描き、揃ったらまとめて差し替える。並べて再生する画面は、
/// 負荷を測るため毎回描く。一覧は、一度描いたフレームを覚えておき、2 周目からは描かない。
pub struct LottieTest {
    pub stack: Vec<LottiePage>,
    sprites: Vec<Sprite>,
    size: f32,
    animations: HashMap<SharedString, Load<Arc<Animation>>>,
    catalog: Option<Load<Vec<Entry>>>,
    /// 一覧で見えている行。
    visible: Range<usize>,
    images: HashMap<Slot, Arc<RenderImage>>,
    /// 一覧で見えている絵文字の、描いたフレーム（1 周分。まだ描いていない所は `None`）。
    // ponytail: 1 個で 2 MB ほど（80 px、2.4 秒）、GPU にも同じだけ使う。見えている分だけに限っている
    loops: HashMap<SharedString, Vec<Option<Arc<RenderImage>>>>,
    rendering: bool,
    /// 再生の時計の始まり。
    epoch: Instant,
    seen: Instant,
    /// 直近の描画の、終わった時刻とかかった時間。
    history: VecDeque<(Instant, Duration)>,
    rate: Rate,
    scroll: ScrollHandle,
    list: UniformListScrollHandle,
}

impl LottieTest {
    pub fn spec(from: PanelId) -> PanelSpec {
        PanelSpec::spawn(from, |id, _, _| Self::new(id))
            .sized(TESTING_SIZE, TESTING_PX)
            .titled("testing.open.lottie")
    }

    pub fn new(_panel: PanelId) -> Self {
        let mut this = Self {
            stack: vec![LottiePage::Stage],
            sprites: Vec::new(),
            size: SIZES[1].0,
            animations: HashMap::new(),
            catalog: None,
            visible: 0..0,
            images: HashMap::new(),
            loops: HashMap::new(),
            rendering: false,
            epoch: drive::now(),
            seen: drive::now(),
            history: VecDeque::new(),
            rate: Rate::default(),
            scroll: ScrollHandle::new(),
            list: UniformListScrollHandle::new(),
        };
        this.add_bundled();
        this
    }

    fn add(&mut self, code: SharedString) {
        if self.sprites.len() < LOTTIE_LIMIT {
            let phase = self.sprites.len() as f64 * 0.37;
            self.sprites.push(Sprite { code, phase });
        }
    }

    fn add_bundled(&mut self) {
        for (code, _) in noto::BUNDLED {
            self.add((*code).into());
        }
    }

    fn clear(&mut self) {
        self.sprites.clear();
        self.images
            .retain(|slot, _| matches!(slot, Slot::Catalog(_)));
        self.rate = Rate::default();
        self.history.clear();
    }

    fn top(&self) -> LottiePage {
        *self.stack.last().unwrap_or(&LottiePage::Stage)
    }

    /// 一覧で見えている絵文字。
    fn visible_entries(&self) -> &[Entry] {
        let Some(Load::Ready(entries)) = &self.catalog else {
            return &[];
        };
        let at = |row: usize| (row * COLUMNS).min(entries.len());
        &entries[at(self.visible.start)..at(self.visible.end)]
    }

    /// いま見せる絵の、場所、絵文字、再生のずれ（秒）、大きさ（px）。
    fn wanted(&self) -> Vec<(Slot, SharedString, f64, f32)> {
        match self.top() {
            LottiePage::Stage => (self.sprites.iter().enumerate())
                .map(|(n, s)| (Slot::Stage(n), s.code.clone(), s.phase, self.size))
                .collect(),
            LottiePage::Catalog => (self.visible_entries().iter())
                .map(|e| {
                    let code = SharedString::from(e.code.clone());
                    (Slot::Catalog(code.clone()), code, 0.0, THUMB)
                })
                .collect(),
        }
    }

    fn load_catalog(&mut self, window: WindowId, cx: &mut Context<Self>) {
        if matches!(self.catalog, Some(Load::Loading | Load::Ready(_))) {
            return;
        }
        self.catalog = Some(Load::Loading);
        let load = cx.background_executor().spawn(async { noto::catalog() });
        cx.spawn(async move |this, cx| {
            let loaded = load.await;
            let _ = this.update(cx, |v, cx| {
                v.catalog = Some(match loaded {
                    Ok(entries) => Load::Ready(entries),
                    Err(e) => Load::Failed(e.into()),
                });
                cx.notify();
                drive::redraw(window, cx);
            });
        })
        .detach();
    }

    /// 見せる絵のうち、まだ読んでいないものを読み始める。
    // ponytail: 読んだアニメーションは、画面を閉じるまで手放さない。全件を見るとメモリーが数百 MB になるなら、見えない
    // ものから捨てる
    fn load_wanted(
        &mut self,
        wanted: &[(Slot, SharedString, f64, f32)],
        window: WindowId,
        cx: &mut Context<Self>,
    ) {
        let loading = (self.animations.values())
            .filter(|a| matches!(a, Load::Loading))
            .count();
        let mut missing: Vec<SharedString> = Vec::new();
        for (_, code, ..) in wanted {
            if loading + missing.len() >= LOADS {
                break;
            }
            if !self.animations.contains_key(code) && !missing.contains(code) {
                missing.push(code.clone());
            }
        }
        for code in missing {
            self.animations.insert(code.clone(), Load::Loading);
            let load = cx.background_executor().spawn({
                let code = code.clone();
                async move { noto::load(&code) }
            });
            cx.spawn(async move |this, cx| {
                let loaded = load.await;
                let _ = this.update(cx, |v, cx| {
                    let state = match loaded {
                        Ok(anim) => Load::Ready(anim),
                        Err(e) => Load::Failed(e.into()),
                    };
                    v.animations.insert(code, state);
                    cx.notify();
                    drive::redraw(window, cx);
                });
            })
            .detach();
        }
    }

    /// 描画のたびに呼ぶ。次のフレームの絵を先に描き、その時刻になってから差し替える。
    fn tick(&mut self, window: WindowId, scale: f32, cx: &mut Context<Self>) {
        let wanted = self.wanted();
        self.load_wanted(&wanted, window, cx);
        if self.rendering {
            return;
        }
        // 動きを止めているときは、まだ絵のない所だけを描く
        let animated = drive::animated(cx);
        let now = drive::now();
        let elapsed = now.saturating_duration_since(self.epoch).as_secs_f64();
        let rate = match self.top() {
            LottiePage::Stage => FRAME_RATE,
            LottiePage::Catalog => CATALOG_RATE,
        };
        let at = if animated {
            ((elapsed * rate).floor() + 1.0) / rate
        } else {
            1.0
        };
        let mut images = Vec::with_capacity(wanted.len());
        let mut jobs = Vec::new();
        for (slot, code, phase, size) in wanted {
            let Some(Load::Ready(anim)) = self.animations.get(&code) else {
                continue;
            };
            if !animated && self.images.contains_key(&slot) {
                continue;
            }
            let mut seconds = at + phase;
            if let Slot::Catalog(_) = slot {
                let frames = (self.loops.entry(code))
                    .or_insert_with(|| vec![None; loop_length(anim, CATALOG_RATE)]);
                let n = (seconds * CATALOG_RATE).round() as usize % frames.len();
                if let Some(image) = &frames[n] {
                    images.push((slot, Some(image.clone())));
                    continue;
                }
                seconds = n as f64 / CATALOG_RATE;
            }
            let edge = (size * scale).ceil() as u32;
            jobs.push((slot, anim.clone(), seconds, edge));
        }
        if images.is_empty() && jobs.is_empty() {
            return;
        }
        self.rendering = true;
        let wait = Duration::from_secs_f64((at - elapsed).max(0.0));
        let hold = drive::not_before(if animated { wait } else { Duration::ZERO }, || ());
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let started = Instant::now();
            let tasks: Vec<_> = jobs
                .into_iter()
                .map(|(slot, anim, seconds, edge)| {
                    background.spawn(async move {
                        let pixels = anim.render(looped(&anim, seconds), edge, edge);
                        (slot, seconds, pixels.as_ref().and_then(to_image))
                    })
                })
                .collect();
            let mut drawn = Vec::with_capacity(tasks.len());
            for task in tasks {
                drawn.push(task.await);
            }
            let spent = started.elapsed();
            background.spawn(async move { hold() }).await;
            let _ = this.update(cx, |v, cx| {
                v.rendering = false;
                for (slot, seconds, image) in drawn {
                    if let Slot::Catalog(code) = &slot
                        && let Some(frames) = v.loops.get_mut(code)
                        && let Some(frame) =
                            frames.get_mut((seconds * CATALOG_RATE).round() as usize)
                    {
                        *frame = image.clone();
                    }
                    images.push((slot, image));
                }
                v.show(images);
                if animated {
                    v.measure(spent);
                }
                cx.notify();
                drive::redraw(window, cx);
                // 描き直しを待たずに続きを描く（待つと、周期が表示周期の整数倍に切り上がる）
                if animated && drive::now().saturating_duration_since(v.seen) < UNSEEN {
                    v.tick(window, scale, cx);
                }
            });
        })
        .detach();
    }

    /// 描けた絵を差し替え、もう見せない絵を手放す。
    fn show(&mut self, images: Vec<(Slot, Option<Arc<RenderImage>>)>) {
        for (slot, image) in images {
            if let Some(image) = image {
                self.images.insert(slot, image);
            }
        }
        let visible: HashSet<String> = (self.visible_entries().iter())
            .map(|e| e.code.clone())
            .collect();
        let count = self.sprites.len();
        self.images.retain(|slot, _| match slot {
            Slot::Stage(n) => *n < count,
            Slot::Catalog(code) => visible.contains(code.as_ref()),
        });
        self.loops.retain(|code, _| visible.contains(code.as_ref()));
    }

    fn measure(&mut self, spent: Duration) {
        let now = Instant::now();
        // 見えない間に止まっていたら、測り直す
        if (self.history.back()).is_some_and(|(at, _)| now.duration_since(*at) > UNSEEN) {
            self.history.clear();
        }
        self.history.push_back((now, spent));
        let first = self.history[0].0;
        let span = now.duration_since(first).as_secs_f64();
        if span >= 1.0 {
            let count = self.history.len();
            let total: Duration = self.history.iter().map(|(_, spent)| *spent).sum();
            self.rate = Rate {
                fps: (count - 1) as f64 / span,
                draw_ms: total.as_secs_f64() * 1000.0 / count as f64,
            };
            self.history.clear();
            self.history.push_back((now, spent));
        }
    }

    /// 絵か、まだ描けていない理由。
    fn picture(&self, slot: &Slot, code: &str, size: f32, theme: &Theme) -> Div {
        let tile = div().size(px(size)).flex_none().overflow_hidden();
        if let Some(image) = self.images.get(slot) {
            return tile.child(img(image.clone()).size_full());
        }
        match self.animations.get(code) {
            Some(Load::Failed(reason)) => tile
                .text_size(px(font_size::SM))
                .text_color(rgba(theme.neutral_text_low))
                .child(reason.clone()),
            _ => tile,
        }
    }

    fn stage(this: &gpui::Entity<Self>, cx: &mut App) -> Div {
        let theme = Theme::current(cx);
        let v = this.read(cx);
        let status = i18n::tf(
            cx,
            "testing.lottie.status",
            &[
                ("count", &v.sprites.len()),
                ("fps", &format!("{:.0}", v.rate.fps)),
                ("ms", &format!("{:.1}", v.rate.draw_ms)),
            ],
        );
        let act = |f: fn(&mut Self)| {
            let this = this.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                this.update(cx, |v, cx| {
                    f(v);
                    cx.notify();
                })
            }
        };
        let controls = row()
            .child(
                button(
                    &theme,
                    "lottie-catalog",
                    i18n::t(cx, "testing.lottie.catalog"),
                    false,
                )
                .on_click(act(|v| v.stack.push(LottiePage::Catalog))),
            )
            .child(
                button(
                    &theme,
                    "lottie-add",
                    format!("+{}", noto::BUNDLED.len()),
                    false,
                )
                .on_click(act(Self::add_bundled)),
            )
            .child(
                button(
                    &theme,
                    "lottie-clear",
                    i18n::t(cx, "testing.lottie.clear"),
                    false,
                )
                .on_click(act(Self::clear)),
            )
            .children(SIZES.map(|(size, id)| {
                let this = this.clone();
                button(&theme, id, format!("{size} px"), v.size == size).on_click(
                    move |_, _, cx| {
                        this.update(cx, |v, cx| {
                            v.size = size;
                            cx.notify();
                        })
                    },
                )
            }))
            .child(
                div()
                    .debug_selector(|| "lottie-status".into())
                    .child(status),
            );
        let tiles = v
            .sprites
            .iter()
            .enumerate()
            .map(|(n, s)| v.picture(&Slot::Stage(n), &s.code, v.size, &theme));
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(spacing::MD))
            .child(controls)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        components::free_scroll(
                            div()
                                .id("lottie-stage")
                                .debug_selector(|| "lottie-stage".into())
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&v.scroll),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(spacing::SM))
                                .children(tiles),
                        ),
                    )
                    .child(components::scrollbars(&theme, "lottie-bars", &v.scroll)),
            )
    }

    fn catalog(this: &gpui::Entity<Self>, cx: &mut App) -> Div {
        let theme = Theme::current(cx);
        let v = this.read(cx);
        let body = div().size_full().relative();
        let entries = match &v.catalog {
            Some(Load::Ready(entries)) => entries,
            Some(Load::Failed(reason)) => {
                return body.child(i18n::tf(cx, "testing.lottie.failed", &[("reason", reason)]));
            }
            _ => {
                return body
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(components::spinner(&theme, 48.0));
            }
        };
        let rows = entries.len().div_ceil(COLUMNS);
        let list = v.list.clone();
        let bars = list.0.borrow().base_handle.clone();
        let this = this.clone();
        body.child(
            uniform_list("lottie-list", rows, move |range, window, cx| {
                let (id, scale) = (window.window_handle().window_id(), window.scale_factor());
                this.update(cx, |v, cx| {
                    if v.visible != range {
                        v.visible = range.clone();
                        v.tick(id, scale, cx);
                    }
                });
                range.map(|row| Self::catalog_row(&this, row, cx)).collect()
            })
            .track_scroll(&list)
            .size_full(),
        )
        .child(components::scrollbars(&theme, "lottie-list-bars", &bars))
    }

    /// 一覧の 1 行。押した絵文字を、並べて再生する画面に足す。
    fn catalog_row(this: &gpui::Entity<Self>, row: usize, cx: &mut App) -> Div {
        let theme = Theme::current(cx);
        let v = this.read(cx);
        let Some(Load::Ready(entries)) = &v.catalog else {
            return div();
        };
        let cells = (entries.iter().skip(row * COLUMNS).take(COLUMNS)).map(|e| {
            let code = SharedString::from(e.code.clone());
            let id = SharedString::from(format!("lottie-pick-{code}"));
            let (this, selector) = (this.clone(), id.to_string());
            div()
                .id(id)
                .debug_selector(move || selector)
                .w(relative(1.0 / COLUMNS as f32))
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .rounded(px(radius::MD))
                .hover(|s| s.bg(rgba(theme.control_hover)))
                .active(|s| s.bg(rgba(theme.control_active)))
                .child(v.picture(&Slot::Catalog(code.clone()), &code, THUMB, &theme))
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_center()
                        .text_size(px(font_size::SM))
                        .child(e.name.clone()),
                )
                .on_click(move |_, _, cx| {
                    this.update(cx, |v, cx| {
                        v.add(code.clone());
                        cx.notify();
                    })
                })
        });
        div().h(px(ROW)).w_full().flex().children(cells)
    }
}

/// 1 周を `rate` で再生するときのフレームの数。
fn loop_length(anim: &Animation, rate: f64) -> usize {
    let seconds = (anim.out_point - anim.in_point) / anim.frame_rate;
    // 壊れた素材で数え切れないほど長くならないよう、1 分までにする
    (seconds * rate).round().clamp(1.0, 60.0 * rate) as usize
}

/// `seconds` 秒目の、くり返して再生するときのフレーム。
fn looped(anim: &Animation, seconds: f64) -> f64 {
    let length = (anim.out_point - anim.in_point).max(1.0);
    anim.in_point + (seconds * anim.frame_rate).floor().rem_euclid(length)
}

impl Render for LottieTest {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = window.window_handle().window_id();
        self.seen = drive::now();
        if self.top() == LottiePage::Catalog {
            self.load_catalog(id, cx);
        }
        self.tick(id, window.scale_factor(), cx);
        let theme = Theme::current(cx);
        let depth = self.stack.len();
        let title = match self.top() {
            LottiePage::Stage => i18n::t(cx, "testing.open.lottie"),
            LottiePage::Catalog => i18n::tf(
                cx,
                "testing.lottie.catalog_title",
                &[("count", &self.sprites.len())],
            ),
        };
        let back = (depth > 1).then(|| {
            components::icon_button(
                &theme,
                "lottie-back",
                &design::icons::CARET_LEFT,
                i18n::t(cx, "common.back"),
                Variant::OnBackground,
            )
            .on_click(cx.listener(|v, _, _, cx| {
                v.stack.truncate(1);
                cx.notify();
            }))
            .into_any_element()
        });
        let (this, swiped) = (cx.entity(), cx.entity());
        components::panel(&theme)
            .flex()
            .flex_col()
            .gap(px(spacing::MD))
            .child(::settings::heading(title, back))
            .child(div().flex_1().min_h_0().child(components::navigation(
                &theme,
                "lottie",
                &self.stack,
                move |page, _, cx| {
                    match page {
                        LottiePage::Stage => Self::stage(&this, cx),
                        LottiePage::Catalog => Self::catalog(&this, cx),
                    }
                    .into_any_element()
                },
                move |_, cx| {
                    swiped.update(cx, |v, cx| {
                        v.stack.truncate(1);
                        cx.notify();
                    })
                },
            )))
            .child(
                div()
                    .text_size(px(font_size::SM))
                    .text_color(rgba(theme.neutral_text_low))
                    .child("Noto Animated Emoji · Google · CC BY 4.0"),
            )
    }
}

#[cfg(test)]
mod tests;
