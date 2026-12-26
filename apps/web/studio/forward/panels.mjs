import * as THREE from "/three/three.module.js";
import {
  FPS,
  PALETTES,
  createStage,
  createCursor,
  createNyawLaser,
  orientLaserRibbon,
  loadImage,
  buildPeriodicSpringTrack,
  sampleLoopTrack,
  headSway,
  smoothstep,
  easeOutCubic,
  easeInOutCubic,
  clamp01,
} from "./stage.mjs";

import { blogDimensions, createBlogCanvas, createNavBarCanvas } from "./scene.mjs";
const V = THREE.Vector3;
const leadIn = 0.3;
const leadOut = 0.45;
const shotSeconds = leadIn + 4.1 + leadOut + 0.4;
const fadeStart = shotSeconds - 0.4;
const cuts = {
  "panel-reattach": {
    duration: 2 * shotSeconds,
    posterTime: leadIn + 2,
    keyframes: [0, 0.55, 2.3, 4.2, 4.65, 5.05, 5.25, 6, 7.55, 9.35, 9.9, 10.3],
  },
  "panel-depth": {
    duration: 2 * shotSeconds,
    posterTime: leadIn + 2,
    keyframes: [0, 1.4, 2.3, 4.2, 4.65, 5.05, 5.25, 6.5, 7.55, 9.35, 9.9, 10.3],
  },
  "slider-drag": {
    duration: 4.25,
    posterTime: 1.32,
    keyframes: [0, 0.26, 1.32, 2.25, 3.12, 4.03, 4.23],
  },
};
const pulse = (t, a, b, c, d) => smoothstep(a, b, t) - smoothstep(c, d, t);
function surface(w, h) {
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  return canvas.getContext("2d");
}
function plate(image, w, h, order) {
  const map = new THREE.Texture(image);
  map.colorSpace = THREE.SRGBColorSpace;
  map.anisotropy = 8;
  map.needsUpdate = true;
  const mesh = new THREE.Mesh(
    new THREE.PlaneGeometry(w, h),
    new THREE.MeshBasicMaterial({ map, transparent: true, depthWrite: false }),
  );
  mesh.renderOrder = order;
  return mesh;
}
function box(ctx, x, y, w, h, r, color) {
  ctx.fillStyle = color;
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, r);
  ctx.fill();
}

// `beam/src/dock.rs`、`bracket.rs`。設定パネルの24px の影を除く領域から18px 外側。
function dockHint(theme, icon, index) {
  const ctx = surface(1012, 828);
  const strong = index !== 1;
  ctx.strokeStyle = strong ? "#0090ff" : theme === "dark" ? "#eeeeeeb0" : "#202020b0";
  ctx.lineWidth = 6;
  ctx.lineCap = "round";
  for (const x of [0, 1012])
    for (const y of [72, 828]) {
      ctx.save();
      ctx.translate(x, y);
      ctx.scale(x ? -1 : 1, y === 72 ? 1 : -1);
      ctx.beginPath();
      ctx.moveTo(43, 3);
      ctx.arcTo(3, 3, 3, 43, 28);
      ctx.lineTo(3, 43);
      ctx.stroke();
      ctx.restore();
    }
  const text = ["Pull to detach", "Bring close to attach", "Let go to attach"][index];
  ctx.font = '500 24px "Gen Interface JP"';
  const width = ctx.measureText(text).width + 64;
  const left = (1012 - width) / 2;
  box(ctx, left, 12, width, 48, 24, "#161616ef");
  ctx.drawImage(icon, left + 16, 24, 24, 24);
  ctx.fillStyle = "white";
  ctx.textBaseline = "middle";
  ctx.fillText(text, left + 48, 36);
  return plate(ctx.canvas, 1.012, 0.828, 1);
}

