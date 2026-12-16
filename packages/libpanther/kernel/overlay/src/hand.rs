//! 手ごとの入力: レーザーのヒット判定とポインタイベント、手ブレ抑え、パネルを掴んで動かす・大きさを変える。

use super::*;

/// トリガーを引き切る直前（押下になる直前）の手ブレ抑え。引き始めからこれへ向けて強める。
/// 押下と判定される前の、トリガーを引く動きでクリック位置がずれないように（押した後は [`CLICK_SLOP`]）。
const TRIGGER_STEADY: f32 = 0.97;
/// 掴み中のスティックを倒し切ったとき、距離が変わる速さ（m/s。距離によらず一定）と、効き始める倒し量。
const PUSH: f32 = 2.0;
const PUSH_DEADZONE: f32 = 0.2;
/// 掴んだパネルを手から離せる距離（m）。
const GRAB_MIN: f32 = 0.15;
const GRAB_MAX: f32 = 10.0;
/// 掴み中にトリガーを押しながら手を 1m 前へ出したときの拡大率の指数（e^SCALE_RATE 倍）。後ろへ引くと縮む。
const SCALE_RATE: f32 = 3.0;
/// 掴み中の拡大縮小の入力（`ControllerState::resize`）を倒し切ったときの、1 tick あたりの拡大率の指数。
// ponytail: tick 単位なので速さはフレームレート次第（90Hz で毎秒約 2.5 倍）。テスト用の入力なので時間では割らない。
const RESIZE_STEP: f32 = 0.01;
/// パネルの幅の範囲（m。等倍の空間の値。手の空間では縮尺を掛ける）。
pub(crate) const SCALE_MIN: f32 = 0.05;
const SCALE_MAX: f32 = 10.0;

