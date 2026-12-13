//! フレームループ（[`run`] / [`pump`]）: カーネルを進行させ、パネルウィンドウの開閉を管理し、入力を配送して描画を読み戻す。

use requests::{InputSource, Motion, tooltip::Tooltips};

use super::*;
use std::collections::HashSet;

/// ホバーのみの入力で再描画する間隔の下限（約 40Hz）。
const HOVER_REDRAW: Duration = Duration::from_millis(25);
/// 再描画しても画像が変わらないパネルの再描画間隔の上限（時計の分の切り替わりはこの遅延で視認可能）。
const IDLE_MAX: Duration = Duration::from_secs(1);

/// ウィンドウごとのツールチップ要求（[`Tooltips`]）を、パネルを指している手に振り分け、
/// 手ごとの向き（[`Kernel::tooltip_anchor`]）とともに [`PanelControl`] へ書き込む。変更があれば `true` を返す（ツールチップを再描画する）。
/// アプリがツールチップを表示しない場合（[`Shell::tooltips_shown`]）は振り分けない。入力配送後に毎フレーム呼び出す。本番と testkit で共通。
pub fn sync_tooltips<B: VrBackend>(
    kernel: &Kernel<B>,
    bridges: &HashMap<(PanelId, Hand), PointerBridge>,
    windows: impl IntoIterator<Item = (PanelId, gpui::WindowId)>,
    cx: &mut App,
) -> bool {
    let windows: Vec<_> = windows.into_iter().collect();
    let shown = shell(cx).tooltips_shown(cx);
    cx.default_global::<InputSource>()
        .1
        .retain(|id| windows.iter().any(|(_, window)| window == id));
    let requests = cx.default_global::<Tooltips>();
    requests.drop_stale();
    let mut tooltip = HashMap::new();
    for (panel, window) in windows {
        for hand in [Hand::Left, Hand::Right] {
            let index = match hand {
                Hand::Left => 0,
                Hand::Right => 1,
            };
            if shown
                && let Some((_, text, _)) = requests.0.get(&(window, index))
                && bridges.get(&(panel, hand)).is_some_and(|b| b.on_panel())
            {
                tooltip.insert(hand, text.clone());
            }
        }
    }
    let anchor: HashMap<Hand, Anchor> = [Hand::Left, Hand::Right]
        .into_iter()
        .map(|h| (h, kernel.tooltip_anchor(h)))
        .collect();
    let ctl = cx.default_global::<PanelControl>();
    let changed = ctl.tooltip != tooltip || ctl.anchor != anchor;
    (ctl.tooltip, ctl.anchor) = (tooltip, anchor);
    changed
}

/// 1 フレーム分の処理: 下位パイプラインを実行し、パネル宛てイベントを GPUI 入力に変換して返す。
/// 本番の [`run`] とテスト用 testkit が共通で通る経路。
pub fn pump<B: VrBackend>(
    kernel: &mut Kernel<B>,
    bridges: &mut HashMap<(PanelId, Hand), PointerBridge>,
) -> Vec<(PanelId, Hand, PlatformInput)> {
    let mut gpui = Vec::new();
    for e in kernel.tick() {
        let mode = kernel.panel_pointer_mode(e.panel);
        let bridge = bridges.entry((e.panel, e.hand)).or_default();
        let p = kernel.panel(e.panel);
        let distance = p.pose.position.distance(kernel.hmd().position);
        bridge.slop =
            SWIPE_SLOP_DEG.to_radians().tan() * distance * p.resolution.0 as f32 / p.size.x;
        let event = if kernel.panel_mouse_buttons(e.panel) {
            e.event
        } else {
            e.event.primary()
        };
        let input = bridge.translate(event, mode);
        if bridge.held() {
            // 長押しでドラッグに遷移した。他パネルへ移動可能にするため、オーバーレイのキャプチャを解除する。
            kernel.release_capture(e.hand);
        }
        // GPUI のマウスはウィンドウに 1 つ。この手が移動させたため、同じパネルのもう一方の手は、次の押下（押下中なら
        // 次の移動）の前に位置を再送出する（再送出しないと、押下がもう一方の手の位置に届いて押せない場合があった）。
        if !input.is_empty() {
            for (&(panel, hand), b) in bridges.iter_mut() {
                if panel == e.panel && hand != e.hand {
                    b.displaced = true;
                    // 退出で GPUI のマウスがウィンドウ外に移る。残った手の次の Move でホバーを戻す。
                    if matches!(event, PointerEvent::Leave) && b.on_panel() {
                        b.rehover = true;
                    }
                }
            }
        }
        gpui.extend(input.into_iter().map(|input| (e.panel, e.hand, input)));
    }
    for (&(panel, hand), b) in bridges.iter_mut() {
        if kernel.desktop_streaming(panel) {
            if b.on_panel() || b.pressed || b.touch.is_some() {
                gpui.extend(
                    b.translate(PointerEvent::Leave, kernel.panel_pointer_mode(panel))
                        .into_iter()
                        .map(|input| (panel, hand, input)),
                );
            }
            *b = PointerBridge::default();
            continue;
        }
        if let Some(input) = b.momentum() {
            gpui.push((panel, hand, input));
        }
    }
    gpui
}