// 動く行のみを更新。`design/src/components/slider.rs` と同じ6px の溝、
// 黄金比のハンドル、ホバー中とドラッグ中の5px のリング。
function sliderPlate(image, theme) {
  const ctx = surface(1024, 768);
  ctx.drawImage(image, 0, 0);
  const panel = plate(ctx.canvas, 1.024, 0.768, 3);
  const dark = theme === "dark";
  function update(x, halo) {
    ctx.fillStyle = dark ? "#2a2a2a" : "#fff";
    ctx.fillRect(406, 211, 533, 48);
    box(ctx, 408, 232, 528, 6, 3, dark ? "#191919" : "#e0e0e0");
    box(ctx, 408, 232, x - 408, 6, 3, "#0090ff");
    const w = (20 * (1 + Math.sqrt(5))) / 2;
    const spread = 5 * halo;
    box(
      ctx,
      x - w / 2 - spread,
      225 - spread,
      w + 2 * spread,
      20 + 2 * spread,
      12 + spread,
      "#0090ff59",
    );
    ctx.save();
    ctx.shadowColor = "#0004";
    ctx.shadowBlur = 5;
    ctx.shadowOffsetY = 2;
    box(ctx, x - w / 2, 225, w, 20, 10, "white");
    ctx.restore();
    ctx.strokeStyle = "#0000001f";
    ctx.stroke();
    panel.material.map.needsUpdate = true;
  }
  return { panel, update };
}

// SteamVR の各 OBJ は同じ原点・UV を持つ。レーザーの出射位置を手の基準点にする。
async function createController(renderer) {
  const response = await fetch("/controller.json", {
    headers: { Authorization: `Bearer ${location.hash.slice(1)}` },
  });
  if (!response.ok) throw new Error(`Could not load controller assets (${response.status})`);
  const { components, maps, lighting } = await response.json();
  const textures = new THREE.TextureLoader();
  const [map, normalMap, roughnessMap, aoMap] = await Promise.all(
    [maps.color, maps.normal, maps.rough, maps.ao].map((src) => textures.loadAsync(src)),
  );
  map.colorSpace = THREE.SRGBColorSpace;
  for (const tex of [map, normalMap, roughnessMap, aoMap]) tex.anisotropy = 8;

  // Blender の白いワールドと半径のある点光源から反射用の環境マップを作る。
  // 材質に光を焼き込まず、視線と各部品の法線から毎フレーム反射を求める。
  const studio = new THREE.Scene();
  studio.background = new THREE.Color(...lighting.world);
  for (const light of lighting.lights) {
    const color = new THREE.Color(...light.color).multiplyScalar(
      light.energy / (4 * Math.PI ** 2 * light.radius ** 2),
    );
    const sphere = new THREE.Mesh(
      new THREE.SphereGeometry(light.radius, 48, 32),
      new THREE.MeshBasicMaterial({ color }),
    );
    sphere.position.fromArray(light.position);
    studio.add(sphere);
  }
  const generator = new THREE.PMREMGenerator(renderer);
  const envMap = generator.fromScene(studio, 0, 0.005, 5).texture;
  generator.dispose();
  studio.children.forEach((o) => {
    o.geometry.dispose();
    o.material.dispose();
  });
  const model = new THREE.Group();
  const loader = new THREE.BufferGeometryLoader();
  const joints = {};
  for (const [name, part] of Object.entries(components)) {
    if (!part.geometry) continue;
    const material = new THREE.MeshPhysicalMaterial({
      map,
      normalMap,
      roughnessMap,
      aoMap,
      envMap,
      metalness: lighting.metallic,
      roughness: 2 * lighting.roughness,
      ior: lighting.ior,
      specularIntensity: 2 * lighting.specular,
    });
    // Blender の AgX High Contrast に合わせ、トーンマッピング後に中間色の差を広げる。
    material.onBeforeCompile = (shader) => {
      shader.fragmentShader = shader.fragmentShader.replace(
        "#include <colorspace_fragment>",
        `#include <colorspace_fragment>
        gl_FragColor.rgb=clamp((gl_FragColor.rgb-.5)*1.23+.5,0.,1.);`,
      );
    };
    const mesh = new THREE.Mesh(loader.parse(part.geometry), material);
    const pivot = new V(...(part.motion?.pivot ?? part.motion?.center ?? [0, 0, 0]));
    mesh.geometry.translate(-pivot.x, -pivot.y, -pivot.z);
    mesh.position.copy(pivot);
    model.add(mesh);
    joints[name] = mesh;
  }
  const tip = components.tip.component_local;
  const aim = new THREE.Group();
  aim.add(model);
  model.rotation.x = -THREE.MathUtils.degToRad(tip.rotate_xyz[0]);
  model.position.fromArray(tip.origin).negate().applyQuaternion(model.quaternion);
  function rotate(name, value) {
    const mesh = joints[name],
      motion = components[name].motion;
    const stick = motion.type === "joystick";
    const axis = stick ? new V(1, 0, 0) : new V(...motion.axis);
    const angle = stick ? motion.joystick_rotation_y[1] : motion.value_mapping[1];
    mesh.quaternion.setFromAxisAngle(axis, THREE.MathUtils.degToRad(angle * value));
    mesh.material.color.setScalar(1 - 0.9 * Math.abs(value));
    mesh.material.emissive.set(0x0090ff).multiplyScalar(Math.abs(value));
  }
  function pose(origin, dir, grip, trigger, stick) {
    aim.position.copy(origin);
    aim.quaternion.setFromUnitVectors(new V(0, 0, -1), dir);
    aim.rotateZ(0.04);
    rotate("button_grip", grip);
    rotate("trigger", trigger);
    rotate("thumbstick", stick);
  }
  return { aim, pose };
}