impl Overlay {
    pub(crate) fn update_hand(
        &mut self,
        c: &ControllerState,
        frame: &Frame,
        out: &mut Vec<UiEvent>,
    ) {
        // 手ブレのない入力は補正すると遅れるため、サブシステムが示す能力に従う。
        let base = if !frame.stabilize_pointer {
            0.0
        } else {
            self.pointer_smoothing()
        };
        let release = self.pointer_release().to_radians();
        let scale = self.scale();
        let hands_held = self.hands_held;
        let st = self.hands.entry(c.hand).or_default();
        // 差し込まれた操作が両手を使っている間は、レーザーもパネルの操作もしない（握りと押下の状態だけ追う）。
        if hands_held {
            st.grab_held = c.grab;
            st.pressed = c.select;
            st.menu = c.menu;
            st.drawn = None;
            // その間に引いたトリガーは、離すまでパネルへ送らない（操作を終えたあと、引き直さずに押下にならないように）。
            // その間に離したら、抑えも解く。
            st.swallow = c.select;
            return;
        }
        // 手ブレを抑えたレーザー。隠れていた後は追わずに手に合わせる。
        let aim = Pose::new(
            c.aim.position,
            st.drawn.map_or(c.aim.orientation, |q| {
                let s = steadiness(base, q.angle_between(c.aim.orientation), release, c);
                q.slerp(c.aim.orientation, 1.0 - s)
            }),
        );
        // 運んでいるものの表示は、掴んだパネルと同じく、コントローラの少し前に置いて頭を向け、なめらかに追う。
        st.drag_pose = st.carry.map(|carry| {
            let at = aim.transform_point(Vec3::NEG_Z * carry.distance);
            let target = Pose::new(
                at,
                facing(at, frame.hmd.position, frame.hmd.panel_up()).unwrap_or(aim.orientation),
            );
            let pose = st
                .drag_pose
                .map_or(target, |(_, now)| approach(now, target, self.dt));
            (c.aim, pose)
        });
        let grab_started = c.grab && !st.grab_held;
        let press = c.select && !st.pressed;
        st.pressed = c.select;
        if !c.select {
            st.swallow = false;
        }
        // 離した tick は固定したままにして、押していたパネルへ離しを届ける。次の押下へは持ち越さない。
        if press || (!c.select && !st.select) {
            st.hide_laser = false;
        }
        st.grab_held = c.grab;
        st.menu = c.menu;
        st.corner = None;

        // 角を掴んでいる間は、レーザーが面に当たる点に合わせて大きさを決める（パネルは動かさない）。
        // 解像度は離したときに変える。それまでは代わりの板だけが伸び縮みする（place_stand_ins）。
        if let Some(mut s) = st.stretch {
            let p = &mut self.panels[s.panel];
            if c.grab && !p.closed && !p.hidden {
                let hit = s.follow(p, &aim, self.dt);
                st.stretch = Some(s);
                st.ray = hit.map(|(point, t)| Ray {
                    hand: c.aim,
                    aim,
                    len: t,
                    hit: Some((s.panel, point)),
                });
                st.drawn = Some(aim.orientation);
                return;
            }
            st.stretch = None;
            // 新しい大きさの絵が届くまで、代わりの板を出したままにする。
            let before = p.surface.texture_size();
            if s.commit(p)
                && let Some(stand_in) = self.stand_ins.get_mut(&s.panel)
            {
                stand_in.waiting = Some((before, Instant::now()));
            }
        }

        if let Some((id, offset, len, pivot, resize)) = st.dragging {
            if c.grab {
                // スティックの上下で、掴んだ点をレーザーに沿って遠く・近くへ。
                let push = if c.scroll.y.abs() < PUSH_DEADZONE {
                    0.0
                } else {
                    c.scroll.y
                };
                let mut new_len = len + PUSH * push * self.dt;
                // トリガーを押しながら手を前後に動かすと拡大縮小。パネルは手に付いて動かず、その場に留める。
                let p = &mut self.panels[id];
                let mut width = p.size.x;
                let resizing = resize && (c.select || c.resize != 0.0);
                if c.select && resize {
                    if let Some(last) = st.scaling {
                        let delta = (c.aim.position - last).dot(aim.forward());
                        width *= (delta * SCALE_RATE).exp();
                        new_len -= delta;
                    }
                    st.scaling = Some(c.aim.position);
                } else {
                    st.scaling = None;
                }
                // 拡大縮小の入力（novr の PageUp / PageDown）。その場で大きさだけ変える。
                if c.resize != 0.0 && resize {
                    width *= (c.resize * RESIZE_STEP).exp();
                }
                let (mut offset, mut pivot) = (offset, pivot);
                // 大きさの範囲に収めるのは、拡大縮小の入力で大きさを変えたときだけ。掴み直しや移動だけでは、幅だけを
                // 変えた解像度の変更（`set_resolution` は高さを保つ）で範囲を外れた大きさも、そのまま残す。
                let width = if width != p.size.x {
                    width.clamp(SCALE_MIN * p.space, SCALE_MAX * p.space)
                } else {
                    width
                };
                if width != p.size.x {
                    // 基準は中身の決まった点（キーボードのホームポジション）なので、大きさに合わせて動かす。
                    if let Some(anchor) = &mut p.grab_anchor {
                        let before = anchor.inverse();
                        anchor.position *= width / p.size.x;
                        if pivot == before {
                            pivot = anchor.inverse();
                        }
                    }
                    let bottom = p.size.y / 2.0 - face_margin(p);
                    p.size *= width / p.size.x;
                    // 親の上端に立てた画面は、親に接する下端を動かさずに大きさを変える（中心を基準にすると、離した時に跳ねる）。
                    if p.parent.is_some_and(|q| q.slot.is_some()) {
                        let lift = p.pose.orientation
                            * Vec3::Y
                            * (p.size.y / 2.0 - face_margin(p) - bottom);
                        p.pose.position += lift;
                        offset += aim.orientation.inverse() * lift;
                    }
                }
                let new_len = new_len.clamp(GRAB_MIN, GRAB_MAX);
                let offset = offset + Vec3::NEG_Z * (new_len - len);
                st.dragging = Some((id, offset, new_len, pivot, resize));
                // 手に付いて動き、頭の方を向く。頭を傾けてもパネルは傾けない（水平にスナップ）が、
                // 寝転がっている間は首の傾きに付いてくる（`Pose::panel_up`）。目標へはなめらかに追いつく。
                let at = aim.transform_point(offset);
                let reference = p.pose * pivot.inverse();
                let target = Pose::new(
                    at,
                    facing(at, frame.hmd.position, frame.hmd.panel_up())
                        .unwrap_or(reference.orientation),
                ) * pivot;
                // はめられる画面は、はまる所との間に磁石が効く（引っこ抜く・吸い付く）。はめる場所は掴んだ後に出入りする
                // （掴んだままダッシュボードを開閉する）ので、消えたら磁石を外し、磁石が無い間は毎 tick 作り直す。
                if st.magnet.is_some_and(|m| {
                    let o = &self.panels[m.owner()];
                    o.closed || o.hidden
                }) {
                    st.magnet = None;
                }
                if st.direct && st.magnet.is_none() {
                    st.magnet = Magnet::grab(&self.panels, &self.present, self.dock_slot, id);
                }
                let slot = st
                    .magnet
                    .map(|m| m.slot(&self.panels, &self.present, scale, id));
                // はまる所に付いている画面は、大きさを変えている間は手が離れても抜かない。
                // 掴んだ点も毎 tick 画面の今の位置に合わせ直すので、抜けるまでの距離は大きさを変え終えた時点から測る
                // （トリガーを離した直後には抜けない）。
                let hold = resizing && st.magnet.is_some_and(|m| m.stuck);
                let animated = !self.reduced_motion;
                // 親の面に吸い付く子は、面の近くでは面に沿って動かす。大きさを変えている間は変えない。
                let parent = self.panels[id].parent.filter(|q| q.surface && !resizing);
                let attached = parent.and_then(|q| {
                    surface::on_surface(
                        &self.panels[q.panel],
                        aim.position,
                        at,
                        new_len,
                        &mut st.surface,
                    )
                });
                if let Some(want) = attached {
                    let p = &mut self.panels[id];
                    p.pose = if animated {
                        approach(p.pose, want, self.dt)
                    } else {
                        want
                    };
                    // 吸い付いた時点で、掴んでいる点を面の上に合わせ直す（手前へ引いた量をここから測る）。
                    if st.surface.is_none() {
                        let len = aim.position.distance(want.position);
                        let offset = aim.inverse().transform_point(want.position);
                        let depth = self.panels[parent.map_or(id, |q| q.panel)]
                            .pose
                            .inverse()
                            .transform_point(aim.position)
                            .z;
                        st.surface = Some((depth, len));
                        st.dragging = Some((id, offset, len, pivot, resize));
                    }
                    st.ray = Some(Ray {
                        hand: c.aim,
                        aim,
                        len: new_len,
                        hit: None,
                    });
                    st.drawn = Some(aim.orientation);
                    return;
                }
                let p = &mut self.panels[id];
                let (pose, flipped) = match (st.magnet.as_mut(), slot) {
                    (Some(m), Some(slot)) => m.follow(
                        p.pose,
                        slot,
                        if hold { slot } else { target },
                        self.dt,
                        animated.then_some(self.style.dock),
                    ),
                    _ => (approach(p.pose, target, self.dt), None),
                };
                p.pose = pose;
                if hold {
                    let offset = aim
                        .inverse()
                        .transform_point((pose * pivot.inverse()).position);
                    st.dragging = Some((id, offset, new_len, pivot, resize));
                }
                if let Some(stuck) = flipped {
                    self.dock_snaps.push((id, stuck));
                }
                if let (Some(false), Some(m)) = (flipped, st.magnet)
                    && magnet::unplug(p, m.owner())
                {
                    self.dock_changes.push((id, false));
                }
                // 取り付け先から届く範囲の外へは出さない。
                if let (Some(reach), Some((device, _))) = (p.reach, &p.attached)
                    && let Some(dp) = frame.pose(device)
                {
                    let from = p.pose.position - dp.position;
                    p.pose.position = dp.position + from.clamp_length_max(reach);
                }
                st.ray = Some(Ray {
                    hand: c.aim,
                    aim,
                    len: new_len,
                    hit: None,
                });
                st.drawn = Some(aim.orientation);
                return;
            }
            st.dragging = None;
            st.scaling = None;
            st.surface = None;
            // はまる所に付けたまま離したら、はめる（はまっていれば戻す）。この tick の終わりに（Overlay::land）。
            if st.magnet.take().is_some_and(|m| m.stuck) {
                self.landed.push(id);
            }
            // 取り付け中なら、離した位置を新しいオフセットにする。
            for q in std::iter::once(id).chain(carried(&self.panels, id)) {
                let p = &mut self.panels[q];
                if let Some((device, offset)) = &mut p.attached
                    && let Some(dp) = frame.pose(device)
                {
                    *offset = dp.inverse() * p.pose;
                    if let Some(reach) = p.reach {
                        offset.position = offset.position.clamp_length_max(reach);
                    }
                }
            }
        }

        // キャプチャが有効なら、押している間は押したパネルの面を指し続ける（はみ出しても離すまでそのパネルへ送る）。
        // 離したフレームも押していたパネルへ送り、Up を届ける。ドラッグ＆ドロップでほかのパネルへ運ぶときは外す（release_capture）。
        let captured = st
            .hover
            .filter(|&id| {
                // つまみをつかんでいる間（レーザーを隠している間）も固定し、ほかのパネルが反応しないようにする。
                (self.capture || self.panels[id].capture || st.hide_laser)
                    && !st.free
                    && st.select
                    && !self.panels[id].closed
                    && !self.panels[id].hidden
            })
            .and_then(|id| plane_hit(&self.panels[id], &aim).map(|(pos, t)| (id, pos, t)));
        // そうでなければ、レーザー上で最も近いパネル。この手のコントローラに付いているもの（手に持ったパネルとその子・
        // ナビゲーションバー）は指さない（レーザーと一緒に動くので指しても意味が無く、根元の近くで誤って当たる）。
        let own = Device::Controller(c.hand);
        let hit = captured.or_else(|| {
            self.present
                .iter()
                .map(|&id| (id, &self.panels[id]))
                .filter(|&(id, p)| {
                    !p.closed
                        && !p.hidden
                        && p.pointer.is_none()
                        && !passes_through(&self.panels, id)
                        && !p.parent.is_some_and(|q| q.hud)
                        && !p.nav_bar_of.is_some_and(|o| self.panels[o].hidden)
                        && !self.panels[root(&self.panels, id)]
                            .attached
                            .as_ref()
                            .is_some_and(|(d, _)| *d == own)
                })
                .filter_map(|(id, p)| hit_test(p, &aim).map(|(pos, t)| (id, pos, t)))
                .min_by(|a, b| a.2.total_cmp(&b.2))
        });
        // 押した瞬間、そこが子の外側ならその子を閉じる（`Parent::dismiss`）。
        if press {
            let on = hit.map(|h| h.0);
            for &i in &self.present {
                let q = &self.panels[i];
                let inside = on.is_some_and(|x| depends_on(&self.panels, x, i));
                if !q.closed && !q.hidden && !inside && q.parent.is_some_and(|p| p.dismiss) {
                    self.dismissed.push(i);
                    st.swallow = true;
                }
            }
        }
        // キャプチャするパネルを押したまま、別のキャプチャするパネルを指しているか。取得元の面より手前か、取得元の面を
        // 外れていれば、レーザーとカーソルはそちらに出す（入力は押したパネルへ送り続ける）。
        let over = captured
            .filter(|&(from, ..)| self.panels[from].capture)
            .and_then(|(from, pos, t)| {
                let (w, h) = self.panels[from].resolution;
                let inside =
                    pos.cmpge(Vec2::ZERO).all() && pos.cmple(Vec2::new(w as f32, h as f32)).all();
                self.present
                    .iter()
                    .filter(|&&id| id != from)
                    .filter_map(|&id| {
                        let p = &self.panels[id];
                        (p.capture
                            && !p.closed
                            && !p.hidden
                            && !passes_through(&self.panels, id)
                            && !blocks_input(&self.panels, id)
                            && !self.panels[root(&self.panels, id)]
                                .attached
                                .as_ref()
                                .is_some_and(|(d, _)| *d == own))
                        .then(|| hit_test(p, &aim))
                        .flatten()
                        .map(|(pos, t)| (id, pos, t))
                    })
                    .min_by(|a, b| a.2.total_cmp(&b.2))
                    .filter(|over| !inside || over.2 < t)
            });
        st.over = over.map(|(id, pos, _)| (id, pos));
        // 何も指していなければレーザーは出さない。
        st.ray = over.or(hit).map(|(id, _, t)| Ray {
            hand: c.aim,
            aim,
            len: t,
            hit: Some((id, aim.position + aim.forward() * t)),
        });
        st.drawn = st.ray.map(|r| r.aim.orientation);
        // 角で大きさを変えられるパネルなら、指している角を覚える（線を出し、掴めば大きさを変える）。
        // トリガーを押している間（中身をドラッグしている間）は出さない。
        st.corner = hit
            .filter(|&(id, ..)| {
                !c.select
                    && self.panels[id].grabbable()
                    && !has_child(&self.panels, &self.present, id)
            })
            .and_then(|(id, pos, _)| Some((id, corner_at(&self.panels[id], pos)?)));
        // ロック中・ゆるく追従中のパネルは掴めない（掴みボタンは無視して普通に指す）。
        // つまみをつかんでいる間は、グリップで画面を掴まない。
        let grab_started = grab_started
            && !st.hide_laser
            && hit.is_some_and(|h| {
                let id = held(&self.panels, h.0);
                std::iter::once(id)
                    .chain(carried(&self.panels, id))
                    .all(|q| self.panels[q].grabbable())
            });

        // 押した・掴んだパネルを手前へ出す（親の面に吸い付く子は、同じ面で重なる）。
        if (press || grab_started)
            && let Some((id, ..)) = hit
        {
            layers::raise(&mut self.panels, &mut self.raises, id);
        }

        let mut emit = |panel, event| {
            out.push(UiEvent {
                panel,
                hand: c.hand,
                event,
            })
        };
        // 子が開いている親（とそのナビゲーションバー）は入力を受けない（掴むことはできる）。HUD の子は塞がない。
        // 入力を止める前に押し始めた操作（キャプチャ中）は、離すまで送り続ける（途中で切らない）。
        let blocked = |id| {
            has_child(&self.panels, &self.present, id)
                || (captured.is_none() && blocks_input(&self.panels, id))
        };
        let swallow = st.swallow;
        let new_hover = hit.map(|h| h.0).filter(|&id| !blocked(id) && !swallow);
        if let Some(old) = st
            .hover
            .filter(|&old| Some(old) != new_hover || grab_started)
        {
            emit(old, PointerEvent::Leave);
        }

        let Some((id, pos, t)) = hit else {
            // 何も無い所を押した（ダッシュボードの外を押して閉じる。何をするかは画面が決める）。
            if press && !st.swallow {
                self.outside_presses += 1;
            }
            st.hover = None;
            st.select = false;
            return;
        };
        if grab_started {
            // 角を掴んだら、動かさずに大きさを変える。
            if let Some((id, corner)) = st.corner {
                st.stretch = Stretch::grab(id, &self.panels[id], corner, &aim);
                if st.stretch.is_some() {
                    st.hover = None;
                    st.select = false;
                    return;
                }
            }
            let t = hit.map_or(0.0, |h| h.2);
            // ナビゲーションバーを掴むと持ち主を、親の面に重ねる子を掴むと親を掴む（バーは持ち主に、子は親に付いてくる）。
            let grabbed = held(&self.panels, id);
            let (id, pivot) = grab_target(&self.panels, &self.present, grabbed, frame);
            // 大きさを変えるのは、掴んだものそのものを動かすときだけ（ダッシュボードのバーを掴んで上の画面を変えない）。
            let resize = id == grabbed && self.panels[id].resizable;
            let reference = self.panels[id].pose * pivot.inverse();
            let offset = aim.inverse().transform_point(reference.position);
            st.dragging = Some((id, offset, t, pivot, resize));
            st.surface = None;
            st.before = (self.panels[id].size, self.panels[id].grab_anchor);
            // はめられる画面そのものを掴んだら、磁石で引っこ抜く・はめる（バーを掴めばダッシュボードごと動く）。
            st.direct = id == grabbed;
            st.magnet =
                Magnet::grab(&self.panels, &self.present, self.dock_slot, id).filter(|_| st.direct);
            st.hover = None;
            st.select = false;
            return;
        }
        if blocked(id) || swallow {
            st.hover = None;
            st.select = false;
            return;
        }

        // 押した点から少し揺れただけなら、離すまで押した位置を指していることにする。
        let pos = match st.press {
            Some((at, point))
                if st.select
                    && st.hover == Some(id)
                    && (point - aim.position).angle_between(aim.forward()) < CLICK_SLOP =>
            {
                at
            }
            _ => {
                st.press = None;
                pos
            }
        };
        emit(id, PointerEvent::Move { pos });
        if c.select != st.select {
            // 手ブレのある入力だけ、押した位置を保持する。
            st.press = (c.select && frame.stabilize_pointer)
                .then(|| (pos, aim.position + aim.forward() * t));
            let event = if c.select {
                st.button = c.click_button;
                match st.button {
                    subsystems::input::ClickButton::Left => PointerEvent::Down { pos },
                    button => PointerEvent::DownButton { pos, button },
                }
            } else {
                match st.button {
                    subsystems::input::ClickButton::Left => PointerEvent::Up { pos },
                    button => PointerEvent::UpButton { pos, button },
                }
            };
            emit(id, event);
        }
        if c.scroll != Vec2::ZERO {
            emit(
                id,
                PointerEvent::Scroll {
                    pos,
                    delta: c.scroll * self.scroll_scale,
                },
            );
        }
        st.hover = Some(id);
        st.select = c.select;
        if !c.select {
            st.free = false;
        }
    }
}