/// テスト等がフレームループに挿入するフック。
#[derive(Default)]
pub struct Hooks {
    /// 毎フレーム、メインスレッドで `App` にアクセスする処理を受け取る（別スレッドのテストが GPUI を操作する）。
    pub remote: Option<std::sync::mpsc::Receiver<Remote>>,
    /// 計測は実行するがプロファイラパネルは表示しない（ベンチマーク自身の描画が計測を汚染しないようにする）。
    pub hide_profiler: bool,
}

/// フレームループ（メインスレッド）で実行する処理。
pub type Remote = Box<dyn FnOnce(&mut App) + Send>;

/// パネルを描画する GPUI アプリケーション。プラットフォームの選択は描画ホスト（Subsystems の rendering）に委ねる。
pub fn application() -> gpui::Application {
    kernel::rendering::gpui::application()
}

/// メインスレッドを占有する。GPUI のイベントループがランタイムのフレームループも駆動する。
/// どのランタイム（OpenVR / OpenXR / novr）でも同一の経路を通る（周期は `poll` が vsync まで待機して生成する）。
/// 終了シグナルの登録と、終了時の後始末は呼び出し側（カーネルの起動とアプリ層）が担う（[`Kernel::quit_requested`]）。
/// アプリの動作は `shell`、パネルに載せる画面は `panels` で受け取る。基盤はどの画面かを関知しない。
/// `profiler` を指定すると起動時から計測を開始し（`PanelControl::profiling`）、段階ごとの所要時間をプロファイラパネルにグラフ表示する。
pub fn run_shell(
    shell: impl Shell,
    mut kernel: Kernel,
    panels: Vec<PanelSpec>,
    profiler: Option<Profiler>,
    hooks: Hooks,
) {
    let remote = hooks.remote;
    let hide_profiler = hooks.hide_profiler;
    // novr はフレーム周期が固定であるため、ドロップをその長さで計数する（間隔からの推定はジッターに弱い）。
    let budget = kernel.frame_interval();
    let with_budget = move |p: Profiler| match budget {
        Some(b) => p.with_budget(b),
        None => p,
    };
    application().run(move |cx: &mut App| {
        set_shell(shell, cx);
        // 画面生成時から実際の設定を参照可能にするため、パネルを開く前に一度反映する。
        // トランジション有効化前のため、起動時のアプリの設定はアニメーションなしで確定する。
        sync_settings(&mut kernel, cx);
        // 部品のトランジションを有効化する（テストキットでは設定しない）。
        cx.set_global(Motion::driven());
        self::shell(cx).start(cx);
        if let Some(p) = profiler {
            cx.set_global(with_budget(p));
            cx.default_global::<PanelControl>().profiling = true;
        }
        let mut profiler_panel: Option<PanelId> = None;
        let mut slots = Slots::default();
        for (i, spec) in panels.into_iter().enumerate() {
            if let Some(opened) = open_panel(&mut kernel, spec, i, cx) {
                slots.push(opened);
            }
        }

        cx.spawn(async move |cx| {
            let mut bridges = HashMap::new();
            let mut warned = false;
            // ホバーのみの Move を受け取ったが、まだ再描画していないパネル。
            let mut hover_pending = std::collections::HashSet::new();
            // 描画して読み戻しを発行したが、まだ結果を受け取っていないパネル。
            let mut collecting = std::collections::HashSet::new();
            // 読み戻しを発行して、まだ受け取っていない絵が何枚目に描き始めた絵か（[`PanelState::received`] を数える）。
            // GPUI は前に発行した読み戻しを次の描画か `collect` で返す。前のものがなければ、開いた直後と大きさを変えた
            // 直後はいま描いた絵を返し、それ以外は発行だけして何も返さない。
            let mut pending = HashMap::new();
            // 読み戻しに失敗し、残ったかもしれない読み戻しをまだ捨てていないパネル。失敗した反復では待たず（後続の
            // パネルを止めない）、次に描く前か、描かない反復で受け取って捨てる。
            let mut discarding = std::collections::HashSet::new();
            // 読み戻しの失敗が続いているパネル。続けて失敗する間は、毎フレームではなくふだんの間隔で描き直す。
            let mut failing = HashSet::new();
            let mut render_sizes = HashMap::new();
            // 再描画テスト（[`PanelControl::flash_elements`]・[`PanelControl::flash_textures`]）の塗り。
            let mut flash = flash::Flash::default();
            let mut flashed_elements = false;
            let limit = kernel
                .max_overlays()
                .map_or(MAX_PANELS, |m| m.min(MAX_PANELS));
            // ドラッグ中の手と、ドラッグの見た目を描画するパネル。
            let mut drag: Option<(Hand, PanelId)> = None;
            // VR では poll がブロックして周期を生成する。待機前に一度 GPUI へ制御を返す。
            // 0 だとこのループが即座に再スケジュールされ、後続の GPUI タスクが実行されない。
            // 途中で開いたパネルのリサイズ（SetWindowPos はタスクで実行される）が反映されず、1x1 のまま表示されなかった。
            // poll は次の vsync までの残り時間を待機するため、ここで 1ms 譲っても周期に影響しない。
            let wait = Duration::from_millis(1);
            loop {
                let begin = Instant::now();
                // GPUI のタイマーは Windows では粗い（1ms を要求しても 6〜12ms 掛かり、フレームレートが 60fps 台で頭打ちになる）。
                // バックグラウンドスレッドで待機してから復帰する（std の sleep は高精度）。
                cx.background_executor()
                    .spawn(async move { std::thread::sleep(wait) })
                    .await;
                if let Some(remote) = &remote {
                    while let Ok(f) = remote.try_recv() {
                        cx.update(f);
                    }
                }
                let mut inputs: HashMap<PanelId, Vec<(Hand, PlatformInput)>> = HashMap::new();
                cx.update(|cx| sync_press(&mut bridges, cx));
                let gpui_inputs = pump(&mut kernel, &mut bridges);
                // アニメーションの描き直しの間隔は、ランタイムの待ち（vsync）が明けたこの時刻から数える。
                cx.update(|cx| {
                    cx.global_mut::<Motion>()
                        .begin_frame(requests::drive::now())
                });
                for (panel, hand, input) in gpui_inputs {
                    inputs.entry(panel).or_default().push((hand, input));
                }
                // タッチの長押し進捗を手ごとに記録し、変更があればカーソルを再描画する（リングが充填されていく）。
                let mut hold: HashMap<Hand, f32> = HashMap::new();
                for (&(_, hand), b) in &bridges {
                    if let Some(p) = b.hold_progress() {
                        let e = hold.entry(hand).or_default();
                        *e = e.max(p);
                    }
                }
                let hold_changed = cx.update(|cx| {
                    let ctl = cx.default_global::<PanelControl>();
                    let changed = ctl.hold != hold;
                    ctl.hold = hold;
                    changed
                });
                // 前フレームの配送でホバーした要素のツールチップを手に振り分ける。変更があればツールチップパネルを再描画する。
                let tooltip_changed = cx.update(|cx| {
                    let ids = slots.open.iter().map(|&p| (p, slots.window(p).window_id()));
                    sync_tooltips(&kernel, &bridges, ids, cx)
                });
                for &p in &slots.open {
                    let w = slots.window(p);
                    let part = kernel.panel(p).pointer.map(|(_, part)| part);
                    if hold_changed && part == Some(Pointer::Cursor) {
                        slots.drawn[p] = None;
                    }
                    if tooltip_changed && part == Some(Pointer::Tooltip) {
                        let _ = cx.update_window(w, |_, w, _| w.refresh());
                        slots.drawn[p] = None;
                    }
                }
                // ドラッグの見た目は中心がカーソル位置に配置されるため、そのウィンドウのマウスを中心に設定して毎フレーム描画する。
                if let Some((_, dp)) = drag {
                    let (w, h) = kernel.panel(dp).resolution;
                    let pos = Vec2::new(w as f32, h as f32) / 2.0;
                    inputs.entry(dp).or_default().extend(
                        PointerBridge::default()
                            .translate(PointerEvent::Move { pos }, PointerMode::Mouse)
                            .into_iter()
                            .map(|input| (Hand::Right, input)),
                    );
                }
                // wait = ランタイムの待機時間（VR は vsync、novr はエミュレーターの周期）。オーバーレイ層と合成は別途計測する。
                let timing = kernel.timing();
                let mut stages = Stages {
                    wait: begin
                        .elapsed()
                        .saturating_sub(timing.overlay + timing.compositor),
                    overlay: timing.overlay,
                    compositor: timing.compositor,
                    ..Default::default()
                };
                if kernel.quit_requested()
                    || cx.update(|cx| self::shell(cx).termination_requested())
                {
                    flush_config(&kernel);
                    drop(kernel);
                    cx.update(quit);
                    return;
                }
                // WindowHandle::update はルートビューを借用したままにするため、draw やクリック処理で
                // ビューを更新すると二重借用でパニックする。AnyWindowHandle 経由で借用を回避する。
                // アイドル状態のパネルの再描画は 1 フレームに 1 枚まで（同一フレームに重なると読み戻しの待機が積み上がる）。
                let mut idle_slot = true;
                let (flash_elements, flash_textures) = cx.update(|cx| {
                    let ctl = cx.default_global::<PanelControl>();
                    (ctl.flash_elements, ctl.flash_textures)
                });
                if flashed_elements && !flash_elements {
                    flash.stop_elements();
                }
                flashed_elements = flash_elements;
                for panel in slots.open.iter().copied() {
                    let window = slots.window(panel);
                    let inputs = inputs.remove(&panel).unwrap_or_default();
                    if kernel.panel(panel).closed {
                        cx.update(|cx| {
                            sync_panel(&mut kernel, panel, cx);
                            let _ = cx.update_window(window, |_, window, _| window.remove_window());
                        });
                        continue;
                    }
                    // 描画と読み戻し（GPU 完了待ちを含む）は高コストのため、入力・状態の変化があった場合と、
                    // 前回描画から idle[panel] 経過した場合（1 フレームに 1 枚）のみ実行する。
                    // 非表示パネル（他パネルに遮蔽・視野外）はアイドル時に再描画しない（カリング）。
                    let visible = kernel.panel_seen(panel);
                    if visible && !slots.seen[panel] {
                        slots.drawn[panel] = None;
                    }
                    slots.seen[panel] = visible;
                    // ボタン非押下の Move のみの場合、変化し得るのはホバーの見た目のみ（カーソルは別パネルで毎フレーム移動する）。
                    // 再描画を HOVER_REDRAW ごとに間引き、間引いた分は後続フレームで描画する（読み戻しはゲーム中 1 回数 ms 掛かる）。
                    let hover_only = !inputs.is_empty()
                        && inputs.iter().all(|(_, i)| match i {
                            PlatformInput::MouseMove(m) => m.pressed_button.is_none(),
                            _ => false,
                        });
                    if hover_only {
                        hover_pending.insert(panel);
                    }
                    let hover_due = hover_pending.contains(&panel)
                        && slots.drawn[panel].is_none_or(|t| t.elapsed() >= HOVER_REDRAW);
                    let forced = (!inputs.is_empty() && !hover_only)
                        || hover_due
                        || slots.drawn[panel].is_none();
                    // ホバーの移動のためだけに描くフレーム。配送しても何も描き直しを頼まなければ（同じボタンの中で手ブレした
                    // だけなど）、描かない（キーボードを指したまま毎フレーム全体を描き直していた）。
                    let hover_forced = hover_due
                        && (inputs.is_empty() || hover_only)
                        && slots.drawn[panel].is_some();
                    if forced {
                        hover_pending.remove(&panel);
                    }
                    // 遠距離（LOD1 以上）のパネルはフレームを間引いて描画する。
                    let due = kernel.panel_frame_due(panel);
                    // 配信中のパネルは GPUI で描画せず描画時刻が進まないため、1 枚の枠を毎フレーム消費させない。
                    let still = cx.update(|cx| {
                        cx.try_global::<PanelControl>()
                            .and_then(|c| c.panels.get(&panel))
                            .is_some_and(|s| s.still)
                    });
                    // 読み戻しの失敗が続くパネルは、静止したパネルでも絵が届くまでふだんの間隔で描き直す。
                    let idle_ready = (!still || failing.contains(&panel))
                        && visible
                        && !kernel.desktop_showing(panel)
                        && due
                        && slots.drawn[panel].is_some_and(|t| t.elapsed() >= slots.idle[panel]);
                    let idle_due = !forced && idle_ready && idle_slot;
                    idle_slot &= !idle_due;
                    let mut redraw = forced || idle_due;
                    let mut changed = false;
                    let mut asked = false;
                    let mut others = false;
                    let mut collected = false;
                    // 返った絵が何枚目に描き始めた絵か。
                    let mut from = None;
                    // 発行した読み戻しを受け取れなかったか。
                    let mut lost = false;
                    // 再描画テストの、この反復で描いた絵の番号と組み直した範囲。
                    let mut drew = None;
                    let Ok(frame) = cx.update_window(window, |_, window, cx| {
                        let t = Instant::now();
                        window.record_redraws(flash_elements);
                        for (hand, input) in inputs {
                            dispatch_input(panel, hand, input, window, cx);
                        }
                        // ふだんの間隔の描き直し（読み戻しの再試行を含む）の期限が来ていれば、ホバーのためのフレームを
                        // そのまま描く（アイドルの枠の空きは問わない。他のパネルに枠を取られて再試行が遅れないように）。
                        if hover_forced && !idle_ready && !window.is_dirty() {
                            redraw = false;
                        }
                        let before = cx
                            .try_global::<PanelControl>()
                            .and_then(|c| c.panels.get(&panel))
                            .map(|s| s.status.clone());
                        changed = sync_panel(&mut kernel, panel, cx);
                        redraw |= changed;
                        let reveal_started = kernel.panel(panel).reveal_started;
                        if slots.reveal_started[panel] != reveal_started {
                            slots.reveal_started[panel] = reveal_started;
                            // 出し直す前の絵は、次の描画や回収で返ってきても送らない。
                            pending.remove(&panel);
                            if collecting.remove(&panel) {
                                discarding.insert(panel);
                            }
                            slots.drawn[panel] = None;
                            redraw = true;
                        }
                        let dropped =
                            std::mem::take(&mut cx.default_global::<PanelControl>().game_drops);
                        for source in dropped {
                            self::shell(cx).game_dropped(source, window, cx);
                        }
                        // パネル固有の状態（`control::shared_change`）の変更のたびに他パネルまで再描画させない。
                        let status = kernel.status(panel);
                        others = changed
                            && before.is_none_or(|b| crate::control::shared_change(&b, &status));
                        // 部品のアニメーションは要求した時刻に、アプリが指定する間（テーマの切り替え中など）は毎フレーム
                        // 再描画する。
                        // 部品の要求で描くときは、頼んだビューだけを描く直前に通知する（`Motion::drawing`）。
                        let due_motion = cx.has_global::<Motion>()
                            && cx
                                .global_mut::<Motion>()
                                .take_due(window.window_handle().window_id());
                        redraw |= due_motion && visible;
                        let transitioning = self::shell(cx).redraws_all(cx);
                        // 要求された再描画は非表示であれば破棄する（表示された瞬間に再描画する）。
                        asked = cx.has_global::<PanelControl>()
                            && cx
                                .global_mut::<PanelControl>()
                                .panels
                                .get_mut(&panel)
                                .is_some_and(|s| std::mem::take(&mut s.redraw));
                        redraw |= asked && visible;
                        if visible
                            && (transitioning
                                || cx
                                    .try_global::<PanelControl>()
                                    .and_then(|c| c.panels.get(&panel))
                                    .is_some_and(|s| s.live))
                        {
                            // ビューが描画ごとに変化する。GPUI が再描画するよう無効化する。アプリが全体を描き直す間（テーマの
                            // フェード）は、キャッシュしたビュー（Markdown・設定画面の子など）も色が変わるので `refresh` する。
                            // それ以外は、`refresh` だと共有ビューまで再描画するため、ルートのみ無効化する。
                            match window.root::<PanelRoot>().flatten() {
                                Some(root) if !transitioning => {
                                    root.update(cx, |_, cx| cx.notify())
                                }
                                _ => window.refresh(),
                            }
                            redraw = true;
                        }
                        let resolution = kernel.panel(panel).resolution;
                        let lod = kernel.panel_lod(panel);
                        if !kernel.desktop_showing(panel)
                            && render_sizes.insert(panel, (resolution, lod))
                                != Some((resolution, lod))
                        {
                            set_render_lod(window, cx, resolution, lod);
                            slots.drawn[panel] = None;
                            redraw = false;
                        }
                        if !cx.has_active_drag() {
                            if let Some((hand, _)) = drag.take() {
                                kernel.set_drag(hand, None);
                            }
                        } else if drag.is_none() {
                            drag = start_drag(&mut kernel, &bridges, &slots.windows, panel);
                        }
                        stages.input += t.elapsed();
                        if kernel.panel(panel).closed {
                            window.remove_window();
                            return None;
                        }
                        // 配信画像はカーネルが直接送出する。GPUI の描画・読み戻しで毎フレーム GPU を待機しない。
                        // 配信が止まった後も最後の画像を出し続けている間は、画面の描画（「閉じました」など）を送らない。
                        if kernel.desktop_showing(panel) {
                            return None;
                        }
                        if redraw && !due {
                            // 間引かれたフレーム。次に描画可能なフレームで必ず描画する。
                            slots.drawn[panel] = None;
                            redraw = false;
                        }
                        if redraw {
                            let t = Instant::now();
                            if discarding.remove(&panel) {
                                collect(window);
                            }
                            if cx.has_global::<Motion>() {
                                let views = cx
                                    .global_mut::<Motion>()
                                    .drawing(window.window_handle().window_id());
                                // 描き直しを頼んだビュー（とその祖先）だけを組み直し、ほかのキャッシュしたビューは使い回す。
                                for view in views {
                                    match view {
                                        Some(view) => window.redraw_view(view),
                                        None => match window.root::<PanelRoot>().flatten() {
                                            Some(root) => root.update(cx, |_, cx| cx.notify()),
                                            None => window.refresh(),
                                        },
                                    }
                                }
                            }
                            window.draw(cx).clear(cx);
                            let scene = Instant::now();
                            let drawn = cx
                                .default_global::<PanelControl>()
                                .panels
                                .get_mut(&panel)
                                .map(|state| {
                                    state.drawn += 1;
                                    state.drawn
                                });
                            if let (Some(redraws), Some(drawn)) = (window.take_redraws(), drawn) {
                                let scale = window.scale_factor();
                                let viewport = window.viewport_size();
                                let size = (
                                    (f32::from(viewport.width) * scale).round() as u32,
                                    (f32::from(viewport.height) * scale).round() as u32,
                                );
                                drew = Some((
                                    drawn,
                                    flash::element_rects(
                                        &redraws.rebuilt,
                                        &redraws.reused,
                                        scale,
                                        size,
                                    ),
                                ));
                            }
                            let previous = pending.remove(&panel);
                            // 読み戻しは GPU 完了を待たず 1 フレーム遅れで返す。描画結果は次のフレームで受け取る。
                            // 前の結果を受け取り済みなら、この描画で返る絵はない（`None`）。
                            let frame = read_back(window);
                            if frame.is_err() {
                                // 失敗では、前の読み戻しが残ったか、いまの描画の読み戻しが積まれたかが分からない。
                                // 残った読み戻しは後で受け取って捨て、次に届く絵と描画の番号をずらさない。
                                collecting.remove(&panel);
                                discarding.insert(panel);
                            } else {
                                collecting.insert(panel);
                                if let Some(drawn) = drawn {
                                    from = previous
                                        .or_else(|| matches!(frame, Ok(Some(_))).then_some(drawn));
                                    if previous.is_some() || matches!(frame, Ok(None)) {
                                        pending.insert(panel, drawn);
                                    }
                                }
                            }
                            stages.draw += scene - t;
                            stages.render += scene.elapsed();
                            Some(frame)
                        } else if discarding.remove(&panel) {
                            let t = Instant::now();
                            collect(window);
                            stages.render += t.elapsed();
                            None
                        } else if collecting.remove(&panel) {
                            let t = Instant::now();
                            let frame = collect(window);
                            from = pending.remove(&panel);
                            stages.render += t.elapsed();
                            collected = true;
                            // 発行した読み戻しを受け取れなかった（GPU の待機や写しの失敗）。失敗として描き直す。
                            lost = frame.is_none() && from.is_some();
                            frame.map(|f| Ok(Some(f)))
                        } else {
                            None
                        }
                    }) else {
                        // ウィンドウが OS の閉じるボタン等で閉じられた。該当パネルのみ閉じる（全パネル閉鎖後に下段で終了する）。
                        kernel.apply(panel, PanelCommand::Close);
                        slots.last[panel] = None;
                        continue;
                    };
                    if kernel.panel(panel).closed {
                        // 閉じたパネルの最終描画（1 枚約 2MB）を解放する。
                        slots.last[panel] = None;
                    }
                    // 再描画テストの塗りを重ねて送るか（塗りをやめた後も、消えるまでは重ねる）。配信画像は塗らない。
                    let flashing = (flash_elements || flash_textures || flash.active(panel))
                        && !kernel.desktop_showing(panel)
                        && !kernel.panel(panel).closed;
                    // この反復で読み戻した絵が何枚目に描き始めた絵か（要素の塗り）と、送る絵を新しくしたか（テクスチャの塗り）。
                    let mut received = None;
                    let mut fresh = false;
                    if let Some((drawn, rects)) = drew {
                        flash.drew(panel, drawn, rects);
                    }
                    if others {
                        redraw_others(
                            &slots.open,
                            &mut slots.drawn,
                            &mut slots.idle,
                            panel,
                            &failing,
                        );
                    }
                    match frame {
                        // 開直後はウィンドウサイズの反映が間に合わず 1x1 で描画される。送出せず次フレームで再描画する。
                        Some(Ok(Some(f)))
                            if render_sizes.get(&panel).is_some_and(|&(res, lod)| {
                                (f.width, f.height)
                                    != ((res.0 >> lod).max(1), (res.1 >> lod).max(1))
                            }) =>
                        {
                            slots.drawn[panel] = None;
                        }
                        // ピクセルが変化した場合のみ送出する（GPU 書き込みと完了待ちを省略する）。
                        // 返る絵がない描画は、直前の絵から変わっていないとみなす（結果は次のフレームで判定する）。
                        Some(Ok(f)) => {
                            // 絵を受け取るまでは、失敗が続いているとみなす（発行だけの描画や回収の失敗では解かない）。
                            if f.is_some() {
                                failing.remove(&panel);
                            }
                            slots.drawn[panel] = Some(Instant::now());
                            // 大きさの合う絵が届いた。読み戻しに失敗した絵があっても、後の絵が届けば数えが進む。
                            if let (Some(_), Some(from)) = (&f, from) {
                                received = Some(from);
                                cx.update(|cx| {
                                    if let Some(state) =
                                        cx.default_global::<PanelControl>().panels.get_mut(&panel)
                                    {
                                        state.received = state.received.max(from);
                                    }
                                });
                            }
                            let same = f
                                .as_ref()
                                .is_none_or(|f| slots.last[panel].as_ref() == Some(f));
                            // 要求による描画は推測間隔を短縮しない（自発的に再描画を要求するビューは推測描画が不要）。
                            // 描画したフレームの画像は前回の読み戻し（1 フレーム遅れ）のため、変化の判定は受け取ったフレームで行う。
                            slots.idle[panel] = if idle_due && same && !changed {
                                // 他パネルの状態変化で 0 にリセットした間隔は、倍にしても 0 のまま毎フレーム再描画して
                                // 1 枚の枠を占有し続け、後続パネルが描画されなくなる。下限から再度延伸する。
                                (slots.idle[panel] * 2).clamp(IDLE_REDRAW, IDLE_MAX)
                            } else if !changed && (asked || (collected && same)) {
                                slots.idle[panel]
                            } else {
                                IDLE_REDRAW
                            };
                            // 出し直した後の絵は、前と同じでも待機を解くために送る。
                            if let Some(f) = f.filter(|_| !same || kernel.panel_awaiting(panel)) {
                                let t = Instant::now();
                                // 再描画テスト中は、塗りを重ねてから送る（下で送る）。
                                if !flashing {
                                    kernel.submit(panel, f.width, f.height, &f.rgba);
                                }
                                stages.upload += t.elapsed();
                                slots.last[panel] = Some(f);
                                fresh = true;
                            }
                        }
                        Some(Err(e)) => {
                            // 失敗した描画の絵は捨てたため、次のフレームで描き直して最新の絵を出す（時刻の更新まで
                            // 再描画しないパネルでも、古い絵を残さない）。続けて失敗する間は、ふだんの間隔に任せる。
                            retry(&mut failing, &mut slots.drawn, &mut slots.idle, panel);
                            if !warned {
                                logger::error!("cannot get panel render", error = e, panel = panel);
                                warned = true;
                            }
                        }
                        None if lost => {
                            retry(&mut failing, &mut slots.drawn, &mut slots.idle, panel)
                        }
                        None => {}
                    }
                    if flashing {
                        let now = Instant::now();
                        if let Some(from) = received.filter(|_| flash_elements) {
                            flash.received(panel, from, now);
                        }
                        if fresh && flash_textures {
                            flash.updated(panel, now);
                        }
                        if let Some(f) =
                            flash.present(panel, slots.last[panel].as_ref(), fresh, now)
                        {
                            let t = Instant::now();
                            kernel.submit(panel, f.width, f.height, &f.rgba);
                            stages.upload += t.elapsed();
                        }
                    }
                }
                // 閉じたウィンドウへの描き直しの要求は、描かずに閉じた分も捨てる（以後描かないため、残すと溜まる）。
                let closed: Vec<_> = slots
                    .windows
                    .iter()
                    .filter(|&&(panel, _)| kernel.panel(panel).closed)
                    .map(|(_, window)| window.window_id())
                    .collect();
                if !closed.is_empty() {
                    cx.update(|cx| {
                        if cx.has_global::<Motion>() {
                            let motion = cx.global_mut::<Motion>();
                            for window in closed {
                                motion.forget(window);
                            }
                        }
                    });
                }
                slots.forget_closed(|p| kernel.panel(p).closed);
                // 終了が要求されたか、全ウィンドウが（OS の閉じるボタン等で）閉じられた場合に終了する。
                hover_pending.retain(|p| !kernel.panel(*p).closed);
                collecting.retain(|p| !kernel.panel(*p).closed);
                pending.retain(|p, _| !kernel.panel(*p).closed);
                discarding.retain(|p| !kernel.panel(*p).closed);
                failing.retain(|p| !kernel.panel(*p).closed);
                flash.retain(|p| !kernel.panel(p).closed);
                if cx.update(|cx| cx.default_global::<PanelControl>().quit)
                    || slots.opened > 0 && slots.open.is_empty()
                {
                    flush_config(&kernel);
                    drop(kernel);
                    cx.update(quit);
                    return;
                }
                let spawns =
                    cx.update(|cx| std::mem::take(&mut cx.default_global::<PanelControl>().spawns));
                // 閉じたパネルの手ごとの状態（慣性スクロール等）は持ち越さない。
                bridges.retain(|&(p, _), _| !kernel.panel(p).closed);
                render_sizes.retain(|&p, _| !kernel.panel(p).closed);
                for spec in spawns {
                    if !spec.can_open(&kernel) {
                        continue;
                    }
                    // 連打により開いたままのパネルが際限なく増加することを防止する。
                    if slots.open.len() >= limit {
                        logger::error!("too many open panels", max = limit);
                        break;
                    }
                    let i = slots.opened;
                    let Some(opened) = cx.update(|cx| open_panel(&mut kernel, spec, i, cx)) else {
                        break;
                    };
                    slots.push(opened);
                }
                let open = slots.open.len();
                cx.update(|cx| {
                    // ウィンドウの更新の外で呼ぶ。更新中のウィンドウのアトラスには適用されない。
                    requests::images::sweep(cx);
                    let c = cx.default_global::<PanelControl>();
                    (c.open, c.limit) = (open, limit);
                });
                sync_profiler(
                    &mut kernel,
                    &mut slots,
                    &mut profiler_panel,
                    hide_profiler,
                    &with_budget,
                    stages,
                    cx,
                );
            }
        })
        .detach();
    });
}

