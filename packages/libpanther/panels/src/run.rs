//! フレームループ（[`run`] / [`pump`]）: カーネルを進行させ、パネルウィンドウの開閉を管理し、入力を配送して描画をリードバックする。

use requests::{InputSource, Motion, tooltip::Tooltips};

use super::{budget::DrawBudget, *};
use kernel::vr::ExternalImage;
use std::{collections::HashSet, sync::Arc};

/// ホバーのみの入力で再描画する間隔の下限（約 40Hz）。
const HOVER_REDRAW: Duration = Duration::from_millis(25);
/// 描画理由（入力・状態や設定の変化・共有の状態の変化・ビューの通知・コンポーネントのアニメーション）がないパネルは再描画しない。
/// その再描画間隔（[`Slots::idle`]）。
const IDLE_NEVER: Duration = Duration::MAX;
/// リードバックに失敗し続けるパネルの再描画間隔の上限（画像が届くまで再試行する）。他のパネルの再描画を要求する際に、前回の
/// 描画をこれだけ古いことにする長さでもある。
const RETRY_MAX: Duration = Duration::from_secs(1);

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

/// 1フレーム分の処理: 下位パイプラインを実行し、パネル宛てイベントを GPUI 入力に変換して返す。
/// 本番の [`run`] とテスト用 `testkit` が共通で通る経路。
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
            // 長押しでドラッグに遷移した。他パネルへ移動可能にするため、オーバーレイのキャプチャーを解除する。
            kernel.release_capture(e.hand);
        }
        // GPUI のマウスはウィンドウに1つ。この手が移動させたため、同じパネルのもう一方の手は、次の押下（押下中なら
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
        // パネルを隠すと Overlay がホバーを直接外すため、次の tick に Leave が届かない。
        // GPUI 側も退出させ、別のパネルを指したときに元のツールチップが残らないようにする。
        if kernel.panel(panel).hidden || kernel.desktop_streaming(panel) {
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
    /// 計測は実行するがプロファイラーパネルは表示しない（ベンチマーク自身の描画が計測を汚染しないようにする）。
    pub hide_profiler: bool,
}

/// フレームループ（メインスレッド）で実行する処理。
pub type Remote = Box<dyn FnOnce(&mut App) + Send>;

/// パネルを描画する GPUI アプリケーション。プラットフォームの選択は描画ホスト（Subsystems の rendering）に委ねる。
pub fn application() -> gpui::Application {
    kernel::rendering::gpui::application()
}