/// この tick の手ブレ抑え: 前の向きを残す割合。`moved` は前のレーザーから手の向きまでの角度。
/// 速く振るほど弱め（`release` ラジアン遅れると半分）、押下前にトリガーを引いている間は強める。
fn steadiness(base: f32, moved: f32, release: f32, c: &ControllerState) -> f32 {
    if base == 0.0 {
        return 0.0;
    }
    let s = base / (1.0 + moved / release);
    if c.select || c.grab {
        return s;
    }
    s.max(TRIGGER_STEADY * c.select_progress())
}

/// レーザーが素通りするか（[`Panel::pass_through`]）。親の面に重ねた子（[`Parent::over`]。配信元のメニューなど）は
/// 親の一部なので、親が素通りなら素通りする。指す先にも、押したまま運ぶ先にもならない。
fn passes_through(panels: &[Panel], id: PanelId) -> bool {
    let p = &panels[id];
    p.pass_through
        || p.parent
            .is_some_and(|q| q.over.is_some() && panels[q.panel].pass_through)
}

/// 中身が入力を受けないか（[`Panel::input_blocked`]）。親の面に重ねた子は親と同じ。掴む操作は受ける。
pub(crate) fn blocks_input(panels: &[Panel], id: PanelId) -> bool {
    let p = &panels[id];
    p.input_blocked
        || p.parent
            .is_some_and(|q| q.over.is_some() && panels[q.panel].input_blocked)
}

