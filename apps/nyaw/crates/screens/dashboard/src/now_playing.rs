//! 再生中: ジャケットをぼかした背景に、アプリのボタン・ジャケット・タイトル・アーティスト・シークバー・再生の操作。
//! nyaw の機能であり、プラグインではない。プラグインには同じ情報と操作を `nyaw.media` で渡す（`plugins` クレート）。

use super::*;
use plugins::MediaApps;

/// 背景の画像の上に置くゴーストのボタンの、ホバー・押下時の背景の不透明度。
const BACKGROUND_OPACITY: f32 = 0.125;
/// ジャケットの一辺、シークバーの行の幅・トラックの太さ・押せる範囲の高さ（px）、背景に重ねるベース色の濃さ（0..=255）。
const ART_DISPLAY_PX: f32 = 280.0;
const SEEK_PX: f32 = 560.0;
const SEEK_BAR_PX: f32 = 6.0;
const SEEK_HIT_PX: f32 = 32.0;
const VEIL: u32 = 0x8c;

/// 再生中の画面の画像。`sources` は元の画像（[`kernel::subsystems::media::Image`]）。同じものかは `Arc` で比較する
/// （アドレスだけを保持すると、元の画像が解放された後に同じ領域へ置かれた別の画像を同一と見なしてしまう）。
pub(crate) struct MediaImages {
    sources: [Option<Arc<[u8]>>; 3],
    art: Option<Arc<RenderImage>>,
    backdrop: Option<Arc<RenderImage>>,
    icon: Option<Arc<RenderImage>>,
}