/// メインスレッドを占有する。GPUI のイベントループがランタイムのフレームループも駆動する。
/// どのランタイム（OpenVR / OpenXR / novr）でも同一の経路を通る（周期は `poll` が VSync まで待機して生成する）。
/// 終了シグナルの登録と、終了時のクリーンアップは呼び出し側（カーネルの起動とアプリ層）が担う（[`Kernel::quit_requested`]）。
/// アプリの動作は `shell`、パネルに載せる画面は `panels` で受け取る。基盤はどの画面かを関知しない。
/// `profiler` を指定すると起動時から計測を開始し（`PanelControl::profiling`）、段階ごとの所要時間をプロファイラーパネルにグラフ表示する。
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
        // コンポーネントのトランジションを有効化する（`testkit` では設定しない）。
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
            // 描画した画像をリードバックせずに渡す GPU。渡せなければ（描画する GPU がランタイムと異なるなど）、以後はリードバックして送信する。
            let mut adapter = kernel.shared_adapter();
            // ホバーのみの Move を受け取ったが、まだ再描画していないパネル。
            let mut hover_pending = std::collections::HashSet::new();
            // 描画してリードバックを発行したが、まだ結果を受け取っていないパネル。
            let mut collecting = std::collections::HashSet::new();
            // リードバックを発行して、まだ受け取っていない画像が何枚目に描き始めた画像か（[`PanelState::received`] をカウントする）。
            // GPUI は前に発行したリードバックを次の描画か `collect` で返す。前のものがなければ、開いた直後と大きさを変えた
            // 直後はいま描画した画像を返し、それ以外は発行だけして何も返さない。
            let mut pending = HashMap::new();
            // リードバックに失敗し、残ったかもしれないリードバックをまだ破棄していないパネル。失敗した反復では待たず（後続の
            // パネルを止めない）、次に描画する前か、描画しない反復で受け取って破棄する。
            let mut discarding = std::collections::HashSet::new();
            // リードバックの失敗が続いているパネル。続けて失敗する間は、毎フレームではなく通常の間隔で再描画する。
            let mut failing = HashSet::new();
            let mut render_sizes = HashMap::new();
            let mut draw_budget = DrawBudget::default();
            let limit = kernel
                .max_overlays()
                .map_or(MAX_PANELS, |m| m.min(MAX_PANELS));
            // ドラッグ中の手と、ドラッグの見た目を描画するパネル。
            let mut drag: Option<(Hand, PanelId)> = None;
            // VR では `poll` がブロックして周期を生成する。待機前に一度 GPUI へ制御を返す。
            // 0だとこのループが即座に再スケジュールされ、後続の GPUI タスクが実行されない。
            // 途中で開いたパネルのリサイズ（`SetWindowPos` はタスクで実行される）が反映されず、1x1 のまま表示されなかった。
            // `poll` は次の VSync までの残り時間を待機するため、ここで 1ms 譲っても周期に影響しない。
            let wait = Duration::from_millis(1);
            loop {
                let begin = Instant::now();
                // GPUI のタイマーは Windows では粗い（1ms を要求しても6〜12ms 掛かり、フレームレートが 60fps 台で頭打ちになる）。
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
                cx.update(|cx| sync_held(&bridges, cx));
                // アニメーションの再描画間隔は、ランタイムの待機（VSync）が明けたこの時刻からカウントする。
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
                // wait = ランタイムの待機時間（VR は VSync、novr はエミュレーターの周期）。オーバーレイ層と合成は別途計測する。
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
                // アイドル状態のパネルの再描画は1フレームに1枚まで（同一フレームに重なるとリードバックの待機が積み上がる）。
                let mut idle_slot = true;
                draw_budget.begin(
                    kernel.display_interval(),
                    timing.overlay + timing.compositor,
                    |p| {
                        !kernel.panel(p).closed
                            && kernel.panel_frame_due(p)
                            && !kernel.desktop_showing(p)
                    },
                );
                for panel in slots.open.iter().copied() {
                    draw_budget.enter(panel);
                    let window = slots.window(panel);
                    let inputs = inputs.remove(&panel).unwrap_or_default();
                    if kernel.panel(panel).closed {
                        cx.update(|cx| {
                            sync_panel(&mut kernel, panel, cx);
                            let _ = cx.update_window(window, |_, window, _| window.remove_window());
                        });
                        continue;
                    }
                    // 復元したオーバーレイが共有テクスチャーの画像を拒否した。再描画し、リードバックした画像を送信する。
                    if kernel.shared_refused(panel) {
                        if adapter.is_some() {
                            stop_sharing(&mut adapter, &"a restored overlay refused the picture");
                        }
                        slots.drawn[panel] = None;
                    }
                    // 描画とリードバック（GPU 完了待ちを含む）は高コストのため、入力・状態の変化があった場合と、
                    // 前回描画から `idle[panel]` 経過した場合（1フレームに1枚）のみ実行する。
                    // 非表示パネル（他パネルに遮蔽・視野外）はアイドル時に再描画しない（カリング）。
                    let visible = kernel.panel_seen(panel);
                    if visible && !slots.seen[panel] {
                        slots.drawn[panel] = None;
                    }
                    slots.seen[panel] = visible;
                    // ボタン非押下の Move のみの場合、変化し得るのはホバーの見た目のみ（カーソルは別パネルで毎フレーム移動する）。
                    // 再描画を `HOVER_REDRAW` ごとに間引き、間引いた分は後続フレームで描画する（リードバックはゲーム中1回数 ms 掛かる）。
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
                    // ホバー移動のためだけに描画するフレーム。配送しても再描画要求がなければ（同じボタン内で手ブレした
                    // だけなど）、描画しない（キーボードを指したまま毎フレーム全体を再描画していた）。
                    let hover_forced = hover_due
                        && (inputs.is_empty() || hover_only)
                        && slots.drawn[panel].is_some();
                    if forced {
                        hover_pending.remove(&panel);
                    }
                    // 遠距離（LOD1 以上）のパネルはフレームを間引いて描画する。
                    let due = kernel.panel_frame_due(panel);
                    // ミラーリング中のパネルは GPUI で描画せず描画時刻が進まないため、1枚の枠を毎フレーム消費させない。
                    // 間隔が来たパネル（リードバックに失敗し続けるパネルの再試行と、他のパネルの状態が変わったときの再描画）。
                    // 1フレームに1枚まで。
                    let idle_ready = visible
                        && !kernel.desktop_showing(panel)
                        && due
                        && slots.drawn[panel].is_some_and(|t| t.elapsed() >= slots.idle[panel]);
                    let idle_due = !forced && idle_ready && idle_slot;
                    idle_slot &= !idle_due;
                    let mut redraw = forced || idle_due;
                    let mut changed = false;
                    let mut asked = false;
                    let mut others = false;
                    // 返った画像が何枚目に描き始めた画像か。
                    let mut from = None;
                    // 発行したリードバックを受け取れなかったか。
                    let mut lost = false;
                    // 要求された再描画を、このフレームでは描画せずに後へ回したか。
                    let mut deferred = false;
                    // 操作しているパネル（指している、入力が届いた）、カーソルなどのポインター、ドラッグの見た目は、再描画の上限
                    // （`DrawBudget`）によらず描画する。
                    let urgent = !inputs.is_empty()
                        || kernel.panel(panel).pointer.is_some()
                        || drag.is_some_and(|(_, p)| p == panel);
                    let before_panel = stages.panels();
                    let mut drew = false;
                    let Ok(frame) = cx.update_window(window, |_, window, cx| {
                        let t = Instant::now();
                        for (hand, input) in inputs {
                            dispatch_input(panel, hand, input, window, cx);
                        }
                        // 通常間隔の再描画（リードバックの再試行を含む）の期限が来ていれば、ホバー用のフレームを
                        // そのまま描画する（アイドルの枠の空きは問わない。他のパネルに枠を取られて再試行が遅れないように）。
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
                            // 復元前の画像は、次の描画や回収で返ってきても送信しない。
                            pending.remove(&panel);
                            if collecting.remove(&panel) {
                                discarding.insert(panel);
                            }
                            slots.drawn[panel] = None;
                            redraw = true;
                        }
                        self::shell(cx).after_sync(panel, window, cx);
                        // パネル固有の状態（`control::shared_change`）の変更のたびに他パネルまで再描画させない。
                        let status = kernel.status(panel);
                        others = changed
                            && before.is_none_or(|b| crate::control::shared_change(&b, &status));
                        // コンポーネントのアニメーションは要求した時刻に、アプリが指定する間（テーマの切り替え中など）は毎フレーム
                        // 再描画する。
                        // コンポーネントの要求で描画するときは、要求したビューだけを描画直前に通知する（`Motion::drawing`）。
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
                        // ビューの `cx.notify()` や `refresh` は、ウィンドウを「再描画が必要」にする。それを見て描画する
                        // （タイマーや非同期の結果で更新したビューが、`ui::notify` を呼ばなくても反映される）。
                        // GPUI が自身のフレーム（`request_animation_frame` のコールバック）で描画した画像は、そのフレームで
                        // 「再描画が必要」が消えるため、リードバックされていなければ再描画して届ける（`take_unread`）。
                        redraw |= visible && (window.is_dirty() || take_unread(window));
                        if visible
                            && (transitioning
                                || cx
                                    .try_global::<PanelControl>()
                                    .and_then(|c| c.panels.get(&panel))
                                    .is_some_and(|s| s.live))
                        {
                            // ビューが描画ごとに変化する。GPUI が再描画するよう無効化する。アプリが全体を再描画する間（テーマの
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
                        // ミラーリング画像はカーネルが直接転送する。GPUI の描画・リードバックで毎フレーム GPU を待機しない。
                        // ミラーリング停止後も最後の画像を表示し続けている間は、画面の描画（「閉じました」など）を送らない。
                        if kernel.desktop_showing(panel) {
                            return None;
                        }
                        // 間引かれたフレームと、再描画の上限に収まらないフレームでは描画しない。次に描画可能なフレームで必ず描画する。
                        let asked = redraw;
                        redraw = due
                            && draw_budget.allows(
                                panel,
                                asked,
                                urgent || status.pointed,
                                stages.panels(),
                            );
                        deferred = asked && !redraw;
                        if redraw {
                            drew = true;
                            let t = Instant::now();
                            if discarding.remove(&panel) {
                                collect(window);
                            }
                            if cx.has_global::<Motion>() {
                                let views = cx
                                    .global_mut::<Motion>()
                                    .drawing(window.window_handle().window_id());
                                // 再描画を要求したビュー（とその祖先）だけを再構築し、ほかのキャッシュ済みビューは再利用する。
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
                            if let Some(adapter) = adapter {
                                from = drawn;
                                let picture = share(window, adapter);
                                stages.draw += scene - t;
                                stages.render += scene.elapsed();
                                return Some(picture.map(|p| Some(Picture::Shared(p.into()))));
                            }
                            let previous = pending.remove(&panel);
                            // リードバックは GPU 完了を待たず1フレーム遅れで返す。描画結果は次のフレームで受け取る。
                            // 前の結果を受け取り済みなら、この描画で返る画像はない（`None`）。
                            let frame = read_back(window);
                            if frame.is_err() {
                                // 失敗では、前のリードバックが残ったか、いまの描画のリードバックがエンキューされたかが分からない。
                                // 残ったリードバックは後で受け取って破棄し、次に届く画像と描画の番号をずらさない。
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
                            Some(frame.map(|f| f.map(Picture::Read)))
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
                            // 発行したリードバックを受け取れなかった（GPU の待機やコピーの失敗）。失敗として再描画する。
                            lost = frame.is_none() && from.is_some();
                            frame.map(|f| Ok(Some(Picture::Read(f))))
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
                        // 閉じたパネルの最終描画（1枚約 2MB）を解放する。
                        slots.last[panel] = None;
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
                                f.size() != ((res.0 >> lod).max(1), (res.1 >> lod).max(1))
                            }) =>
                        {
                            slots.drawn[panel] = None;
                        }
                        // ピクセルが変化した場合のみ送出する（GPU 書き込みと完了待ちを省略する）。
                        // 返る画像がない描画は、直前の画像から変わっていないとみなす（結果は次のフレームで判定する）。
                        Some(Ok(f)) => {
                            // 画像を受け取るまでは、失敗が続いているとみなす（発行だけの描画や回収の失敗では解かない）。
                            if f.is_some() {
                                failing.remove(&panel);
                            }
                            slots.drawn[panel] = Some(Instant::now());
                            let mut arrived = f.is_some();
                            // 共有テクスチャーの画像は CPU から比較できない。GPU 上でコピーするだけなので、同じでも送信する。
                            let same = match &f {
                                Some(Picture::Read(f)) => slots.last[panel].as_ref() == Some(f),
                                Some(Picture::Shared(_)) => false,
                                None => true,
                            };
                            // 次に描画するのは、描画理由があったときだけ。リードバックの失敗が続くパネルは、画像が届くまで間隔を置いて
                            // 再描画する（`retry`）。
                            if !failing.contains(&panel) {
                                slots.idle[panel] = IDLE_NEVER;
                            }
                            // 復元後の画像は、前と同じでも待機を解くために送信する。
                            if let Some(f) = f.filter(|_| !same || kernel.panel_awaiting(panel)) {
                                let t = Instant::now();
                                match f {
                                    Picture::Read(f) => {
                                        kernel.submit(panel, f.width, f.height, &f.rgba);
                                        slots.last[panel] = Some(f);
                                    }
                                    Picture::Shared(image) => {
                                        if let Err(e) = kernel.submit_shared(panel, image) {
                                            stop_sharing(&mut adapter, &e);
                                            slots.drawn[panel] = None;
                                            arrived = false;
                                        }
                                    }
                                }
                                stages.upload += t.elapsed();
                            }
                            // 大きさの合う画像が届いた。リードバックに失敗した画像や、ランタイムが拒否した画像があっても、後の画像が届けば
                            // カウントが進む。
                            if let Some(from) = from.filter(|_| arrived) {
                                cx.update(|cx| {
                                    if let Some(state) =
                                        cx.default_global::<PanelControl>().panels.get_mut(&panel)
                                    {
                                        state.received = state.received.max(from);
                                    }
                                });
                            }
                        }
                        Some(Err(e)) if adapter.is_some() => {
                            stop_sharing(&mut adapter, &e);
                            slots.drawn[panel] = None;
                        }
                        Some(Err(e)) => {
                            // 失敗した描画の画像は破棄したため、次のフレームで再描画して最新の画像を表示する（時刻の更新まで
                            // 再描画しないパネルでも、古い画像を残さない）。続けて失敗する間は、通常の間隔に任せる。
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
                    // 後へ回した再描画は、前に描画した画像の受け取りやその失敗で上の時刻が進んでも、次のフレームで改めて要求する。
                    if deferred {
                        slots.drawn[panel] = None;
                    }
                    if drew {
                        draw_budget.drew(panel, stages.panels() - before_panel);
                    }
                }
                // 閉じたウィンドウへの再描画の要求は、描画せずに閉じた分も破棄する（以後描画しないため、残すと溜まる）。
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
                draw_budget.retain(|p| !kernel.panel(p).closed);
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

/// 描画した1枚の画像。
enum Picture {
    /// リードバックしたピクセル。
    Read(Frame),
    /// GPU 上にあるままの画像。
    Shared(Arc<ExternalImage>),
}

impl Picture {
    fn size(&self) -> (u32, u32) {
        match self {
            Self::Read(f) => (f.width, f.height),
            Self::Shared(image) => (image.width(), image.height()),
        }
    }
}

/// 描画した画像をリードバックせずに渡すのをやめる（[`share`] か [`Kernel::submit_shared`] が失敗した）。
fn stop_sharing(adapter: &mut Option<kernel::vr::GpuId>, error: &dyn std::fmt::Display) {
    logger::warn!("panels are read back from the GPU", error = error);
    *adapter = None;
}

/// リードバックに失敗した `panel` を再描画する。最初の失敗は次のフレームで、続く失敗は `IDLE_REDRAW` から `RETRY_MAX` の間隔で。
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
        idle[panel] = idle[panel].clamp(IDLE_REDRAW, RETRY_MAX);
    }
}

/// 状態は任意のパネルに表示されうるため、`panel` の状態が変わったら他パネルも再描画する（1フレームに1枚ずつ）。
/// リードバックの失敗が続くパネル（`failing`）は、再試行の間隔（`retry`）を保つため再描画を早めない。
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
            *t = t.checked_sub(RETRY_MAX).unwrap_or(*t);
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

/// フレームループがパネルごとに保持する状態。`windows` 以外の添字は `PanelId`（カーネルが開いた順に0から割り当てる）。
/// カーネルが自分で開くパネル（ミラーリング中のウィンドウのメニュー）にはウィンドウがないため、その `PanelId` は欠番になる。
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
    /// リードバックを破棄した最後の復元の時刻。
    reveal_started: Vec<Option<Instant>>,
    /// 描画理由がなくても再描画する間隔。通常は `IDLE_NEVER`（描画しない）。リードバックの失敗が続くパネルの再試行と、他のパネルの
    /// 状態が変わったときの再描画（0）だけが、この間隔で1フレームに1枚描画する。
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
        self.idle.resize(n, IDLE_NEVER);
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

/// 終了する。プロファイル実行中であれば集計をログに出力する。コピーで持ち続けたクリップボードは、終了後も貼り付け
/// られるよう、先に解放する（`desktop::release_clipboard`）。
pub(crate) fn quit(cx: &mut App) {
    log_summary(cx);
    kernel::desktop::release_clipboard();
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