// つまみを中央でドラッグし、右、左、中央の順に溝に沿って動かす。
function sliderTarget(t) {
  const x = 672 + 208 * pulse(t, 0.3, 1.18, 1.4, 2.8) - 178 * pulse(t, 1.4, 2.8, 3, 3.72);
  return new V(x, 235, 0);
}

// レンダリングカメラと操作するユーザーの頭は別。立位で頭を原点に置き、+Z 側の面を頭に向ける。
// `libpanther/kernel/overlay/src/geometry.rs` の `facing` と `approach`。
const eye = new V();
const up = new V(0, 1, 0);
const follow = 1 - (1 - 0.3) ** (120 / FPS);
const facing = (p) =>
  new THREE.Quaternion().setFromRotationMatrix(new THREE.Matrix4().lookAt(eye, p, up));
const track = (fn) => buildPeriodicSpringTrack(fn, shotSeconds * FPS, FPS, 100, 20);

// `gestures/src/dock_magnet.rs` と同じく、目標の位置と向きの両方にマグネット吸着を適用する。
function magnet(slot) {
  let stuck = true,
    jump,
    detached = false;
  const pos = slot.clone(),
    rotation = new THREE.Quaternion();
  return (target, t) => {
    const distance = target.distanceTo(slot);
    if (stuck ? distance > 0.18 : distance < 0.1) {
      stuck = !stuck;
      detached = true;
      jump = { start: t, pos: pos.clone(), rotation: rotation.clone() };
    }
    const pull = stuck ? 1 : 0.5 * smoothstep(0.35, 0.1, distance);
    const want = target.clone().lerp(slot, pull);
    const orientation = facing(target).slerp(new THREE.Quaternion(), pull);
    if (jump && t - jump.start < 0.3) {
      const u = (t - jump.start + 1 / FPS) / 0.3 - 1;
      const k = 1 + 2.70158 * u ** 3 + 1.70158 * u ** 2;
      pos.copy(jump.pos).lerp(want, k);
      rotation.copy(jump.rotation).slerp(orientation, clamp01(k));
    } else {
      pos.lerp(want, stuck ? 1 : follow);
      rotation.slerp(orientation, stuck ? 1 : follow);
    }
    const blend = jump ? easeInOutCubic(clamp01((t - jump.start) / 0.3)) : 1;
    return {
      pos: pos.clone(),
      rotation: rotation.clone(),
      pinned: stuck ? blend : 1 - blend,
      hint: stuck ? (detached ? 2 : 0) : 1,
    };
  };
}