/// 読み戻しに失敗した `panel` を描き直す。最初の失敗は次のフレームで、続く失敗は少なくとも `IDLE_REDRAW` の間隔で。
fn retry(
    failing: &mut HashSet<PanelId>,
    drawn: &mut [Option<Instant>],
    idle: &mut [Duration],
    panel: PanelId,
) {
    if failing.insert(panel) {
        drawn[panel] = None;
    } else {
        drawn[panel] = Some(Instant::now());
        idle[panel] = idle[panel].max(IDLE_REDRAW);
    }
}

/// 状態は任意のパネルに表示されうるため、`panel` の状態が変わったら他パネルも再描画する（1 フレームに 1 枚ずつ）。
/// 読み戻しの失敗が続くパネル（`failing`）は、再試行の間隔（`retry`）を保つため描き直しを早めない。
fn redraw_others(
    open: &[PanelId],
    drawn: &mut [Option<Instant>],
    idle: &mut [Duration],
    panel: PanelId,
    failing: &HashSet<PanelId>,
) {
    for &p in open {
        if p != panel
            && !failing.contains(&p)
            && let Some(t) = &mut drawn[p]
        {
            *t = t.checked_sub(IDLE_MAX).unwrap_or(*t);
            idle[p] = Duration::ZERO;
        }
    }
}

