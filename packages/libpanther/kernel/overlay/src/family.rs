//! 親子関係（ダイアログ・ポップオーバー・ドッキングスロット）とナビゲーションバーの配置。

use super::*;

/// 表示専用の子パネル（[`Parent::hud`]）とナビゲーションバーを親平面からどれだけ手前（m）に配置するか。
/// その上を指したポインター（[`CURSOR_LIFT`]）より奥にする。
const HUD_LIFT: f32 = LIFT_STEP;
/// スロット子をドッキング解除したとき、離脱を明示するために平面の法線方向（頭側）へ移動する距離（m）。
const UNDOCK_PULL: f32 = 0.2;
/// スタック子（[`Parent::stack`]）が変化した配置先へ追従する時定数（秒）。
const STACK_FOLLOW: f32 = 0.12;
/// 持ち主もバーも非ポイント状態になってからナビゲーションバー（縮んだ線）がフェードアウト開始するまでの待機時間。
// ponytail: 固定値。早すぎる・遅すぎればここを調整する。
const NAV_BAR_LINGER: std::time::Duration = std::time::Duration::from_millis(1500);

impl Overlay {
    /// `id` を `parent` の子にする（`None` で独立）。現在位置を保持し以降は親に追従する。アタッチは解除される。
    /// 自分自身・子孫・閉じたパネルは親に指定不可（何もしない）。
    /// ナビゲーションバーには親を付けない。親と持ち主の両方に追従させると、配置と表示状態の決め方が衝突する（何もしない）。
    ///
    /// 表示中の独立パネルをドッキングスロットへ移すとき（ダッシュボードやナビゲーションバーのメニューで呼び戻す）は、
    /// 呼び出し元によらず装着音を鳴らすよう通知する（[`Overlay::take_dock_snaps`]）。非表示・未描画のパネル
    /// （ドッキング中のミラーリングを再表示する、開いた直後のパネルをドッキングする）は視覚的に移動しないため通知しない。
    pub fn set_parent(&mut self, vr: &mut dyn VrBackend, id: PanelId, parent: Option<Parent>) {
        self.reparent(vr, id, parent, true);
    }