/// 再生位置・再生時間を `分:秒` にする（1時間以上なら `時:分:秒`）。
pub(crate) fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl Screen {
    pub(crate) fn now_playing(&mut self, cx: &mut Context<Self>) -> Div {
        let Some(m) = cx.global::<PanelControl>().media.clone() else {
            let theme = Theme::current(cx);
            return components::card_panel(&theme)
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgba(theme.neutral_text_low))
                .child(
                    div()
                        .debug_selector(|| "now-playing-nothing".into())
                        .child(i18n::t(cx, "dashboard.nothing_playing")),
                );
        };
        let source = |i: &Option<media::Image>| i.as_ref().map(|i| i.rgba.clone());
        let sources = [source(&m.art), source(&m.backdrop), source(&m.app.icon)];
        let same = |a: &Option<Arc<[u8]>>, b: &Option<Arc<[u8]>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let changed = (self.media_images.as_ref())
            .is_none_or(|i| !i.sources.iter().zip(&sources).all(|(a, b)| same(a, b)));
        if changed {
            let convert = |i: &Option<media::Image>| {
                i.as_ref()
                    .and_then(|i| ui::render_image(i.width, i.height, i.rgba.to_vec()))
            };
            self.media_images = Some(MediaImages {
                sources,
                art: convert(&m.art),
                backdrop: convert(&m.backdrop),
                icon: convert(&m.app.icon),
            });
        }
        let images = self.media_images.as_ref().expect("made above");
        // 背景がジャケットで変わるため、明るい背景にはライトテーマ（暗い文字）、暗い背景にはダークテーマの色を使う。
        let theme = match m.light {
            Some(true) => Theme::LIGHT,
            Some(false) => Theme::DARK,
            None => Theme::current(cx),
        };
        let low = theme.neutral_text_low;
        // ゴーストのボタンの背景は、背景に埋もれないよう反対のテーマの色を使う（明→暗、暗→明）。
        let contrast = theme.opposite();
        // アプリのウィンドウ（一覧は別スレッドで再取得する。古ければここで要求する）。
        let window = self.media_windows.window(&m.app, cx);
        let can_open_app = window.is_some() || m.controls.raise;
        let icon = (images.icon.clone()).or_else(|| window.and_then(|w| w.icon));
        // 操作は、描いたときのセッションに送る。
        let session = m.session.clone();
        let seek_session = session.clone();
        let send = move |command| {
            let session = session.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                plugins::send_media(&session, command, cx)
            }
        };
        let control = |id: &'static str, glyph, key, enabled: bool, command| {
            let b = components::icon_button(&theme, id, glyph, i18n::t(cx, key), Variant::Ghost)
                .ghost_background(&contrast)
                .background_opacity(BACKGROUND_OPACITY);
            if enabled {
                b.on_click(send(command))
            } else {
                b.disabled()
            }
        };
        let app_button = components::content_button(&theme, "now-playing-app", Variant::Ghost)
            .ghost_background(&contrast)
            .background_opacity(BACKGROUND_OPACITY)
            .tooltip(i18n::t(
                cx,
                if can_open_app {
                    "dashboard.open_app"
                } else {
                    "dashboard.app_unavailable"
                },
            ))
            .child(match icon {
                Some(icon) => img(icon).size(px(font_size::LG)).into_any_element(),
                None => design::icon(&icons::APP_WINDOW)
                    .size(px(font_size::LG))
                    .into_any_element(),
            })
            .child(m.app.name.clone());
        // 押したときの一覧で決めるため、再取得してから開く（`MediaWindows::open`）。
        let app_button = if can_open_app {
            let windows = self.media_windows.clone();
            let panel = self.panel;
            app_button.on_click(move |_, _, cx| windows.open(Some(panel), cx))
        } else {
            app_button.disabled()
        };
        let (position, duration) = (m.position_now(), m.duration);
        let fraction = duration.map_or(0.0, |d| {
            (position.as_secs_f32() / d.as_secs_f32().max(0.001)).clamp(0.0, 1.0)
        });
        let seek_bounds = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
        let bounds_in = seek_bounds.clone();
        let radius = px(design::radius::XL);
        components::card_panel(&theme)
            // 広げた画像はコンテナからはみ出して描画されるため、ページの角に合わせて丸めたコンテナでクリッピングする。
            .when_some(images.backdrop.clone(), |d, backdrop| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .overflow_hidden()
                        .rounded(radius)
                        .child(
                            img(backdrop)
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(gpui::ObjectFit::Cover)
                                .rounded(radius),
                        ),
                )
            })
            // ぼかしたジャケットの上にベース色を半透明で重ね、文字とコンポーネントを読みやすくする。
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(radius)
                    .bg(rgba(theme.background & !0xff | VEIL)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(spacing::LG))
                    .left(px(spacing::LG))
                    .child(app_button),
            )
            // メディアのセッションが複数あるときだけ、右上に前後のメディアへの切り替えを出す。
            .when(m.sessions > 1, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(spacing::LG))
                        .right(px(spacing::LG))
                        .flex()
                        .gap(px(spacing::SM))
                        .child(control(
                            "now-playing-previous-media",
                            &icons::CARET_LEFT,
                            "dashboard.previous_media",
                            true,
                            media::Command::Switch(false),
                        ))
                        .child(control(
                            "now-playing-next-media",
                            &icons::CARET_RIGHT,
                            "dashboard.next_media",
                            true,
                            media::Command::Switch(true),
                        )),
                )
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(spacing::SM))
                    .text_color(rgba(theme.neutral_text))
                    .child(match images.art.clone() {
                        Some(art) => img(art)
                            .size(px(ART_DISPLAY_PX))
                            .rounded(px(design::radius::LG))
                            .into_any_element(),
                        None => div()
                            .size(px(ART_DISPLAY_PX))
                            .rounded(px(design::radius::LG))
                            .bg(rgba(theme.control))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(design::icon(&icons::MUSIC_NOTES).size(px(TILE_ICON_PX)))
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .debug_selector(|| "now-playing-title".into())
                            .mt(px(spacing::MD))
                            .max_w(px(SEEK_PX))
                            .truncate()
                            .text_size(px(font_size::LG))
                            .font_weight(FontWeight::BOLD)
                            .child(m.title.clone()),
                    )
                    .child(
                        div()
                            .max_w(px(SEEK_PX))
                            .truncate()
                            .text_color(rgba(low))
                            .child(m.artist.clone()),
                    )
                    // 1行に再生位置・シークバー・曲の長さを置く。
                    .child(
                        div()
                            .mt(px(spacing::MD))
                            .w(px(SEEK_PX))
                            .flex()
                            .items_center()
                            .gap(px(spacing::SM))
                            .text_size(px(font_size::SM))
                            .text_color(rgba(low))
                            .child(
                                div()
                                    .flex_none()
                                    .debug_selector(|| "now-playing-position".into())
                                    .child(clock(position)),
                            )
                            // シークバー: ハンドルの無い無彩色のトラック。押した位置へシークする（シークできるときだけ）。
                            .child(
                                div()
                                    .id("now-playing-seek")
                                    .debug_selector(|| "now-playing-seek".into())
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(SEEK_HIT_PX))
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .child(
                                        gpui::canvas(
                                            move |bounds, _, _| bounds_in.set(bounds),
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(SEEK_BAR_PX))
                                            .rounded(px(design::radius::FULL))
                                            .bg(rgba(theme.neutral_text_low & !0xff | 0x55))
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(gpui::relative(fraction))
                                                    .rounded(px(design::radius::FULL))
                                                    .bg(rgba(theme.neutral_text)),
                                            ),
                                    )
                                    .when_some(
                                        duration.filter(|_| m.controls.seek),
                                        |d, duration| {
                                            d.on_mouse_down(
                                                gpui::MouseButton::Left,
                                                move |e, _, cx| {
                                                    let b = seek_bounds.get();
                                                    let at = f32::from(e.position.x - b.origin.x)
                                                        / f32::from(b.size.width).max(1.0);
                                                    let to = duration.mul_f32(at.clamp(0.0, 1.0));
                                                    // 描いた後に曲が替わっていれば、今の曲の長さに収めて送る。
                                                    plugins::send_media(
                                                        &seek_session,
                                                        media::Command::Seek(to),
                                                        cx,
                                                    );
                                                },
                                            )
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .debug_selector(|| "now-playing-duration".into())
                                    .child(duration.map_or_else(|| "--:--".to_owned(), clock)),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(spacing::SM))
                            .flex()
                            .gap(px(spacing::LG))
                            .child(control(
                                "now-playing-previous",
                                &icons::SKIP_BACK,
                                "dashboard.previous",
                                m.controls.previous,
                                media::Command::Previous,
                            ))
                            .child(control(
                                "now-playing-play-pause",
                                if m.playing {
                                    &icons::PAUSE
                                } else {
                                    &icons::PLAY
                                },
                                if m.playing {
                                    "dashboard.pause"
                                } else {
                                    "dashboard.play"
                                },
                                m.controls.play_pause,
                                media::Command::PlayPause,
                            ))
                            .child(control(
                                "now-playing-next",
                                &icons::SKIP_FORWARD,
                                "dashboard.next",
                                m.controls.next,
                                media::Command::Next,
                            )),
                    ),
            )
    }
}

#[cfg(test)]
mod tests;