/// イベントループを閉じる前に、受け付けた設定の保存が完了するのを上限まで待つ。
fn flush_config(kernel: &Kernel) {
    if let Some(store) = kernel.config_store()
        && !store.flush()
    {
        logger::warn!("some settings could not be saved before exit");
    }
}

/// フレームループがパネルごとに保持する状態。`windows` 以外の添字は PanelId（カーネルが開いた順に 0 から割り当てる）。
/// カーネルが自分で開くパネル（配信しているウィンドウのメニュー）にはウィンドウが無いので、その PanelId は欠番になる。
#[derive(Default)]
pub(crate) struct Slots {
    /// 開いたウィンドウ（PanelId の順）。
    pub(crate) windows: Vec<(PanelId, AnyWindowHandle)>,
    /// 開いているパネル（閉じたものは除く）。
    open: Vec<PanelId>,
    /// 最後に送出した描画（同一なら送出しない）。
    last: Vec<Option<Frame>>,
    /// 最後に描画した時刻（None = 次のフレームで必ず描画する）。
    pub(crate) drawn: Vec<Option<Instant>>,
    /// 読み戻しを捨てた最後の出し直しの時刻。
    reveal_started: Vec<Option<Instant>>,
    /// 入力も変化もない場合に再描画する間隔。描画しても変化がなければ IDLE_MAX まで延伸する。
    idle: Vec<Duration>,
    /// 前フレームで表示されていたか（遮蔽・視野外だったパネルは表示された瞬間に再描画する）。
    seen: Vec<bool>,
    /// 今まで開いたウィンドウの数。閉じても戻さない（オーバーレイのキーの連番に使うため、再利用しない）。
    pub(crate) opened: usize,
}

