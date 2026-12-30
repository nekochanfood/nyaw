//! 手首の時計に登録する再生中の画面: ジャケットを暗くして円いっぱいに敷き、曲名、アーティスト、再生の操作を重ねる。
//! 再生位置は縁のリングで示すだけにする（横に動かすシークバーは、画面を切り替えるスワイプと区別できない）。

use super::*;
use design::dial::{Pen, fade};

/// 寸法を決める基準の直径（時計の文字盤と同じ）。
const BASE: f32 = 400.0;
/// ジャケットに重ねる黒の濃さ（0..=255）。
const VEIL: u32 = 0x8c;
/// ボタンの直径と、アイコンの大きさ。時計のパネルは 4px/mm なので、コンポーズモードのボタン（18mm）と同じ大きさになる。
const BUTTON: f32 = 72.0;
const GLYPH: f32 = 36.0;
const PLAY: f32 = 84.0;
/// ボタンのホバー・押下の背景の不透明度（再生のボタンは、通常時にも付ける）。
const BUTTON_OPACITY: f32 = 0.25;
/// 再生位置のリングの、中心からの距離（半径に対する割合）と太さ。
const RING: f32 = 0.96;
const RING_WIDTH: f32 = 6.0;

/// 現在のジャケットと、変換した画像。元の画像が同じ（`Arc` で比較）間は再利用する。
#[derive(Default)]
struct Art(Option<(Arc<[u8]>, Arc<RenderImage>)>);

impl gpui::Global for Art {}

fn art(m: &media::NowPlaying, cx: &mut App) -> Option<Arc<RenderImage>> {
    let cache = &mut cx.default_global::<Art>().0;
    let source = m.art.as_ref()?;
    if let Some((from, image)) = cache.as_ref()
        && Arc::ptr_eq(from, &source.rgba)
    {
        return Some(image.clone());
    }
    let image = ui::render_image(source.width, source.height, source.rgba.to_vec())?;
    *cache = Some((source.rgba.clone(), image.clone()));
    Some(image)
}

/// 再生中の画面を、手首の時計に登録する。メディアがある間だけ並ぶ。
pub fn register_wrist_screen(cx: &mut App) {
    let screen = ui::WristScreen {
        id: "now-playing",
        shown: |cx| {
            cx.try_global::<PanelControl>()
                .is_some_and(|c| c.media.is_some())
        },
        draw,
    };
    ui::register_wrist_screen(screen, cx);
}

