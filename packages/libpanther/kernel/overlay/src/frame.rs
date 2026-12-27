//! 1フレームの進行（[`Overlay::tick`]）と、ランタイムへの転送・表示アニメーション・暗転の配置。

use super::*;

/// 暗転の幕は黒い正方形で、毎 tick 頭の正面のこの距離（m）に再配置する。描画順だけでなく奥行きでもパネルより奥にする
/// （SteamVR は頭に相対配置したオーバーレイを描画順に関係なく手前に合成し、パネルが幕の向こうで消えた）。
// ponytail: 固定の距離。これより遠いパネルは幕の手前に出ない。
const VEIL_DISTANCE: f32 = 50.0;
/// 幕の一辺（m）。正面から `atan(2500 / 50)` ≈ 89° まで覆う。
const VEIL_SIZE: f32 = 5000.0;

/// 1 tick の経過の下限・上限（秒）。テストのように連続 tick しても1フレーム分は進め、停止後に飛ばない。
pub(crate) const TICK_MIN: f32 = 1.0 / 120.0;

pub(crate) const TICK_MAX: f32 = 1.0 / 30.0;

/// スティックのスクロール量の基準の周期（Hz）。スティックを倒しきると、この回数の行を1秒間に送る。
const SCROLL_RATE: f32 = 90.0;

/// 再表示したパネルが新しい画像を待つ上限。リードバック失敗が続くなどで届かなくても消えたままにせず、手元の画像で表示する。
pub(crate) const REVEAL_WAIT: std::time::Duration = std::time::Duration::from_millis(100);

/// この tick で送るスティックのスクロール量の倍率。tick の回数によらず、1秒間の量を同じにする。`elapsed` が
/// `None`（最初の tick と、実時間で進まないランタイム）なら基準の1フレーム分。上限は、停止後に大きく飛ばない
/// ための [`TICK_MAX`]（30 fps を下回る間は遅くなる）。下限は設けない（[`TICK_MIN`] を使うと、120 Hz を超える画面で
/// 速くなる）。
fn scroll_scale(elapsed: Option<f32>) -> f32 {
    elapsed.map_or(1.0, |s| s.min(TICK_MAX) * SCROLL_RATE)
}

/// RGBA のピクセルのバイト数が画像サイズと一致しなければ panic する。閉じたパネルへの送信でも検査する。
fn assert_rgba_len(width: u32, height: u32, len: usize) {
    assert_eq!(
        len,
        width as usize * height as usize * 4,
        "invalid RGBA buffer size"
    );
}

impl Overlay {
    /// `panel` の描画済み UI フレームを VR ランタイムへ転送する。
    /// テクスチャーの大きさは `resolution`（交差判定用の論理ピクセル）と独立してよい。
    /// HiDPI では UI が `resolution × 拡大率` で描かれるため。
    pub fn submit(
        &mut self,
        vr: &mut dyn VrBackend,
        panel: PanelId,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        assert_rgba_len(width, height, rgba.len());
        self.set_streamed(panel, false);
        // RGBA の送信は失敗を返さない（バックエンドがログに記録する）。
        let _ = self.submit_with(vr, panel, |surface| surface.store(width, height, rgba));
    }

    /// [`Self::submit`] の、ピクセルデータを複製せずに受け取る版（ミラーリング映像）。
    pub fn submit_owned(
        &mut self,
        vr: &mut dyn VrBackend,
        panel: PanelId,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) {
        assert_rgba_len(width, height, rgba.len());
        self.set_streamed(panel, true);
        let _ = self.submit_with(vr, panel, |surface| {
            surface.store_owned(width, height, rgba)
        });
    }