    /// [`Self::set_parent`] の本体。`announce` が `false` なら、独立パネルをドッキングしても装着音を通知しない
    /// （手で吸着させて離したとき。音は吸着時に鳴らしている）。
    pub(crate) fn reparent(
        &mut self,
        vr: &mut dyn VrBackend,
        id: PanelId,
        parent: Option<Parent>,
        announce: bool,
    ) {
        if self.panels.get(id).is_none_or(|p| p.closed) {
            return;
        }
        if parent.is_some() && self.panels[id].nav_bar_of.is_some() {
            return;
        }
        if let Some(p) = parent
            && (self.panels.get(p.panel).is_none_or(|q| q.closed)
                || depends_on(&self.panels, p.panel, id))
        {
            return;
        }
        let at = parent.map(|p| self.panels[p.panel].pose);
        // ドッキング / ドッキング解除時は可視ならトランジションで移動する。どちらも少し行き過ぎてから収束し（[`Style::dock`]）、
        // ドッキング解除時は離脱を示すため手前へ飛び出す。グラブ中は手に追従するため移動しない。
        let held = self.grabbed(id);
        let q = &self.panels[id];
        let (was_slot, to_slot) = (
            q.parent.is_some_and(|p| p.slot.is_some()),
            parent.is_some_and(|p| p.slot.is_some()),
        );
        let motion = if to_slot {
            self.style.dock
        } else {
            self.style.shift
        };
        // 手からドッキングするときは、移動中の見せ方をジェスチャーに任せられる（[`Gesture::jumped`]）。
        let from_hand = q.parent.is_none()
            && q.attached
                .as_ref()
                .is_some_and(|(d, _)| matches!(d, Device::Controller(_)));
        let jump = to_slot && !was_slot && from_hand && !held;
        let snap = announce
            && to_slot
            && q.parent.is_none()
            && !jump
            && !held
            && !q.hidden
            && q.surface.has_texture();
        let to = match (was_slot, to_slot) {
            _ if jump => None,
            _ if held => None,
            (true, false) if parent.is_none() && !q.hidden => Some((
                Some(q.pose * Pose::new(Vec3::Z * UNDOCK_PULL, Quat::IDENTITY)),
                self.style.dock,
            )),
            (false, true) => Some((None, self.style.dock)),
            _ => None,
        };
        if let Some((to, motion)) = to {
            self.glide_to(id, to, motion);
        }
        let rest = self.rest_pose(id);
        let q = &mut self.panels[id];
        // 呼び出しの外で、隠れた親からデタッチされた場合: 呼び出しに従うパネルだけが残らないよう、次の呼び出しまで隠しておく。
        if parent.is_none()
            && q.parent.is_some()
            && q.hidden
            && !q.hidden_self
            && q.follows_summon
            && !self.summoned
        {
            q.stashed = Some(self.summon_head.inverse() * rest);
        }
        q.parent = parent;
        if let Some(at) = at {
            q.attached = None;
            // 姿勢はオフセットを維持したまま残す（次の順位決めまでの交差判定がずれないように）。要望にはオフセット前を使う。
            q.offset = at.inverse() * q.unlifted();
        } else {
            // 独立したら、今の位置がそのまま要望になる。
            q.lift = 0.0;
        }
        // 子は親のいる空間に入る。独立したら、アタッチ（手に持った）状態でなければ等倍の空間に戻る。
        let space = match parent {
            Some(p) => (!p.popover()).then(|| self.panels[p.panel].space),
            None => self.panels[id].attached.is_none().then_some(1.0),
        };
        if let Some(space) = space {
            self.set_space(vr, id, space, motion);
        }
        self.refresh_hidden(vr, id);
        // 付けたばかりの子は、ほかの兄弟より手前に出す。
        layers::raise(&mut self.panels, &mut self.raises, id);
        if snap {
            self.dock_snaps.push((id, true));
        }
        // 見せ方を引き受けたジェスチャーは、着いたように見えるタイミングで自身で通知する（[`Self::snap_dock`]）。
        if jump && !self.jump(id) {
            self.glide_to(id, None, self.style.dock);
            self.dock_snaps.push((id, true));
        }
        self.cover(vr, id);
    }

    /// 親パネルの面の一部に重ねる子（[`Parent::over`]）の領域をその範囲に収め、親の1段手前を要望する（子どうしの前後と奥行きは
    /// [`Overlay::place_layers`] が決める）。
    fn cover(&mut self, vr: &mut dyn VrBackend, id: PanelId) {
        let Some(Parent {
            panel,
            over: Some([x, y, w, h]),
            ..
        }) = self.panels[id].parent
        else {
            return;
        };
        let outer = &self.panels[panel];
        let face = outer.size - Vec2::splat(2.0 * face_margin(outer));
        let offset = Pose::new(
            Vec3::new(
                (x + w / 2.0 - 0.5) * face.x,
                (0.5 - y - h / 2.0) * face.y,
                LIFT_STEP,
            ),
            Quat::IDENTITY,
        );
        let pose = outer.pose * offset;
        let p = &mut self.panels[id];
        // 子の面のピクセル数。ランタイムは幅とピクセルの縦横比で描画するため、比率は変えずに範囲へ収める。
        let res = Vec2::new(p.resolution.0 as f32, p.resolution.1 as f32);
        let margin = if p.capture { 0.0 } else { p.margin };
        let inner = (res - Vec2::splat(2.0 * margin)).max(Vec2::ONE);
        let size = res * (face * Vec2::new(w, h) / inner).min_element();
        (p.offset, p.pose, p.lift) = (offset, pose, 0.0);
        if !p.size.abs_diff_eq(size, 1e-6) {
            p.size = size;
            p.surface.set_width(vr, p.displayed_size().x);
        }
    }