fn draw(d: f32, _: &mut Window, cx: &mut App) -> AnyElement {
    let Some(m) = cx.global::<PanelControl>().media.clone() else {
        return gpui::Empty.into_any_element();
    };
    let k = d / BASE;
    let art = art(&m, cx);
    let current = Theme::current(cx).for_bar();
    // 背景が常に暗いため、操作部品のマテリアル以外の色はダークのものを使う。マテリアルを使う部品には
    // 材質と合う前景色を与えるため、そのテーマの色をそのまま渡す。
    let theme = Theme {
        surfaces: current.surfaces,
        ..Theme::DARK
    };
    let contrast = theme.opposite();
    let white = 0xffffffff;
    let played = (m.duration)
        .filter(|d| !d.is_zero())
        .map(|d| (m.position_now().as_secs_f32() / d.as_secs_f32()).clamp(0.0, 1.0));
    let control = |id: &'static str, glyph, key, enabled: bool, command, size: f32| {
        let session = m.session.clone();
        let button_theme = if current.surfaces.icon.material.is_some() {
            &current
        } else {
            &theme
        };
        let b = components::round_button(button_theme, id, i18n::t(cx, key), Variant::Ghost)
            .ghost_background(&contrast)
            .background_opacity(BUTTON_OPACITY)
            .size(px(size * k))
            // 円い画面に並べるので、全域のスーパーエリプスではなく正円にする。
            .circular_corners()
            .child(
                design::icon(glyph)
                    .weight(design::Weight::Bold)
                    .size(px(GLYPH * k)),
            );
        if enabled {
            b.on_click(move |_, _, cx| plugins::send_media(&session, command, cx))
        } else {
            b.disabled()
        }
    };
    let line = |top: f32, size: f32, width: f32| {
        div()
            .absolute()
            .top(px(top * k))
            .left(px((BASE - width) / 2.0 * k))
            .w(px(width * k))
            .text_size(px(size * k))
            .line_height(px(size * 1.3 * k))
            .text_center()
            .truncate()
    };
    let (play_glyph, play_key) = if m.playing {
        (&icons::PAUSE, "dashboard.pause")
    } else {
        (&icons::PLAY, "dashboard.play")
    };
    div()
        .debug_selector(|| "wrist-now-playing".into())
        .relative()
        .size(px(d))
        // 円に合わせて寸法を決めているので、文字盤と同じく文字の拡大と太字化には従わない。
        .text_exact()
        .text_color(rgba(white))
        // 切り替えの途中で四角い端が見えないよう、画面ごと円にする。
        .when_some(art, |screen, art| {
            screen
                .child(
                    img(art)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(gpui::ObjectFit::Cover)
                        .rounded(px(d / 2.0))
                        .circular_corners(),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(d / 2.0))
                        .circular_corners()
                        .bg(rgba(VEIL)),
                )
        })
        .when_some(played, |screen, played| {
            screen.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let mut pen = Pen::new(window, bounds, k);
                        pen.arc(0.0, 1.0, RING, RING_WIDTH, fade(white, 0.25));
                        pen.rounded_arc(0.0, played, RING, RING_WIDTH, white);
                    },
                )
                .absolute()
                .size_full(),
            )
        })
        .child(
            line(108.0, 36.0, 320.0)
                .debug_selector(|| "wrist-now-playing-title".into())
                .font_weight(FontWeight::BOLD)
                .child(m.title.clone()),
        )
        .child(
            line(158.0, 24.0, 320.0)
                .text_color(rgba(fade(white, 0.8)))
                .child(m.artist.clone()),
        )
        .child(
            div()
                .absolute()
                .top(px((250.0 - PLAY / 2.0) * k))
                .left_0()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(14.0 * k))
                .child(control(
                    "wrist-now-playing-previous",
                    &icons::SKIP_BACK,
                    "dashboard.previous",
                    m.controls.previous,
                    media::Command::Previous,
                    BUTTON,
                ))
                .child(
                    control(
                        "wrist-now-playing-play-pause",
                        play_glyph,
                        play_key,
                        m.controls.play_pause,
                        media::Command::PlayPause,
                        PLAY,
                    )
                    .selected(true),
                )
                .child(control(
                    "wrist-now-playing-next",
                    &icons::SKIP_FORWARD,
                    "dashboard.next",
                    m.controls.next,
                    media::Command::Next,
                    BUTTON,
                )),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::*;
    use gpui::TestAppContext;

    struct Dial;

    impl Render for Dial {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            draw(BASE, window, cx)
        }
    }

    /// メディアがある間だけ並び、ボタンはカーネルへの要求を出す。プレイヤーが受け付けない操作（前へ）は送らない。
    #[gpui::test]
    fn listed_while_media_exists_and_sends_commands(cx: &mut TestAppContext) {
        cx.update(|cx| {
            register_wrist_screen(cx);
            assert!(ui::wrist_screens(cx).is_empty(), "メディアが無い");
            cx.default_global::<PanelControl>().media = Some(playing());
            assert_eq!(ui::wrist_screens(cx).len(), 1);
        });
        let (_, cx) = cx.add_window_view(|_, _| Dial);
        cx.run_until_parked();
        assert!(cx.debug_bounds("wrist-now-playing-title").is_some());
        for id in ["previous", "play-pause", "next"] {
            click(cx, format!("wrist-now-playing-{id}").leak());
        }
        let send = |command| Request::Media(playing().session.clone(), command);
        assert_eq!(
            take_requests(cx),
            [send(media::Command::PlayPause), send(media::Command::Next)]
        );
    }
}