/// `grabbed` を掴んだとき、実際に手で動かすパネルと、基準（手で動かして頭へ向けるもの）から見たそのパネルの姿勢。
/// 固定した子（[`Parent::docked`]）でつながったもの（ダッシュボードのバー・そこにはめた画面・キーボード）は、どれを掴んでも
/// 上にはめた画面を基準に動かす（頭に向けて垂直に立て、ほかは付いてくる）。はめた画面が無ければ、根元の
/// [`Panel::grab_anchor`]（画面が立つ所）を基準にする。それも無ければ根元を今の傾きのまま動かす。
pub(crate) fn grab_target(
    panels: &[Panel],
    present: &[PanelId],
    grabbed: PanelId,
    frame: &Frame,
) -> (PanelId, Pose) {
    // 掴めない子（ダッシュボードの上の通知など）は、掴み方を変えない。
    let docked = |id: PanelId| {
        present.iter().any(|&c| {
            panels[c].parent.is_some_and(|q| q.panel == id && q.docked)
                && !panels[c].closed
                && !panels[c].locked
        })
    };
    if !panels[grabbed].parent.is_some_and(|q| q.docked)
        && !docked(grabbed)
        && panels[grabbed].grab_anchor.is_none()
    {
        return (grabbed, Pose::IDENTITY);
    }
    let root = carried(panels, grabbed).last().copied().unwrap_or(grabbed);
    let slot = present.iter().copied().find(|&c| {
        let q = &panels[c];
        !q.closed
            && !q.hidden
            && !q.locked
            && q.parent
                .is_some_and(|q| q.panel == root && q.slot.is_some())
    });
    if let Some(slot) = slot {
        return (slot, Pose::IDENTITY);
    }
    let p = &panels[root];
    if let Some(anchor) = p.grab_anchor {
        return (root, anchor.inverse());
    }
    let lean = facing(p.pose.position, frame.hmd.position, frame.hmd.panel_up())
        .map_or(Quat::IDENTITY, |q| q.inverse() * p.pose.orientation);
    (root, Pose::new(Vec3::ZERO, lean))
}

#[cfg(test)]
mod tests;