    /// 外部の画像（ミラーリング映像か、`streamed` が `false` なら UI の描画）を、CPU を介さずランタイムの GPU へ取り込ませる
    /// （[`Self::submit`] と同じ扱い）。取り込めなければエラーを返し、呼び出し側は RGBA の画像を送る。
    pub fn submit_external(
        &mut self,
        vr: &mut dyn VrBackend,
        panel: PanelId,
        image: Arc<vr::ExternalImage>,
        streamed: bool,
    ) -> Result<(), VrError> {
        // 明るさは送る画像に合わせる（ミラーリング映像を除外する設定）ので、送信前にミラーリング画像とみなす。失敗したら戻す。
        let was = self.panels[panel].streamed;
        self.set_streamed(panel, streamed);
        let sent = self.submit_with(vr, panel, |s| s.store_external(image));
        if sent.is_err() {
            // 送信前に掛けた明るさ（ミラーリング画像とみなした倍率）を、前の画像の倍率に戻して再適用する。
            self.set_streamed(panel, was);
            Self::present(vr, &mut self.panels[panel], false);
        }
        sent
    }

    /// 最後の画像がミラーリングから届いたかを記録し、それに合わせた明るさの倍率にする（送信時に掛かる）。
    fn set_streamed(&mut self, panel: PanelId, streamed: bool) {
        let shade = self.shade(streamed);
        let p = &mut self.panels[panel];
        p.streamed = streamed;
        p.shade = shade;
    }

    /// `store` で描画先に画像を持たせて送る。
    fn submit_with(
        &mut self,
        vr: &mut dyn VrBackend,
        panel: PanelId,
        store: impl FnOnce(&mut Surface),
    ) -> Result<(), VrError> {
        let p = &mut self.panels[panel];
        if p.closed {
            return Ok(());
        }
        // ナビゲーションバーは持ち主の出入りに乗る（place_nav_bars）。
        let entering = !p.surface.has_texture() && p.animates() && p.nav_bar_of.is_none();
        // 隠したまま最初の描画が届いたら、出し直すまで見せない。
        if !p.surface.has_texture() && p.hidden {
            p.opacity = 0.0;
        }
        if entering {
            p.opacity = 0.0;
        }
        store(&mut p.surface);
        p.drawn_width = None;
        let sent = Self::try_present(vr, p, true);
        if entering && !p.hidden {
            // 初回の GPU 転送が終わってから時計を始める。
            self.animations.insert(
                panel,
                (Animation::new(0.0, 1.0, self.style.enter), Instant::now()),
            );
        }
        if sent.is_ok() && self.panels[panel].awaiting.is_some() {
            self.reveal(vr, panel);
        }
        sent
    }

    /// 画像を待っていた（[`Panel::awaiting`]）パネルを表示する。
    fn reveal(&mut self, vr: &mut dyn VrBackend, id: PanelId) {
        let p = &mut self.panels[id];
        p.awaiting = None;
        if p.animates() {
            let tween = Animation::new(0.0, 1.0, self.style.enter);
            self.animations.insert(id, (tween, Instant::now()));
        } else {
            p.opacity = 1.0;
            Self::present(vr, p, false);
        }
    }

    pub(crate) fn present(vr: &mut dyn VrBackend, p: &mut Panel, upload: bool) {
        if let Err(error) = Self::try_present(vr, p, upload) {
            logger::warn!("cannot import a desktop image", error = error);
        }
    }

    fn try_present(vr: &mut dyn VrBackend, p: &mut Panel, upload: bool) -> Result<(), VrError> {
        if p.surface.released() {
            return Ok(());
        }
        if p.pointer.is_none() {
            p.surface.set_width(vr, p.overlay_width());
        }
        if p.closed && p.opacity == 0.0 {
            p.surface.release(vr);
            Ok(())
        } else {
            p.surface.try_present(
                vr,
                p.opacity * p.awake * (1.0 - p.stand_in) * p.view.map_or(1.0, |v| v.opacity),
                // 暗転（子が開いている間など）と UI の明るさを重ねる。どちらも色を黒へ寄せるだけで、透明度は変えない。
                1.0 - (1.0 - p.dim) * p.shade,
                upload,
            )
        }
    }