    /// 親子の姿勢を同期する。グラブ中の子は carry なら親を子に合わせ、そうでなければ親との相対位置を再計算する。
    /// その後、非グラブの子を親（浅い順）に合わせる。親がグラブされてもデバイス追従で動いても子はここで追従する。
    // ponytail: 親のリサイズでは子の相対位置を変えない（子はそのサイズのまま）。
    /// ジェスチャーが配置先を決めている子（`steered`。[`Steer`]）は親を連れず、親との位置関係も変更しない。
    pub(crate) fn settle_family(
        &mut self,
        vr: &mut dyn VrBackend,
        dragged: &[PanelId],
        steered: &[PanelId],
    ) {
        for &id in dragged.iter().filter(|id| !steered.contains(id)) {
            let mut cur = id;
            while let Some(Parent {
                panel, carry, slot, ..
            }) = self.panels[cur].parent
            {
                // グラブ中もスロット子のサイズに合わせて親との位置関係を再計算（リサイズしても親が追従する）。
                if let Some(tilt) = slot {
                    self.panels[cur].offset = self.slot_offset(cur, panel, tilt);
                }
                if carry {
                    let (pose, offset) = (self.panels[cur].unlifted(), self.panels[cur].offset);
                    self.panels[panel].pose = pose * offset.inverse();
                } else {
                    self.panels[cur].offset =
                        self.panels[panel].pose.inverse() * self.panels[cur].unlifted();
                    break;
                }
                cur = panel;
            }
        }
        let mut kids: Vec<PanelId> = self
            .present
            .iter()
            .copied()
            .filter(|&i| self.panels[i].parent.is_some() && !dragged.contains(&i))
            .collect();
        kids.sort_by_key(|&i| ancestors(&self.panels, i).len());
        for id in kids {
            if let Some(parent) = self.panels[id].parent {
                if let Some(tilt) = parent.slot {
                    let to = self.slot_offset(id, parent.panel, tilt);
                    let p = &self.panels[id];
                    // スタック子は配置先が出入りしてもジャンプせず追従する。フェードイン完了まではそのまま合わせる
                    // （再表示時に前の位置からスライドしてくるのを防止）。
                    self.panels[id].offset =
                        if parent.stack && p.animates() && !p.hidden && p.opacity >= 1.0 {
                            let k = 1.0 - (-self.dt / STACK_FOLLOW).exp();
                            Pose::new(
                                p.offset.position.lerp(to.position, k),
                                p.offset.orientation.slerp(to.orientation, k),
                            )
                        } else {
                            to
                        };
                } else if parent.hud {
                    // 親のアスペクト比はキャプチャー元に合わせて変わるため、角からの位置を毎 tick 再計算する。
                    let (outer, inner) = (self.panels[parent.panel].size, self.panels[id].size);
                    self.panels[id].offset = Pose::new(
                        Vec3::new(
                            (inner.x - outer.x) / 2.0,
                            (outer.y - inner.y) / 2.0,
                            HUD_LIFT,
                        ),
                        Quat::IDENTITY,
                    );
                } else if parent.over.is_some() {
                    self.cover(vr, id);
                }
                self.panels[id].pose = self.panels[parent.panel].pose * self.panels[id].offset;
            }
        }
    }

    /// 親・持ち主に追従するもの（子・ナビゲーションバー）は、ルートパネルがデバイス追従中（`follow`）なら
    /// 同じデバイスへの相対配置にする。ルートはランタイムが合成直前の姿勢で移動するため、毎 tick の姿勢で配置すると遅延が見える。
    pub(crate) fn follow_roots(&mut self) {
        let follows: Vec<_> = self
            .present
            .iter()
            .filter_map(|&id| {
                let p = &self.panels[id];
                let r = root(&self.panels, id);
                let (device, offset) = self.panels[r].follow.clone().filter(|_| r != id)?;
                let r = &self.panels[r];
                Some((id, (device, offset * r.pose.inverse() * p.pose)))
            })
            .collect();
        for (id, follow) in follows {
            self.panels[id].follow = Some(follow);
        }
    }

    /// スロット子（[`Parent::slot`]）の親から見た姿勢（[`slot_offset_in`]）。
    pub(crate) fn slot_offset(&self, id: PanelId, parent: PanelId, tilt: f32) -> Pose {
        slot_offset_in(&self.panels, &self.present, self.scale(), id, parent, tilt)
    }