impl Slots {
    /// 開いたパネルを追加する。PanelId は開いた順に増える。
    pub(crate) fn push(&mut self, (panel, window): (PanelId, AnyWindowHandle)) {
        // 添字でアクセスするため、戻ると別パネルの状態を上書きしてしまう。
        assert!(panel >= self.last.len(), "PanelId must grow");
        self.windows.push((panel, window));
        self.open.push(panel);
        self.opened += 1;
        // 間のウィンドウの無いパネルの分も空けておく。
        let n = panel + 1;
        self.last.resize_with(n, || None);
        self.drawn.resize(n, None);
        self.reveal_started.resize(n, None);
        self.idle.resize(n, IDLE_REDRAW);
        self.seen.resize(n, false);
    }

    /// このフレームで閉じたパネルのウィンドウと最後の画像を取り除く。
    fn forget_closed(&mut self, closed: impl Fn(PanelId) -> bool) {
        self.windows.retain(|&(panel, _)| !closed(panel));
        self.open.retain(|&panel| {
            if closed(panel) {
                self.last[panel] = None;
                false
            } else {
                true
            }
        });
    }

    /// `panel` のウィンドウ。
    pub(crate) fn window(&self, panel: PanelId) -> AnyWindowHandle {
        let i = self
            .windows
            .binary_search_by_key(&panel, |&(id, _)| id)
            .expect("the panel has a window");
        self.windows[i].1
    }
}

/// 終了する。プロファイル実行中であれば集計をログに出力する。
pub(crate) fn quit(cx: &mut App) {
    log_summary(cx);
    cx.quit();
}

/// プロファイル実行中であれば集計をログに出力する。
pub(crate) fn log_summary(cx: &App) {
    if let Some(p) = cx.try_global::<Profiler>() {
        let s = p.summary();
        let ms = |d: Duration| format!("{:.3}", d.as_secs_f64() * 1e3);
        logger::info!(
            "profile summary (recent)",
            frames = s.frames,
            dropped = s.dropped,
            fps = format!("{:.1}", s.fps),
            frame_avg_ms = ms(s.frame_avg),
            frame_p99_ms = ms(s.frame_p99),
            cpu_avg_ms = ms(s.cpu_avg),
            gpu_avg_ms = ms(s.gpu_avg)
        );
    }
}

#[cfg(test)]
mod tests;