    pub(crate) fn animate(&mut self, vr: &mut dyn VrBackend, now: Instant) {
        self.animations.retain(|id, (tween, last)| {
            let v = tween.advance((now - *last).as_secs_f32());
            *last = now;
            let p = &mut self.panels[*id];
            p.opacity = v;
            Self::present(vr, p, false);
            !tween.is_done()
        });
        self.zooms.retain(|id, (from, tween, last)| {
            let v = tween.advance((now - *last).as_secs_f32());
            *last = now;
            let p = &mut self.panels[*id];
            p.zoom = *from + (1.0 - *from) * v;
            Self::present(vr, p, false);
            !tween.is_done()
        });
        self.dims.retain(|id, (tween, last)| {
            let v = tween.advance((now - *last).as_secs_f32());
            *last = now;
            let p = &mut self.panels[*id];
            p.dim = v;
            Self::present(vr, p, false);
            !tween.is_done()
        });
    }

    /// 1フレームの処理。ランタイムの待ち（`poll`）は呼ぶ側が行う（別々に計測するため）。
    pub fn tick_frame(&mut self, vr: &mut dyn VrBackend, frame: Frame) -> Vec<UiEvent> {
        let now = Instant::now();
        let overdue: Vec<PanelId> = self
            .present
            .iter()
            .copied()
            .filter(|&id| {
                self.panels[id]
                    .awaiting
                    .is_some_and(|since| now - since >= REVEAL_WAIT)
            })
            .collect();
        for id in overdue {
            self.reveal(vr, id);
        }
        self.animate(vr, now);
        self.present
            .retain(|&id| !self.panels[id].surface.released());
        let elapsed = self.last_tick.map(|t| (now - t).as_secs_f32());
        self.dt = elapsed.unwrap_or(TICK_MIN).clamp(TICK_MIN, TICK_MAX);
        self.scroll_scale = scroll_scale(elapsed.filter(|_| vr.realtime()));
        self.last_tick = Some(now);
        self.quit = frame.quit;
        self.hmd = frame.hmd;
        self.steadied = frame.stabilize_pointer && self.pointer_smoothing() > 0.0;
        self.trackers = frame.trackers.iter().map(|(id, _)| id.clone()).collect();
        self.skeletons.clone_from(&frame.hands);
        self.controllers.clone_from(&frame.controllers);
        // グラブ中のパネルは手に従う（離したフレームで `update_hand` がオフセットを付け直す）。
        // アタッチ先が見失われたフレームは最後の姿勢のまま。
        let mut dragged: Vec<PanelId> = self
            .hands
            .values()
            .filter_map(|h| h.dragging)
            .map(|d| d.0)
            .collect();
        // 子をグラブして親を連れていくときは、親も手に従う。ジェスチャーが配置先を決めているパネルは親を連れていかない。
        let steered = self.steered();
        for d in dragged.clone() {
            if steered.contains(&d) {
                continue;
            }
            dragged.extend(carried(&self.panels, d));
        }
        let dt = self.dt;
        for &id in &self.present {
            let p = &mut self.panels[id];
            p.follow = None;
            // 子はアタッチ先ではなく親に追従する（下の `settle_family`）。
            if dragged.contains(&id) || p.parent.is_some() || p.nav_bar_of.is_some() {
                continue;
            }
            // 頭に緩く追従するパネルは、アタッチではなく頭の向きと位置から配置する（ランタイムには任せず毎 tick 配置する）。
            if let Some(lazy) = p.lazy_follow.as_mut() {
                p.pose = lazy.step(&frame.hmd, dt);
                continue;
            }
            // 骨格で操作している手も、ランタイムがその手のデバイスを追っていれば相対配置を任せる（`Frame::pose` も同じ姿勢）。
            // 無ければ `set_overlay_pose_relative` が断るので、骨格から求めた姿勢で置く。
            p.follow = p.attached.clone();
            if let Some(pose) = p
                .attached
                .as_ref()
                .and_then(|(d, o)| Some(frame.pose(d)? * *o))
            {
                p.pose = pose;
            }
        }
        let mut events = Vec::new();
        for h in self.hands.values_mut() {
            h.ray = None;
        }
        // 差し込まれた操作は、手ごとの入力より先に決める（両手を使う間、その手ではパネルを操作しない）。
        self.hands_held = false;
        if self.isolation.is_some() {
            // 表示を限っている間は、差し込まれた操作も両手の操作も止める（Overlay::set_isolation）。
            self.refresh_isolation(vr);
            self.hold_hands();
        } else {
            self.each_gesture(|g, overlay| g.input(overlay, &frame));
        }
        events.append(&mut self.left);
        // パネルを掴んでいる間に握りの入力が届かなくなった手は、放したのではないので、見失った手と同じく扱う
        // （パネルはその場に残り、また届いたときに握っていれば掴み続ける）。
        let hands = &self.hands;
        let (seen, lost): (Vec<_>, Vec<_>) = frame.controllers.iter().partition(|c| {
            c.grab_active || !hands.get(&c.hand).is_some_and(HandState::holds_panel)
        });
        for c in seen {
            self.update_hand(c, &frame, &mut events);
            if let Some((id, ..)) = self.hands[&c.hand].dragging
                && self.hands[&c.hand].scaling.is_some()
            {
                let p = &self.panels[id];
                p.surface.set_width(vr, p.overlay_width());
            }
        }
        // 見えなくなった手（電源が切れた・novr のマウスが画面の外へ出た）は、指していたパネルから離れる。
        for (hand, st) in &mut self.hands {
            if frame.controllers.iter().any(|c| c.hand == *hand)
                && lost.iter().all(|c| c.hand != *hand)
            {
                continue;
            }
            if let Some(panel) = st.hover.take() {
                events.push(UiEvent {
                    panel,
                    hand: *hand,
                    event: PointerEvent::Leave,
                });
            }
            st.select = false;
        }
        for id in std::mem::take(&mut self.dismissed) {
            self.close(vr, id);
        }
        self.settle_family(vr, &dragged, &steered);
        self.glide(&dragged, now);
        // 離したパネルを操作が動かすのは次の tick から（この tick はまだ掴んでいた扱いで、動きを止めてしまう）。
        for (hand, id) in std::mem::take(&mut self.released) {
            self.each_gesture(|g, overlay| g.released(overlay, vr, hand, id));
        }
        let mut parents = std::collections::HashSet::new();
        for &id in &self.present {
            let p = &self.panels[id];
            if !p.closed
                && !p.hidden
                && let Some(parent) = p.parent.filter(Parent::blocks)
            {
                parents.insert(parent.panel);
            }
        }
        let now = Instant::now();
        for &id in &self.present {
            let p = &mut self.panels[id];
            if p.closed {
                continue;
            }
            let parent = parents.contains(&p.nav_bar_of.unwrap_or(id)) || p.dimmed;
            let to = if parent { self.style.dim } else { 0.0 };
            // ナビゲーションバーの暗さは持ち主を写す（place_nav_bars）。
            if p.dim_to == to || p.nav_bar_of.is_some() {
                continue;
            }
            p.dim_to = to;
            if p.animates() && !p.closed {
                // 戻るときも ease-out: 終わり際に急に明るくなると、子が消える瞬間と重なってちらつく。
                let tween = Animation::new(
                    p.dim,
                    to,
                    if parent {
                        self.style.enter
                    } else {
                        self.style.restore
                    },
                );
                self.dims.insert(id, (tween, now));
            } else {
                self.dims.remove(&id);
                p.dim = to;
                Self::present(vr, p, false);
            }
        }
        // バーは持ち主の見せ方（`View::bar`）に従うので、先に決めさせる（後だと1フレーム遅れる）。
        self.each_gesture(|g, overlay| g.view(overlay, vr, now));
        self.place_nav_bars(vr, now);
        self.place_layers(vr, &dragged);
        self.place_pointers(vr);
        self.place_stand_ins(vr, now);
        self.place_corners(vr, now);
        self.each_gesture(|g, overlay| g.place(overlay, vr, now));
        self.follow_roots();
        for &id in &self.present {
            // 見せ方（View）が決まっていないもののうち、ナビゲーションバーとポップオーバーは、持ち主の見せ方に合わせて
            // 同じだけずらす。
            let q = &self.panels[id];
            let owner = q
                .nav_bar_of
                .or(q.parent.filter(Parent::popover).map(|p| p.panel));
            let inherited = owner.and_then(|o| self.panels[o].view).map(|view| {
                let pose = view
                    .pose
                    .filter(|_| q.nav_bar_of.is_none())
                    .map(|f| f * q.offset);
                (pose, view.shift)
            });
            let p = &mut self.panels[id];
            match p.view.map(|v| (v.pose, v.shift)).or(inherited) {
                // 見せ方を変えている間は、ランタイムの追従に任せず、見せる姿勢に置く。
                Some((pose, shift)) => {
                    let mut pose = pose.unwrap_or(p.pose);
                    pose.position += shift;
                    p.surface.place(vr, pose, None);
                }
                None => p.surface.place(vr, p.pose, p.follow.as_ref()),
            }
        }
        self.place_veil(vr, now);
        events
    }