    /// 子 `id` の親から見た姿勢を `offset`（等倍のつもりの値）に変え、今の位置から滑らかに移す（[`Style::shift`]）。
    /// 親の無いパネルには何もしない。
    pub fn set_offset(&mut self, id: PanelId, offset: Pose) {
        if self.panels[id].parent.is_none() {
            return;
        }
        self.glide_to(id, None, self.style.shift);
        let scaled = Pose::new(offset.position * self.scale(), offset.orientation);
        self.panels[id].offset = scaled;
    }

    /// `id` を現在位置から `to`（`None` なら毎 tick 算出のドッキング位置）へ `motion` で移動する（[`Glide`]）。非表示ならその場で移動。
    pub(crate) fn glide_to(&mut self, id: PanelId, to: Option<Pose>, motion: Curve) {
        let q = &mut self.panels[id];
        if q.animates() && q.surface.has_texture() && !q.hidden {
            let tween = Animation::new(0.0, 1.0, motion);
            let (from, last) = (q.pose, Instant::now());
            self.glides.insert(
                id,
                Glide {
                    from,
                    to,
                    tween,
                    last,
                },
            );
        } else if let Some(pose) = to {
            q.pose = pose;
        }
    }

    /// 位置トランジションを進行させる（[`Glide`]）。グラブされたら即座に中止する。
    pub(crate) fn glide(&mut self, dragged: &[PanelId], now: Instant) {
        let panels = &mut self.panels;
        self.glides.retain(|&id, g| {
            let p = &mut panels[id];
            if dragged.contains(&id) {
                return false;
            }
            let t = g
                .tween
                .advance(now.saturating_duration_since(g.last).as_secs_f32());
            g.last = now;
            let to = g.to.unwrap_or(p.pose);
            // オーバーシュートする動き（[`Style::dock`]）でも向きはオーバーシュートさせない。
            p.pose = Pose::new(
                g.from.position.lerp(to.position, t),
                g.from.orientation.slerp(to.orientation, t.clamp(0.0, 1.0)),
            );
            !g.tween.is_done()
        });
    }