// 片手でパネルの中心をグラブする。先に手と入力を決め、そこからレーザーとパネルの姿勢を求める。
// タイムラインを順に積分しておき、プレビューのシークでも同じ結果を使う。
function gesture(kind, slot) {
  const dock = kind === "dock",
    resize = kind === "resize",
    scroll = kind === "scroll";
  const center = dock ? slot : new V(0, 0, resize ? -1.23 : -1.16);
  const start =
    resize || kind === "depth" ? new V(0.1, -0.095, -0.4) : new V(0.215, -0.103, -0.421);
  const initial = center.clone().sub(start).normalize();
  // ボタンは短いストロークで応答させ、手とスティックは従来のばねで追従させる。
  const buttons = buildPeriodicSpringTrack(
    (t) =>
      new V(
        scroll ? 0 : pulse(t - leadIn, 0.08, 0.22, 3.89, 4.03),
        resize ? pulse(t - leadIn, 0.24, 0.38, 3.71, 3.85) : 0,
        0,
      ),
    shotSeconds * FPS,
    FPS,
    576,
    48,
  );
  const tilts = track(
    (t) =>
      new V(
        (scroll ? -1 : 1) *
          (pulse(t - leadIn, 0.32, 0.7, 1.31, 1.69) - pulse(t - leadIn, 2.23, 2.61, 3.22, 3.6)),
        0,
        0,
      ),
  );
  const path = track(
    (t) =>
      new V(
        dock ? pulse(t - leadIn, 0.28, 1.64, 2.21, 3.56) : 0,
        resize ? 0.129 * pulse(t - leadIn, 0.46, 1.43, 2.26, 3.25) : 0,
        scroll ? 0.042 * Math.sin((2 * t * Math.PI) / shotSeconds) : 0,
      ),
  );
  const attract = magnet(slot);
  const pos = center.clone(),
    rotation = facing(pos);
  let length = start.distanceTo(center),
    scale = 1,
    prev = start,
    offset = 0;
  return path.map(({ x: pull, y: travel, z: sway }, i) => {
    const t = i / FPS;
    const { x: grip, y: trigger } = buttons[i];
    const tilt = tilts[i].x;
    const stick = scroll ? tilt : kind === "depth" ? 0.41 * tilt : 0;
    const hand = start
      .clone()
      .add(new V(0.082 * pull + sway * 0.45, -0.018 * pull, 0.134 * pull))
      .addScaledVector(initial, travel);
    const dir = initial.clone().applyAxisAngle(up, -0.329 * pull + sway);
    if (resize && trigger > 0.5) {
      // `hand.rs`: 前進量だけレーザーを短くし、位置を保って大きさだけ変える。
      const delta = hand.clone().sub(prev).dot(dir);
      scale *= Math.exp(3 * delta);
      length -= delta;
    }
    prev = hand;
    if (grip > 0.5 && Math.abs(stick) >= 0.2) length += (2 * stick) / FPS;
    if (scroll) offset = Math.max(0, offset - (520 * stick) / FPS);
    const hit = hand.clone().addScaledVector(dir, length);
    let pose;
    if (dock) pose = attract(hit, t);
    else {
      if (grip > 0.5) {
        pos.lerp(hit, follow);
        rotation.slerp(facing(hit), follow);
      }
      pose = { pos: pos.clone(), rotation: rotation.clone() };
    }
    return { ...pose, hand, hit, dir, scale, grip, trigger, stick, offset };
  });
}

// 転送動画のブラウザーと同じ余白で、本文だけをスクロールする。
async function mirror(theme, layout) {
  const [photo, navImg] = await Promise.all([
    loadImage("./jellyfish.webp"),
    loadImage("./plates/" + theme + "/nav-bar.webp"),
  ]);
  const screen = layout("screen"),
    navQuad = layout("nav-bar");
  const { visibleW: w, visibleH: h } = blogDimensions(screen, navQuad);
  const blog = createBlogCanvas(theme, PALETTES[theme], photo, w / h);
  const panel = plate(blog.canvas, w * (1 + 2 * blog.padFracX), h * (1 + 2 * blog.padFracY), 3);
  const bar = createNavBarCanvas(navImg, PALETTES[theme]);
  bar.draw(0);
  const nav = plate(bar.canvas, navQuad.width, navQuad.height, 4);
  let last;
  function update(offset) {
    const scroll = Math.round(offset);
    if (last === scroll) return;
    blog.draw({ selectedChars: 0, scroll });
    panel.material.map.needsUpdate = true;
    last = scroll;
  }
  return { panel, nav, halfHeight: h / 2, update };
}