    /// 暗転を求めるパネルが出ている間だけ幕を出し、頭の正面に置く。
    fn place_veil(&mut self, vr: &mut dyn VrBackend, now: Instant) {
        // パネルのフェードインと一緒に暗くするので、最初の描画が届くまで待つ。
        let on = self.present.iter().any(|&id| {
            let p = &self.panels[id];
            p.veil && !p.closed && !p.hidden && p.surface.has_texture()
        });
        // 暗転中に濃さを変更した場合も（設定画面のスライダーなど）、同じフェードで新しい濃さへ遷移させる。
        let to = if on { self.veil_opacity() } else { 0.0 };
        // 暗転中（ダッシュボード表示中）は、ゲームへの入力を両手とも常に遮断する。それ以外では、レーザーが
        // パネルを指している・グラブしている手だけを遮断する（設定で透過可能）。
        let blocks = |hand| {
            on || (!self.pass_input && self.hands.get(&hand).is_some_and(|h| h.ray.is_some()))
        };
        let block = (blocks(Hand::Left), blocks(Hand::Right));
        let still = self.reduced_motion;
        let v = &mut self.veil;
        if v.blocked != block {
            v.blocked = block;
            vr.block_app_input(block.0, block.1);
        }
        if v.to != to {
            v.to = to;
            if on && v.surface.is_none() {
                let key = format!("{}.veil", os::app().id);
                match Surface::new(vr, &key, VEIL_SIZE, self.hmd) {
                    Ok(mut s) => {
                        s.set_sort(vr, VEIL_SORT);
                        s.store(1, 1, &[0, 0, 0, 255]);
                        s.present(vr, 0.0, 0.0, true);
                        v.surface = Some(s);
                    }
                    Err(e) => logger::warn!("暗転の幕を作れない", error = ?e),
                }
            }
            let motion = if on {
                self.style.enter
            } else {
                self.style.exit
            };
            v.fade = Some((Animation::new(v.opacity, to, motion), now));
        }
        // 動きを止めているときは、フェードせずに遷移先の濃さにする（途中で止めた場合も、その場で終わらせる）。
        // 濃さが変わったこの tick だけ、幕へ送る。
        let mut changed = still && v.fade.take().is_some();
        if changed {
            v.opacity = v.to;
        }
        let Some(surface) = &mut v.surface else {
            return;
        };
        if let Some((tween, last)) = &mut v.fade {
            v.opacity = tween.advance((now - *last).as_secs_f32());
            *last = now;
            if tween.is_done() {
                v.fade = None;
            }
            changed = true;
        }
        if changed {
            surface.show(vr, v.opacity > 0.0, None, VEIL_SIZE);
            surface.present(vr, v.opacity, 0.0, false);
        }
        if v.opacity > 0.0 {
            let offset = Pose::new(Vec3::new(0.0, 0.0, -VEIL_DISTANCE), Quat::IDENTITY);
            surface.place(vr, self.hmd * offset, None);
        }
    }
}

#[cfg(test)]
mod tests;