    /// ナビゲーションバーを持ち主の下端へ配置する。持ち主面の下端（影の余白 [`PanelMetrics::margin`] の内側）の左右中央を
    /// アンカーに、バーの上端の左右中央を合わせる。頭から同じ見かけサイズになるようアンカーまでの距離に比例して拡大する
    /// （固定した持ち主のバーは 1m 先でのサイズ固定。切り替えは [`Style::morph`] で遷移させる）。
    /// 持ち主の表示トランジション（75%〜100%）で縮んだ下端にも追従する。
    /// 持ち主もバーも非ポイント状態で [`NAV_BAR_LINGER`] 経過するとフェードアウトし（[`Style::fade`]）、完了後に
    /// ランタイムのオーバーレイを解放する（[`Surface::park`]。パネル・ビュー・最終画像は保持）。
    /// ポイントされたら再生成して出現する（[`Style::enter`]）。
    pub(crate) fn place_nav_bars(&mut self, vr: &mut dyn VrBackend, now: Instant) {
        for &id in &self.present {
            let Some(owner) = self.panels[id]
                .nav_bar_of
                .filter(|_| !self.panels[id].surface.released())
            else {
                continue;
            };
            let pointed = self.pointed(id) || self.panels[id].stay_awake;
            let o = &self.panels[owner];
            let (opacity, dim) = (o.opacity * o.view.map_or(1.0, |v| v.bar), o.dim);
            let up = o.pose.orientation * Vec3::Y;
            // キャプチャー中のパネルはシャドウマージンなし。マージンありとして内側に配置するとバーが描画に食い込む（`face_margin`）。
            // 角をグラブしてサイズ変更している間は、代替プレートの下端に付ける。
            let k = o.displayed_size().y / o.size.y;
            let height = self.stretched(owner).map_or(o.size.y, |s| s.y) * k;
            let shift = self.stretch_shift(owner).y * k;
            let anchor = o.pose.position + up * (shift - (height / 2.0 - face_margin(o) * k));
            let rotation = o.pose.orientation;
            let eye = self.hmd.position;
            // スロット子（ダッシュボードにドッキングしたパネル）のバーは頭からの距離でサイズ変更しない（1m 先でのサイズ固定。
            // ダッシュボードと一体のコンポーネントとして画面との比率を維持する）。グラブしたまま吸着したパネルも、リリースを待たずドッキング扱い。
            let docked = o.parent.is_some_and(|q| q.docked) || self.steered_to_dock(owner);
            let leaving = o.hidden || o.closed;
            let p = &mut self.panels[id];
            let size = if leaving {
                // 隠れている間は大きさを変えない。出し直すときはその時の拡大の仕方で現れる。
                p.pinned = None;
                p.size
            } else {
                // 固定（1）と距離に比例（0）の補間係数。切り離し・ドッキングでサイズが瞬時に飛ばないように遷移させる。
                // 見えていないバーはその場で切り替える。
                let to = if docked { 1.0 } else { 0.0 };
                let animated = p.animates() && p.surface.has_texture();
                let pinned = p.pinned.get_or_insert(Transition::rest(to));
                pinned.go(to, self.style.morph, now, animated);
                let k = pinned.at(now).0;
                let far = anchor.distance(eye);
                p.nav_bar_size * (far + (1.0 - far) * k)
            };
            let resized = !p.size.abs_diff_eq(size, 1e-4);
            p.size = size;
            // 非ポイント状態が続くとフェードアウトして消える。ポイントされると出現する。
            if pointed {
                p.pointed_at = now;
            }
            let asleep = now.saturating_duration_since(p.pointed_at) >= NAV_BAR_LINGER;
            let to = if asleep { 0.0 } else { 1.0 };
            let woke = p.wake.target() != to && !asleep;
            let motion = if asleep {
                self.style.fade
            } else {
                self.style.enter
            };
            p.wake.go(to, motion, now, p.animates());
            let (awake, _) = p.wake.at(now);
            // 出入りと暗転度は持ち主と同期（バーは close されても持ち主が消えきるまで残存する）。
            let faded = p.opacity != opacity
                || p.dim != dim
                || p.awake != awake
                || (p.closed && opacity == 0.0);
            (p.opacity, p.dim, p.dim_to, p.awake) = (opacity, dim, dim, awake);
            // 上端は持ち主のシャドウマージンと重なる。同一面だと Z ファイティングするため表示専用子と同じ分だけ手前に浮かせる。
            p.pose = Pose::new(
                anchor - up * (size.y * (0.75 + 0.25 * opacity) / 2.0)
                    + rotation * Vec3::Z * HUD_LIFT,
                rotation,
            );
            if woke
                && let Err(e) =
                    p.surface
                        .restore(vr, p.displayed_size().x, p.pose, opacity * awake, dim)
            {
                logger::warn!("ナビバーのオーバーレイを再生成できない", error = ?e, panel = id);
            }
            if (faded && p.surface.has_texture()) || (p.closed && opacity == 0.0) {
                Self::present(vr, p, false);
            } else if resized {
                p.surface.set_width(vr, p.displayed_size().x);
            }
            if asleep && awake == 0.0 {
                p.surface.park(vr);
            }
        }
    }
}