export async function createPanelScene({ canvas, theme, variant }) {
  const { duration, posterTime, keyframes } = cuts[variant];
  const slider = variant === "slider-drag",
    depth = variant === "panel-depth";
  const ctx = canvas.getContext("2d", { alpha: false });
  const buffer = document.createElement("canvas");
  buffer.width = canvas.width;
  buffer.height = canvas.height;
  const { scene, camera, renderer } = createStage(buffer, theme, slider ? 30 : 46);
  const feature = (name) => loadImage("/features/" + name + "-" + theme + ".webp");
  const plates = `./plates/${variant === "panel-reattach" ? "panel-reattach/" : ""}${theme}`;
  const layout = await fetch(`${plates}/scene.json`).then((r) => r.json());
  const quad = (role) => layout.find((q) => q.role === role);
  const slot = new V(...quad("screen").position);
  const group = new THREE.Group();
  const cursor = createCursor(),
    laser = createNyawLaser(theme);
  scene.add(group, cursor, laser);

  let draw;
  if (slider) {
    const control = sliderPlate(await feature("settings-pointer"), theme);
    group.add(control.panel);
    group.position.copy(slot);
    const pointer = buildPeriodicSpringTrack(sliderTarget, duration * FPS, FPS, 150, 24.5);
    const gaze = buildPeriodicSpringTrack(
      (t) => new V(0.036 + (sampleLoopTrack(pointer, t).x - 672) * 0.00015, 0.106, slot.z),
      duration * FPS,
      FPS,
      24,
      9.6,
    );
    draw = (t) => {
      const aim = sampleLoopTrack(pointer, t);
      const { headSwayX, headSwayY } = headSway(t, duration);
      camera.position.set(0.11 + headSwayX, 0.155 + headSwayY, -0.07);
      camera.lookAt(sampleLoopTrack(gaze, t));
      // `pointers.rs` の `hide_laser`。`Motion::Exit`（200ms、`InCubic`）と
      // `Motion::Return`（150ms、`OutCubic`）は押下状態とは別に進む。
      const press = 0.06,
        release = 4.03;
      const held = t >= press && t < release;
      const laserAlpha =
        t < release ? 1 - clamp01((t - press) / 0.2) ** 3 : easeOutCubic((t - release) / 0.15);
      control.update(held ? aim.x : 672, 1);
      const hit = slot.clone().add(new V((aim.x - 512) / 1000, (384 - aim.y) / 1000, 0));
      return { hit, hand: new V(0.46, -0.035, -0.61), grip: 0, laserAlpha };
    };
  } else {
    const pad = await createController(renderer);
    renderer.toneMapping = THREE.AgXToneMapping;
    renderer.toneMappingExposure = 1.15;
    scene.add(pad.aim);
    const actions = depth ? ["scroll", "depth"] : ["dock", "resize"];
    const shots = actions.map((kind) => {
      const frames = gesture(kind, slot);
      const gaze = buildPeriodicSpringTrack(
        (t) => {
          const { pos } = frames[Math.round(t * FPS) % frames.length];
          return new V(
            pos.x * 0.48,
            pos.y * 0.54 - (kind === "dock" || kind === "scroll" ? 0.048 : 0.007),
            kind === "depth" ? -0.995 + (pos.z + 1.16) * 0.24 : kind === "resize" ? -1.16 : pos.z,
          );
        },
        frames.length,
        FPS,
        24,
        9.6,
      );
      return { kind, frames, gaze };
    });
    let bar, hints, page, panel, nav, halfHeight;
    if (depth) {
      page = await mirror(theme, quad);
      ({ panel, nav, halfHeight } = page);
    } else {
      const capturedPlate = async (role, order) => {
        const { width, height } = quad(role);
        return plate(await loadImage(`${plates}/${role}.webp`), width, height, order);
      };
      const [settings, navigation, dashboard, icons] = await Promise.all([
        capturedPlate("screen", 3),
        capturedPlate("nav-bar", 4),
        capturedPlate("dashboard", 2),
        fetch("/dock-icons.json")
          .then((r) => r.json())
          .then((list) =>
            Promise.all(
              list.map((svg) => loadImage("data:image/svg+xml," + encodeURIComponent(svg))),
            ),
          ),
      ]);
      nav = navigation;
      halfHeight = slot.y - quad("nav-bar").position[1] - quad("nav-bar").height / 2;
      panel = settings;
      bar = dashboard;
      bar.position.fromArray(quad("dashboard").position);
      bar.quaternion.fromArray(quad("dashboard").orientation);
      hints = icons.map((icon, i) => dockHint(theme, icon, i));
      for (const hint of hints) hint.position.copy(slot).add(new V(0, 0.036, -0.01));
      scene.add(bar, ...hints);
    }
    group.add(panel, nav);
    scene.traverse((o) => {
      if (o.material && !o.material.isMeshPhysicalMaterial) o.material.toneMapped = false;
    });
    draw = (t, index) => {
      const { frames, gaze, kind } = shots[index];
      const state = frames[(Math.round(t * FPS) + frames.length) % frames.length];
      const { pos, rotation, scale, hand, dir, grip, trigger, stick, offset } = state;
      group.position.copy(pos);
      group.quaternion.copy(rotation);
      panel.scale.setScalar(scale);
      // `place_nav_bars`: 下端に追従し、非固定時は目からの距離で見かけの大きさを保つ。
      const bottom = -halfHeight * scale;
      const anchor = new V(0, bottom, 0).applyQuaternion(rotation).add(pos);
      const distance = anchor.distanceTo(eye);
      const navScale = distance + (1 - distance) * (state.pinned ?? 0);
      nav.scale.setScalar(navScale);
      nav.position.set(0, bottom - (quad("nav-bar").height * navScale) / 2, 0.001);
      if (page) page.update(offset);
      if (bar) {
        bar.visible = kind === "dock";
        hints.forEach((h, i) => {
          h.visible = state.hint === i && grip > 0.001;
          h.material.opacity = grip;
        });
      }
      const { headSwayX, headSwayY } = headSway(t, shotSeconds);
      const side = kind === "depth" || kind === "resize";
      camera.fov = side ? 51 : 46;
      camera.updateProjectionMatrix();
      camera.position.set(
        (side ? -0.68 : 0) + headSwayX,
        (side ? 0.045 : 0.015) + headSwayY,
        side ? 0.2 : 0.24,
      );
      camera.lookAt(sampleLoopTrack(gaze, t));
      pad.pose(hand, dir, grip, trigger, stick);
      return state;
    };
  }
  function renderShot(t, index, opacity) {
    const { hand, hit, grip, laserAlpha = 1 } = draw(t, index);
    camera.updateMatrixWorld();
    cursor.visible = grip < 0.5;
    cursor.position
      .copy(hit)
      .addScaledVector(new V(0, 0, 1).applyQuaternion(group.quaternion), 0.005);
    cursor.quaternion.copy(group.quaternion);
    cursor.scale.setScalar(hit.distanceTo(slider ? camera.position : eye));
    laser.visible = laserAlpha > 0;
    laser.material.uniforms.uBaseAlpha.value = 0.816 * laserAlpha;
    laser.material.uniforms.uOutlineAlpha.value = theme === "light" ? 0.24 * laserAlpha : 0;
    const ray = hit.clone().sub(hand);
    orientLaserRibbon(
      laser,
      hand,
      ray.clone().normalize(),
      Math.min(1.25, ray.length() - 0.03),
      camera.position,
      0.0046,
    );
    renderer.render(scene, camera);
    ctx.globalAlpha = opacity;
    ctx.drawImage(buffer, 0, 0);
  }
  function render(seconds) {
    const t = ((seconds % duration) + duration) % duration;
    const index = slider ? 0 : Math.floor(t / shotSeconds),
      local = slider ? t : t % shotSeconds;
    renderShot(local, index, 1);
    // 最後の0.4秒は次の導入に重ねる。2カット目から先頭へも同じフェード。
    if (!slider && local > fadeStart)
      renderShot(local - shotSeconds, 1 - index, smoothstep(fadeStart, shotSeconds, local));
  }
  const renderFrame = (i) => render(i / FPS);
  renderFrame(0);
  return { render, renderFrame, duration, fps: FPS, posterTime, keyframes };
}
