//! ダッシュボードのバーのボタンについて、実 GPU キャプチャーで次を確認する。
//! - スライドインの途中で薄くなる間、選択中（Primary）ボタンの前景（アイコン・文字・画像）が背景の下に透けないか
//!   （静止した途中状態と、`Entering` の各フレーム。LOD を下げた描画も含む）。
//! - 選択の切り替え（Default ↔ Primary）で背景色がフェードする間、前景色とのコントラスト比が落ちないか
//!   （ライトテーマとダークテーマの両方。前景色が背景色より先に切り替わると、遷移中にコントラストが崩れる）。

pub fn main() {
    if !crate::common::should_run("dashboard_fade") {
        return;
    }

    use std::{cell::RefCell, rc::Rc, time::Duration};

    use design::{
        Accent, Theme,
        components::slide::{Entering, fit_bar, slide_in},
        components::{Variant, content_button, icon_button},
        icons,
    };
    use gpui::{
        AppContext, Context, Div, IntoElement, Render, ScrollHandle, Styled, Window, div,
        prelude::*, px, rgba,
    };
    use ui::{capture, open_panel_window};

    const RES: (u32, u32) = (760, 220);
    /// 透明度 0.5 になる出具合（`reveal` の式: rise 1.0 × ((grow 0.7 - 0.4) / 0.6) = 0.5）。
    const MID: design::animation::Slide = design::animation::Slide {
        rise: 1.0,
        grow: 0.7,
    };
    const SHOWN: design::animation::Slide = design::animation::Slide::SHOWN;
    /// アニメーションで撮るフレーム数（33ms 間隔で約1秒）。
    const ANIM_FRAMES: usize = 30;

    struct Bar {
        scroll: ScrollHandle,
        /// 0 = アイコン（静止）、1 = 文字（静止）、2 = アニメーション、5..7 = 画像（LOD 含む）、
        /// 8 = アイコン（LOD1）、9 = 選択切り替え（ライト）、10 = 選択切り替え（ダーク）。
        kind: u8,
        enter: Entering,
        start: Option<std::time::Instant>,
    }

    impl Bar {
        fn new(kind: u8) -> Self {
            Self {
                scroll: ScrollHandle::new(),
                kind,
                enter: Entering::default(),
                start: None,
            }
        }
    }

    impl Render for Bar {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = Theme::current(cx);
            let h = design::components::BUTTON_HEIGHT;
            if self.kind == 9 || self.kind == 10 {
                // 選択（Default ↔ Primary）を切り替える。背景色はフェードし、前景色がいつ切り替わるかを見る。
                // テーマはウィンドウごとに固定する（グローバルはダークのまま）。
                let theme = if self.kind == 9 {
                    Theme::LIGHT
                } else {
                    Theme::DARK
                };
                let now = design::drive::now();
                let t = now.duration_since(*self.start.get_or_insert(now));
                let variant = if t < Duration::from_millis(350) {
                    Variant::Default
                } else if t < Duration::from_millis(1100) {
                    Variant::Primary
                } else {
                    Variant::Default
                };
                return div()
                    .size_full()
                    .bg(rgba(theme.background))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        content_button(&theme, "fade-flip", variant)
                            .px(px(design::spacing::XL))
                            .child(div().font_weight(gpui::FontWeight::BOLD).child("12:34")),
                    )
                    .into_any_element();
            }
            let items: Vec<gpui::AnyElement> = match self.kind {
                5..=7 => {
                    // ミラーリングボタンの画像アイコン（中央だけ白く塗った 48px 画像）。
                    let mut rgba = vec![0u8; 48 * 48 * 4];
                    for y in 12..36 {
                        for x in 12..36 {
                            let i = (y * 48 + x) * 4;
                            rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                        }
                    }
                    let glyph = ui::render_image(48, 48, rgba).expect("glyph");
                    vec![
                        slide_in(
                            &theme,
                            MID,
                            h,
                            design::components::round_button(
                                &theme,
                                "fade-stream-mid",
                                "stream",
                                Variant::Primary,
                            )
                            .child(gpui::img(glyph.clone()).size(px(24.0))),
                        )
                        .into_any_element(),
                        slide_in(
                            &theme,
                            SHOWN,
                            h,
                            design::components::round_button(
                                &theme,
                                "fade-stream-shown",
                                "stream",
                                Variant::Primary,
                            )
                            .child(gpui::img(glyph).size(px(24.0))),
                        )
                        .into_any_element(),
                    ]
                }
                1 | 4 => {
                    let clock = |id: &'static str, s: design::animation::Slide| {
                        slide_in(
                            &theme,
                            s,
                            170.0,
                            content_button(&theme, id, Variant::Primary)
                                .px(px(design::spacing::XL))
                                .child(div().font_weight(gpui::FontWeight::BOLD).child("12:34")),
                        )
                        .into_any_element()
                    };
                    vec![
                        clock("fade-clock-mid", MID),
                        clock("fade-clock-shown", SHOWN),
                    ]
                }
                2 => {
                    let now = design::drive::now();
                    self.enter.begin(false, now);
                    let mut t =
                        |id: &'static str, slot: usize| self.enter.progress(&id.into(), slot, now);
                    let (t_menu, t_quick, t_launcher, t_stream) = (
                        t("anim-menu", 0),
                        t("anim-quick", 1),
                        t("anim-launcher", 2),
                        t("anim-stream", 3),
                    );
                    let scrolling = self.enter.follow_scroll(&self.scroll, now);
                    if self.enter.finish() || scrolling {
                        design::components::keep_drawing(window, cx);
                    }
                    vec![
                        slide_in(
                            &theme,
                            t_menu,
                            h,
                            icon_button(
                                &theme,
                                "anim-menu",
                                &icons::LIST,
                                "anim-menu",
                                Variant::Primary,
                            ),
                        )
                        .into_any_element(),
                        slide_in(
                            &theme,
                            t_quick,
                            170.0,
                            content_button(&theme, "anim-quick", Variant::Primary)
                                .px(px(design::spacing::XL))
                                .child(div().font_weight(gpui::FontWeight::BOLD).child("12:34")),
                        )
                        .into_any_element(),
                        slide_in(
                            &theme,
                            t_launcher,
                            h,
                            icon_button(
                                &theme,
                                "anim-launcher",
                                &icons::DOTS_NINE,
                                "anim-launcher",
                                Variant::Primary,
                            ),
                        )
                        .into_any_element(),
                        slide_in(
                            &theme,
                            t_stream,
                            h,
                            icon_button(
                                &theme,
                                "anim-stream",
                                &icons::MONITOR,
                                "anim-stream",
                                Variant::Primary,
                            ),
                        )
                        .into_any_element(),
                    ]
                }
                _ => {
                    let item = |id: &'static str,
                                glyph: &'static design::Icon,
                                variant: Variant,
                                s: design::animation::Slide| {
                        slide_in(&theme, s, h, icon_button(&theme, id, glyph, id, variant))
                            .into_any_element()
                    };
                    vec![
                        item("fade-menu", &icons::LIST, Variant::Default, SHOWN),
                        item(
                            "fade-selected-mid",
                            &icons::DOTS_NINE,
                            Variant::Primary,
                            MID,
                        ),
                        item("fade-selected", &icons::PLAYLIST, Variant::Primary, SHOWN),
                        item("fade-default-mid", &icons::MONITOR, Variant::Default, MID),
                    ]
                }
            };
            let grow = if self.kind == 2 {
                self.enter.peak()
            } else {
                1.0
            };
            let id = match self.kind {
                1 | 4 => "fade-bar-text",
                2 => "anim-bar",
                _ => "fade-bar",
            };
            let bar: Div = fit_bar(&theme, id, &self.scroll, grow, Some(720.0), items);
            div()
                .size_full()
                .bg(rgba(theme.background))
                .child(
                    div()
                        .absolute()
                        .inset(px(design::components::PANEL_MARGIN))
                        .flex()
                        .justify_center()
                        .child(bar),
                )
                .into_any_element()
        }
    }

    // (種類, 通し番号, 画像)。
    let frames = Rc::new(RefCell::new(Vec::new()));
    let out = frames.clone();
    ui::application().run(move |cx| {
        ui::install(cx);
        design::font::install(cx);
        design::corner::install();
        cx.set_global(design::Scheme::DARK);
        cx.set_global(Accent::DEFAULT);
        cx.set_global(design::Motion::driven());
        for kind in [0u8, 1, 2, 5, 6, 7, 8, 9, 10] {
            let out = out.clone();
            let window = open_panel_window(cx, RES, move |_, cx| cx.new(|_| Bar::new(kind)))
                .expect("cannot open panel window");
            // 種別6・8は LOD1、種別7は LOD2 で撮る（本番の `set_render_lod` 経由）。
            let lod: u8 = match kind {
                6 | 8 => 1,
                7 => 2,
                _ => 0,
            };
            if lod > 0 {
                let _ = cx.update_window(window.into(), |_, window, cx| {
                    ui::set_render_lod(window, cx, RES, lod);
                });
            }
            let expect_w = RES.0 >> lod;
            cx.spawn(async move |cx| {
                let want = match kind {
                    2 => ANIM_FRAMES,
                    9 | 10 => 90,
                    _ => 1,
                };
                let interval = match kind {
                    2 => 33,
                    9 | 10 => 16,
                    _ => 50,
                };
                let mut got = 0;
                let mut tries = 0;
                while got < want && tries < want * 4 + 100 {
                    tries += 1;
                    cx.background_executor()
                        .timer(Duration::from_millis(interval))
                        .await;
                    let f = cx
                        .update_window(window.into(), |_, window, cx| capture(window, cx))
                        .expect("window is closed");
                    if matches!(&f, Ok(f) if f.width == expect_w) {
                        out.borrow_mut().push((kind, got, f.unwrap()));
                        got += 1;
                    }
                }
            })
            .detach();
        }
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_secs(10))
                .await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let rgb = |c: u32| -> [f32; 3] {
        [
            ((c >> 24) & 0xff) as f32,
            ((c >> 16) & 0xff) as f32,
            ((c >> 8) & 0xff) as f32,
        ]
    };
    let theme = Theme::DARK;
    let (card, accent, on, control, neutral) = (
        rgb(theme.card),
        rgb(theme.accent_solid),
        rgb(theme.on_accent),
        rgb(theme.control),
        rgb(theme.neutral_text),
    );
    println!(
        "dashboard_fade: card={card:?} accent={accent:?} on_accent={on:?} control={control:?} neutral={neutral:?}"
    );
    let at = |parts: &[([f32; 3], f32)]| -> [i32; 3] {
        let mut out = [0f32; 3];
        for (c, w) in parts {
            for i in 0..3 {
                out[i] += c[i] * w;
            }
        }
        out.map(|v| v.round() as i32)
    };
    let near_count = |f: &ui::Frame, want: [i32; 3]| -> usize {
        f.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| (0..3).all(|i| (p[i] as i32 - want[i]).abs() <= 3))
            .count()
    };
    // `ground` の上に `want` を 3/4 以上の割合で重ねた色のピクセルの数。縮小した細いアイコンでは、輪郭がピクセルの一部しか
    // 覆わず、`want` そのものの色のピクセルが無いことがある。
    let covered_count = |f: &ui::Frame, ground: [i32; 3], want: [i32; 3]| -> usize {
        let mixed = |p: &[u8; 4], covered: f32| {
            (0..3).all(|i| {
                let mix = ground[i] as f32 + (want[i] - ground[i]) as f32 * covered;
                (p[i] as f32 - mix).abs() <= 3.0
            })
        };
        f.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| (15..=20).any(|step| mixed(p, step as f32 / 20.0)))
            .count()
    };
    let ground_primary = at(&[(accent, 0.5), (card, 0.5)]);
    let fg_group = at(&[(on, 0.5), (card, 0.5)]);
    let fg_through = at(&[(on, 0.5), (accent, 0.25), (card, 0.25)]);
    let ground_default = at(&[(control, 0.5), (card, 0.5)]);
    let fg_default_group = at(&[(neutral, 0.5), (card, 0.5)]);

    let mut failures: Vec<String> = Vec::new();
    let frames = frames.take();
    let (mut flips, rest): (Vec<_>, Vec<_>) =
        frames.into_iter().partition(|(kind, _, _)| *kind >= 9);
    let (statics, mut anims): (Vec<_>, Vec<_>) =
        rest.into_iter().partition(|(kind, _, _)| *kind != 2);
    assert_eq!(statics.len(), 6, "all static windows were captured");
    for (kind, _, f) in &statics {
        save(
            f,
            &match kind {
                1 => "target/tmp/dashboard-fade-text.bmp".to_string(),
                6 => "target/tmp/dashboard-fade-lod1-image.bmp".to_string(),
                7 => "target/tmp/dashboard-fade-lod2-image.bmp".to_string(),
                8 => "target/tmp/dashboard-fade-lod1-icon.bmp".to_string(),
                5 => "target/tmp/dashboard-fade-image.bmp".to_string(),
                _ => "target/tmp/dashboard-fade.bmp".to_string(),
            },
        );
        let label = match kind {
            1 => "text",
            6 => "image-lod1",
            7 => "image-lod2",
            8 => "icon-lod1",
            5 => "image",
            _ => "icon",
        };
        println!(
            "dashboard_fade: {label} ground={} fg_group={} fg_through={} shown_on={}",
            near_count(f, ground_primary),
            near_count(f, fg_group),
            near_count(f, fg_through),
            near_count(f, at(&[(on, 1.0)]))
        );
        if *kind == 0 || *kind == 8 {
            println!(
                "dashboard_fade: icon ground_default={} fg_default_group={}",
                near_count(f, ground_default),
                near_count(f, fg_default_group)
            );
            if near_count(f, fg_default_group) < if *kind == 8 { 8 } else { 20 } {
                failures.push("icon: default foreground is not the group blend".into());
            }
        }
        // LOD の小さい画像では前景の全面のピクセルが少ないため、透けた色より多いことを確認する。
        let ok = if *kind >= 6 {
            let group_px = covered_count(f, ground_primary, fg_group);
            group_px >= 3 && group_px > covered_count(f, ground_primary, fg_through)
        } else {
            near_count(f, fg_group) >= 20
        };
        if !ok {
            failures.push(format!("{label}: foreground is not the group blend"));
        }
    }

    // アニメーションの各フレーム: 出具合によらず、前景は「一枚の画像として薄めた色」（group）にあり、
    // 地が透けた色（through）にはあってはならない。途中（ground が見えるフレーム）だけを判定する。
    let opacities: Vec<f32> = (3..=18).map(|i| i as f32 * 0.05).collect();
    let group_colors: Vec<[i32; 3]> = opacities
        .iter()
        .map(|&o| at(&[(on, o), (card, 1.0 - o)]))
        .collect();
    let through_colors: Vec<[i32; 3]> = opacities
        .iter()
        .map(|&o| {
            at(&[
                (on, o),
                (accent, o * (1.0 - o)),
                (card, (1.0 - o) * (1.0 - o)),
            ])
        })
        .collect();
    let ground_colors: Vec<[i32; 3]> = opacities
        .iter()
        .map(|&o| at(&[(accent, o), (card, 1.0 - o)]))
        .collect();
    let near_any = |f: &ui::Frame, wants: &[[i32; 3]]| -> usize {
        f.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| {
                wants
                    .iter()
                    .any(|w| (0..3).all(|i| (p[i] as i32 - w[i]).abs() <= 3))
            })
            .count()
    };
    anims.sort_by_key(|(_, i, _)| *i);
    for (kind, i, f) in &anims {
        let _ = kind;
        save(f, &format!("target/tmp/dashboard-fade-anim-{i:02}.bmp"));
        let (ground, group, through) = (
            near_any(f, &ground_colors),
            near_any(f, &group_colors),
            near_any(f, &through_colors),
        );
        println!("dashboard_fade: anim {i:02} ground={ground} group={group} through={through}");
        if ground >= 800 && ((group < 10 && through > group) || through > group + 50) {
            failures.push(format!("anim {i:02}: group={group} through={through}"));
        }
    }
    assert_eq!(anims.len(), ANIM_FRAMES, "animation frames were captured");

    // 選択切り替えのフェード: 背景色が遷移する間も、前景色とのコントラスト比が落ちないこと。
    flips.sort_by_key(|(_, i, _)| *i);
    let lum = |c: [u8; 3]| -> f32 {
        let lin = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    };
    let mut min_ratio = [(9u8, None::<f32>), (10u8, None::<f32>)];
    for (kind, i, f) in &flips {
        let label = if *kind == 9 { "light" } else { "dark" };
        save(
            f,
            &format!("target/tmp/dashboard-fade-flip-{label}-{i:02}.bmp"),
        );
        // ボタン中央付近のピクセルから、背景（最頻色）と前景（次点の色）を拾う。
        let mut counts: std::collections::HashMap<[u8; 3], usize> =
            std::collections::HashMap::new();
        for y in 95..125u32 {
            for x in 330..430u32 {
                let p = ((y * f.width + x) * 4) as usize;
                *counts
                    .entry([f.rgba[p], f.rgba[p + 1], f.rgba[p + 2]])
                    .or_default() += 1;
            }
        }
        let mut ranked: Vec<_> = counts.into_iter().collect();
        ranked.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        if ranked.len() < 2 {
            if *i >= 2 {
                failures.push(format!("flip {label} {i:02}: missing foreground color"));
            }
            continue;
        }
        let (bg, fg) = (ranked[0].0, ranked[1].0);
        let (hi, lo) = (lum(bg).max(lum(fg)), lum(bg).min(lum(fg)));
        let ratio = (hi + 0.05) / (lo + 0.05);
        if *i >= 2 {
            let m = min_ratio.iter_mut().find(|(k, _)| k == kind).unwrap();
            m.1 = Some(m.1.map_or(ratio, |min| min.min(ratio)));
        }
        println!("dashboard_fade: flip {label} {i:02} bg={bg:?} fg={fg:?} ratio={ratio:.2}");
    }
    assert_eq!(flips.len(), 180, "flip frames were captured");
    for (kind, ratio) in min_ratio {
        let label = if kind == 9 { "light" } else { "dark" };
        let Some(ratio) = ratio else {
            failures.push(format!("flip {label}: no contrast ratios measured"));
            continue;
        };
        println!("dashboard_fade: flip {label} min_ratio={ratio:.2}");
        if ratio < 2.9 {
            failures.push(format!("flip {label}: min contrast ratio {ratio:.2}"));
        }
    }
    assert!(failures.is_empty(), "failures: {failures:?}");
}

fn save(frame: &ui::Frame, path: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(path);
    let mut bmp = vec![0u8; 54];
    bmp[..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&(54 + frame.rgba.len() as u32).to_le_bytes());
    bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&frame.width.to_le_bytes());
    bmp[22..26].copy_from_slice(&(-(frame.height as i32)).to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&32u16.to_le_bytes());
    for p in frame.rgba.as_chunks::<4>().0 {
        bmp.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bmp).unwrap();
}