/// 親 `parent` の上端に立てる子 `id`（[`Parent::slot`]）の、親から見た姿勢。子のナビゲーションバーの分を空ける。
/// 子の大きさは等倍の空間（はめる場所がある所）で数える。手に持ったまま掴んで運んでいる画面も、はめた後の中心になる。
/// 隙間は UI スケール `scale` に合わせる。積む子（[`Parent::stack`]）は、ほかに立てた子があればその上端の上に置く。
pub(crate) fn slot_offset_in(
    panels: &[Panel],
    present: &[PanelId],
    scale: f32,
    id: PanelId,
    parent: PanelId,
    tilt: f32,
) -> Pose {
    let rotation = Quat::from_rotation_x(tilt);
    let up = rotation * Vec3::Y;
    let (outer, inner) = (&panels[parent], &panels[id]);
    // ナビゲーションバーは、はまっている間の大きさ（頭からの距離で変わらない）で空ける。外れて動かしている間も
    // はまる所が動かないように（外れたバーは距離で大きさが変わる）。
    let bar = present
        .iter()
        .find(|&&b| panels[b].nav_bar_of == Some(id))
        .map_or(0.0, |&b| panels[b].nav_bar_size.y);
    // 隙間も UI スケールに合わせ、全体を相似に保つ。
    let lift = SLOT_GAP * scale + bar + (inner.size.y / 2.0 - face_margin(inner)) / inner.space;
    let below = inner.parent.filter(|p| p.stack).and_then(|_| {
        present.iter().copied().find(|&c| {
            let q = &panels[c];
            c != id
                && !q.closed
                && !q.hidden
                && q.parent
                    .is_some_and(|q| q.panel == parent && q.slot.is_some() && !q.stack)
        })
    });
    if let Some((below, tilt)) = below.and_then(|b| Some((b, panels[b].parent?.slot?))) {
        let under = slot_offset_in(panels, present, scale, below, parent, tilt);
        let b = &panels[below];
        let top = under.position + under.orientation * Vec3::Y * (b.size.y / 2.0 - face_margin(b));
        return Pose::new(top + up * lift, rotation);
    }
    let top = Vec3::Y * (outer.size.y / 2.0 - face_margin(outer));
    Pose::new(top + up * lift, rotation)
}

/// 開いている子がいる（暗くして入力を止める）。ナビゲーションバーは持ち主に子がいれば同じ扱い。
pub(crate) fn has_child(panels: &[Panel], present: &[PanelId], id: PanelId) -> bool {
    let id = panels[id].nav_bar_of.unwrap_or(id);
    present
        .iter()
        .map(|&id| &panels[id])
        .any(|q| !q.closed && !q.hidden && q.parent.is_some_and(|p| p.panel == id && p.blocks()))
}

/// `id` をグラブしたときにグラブ対象となるパネル。ナビゲーションバーなら持ち主、前面レイヤー（[`Parent::over`]）なら親。
pub(crate) fn held(panels: &[Panel], id: PanelId) -> PanelId {
    let p = &panels[id];
    p.nav_bar_of
        .or(p.parent.filter(|q| q.over.is_some()).map(|q| q.panel))
        .unwrap_or(id)
}

/// `id` の親、その親…（近い順）。
/// 親・持ち主（ナビゲーションバーの）をたどった根元。親も持ち主も無ければ `id` 自身。
pub(crate) fn root(panels: &[Panel], id: PanelId) -> PanelId {
    let up = |q: &Panel| q.nav_bar_of.or(q.parent.map(|r| r.panel));
    std::iter::successors(Some(id), |&r| up(&panels[r]))
        .take(panels.len())
        .last()
        .unwrap_or(id)
}

pub(crate) fn ancestors(panels: &[Panel], id: PanelId) -> Vec<PanelId> {
    let mut v = Vec::new();
    let mut cur = id;
    while let Some(p) = panels[cur].parent {
        if v.contains(&p.panel) {
            break;
        }
        v.push(p.panel);
        cur = p.panel;
    }
    v
}

/// 親とナビゲーションバーの持ち主を両方たどり、`id` が `target` 自身かその従属物か調べる。
pub(crate) fn depends_on(panels: &[Panel], id: PanelId, target: PanelId) -> bool {
    let mut pending = vec![id];
    let mut seen = Vec::new();
    while let Some(id) = pending.pop() {
        if id == target {
            return true;
        }
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        if let Some(panel) = panels.get(id) {
            pending.extend(panel.parent.map(|p| p.panel));
            pending.extend(panel.nav_bar_of);
        }
    }
    false
}

/// `id` を掴んだとき一緒に動く親たち（`carry` でつながっている間）。
pub(crate) fn carried(panels: &[Panel], id: PanelId) -> Vec<PanelId> {
    let mut v = Vec::new();
    let mut cur = id;
    while let Some(Parent {
        panel, carry: true, ..
    }) = panels[cur].parent
    {
        if v.contains(&panel) {
            break;
        }
        v.push(panel);
        cur = panel;
    }
    v
}

#[cfg(test)]
mod tests;
