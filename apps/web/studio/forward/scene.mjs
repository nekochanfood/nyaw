import * as THREE from "/three/three.module.js";

export const DURATION = 13.0;
export const FPS = 60;
export const POSTER_TIME = 3.25;

const NAV_MORPH_SEC = 0.24;

// Seamless 13.0s loop with 2 complete transfers:
//   Transfer 1 (0.0s .. 5.2s): Real jellyfish photo dragged off panel -> spawns as frameless rounded image in VR space
//   Transfer 2 (5.2s .. 13.0s): Character-locked text selection -> dragged over VR game input UI -> pasted -> pointer clicks submit button to close
const T1_IMG_ARRIVE = 1.05;
const T1_DRAG_START = 1.55;
const T1_EXIT_PANEL = 2.22;
const T1_CARD_IN = 2.32;
const T1_RELEASE = 3.72;
const T1_RETURN_START = 3.85;
const T1_SPAWN_FADE_OUT = 5.05;

const T2_GAME_UI_IN = 5.35;
const T2_SEL_START = 5.45;
const T2_SEL_END = 6.55;
const T2_SEL_LOCK = 6.72;
const T2_GRAB_READY = 7.18;
const T2_DRAG_START = 7.55;
const T2_EXIT_PANEL = 8.22;
const T2_CARD_IN = 8.32;
const T2_RELEASE = 9.75;
const T2_BTN_MOVE_START = 10.1;
const T2_BTN_ARRIVE = 10.68;
const T2_BTN_PRESS = 10.82;
const T2_BTN_RELEASE = 10.98;
const T2_GAME_UI_OUT = 11.0;
const T2_LOOP_RETURN = 11.35;

const BLOG_DRAG_TEXT = "Moon jellyfish drifting in calm water";
// Exact match to beam/src/forward.rs TEXT_CHARS = 40 truncation
const BLOG_DRAG_SNIPPET =
  BLOG_DRAG_TEXT.length > 40 ? `${BLOG_DRAG_TEXT.slice(0, 40)}…` : BLOG_DRAG_TEXT;

const VARIANTS = {
  wide: {
    fov: 47,
    cameraZ: 0.42,
    cameraFollowX: 0.14,
    handY: -0.31,
    handZ: -0.16,
    gameObjPos: [0.76, 0.02, -1.56],
    gameInputPos: [0.74, -0.03, -1.56],
    imgDropWorld: [0.66, 0.04, -1.24],
    textDropWorld: [0.67, -0.02, -1.24],
    gazeStiffness: 24,
    gazeDamping: 9.6,
  },
  // About ページのカルーセル向け（16:9〜2:1 に加え、左右端が切れる 1:1・4:5 枠でも中央の 4:5 領域に被写体を収める）
  about: {
    fov: 50,
    cameraZ: 0.62,
    cameraFollowX: 0.24,
    handY: -0.48,
    handZ: 0.08,
    gameObjPos: [0.58, 0.02, -1.52],
    gameInputPos: [0.58, -0.02, -1.52],
    imgDropWorld: [0.5, 0.04, -1.22],
    textDropWorld: [0.5, -0.02, -1.22],
    gazeStiffness: 34,
    gazeDamping: 11.7,
  },
};

function aboutFocusX(t) {
  const panelX = -0.58;
  const imgX = 0.36;
  const textX = 0.38;
  const t1Return = T1_SPAWN_FADE_OUT - 0.1;
  const t2Return = T2_GAME_UI_OUT + 0.12;
  if (t >= T1_DRAG_START && t < T1_EXIT_PANEL) {
    return lerp(
      panelX,
      imgX,
      easeInOutCubic((t - T1_DRAG_START) / (T1_EXIT_PANEL - T1_DRAG_START)),
    );
  }
  if (t >= T1_EXIT_PANEL && t < t1Return) return imgX;
  if (t >= t1Return && t < T2_SEL_START) {
    return lerp(imgX, panelX, easeInOutCubic((t - t1Return) / (T2_SEL_START - t1Return)));
  }
  if (t >= T2_DRAG_START && t < T2_EXIT_PANEL) {
    return lerp(
      panelX,
      textX,
      easeInOutCubic((t - T2_DRAG_START) / (T2_EXIT_PANEL - T2_DRAG_START)),
    );
  }
  if (t >= T2_EXIT_PANEL && t < t2Return) return textX;
  if (t >= t2Return) {
    return lerp(textX, panelX, easeInOutCubic((t - t2Return) / (DURATION - t2Return)));
  }
  return panelX;
}

const clamp01 = (v) => Math.min(Math.max(v, 0), 1);
const lerp = (a, b, t) => a + (b - a) * t;
const smoothstep = (a, b, x) => {
  const t = clamp01((x - a) / (b - a));
  return t * t * (3 - 2 * t);
};
const easeInOutCubic = (t) => {
  const x = clamp01(t);
  return x < 0.5 ? 4 * x * x * x : 1 - (-2 * x + 2) ** 3 / 2;
};
const easeOutCubic = (t) => 1 - (1 - clamp01(t)) ** 3;

// 指先の動きの部品。(p, t) で p に位置を書く
const hold = (at) => (p) => p.copy(at);
/** a から b へ [t0, t1) で滑らかに動く。途中で (dx, dy) × sin(kπ) だけ膨らむ */
const arc = (a, b, t0, t1, dx, dy) => (p, t) => {
  const k = easeInOutCubic((t - t0) / (t1 - t0));
  p.lerpVectors(a, b, k);
  const bulge = Math.sin(k * Math.PI);
  p.x += bulge * dx;
  p.y += bulge * dy;
};
/** a から b へ 0.85 秒かけて着き、着いたあとも手が少し揺れる */
const settle = (a, b, t0) => (p, t) => {
  const k = easeOutCubic(clamp01((t - t0) / 0.85));
  p.lerpVectors(a, b, k);
  p.y += Math.sin((t - t0) * 2.1) * 0.007 * k;
  p.x += Math.cos((t - t0) * 1.6) * 0.005 * k;
};

/**
 * Pure achromatic neutral tokens derived from apps/nyaw/crates/design/tokens.json (gray scale).
 * Zero accent colour and zero gradients on UI/panel/game-UI.
 */
const PALETTES = {
  dark: {
    skyTop: "#060606",
    skyHorizon: "#111111",
    skyBottom: "#0a0a0a",
    fog: "#121212",
    floorCenter: "#242424",
    floorEdge: "#181818",
    floorShadowAlpha: 0.52,
    // Blog & game UI neutral tokens (tokens.json gray.dark)
    bg: "#111111",
    surface: "#1a1a1a",
    card: "#222222",
    cardRaised: "#2a2a2a",
    border: "#3e3e3e",
    borderStrong: "#5c5c5c",
    muted: "#6e6e6e",
    textLow: "#b8b8b8",
    text: "#eeeeee",
    selectionBg: "rgba(238, 238, 238, 0.22)",
    // In-game input panel tonal surfaces (stroke-free)
    gamePanelBg: "#242424",
    gameFieldBg: "#161616",
    navCardHex: [0x2a, 0x2a, 0x2a],
  },
  light: {
    skyTop: "#f4f4f4",
    skyHorizon: "#eaeaea",
    skyBottom: "#e0e0e0",
    fog: "#e5e5e5",
    floorCenter: "#d7d7d7",
    floorEdge: "#cacaca",
    floorShadowAlpha: 0.18,
    // Blog & game UI neutral tokens (tokens.json gray.light)
    bg: "#fcfcfc",
    surface: "#f5f5f5",
    card: "#efefef",
    cardRaised: "#e8e8e8",
    border: "#dadada",
    borderStrong: "#a8a8a8",
    muted: "#949494",
    textLow: "#666666",
    text: "#202020",
    selectionBg: "rgba(32, 32, 32, 0.15)",
    // In-game input panel tonal surfaces (stroke-free)
    gamePanelBg: "#fcfcfc",
    gameFieldBg: "#ededed",
    navCardHex: [0xff, 0xff, 0xff],
  },
};

function loadImage(src) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error(`Failed to load image: ${src}`));
    img.src = src;
  });
}

function roundRectPath(ctx, x, y, w, h, r) {
  const rad = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, rad);
}

/**
 * Draws a real photograph cleanly cropped to cover (x, y, w, h) with rounded corners.
 */
function drawPhotoCover(ctx, img, x, y, w, h, radius) {
  ctx.save();
  roundRectPath(ctx, x, y, w, h, radius);
  ctx.clip();
  const imgAspect = img.naturalWidth / img.naturalHeight;
  const boxAspect = w / h;
  let sx = 0;
  let sy = 0;
  let sw = img.naturalWidth;
  let sh = img.naturalHeight;
  if (imgAspect > boxAspect) {
    sw = img.naturalHeight * boxAspect;
    sx = (img.naturalWidth - sw) / 2;
  } else {
    sh = img.naturalWidth / boxAspect;
    sy = (img.naturalHeight - sh) / 2;
  }
  ctx.drawImage(img, sx, sy, sw, sh, x, y, w, h);
  ctx.restore();
}

/**
 * Full-screen minimalist editorial blog page strictly styled with nyaw neutral design tokens.
 * Displays the real jellyfish photograph (100% static on grab) and precomputes exact per-character
 * metrics so text selection tracks the rendered cursor dot pixel-for-pixel.
 */
function createBlogCanvas(theme, pal, photoImg, aspect = 16 / 9) {
  const PAD = 48;
  const W = aspect >= 16 / 9 ? Math.round(900 * aspect) : 1600;
  const H = aspect >= 16 / 9 ? 900 : Math.round(1600 / aspect);
  const canvas = document.createElement("canvas");
  canvas.width = W + PAD * 2;
  canvas.height = H + PAD * 2;
  const ctx = canvas.getContext("2d");

  // Balanced webpage editorial column (680px wide inside 1600px) with exact 4:3 image (680x510)
  const colW = 680;
  const colX = (W - colW) / 2;
  const hero = { x: colX, y: 64, w: colW, h: 510, r: 18 };
  const titleFont = '700 38px "Gen Interface JP", sans-serif';
  const textFont = '400 28px "Gen Interface JP", sans-serif';
  const textX = colX;
  const textY = 696;

  // Exact cumulative width of each prefix BLOG_DRAG_TEXT.slice(0, k) for character-accurate selection
  ctx.font = textFont;
  const charEdges = [0];
  for (let i = 1; i <= BLOG_DRAG_TEXT.length; i++) {
    charEdges.push(ctx.measureText(BLOG_DRAG_TEXT.slice(0, i)).width);
  }
  const textW = charEdges[charEdges.length - 1];

  const imageCenterUV = {
    u: (hero.x + hero.w * 0.56) / W,
    v: (hero.y + hero.h * 0.5) / H,
  };
  const textStartUV = { u: (textX - 4) / W, v: textY / H };
  const textEndUV = { u: (textX + textW + 8) / W, v: textY / H };
  const textMidUV = { u: (textX + textW * 0.54) / W, v: textY / H };

  /** Convert an actual rendered panel cursor U (0..1) to the exact selected character count. */
  function cursorUToCharCount(u) {
    const localPx = u * W - textX;
    if (localPx <= 0) return 0;
    if (localPx >= textW) return BLOG_DRAG_TEXT.length;
    for (let i = 0; i < BLOG_DRAG_TEXT.length; i++) {
      const mid = (charEdges[i] + charEdges[i + 1]) * 0.5;
      if (localPx < mid) return i;
    }
    return BLOG_DRAG_TEXT.length;
  }

  function draw({ selectedChars, dragGhost }) {
    ctx.clearRect(0, 0, canvas.width, canvas.height);

    // Subtle panel elevation shadow
    ctx.save();
    ctx.shadowColor = theme === "dark" ? "rgba(0, 0, 0, 0.52)" : "rgba(0, 0, 0, 0.16)";
    ctx.shadowBlur = 34;
    ctx.shadowOffsetY = 8;
    ctx.fillStyle = pal.bg;
    roundRectPath(ctx, PAD, PAD, W, H, 32);
    ctx.fill();
    ctx.restore();

    ctx.save();
    roundRectPath(ctx, PAD, PAD, W, H, 32);
    ctx.clip();
    ctx.translate(PAD, PAD);

    // Full-screen blog background (flat solid neutral-1) — thumbnail, headline, body only
    ctx.fillStyle = pal.bg;
    ctx.fillRect(0, 0, W, H);

    // Real jellyfish thumbnail — 100% static, stroke-free rounded image
    drawPhotoCover(ctx, photoImg, hero.x, hero.y, hero.w, hero.h, hero.r);

    // Headline (Gen Interface JP Bold)
    ctx.font = titleFont;
    ctx.textAlign = "left";
    ctx.textBaseline = "middle";
    ctx.fillStyle = pal.text;
    ctx.fillText("Moon Jellyfish", colX, 632);

    // Character-exact text selection highlight (locked to actual cursor X)
    const count = Math.min(Math.max(selectedChars, 0), BLOG_DRAG_TEXT.length);
    if (count > 0) {
      const selW = charEdges[count];
      ctx.fillStyle = pal.selectionBg;
      roundRectPath(ctx, textX - 3, textY - 21, selW + 6, 42, 5);
      ctx.fill();
    }

    // Body text (Gen Interface JP Regular)
    ctx.font = textFont;
    ctx.textAlign = "left";
    ctx.textBaseline = "middle";
    ctx.fillStyle = pal.text;
    ctx.fillText(BLOG_DRAG_TEXT, textX, textY);

    ctx.fillStyle = pal.textLow;
    ctx.fillText("observed under soft light in the aquarium.", textX, textY + 44);

    ctx.fillStyle = pal.border;
    roundRectPath(ctx, colX, 784, colW * 0.94, 13, 6.5);
    ctx.fill();
    roundRectPath(ctx, colX, 814, colW * 0.68, 13, 6.5);
    ctx.fill();

    // Real desktop/browser semi-transparent drag ghost inside the panel, locked to the exact cursor position
    if (dragGhost && dragGhost.alpha > 0.004) {
      const gx = dragGhost.u * W;
      const gy = dragGhost.v * H;
      ctx.save();
      if (dragGhost.mode === "image") {
        const gw = 240;
        const gh = 180; // exact 4:3 matching blog thumbnail
        ctx.globalAlpha = dragGhost.alpha * 0.58;
        drawPhotoCover(ctx, photoImg, gx - gw / 2, gy - gh / 2, gw, gh, 10);
      } else {
        // Real browser translucent text drag ghost (exact same Gen Interface JP text, centered on cursor)
        ctx.globalAlpha = dragGhost.alpha * 0.62;
        ctx.font = textFont;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillStyle = pal.text;
        ctx.fillText(BLOG_DRAG_TEXT, gx, gy);
      }
      ctx.restore();
    }

    // Subtle crisp panel border
    ctx.strokeStyle = theme === "dark" ? "rgba(255, 255, 255, 0.06)" : "rgba(0, 0, 0, 0.07)";
    ctx.lineWidth = 2;
    roundRectPath(ctx, 1, 1, W - 2, H - 2, 31);
    ctx.stroke();

    ctx.restore();
  }

  return {
    canvas,
    draw,
    cursorUToCharCount,
    imageCenterUV,
    textStartUV,
    textEndUV,
    textMidUV,
    padFracX: PAD / W,
    padFracY: PAD / H,
  };
}

/**
 * Native 60 FPS nav-bar renderer implementing the exact morph math from
 * apps/nyaw/crates/design/src/components.rs (`nav_bar`), compositing the real
 * studio-captured 2x `nav-bar.webp` inside the morphing pill.
 */
function createNavBarCanvas(navImg, pal) {
  const W = navImg.naturalWidth;
  const H = navImg.naturalHeight;
  const MARGIN = 48;
  const BAR_W = W - MARGIN * 2;
  const BAR_H = H - MARGIN * 2;
  const LINE_W = BAR_W * 0.4;
  const LINE_H = 24;
  const MOVE_END = 0.35;

  const canvas = document.createElement("canvas");
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext("2d");

  // Extract foreground (icon, title, close button) without the opaque pill background or outer shadow
  const fgCanvas = document.createElement("canvas");
  fgCanvas.width = W;
  fgCanvas.height = H;
  const fgCtx = fgCanvas.getContext("2d");
  fgCtx.drawImage(navImg, 0, 0, W, H);
  const imgData = fgCtx.getImageData(0, 0, W, H);
  const d = imgData.data;
  const [r0, g0, b0] = pal.navCardHex;
  for (let py = 0; py < H; py++) {
    const inY = py >= MARGIN && py < H - MARGIN;
    for (let px = 0; px < W; px++) {
      const idx = (py * W + px) * 4;
      if (!inY || px < MARGIN || px >= W - MARGIN) {
        d[idx + 3] = 0;
        continue;
      }
      const r = d[idx];
      const g = d[idx + 1];
      const b = d[idx + 2];
      const tr =
        r > r0 ? (r - r0) / Math.max(1, 255 - r0) : r < r0 ? (r0 - r) / Math.max(1, r0) : 0;
      const tg =
        g > g0 ? (g - g0) / Math.max(1, 255 - g0) : g < g0 ? (g0 - g) / Math.max(1, g0) : 0;
      const tb =
        b > b0 ? (b - b0) / Math.max(1, 255 - b0) : b < b0 ? (b0 - b) / Math.max(1, b0) : 0;
      const t = Math.max(tr, tg, tb);
      if (t <= 0.004) {
        d[idx + 3] = 0;
      } else {
        d[idx] = Math.min(255, Math.max(0, Math.round(r0 + (r - r0) / t)));
        d[idx + 1] = Math.min(255, Math.max(0, Math.round(g0 + (g - g0) / t)));
        d[idx + 2] = Math.min(255, Math.max(0, Math.round(b0 + (b - b0) / t)));
        d[idx + 3] = Math.round(d[idx + 3] * t);
      }
    }
  }
  fgCtx.putImageData(imgData, 0, 0);

  function draw(open) {
    ctx.clearRect(0, 0, W, H);
    const o = clamp01(open);
    if (o >= 0.999) {
      ctx.drawImage(navImg, 0, 0, W, H);
      return;
    }

    const moved = smoothstep(0, MOVE_END, o);
    const grown = smoothstep(MOVE_END, 1.0, o);
    const curW = lerp(LINE_W, BAR_W, grown);
    const curH = lerp(LINE_H, BAR_H, grown);
    const centerOffset = lerp(-(BAR_H - LINE_H) / 2, 0, moved);

    const cx = W / 2;
    const cy = H / 2 + centerOffset;
    const x = cx - curW / 2;
    const y = cy - curH / 2;
    const r = curH / 2;

    const cr = Math.round(lerp(255, pal.navCardHex[0], grown));
    const cg = Math.round(lerp(255, pal.navCardHex[1], grown));
    const cb = Math.round(lerp(255, pal.navCardHex[2], grown));

    ctx.save();
    ctx.shadowColor = "rgba(0, 0, 0, 0.25)";
    ctx.shadowBlur = 24;
    ctx.shadowOffsetY = 6;
    ctx.fillStyle = `rgb(${cr}, ${cg}, ${cb})`;
    roundRectPath(ctx, x, y, curW, curH, r);
    ctx.fill();
    ctx.restore();

    const contentAlpha = clamp01(grown * 2.0 - 1.0);
    if (contentAlpha > 0.005) {
      const closeW = Math.min(72, BAR_W * 0.25);
      const splitX = W - MARGIN - closeW;
      const rightW = MARGIN + closeW;
      ctx.save();
      roundRectPath(ctx, x, y, curW, curH, r);
      ctx.clip();
      ctx.globalAlpha = contentAlpha;

      // Left-anchored title & leading icon (clipped before the right-anchored close button)
      const leftClipW = Math.max(0, curW - closeW);
      if (leftClipW > 0) {
        ctx.save();
        ctx.beginPath();
        ctx.rect(x, 0, leftClipW, H);
        ctx.clip();
        ctx.drawImage(fgCanvas, 0, 0, splitX, H, x - MARGIN, centerOffset, splitX, H);
        ctx.restore();
      }

      // Right-anchored close button pinned to the right edge of the morphing pill
      ctx.drawImage(fgCanvas, splitX, 0, rightW, H, x + curW - closeW, centerOffset, rightW, H);
      ctx.restore();
    }
  }

  return { canvas, draw };
}

/**
 * Exact replica of nyaw's DragLayer game_card (apps/nyaw/crates/screens/beam/src/forward.rs):
 * - Carried image (real jellyfish photo) or 1-line white text centered dead-on (S/2, S/2) = pointer tip
 * - Soft blurred black drop shadow behind content + label (no accent colour, no icon)
 */
function createDragCardCanvas(photoImg) {
  const S = 768;
  const canvas = document.createElement("canvas");
  canvas.width = S;
  canvas.height = S;
  const ctx = canvas.getContext("2d");

  function draw({ mode, opacity }) {
    ctx.clearRect(0, 0, S, S);
    if (opacity <= 0.004) return;

    ctx.save();
    ctx.globalAlpha = opacity;

    const pad = 24;
    const labelGap = 16;
    const labelH = 28;
    const labelFont = '400 24px "Gen Interface JP", sans-serif';
    const textFont = '500 25px "Gen Interface JP", sans-serif';

    let contentW;
    let contentH;
    if (mode === "image") {
      contentW = 264;
      contentH = 198; // exact 4:3 matching blog thumbnail
    } else {
      ctx.font = textFont;
      contentW = Math.min(480, Math.ceil(ctx.measureText(BLOG_DRAG_SNIPPET).width) + 16);
      contentH = 34;
    }

    const contentCenterY = S / 2;
    const contentTop = contentCenterY - contentH / 2;
    const boxW = Math.max(contentW, 210) + pad * 2;
    const boxH = contentH + labelGap + labelH + pad * 2;
    const boxX = (S - boxW) / 2;
    const boxY = contentTop - pad;

    for (const [alpha, blur] of [
      [0.42, 46],
      [0.36, 22],
    ]) {
      ctx.save();
      ctx.fillStyle = `rgba(0, 0, 0, ${alpha})`;
      ctx.filter = `blur(${blur}px)`;
      roundRectPath(ctx, boxX + 6, boxY + 6, boxW - 12, boxH - 12, 24);
      ctx.fill();
      ctx.restore();
    }

    if (mode === "image") {
      const imgX = (S - contentW) / 2;
      drawPhotoCover(ctx, photoImg, imgX, contentTop, contentW, contentH, 12);
    } else {
      ctx.font = textFont;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillStyle = "#ffffff";
      ctx.fillText(BLOG_DRAG_SNIPPET, S / 2, contentCenterY);
    }

    ctx.font = labelFont;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillStyle = "rgba(255, 255, 255, 0.82)";
    ctx.fillText("Release to send", S / 2, contentTop + contentH + labelGap + labelH / 2);

    ctx.restore();
  }

  return { canvas, draw };
}

/**
 * Frameless rounded-corner jellyfish photograph that appears cleanly in VR world space
 * when released outside the mirrored panel (no border frame, subtle soft shadow).
 */
function createSpawnedPhotoObject(photoImg, theme) {
  const PAD = 36;
  const W = 800;
  const H = 600; // exact 4:3 matching blog thumbnail
  const canvas = document.createElement("canvas");
  canvas.width = W + PAD * 2;
  canvas.height = H + PAD * 2;
  const ctx = canvas.getContext("2d");

  ctx.save();
  ctx.shadowColor = theme === "dark" ? "rgba(0, 0, 0, 0.52)" : "rgba(0, 0, 0, 0.18)";
  ctx.shadowBlur = 28;
  ctx.shadowOffsetY = 8;
  ctx.fillStyle = "#000000";
  roundRectPath(ctx, PAD + 1, PAD + 1, W - 2, H - 2, 27);
  ctx.fill();
  ctx.restore();

  drawPhotoCover(ctx, photoImg, PAD, PAD, W, H, 28);

  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.needsUpdate = true;

  const mat = new THREE.MeshBasicMaterial({
    map: tex,
    transparent: true,
    opacity: 0,
    depthWrite: false,
  });
  const planeW = 0.52 * ((W + PAD * 2) / W);
  const planeH = 0.52 * (H / W) * ((H + PAD * 2) / H);
  const mesh = new THREE.Mesh(new THREE.PlaneGeometry(planeW, planeH), mat);
  mesh.renderOrder = 12;

  return {
    mesh,
    setOpacity(alpha) {
      mat.opacity = alpha;
      mesh.visible = alpha > 0.004;
    },
    setAnisotropy(aniso) {
      tex.anisotropy = aniso;
    },
  };
}

/**
 * Minimalist stroke-free VR game input-field UI panel built strictly with tonal surface layers
 * and soft elevation shadow (no strokes/borders, no gradients).
 */
function createGameInputPanel(theme, pal) {
  const PAD = 32;
  const W = 920;
  const H = 296;
  const canvas = document.createElement("canvas");
  canvas.width = W + PAD * 2;
  canvas.height = H + PAD * 2;
  const ctx = canvas.getContext("2d");
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;

  const inputFont = '400 30px "Gen Interface JP", sans-serif';
  const btnRect = { x: W - 188, y: 208, w: 152, h: 56 };
  const totalW = W + PAD * 2;
  const totalH = H + PAD * 2;
  const btnCenterUV = {
    u: (PAD + btnRect.x + btnRect.w / 2) / totalW,
    v: (PAD + btnRect.y + btnRect.h / 2) / totalH,
  };
  const btnUVRect = {
    uMin: (PAD + btnRect.x) / totalW,
    uMax: (PAD + btnRect.x + btnRect.w) / totalW,
    vMin: (PAD + btnRect.y) / totalH,
    vMax: (PAD + btnRect.y + btnRect.h) / totalH,
  };

  function draw({ opacity, pasted, caretVisible, btnHover, btnPressed }) {
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    if (opacity <= 0.004) return;

    ctx.save();
    ctx.globalAlpha = opacity;

    // Soft elevation shadow + flat outer card surface (no stroke)
    ctx.save();
    ctx.shadowColor = theme === "dark" ? "rgba(0, 0, 0, 0.48)" : "rgba(0, 0, 0, 0.14)";
    ctx.shadowBlur = 24;
    ctx.shadowOffsetY = 6;
    ctx.fillStyle = pal.gamePanelBg;
    roundRectPath(ctx, PAD, PAD, W, H, 28);
    ctx.fill();
    ctx.restore();

    ctx.save();
    ctx.translate(PAD, PAD);

    // Minimalist top row (flat geometric mark + title bar)
    ctx.fillStyle = pal.muted;
    roundRectPath(ctx, 36, 36, 22, 22, 6);
    ctx.fill();
    ctx.fillStyle = pal.textLow;
    roundRectPath(ctx, 72, 41, 148, 12, 6);
    ctx.fill();

    // Stroke-free tonal input field surface
    const fx = 36;
    const fy = 90;
    const fw = W - 72;
    const fh = 96;
    ctx.fillStyle = pal.gameFieldBg;
    roundRectPath(ctx, fx, fy, fw, fh, 18);
    ctx.fill();

    // Input contents + blinking caret
    ctx.font = inputFont;
    ctx.textAlign = "left";
    ctx.textBaseline = "middle";
    const textStartX = fx + 28;
    const textCenterY = fy + fh / 2;

    let caretX = textStartX;
    if (pasted) {
      ctx.fillStyle = pal.text;
      ctx.fillText(BLOG_DRAG_TEXT, textStartX, textCenterY);
      caretX = textStartX + ctx.measureText(BLOG_DRAG_TEXT).width + 3;
    }

    if (caretVisible) {
      ctx.fillStyle = pal.text;
      roundRectPath(ctx, caretX, textCenterY - 19, 3, 38, 1.5);
      ctx.fill();
    }

    // Minimalist flat tonal action pill on bottom-right (reacts subtly to hover / click)
    const bx = btnRect.x;
    const by = btnRect.y;
    const bw = btnRect.w;
    const bh = btnRect.h;
    ctx.save();
    if (btnPressed) {
      const bcx = bx + bw / 2;
      const bcy = by + bh / 2;
      ctx.translate(bcx, bcy);
      ctx.scale(0.94, 0.94);
      ctx.translate(-bcx, -bcy);
    }
    let pillBg = pal.cardRaised;
    if (pasted) {
      pillBg = btnPressed ? pal.muted : btnHover ? pal.textLow : pal.text;
    }
    ctx.fillStyle = pillBg;
    roundRectPath(ctx, bx, by, bw, bh, bh / 2);
    ctx.fill();
    ctx.fillStyle = pasted ? pal.bg : pal.muted;
    roundRectPath(ctx, bx + (bw - 64) / 2, by + (bh - 12) / 2, 64, 12, 6);
    ctx.fill();
    ctx.restore();

    ctx.restore();
    ctx.restore();

    tex.needsUpdate = true;
  }

  const planeW = 0.78;
  const planeH = planeW * ((H + PAD * 2) / (W + PAD * 2));
  const mesh = new THREE.Mesh(
    new THREE.PlaneGeometry(planeW, planeH),
    new THREE.MeshBasicMaterial({ map: tex, transparent: true, depthWrite: false }),
  );
  mesh.renderOrder = 14;

  return {
    mesh,
    planeW,
    planeH,
    btnCenterUV,
    btnUVRect,
    draw,
    setAnisotropy(aniso) {
      tex.anisotropy = aniso;
    },
  };
}

/**
 * Exact replica of nyaw's panel cursor (apps/nyaw/crates/screens/beam/src/lib.rs Cursor):
 * Pure white dot (0xffffffd0) with crisp dark outline (0x000000a0).
 */
function createCursorCanvas() {
  const S = 128;
  const canvas = document.createElement("canvas");
  canvas.width = S;
  canvas.height = S;
  const ctx = canvas.getContext("2d");

  const c = S / 2;
  const dotR = 26;
  ctx.fillStyle = "rgba(255, 255, 255, 0.82)";
  ctx.strokeStyle = "rgba(0, 0, 0, 0.63)";
  ctx.lineWidth = 8;
  ctx.beginPath();
  ctx.arc(c, c, dotR, 0, Math.PI * 2);
  ctx.fill();
  ctx.stroke();

  return canvas;
}

/**
 * Clean achromatic cyclorama sky dome.
 */
function createSkyDome(pal) {
  const geo = new THREE.SphereGeometry(40, 32, 24);
  const mat = new THREE.ShaderMaterial({
    side: THREE.BackSide,
    depthWrite: false,
    uniforms: {
      uTop: { value: new THREE.Color(pal.skyTop) },
      uHorizon: { value: new THREE.Color(pal.skyHorizon) },
      uBottom: { value: new THREE.Color(pal.skyBottom) },
    },
    vertexShader: `
      varying vec3 vDir;
      void main() {
        vDir = normalize(position);
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }
    `,
    fragmentShader: `
      uniform vec3 uTop;
      uniform vec3 uHorizon;
      uniform vec3 uBottom;
      varying vec3 vDir;
      void main() {
        float y = vDir.y;
        vec3 col = y >= 0.0
          ? mix(uHorizon, uTop, pow(clamp(y * 1.6, 0.0, 1.0), 0.75))
          : mix(uHorizon, uBottom, pow(clamp(-y * 2.0, 0.0, 1.0), 0.8));
        gl_FragColor = vec4(col, 1.0);
        #include <colorspace_fragment>
      }
    `,
  });
  return new THREE.Mesh(geo, mat);
}

/**
 * Plain solid achromatic matte floor (NO grid) with soft grounded shadows underneath the
 * floating 3D nyaw panels and the right-side in-game VR objects.
 */
function createPlainFloor(pal, gameShadowXZ) {
  const geo = new THREE.PlaneGeometry(44, 44);
  geo.rotateX(-Math.PI / 2);
  const mat = new THREE.ShaderMaterial({
    transparent: false,
    depthWrite: true,
    uniforms: {
      uCenter: { value: new THREE.Color(pal.floorCenter) },
      uEdge: { value: new THREE.Color(pal.floorEdge) },
      uFog: { value: new THREE.Color(pal.fog) },
      uShadowAlpha: { value: pal.floorShadowAlpha },
      uGameShadow: { value: 0.0 },
      uGameShadowXZ: { value: new THREE.Vector2(...gameShadowXZ) },
    },
    vertexShader: `
      varying vec3 vWorld;
      void main() {
        vec4 wp = modelMatrix * vec4(position, 1.0);
        vWorld = wp.xyz;
        gl_Position = projectionMatrix * viewMatrix * wp;
      }
    `,
    fragmentShader: `
      uniform vec3 uCenter;
      uniform vec3 uEdge;
      uniform vec3 uFog;
      uniform float uShadowAlpha;
      uniform float uGameShadow;
      uniform vec2 uGameShadowXZ;
      varying vec3 vWorld;

      void main() {
        vec2 poolOffset = vWorld.xz - vec2(-0.05, -1.32);
        float poolDist = length(poolOffset);
        float pool = exp(-poolDist * poolDist * 0.065);
        vec3 col = mix(uEdge, uCenter, pool);

        // Soft grounded shadow beneath the floating 3D nyaw panel rig
        vec2 sh = (vWorld.xz - vec2(-0.42, -1.28)) / vec2(0.88, 0.32);
        float shadow = exp(-dot(sh, sh) * 1.45) * uShadowAlpha;

        // Soft grounded shadow beneath the right-side VR game photo / input panel when visible
        vec2 gsh = (vWorld.xz - uGameShadowXZ) / vec2(0.52, 0.24);
        shadow += exp(-dot(gsh, gsh) * 1.6) * uShadowAlpha * 0.55 * uGameShadow;

        col *= (1.0 - clamp(shadow, 0.0, 0.78));

        float camDist = length(vWorld.xz);
        float fogAmt = smoothstep(5.5, 19.0, camDist) * 0.72;
        col = mix(col, uFog, fogAmt);

        gl_FragColor = vec4(col, 1.0);
        #include <colorspace_fragment>
      }
    `,
  });
  const mesh = new THREE.Mesh(geo, mat);
  mesh.position.y = -1.16;
  return mesh;
}

/**
 * Exact replica of nyaw's beam::Laser (apps/nyaw/crates/screens/beam/src/lib.rs).
 */
function createNyawLaser(theme) {
  const geo = new THREE.PlaneGeometry(1, 1, 1, 1);
  geo.translate(0.5, 0, 0);
  const mat = new THREE.ShaderMaterial({
    transparent: true,
    depthWrite: false,
    side: THREE.DoubleSide,
    uniforms: {
      uLength: { value: 1.25 },
      uWidth: { value: 0.0046 },
      uBaseAlpha: { value: 0.816 },
      uOutlineAlpha: { value: theme === "light" ? 0.24 : 0.0 },
    },
    vertexShader: `
      varying vec2 vUv;
      void main() {
        vUv = uv;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }
    `,
    fragmentShader: `
      uniform float uLength;
      uniform float uWidth;
      uniform float uBaseAlpha;
      uniform float uOutlineAlpha;
      varying vec2 vUv;

      void main() {
        float x = vUv.x;
        float dy = abs(vUv.y - 0.5) * 2.0;

        float capLen = (uWidth * 0.5) / max(uLength, 0.02);
        float shape = 1.0;
        if (x < capLen) {
          float nx = (capLen - x) / capLen;
          float r = length(vec2(nx, dy));
          shape = 1.0 - smoothstep(0.86, 1.0, r);
        } else {
          shape = 1.0 - smoothstep(0.84, 1.0, dy);
        }

        float fade = 1.0 - sin(clamp(x, 0.0, 1.0) * 1.5707963);
        float isEdge = smoothstep(0.58, 0.9, dy) * uOutlineAlpha;
        vec3 col = mix(vec3(1.0), vec3(0.15), isEdge);
        float alpha = (uBaseAlpha + isEdge * 0.4) * fade * shape;
        gl_FragColor = vec4(col, clamp(alpha, 0.0, 1.0));
      }
    `,
  });
  const mesh = new THREE.Mesh(geo, mat);
  mesh.renderOrder = 30;
  return mesh;
}

function orientLaserRibbon(mesh, start, dirNorm, visibleLen, cameraPos, width) {
  const end = start.clone().addScaledVector(dirNorm, visibleLen);
  const mid = new THREE.Vector3().addVectors(start, end).multiplyScalar(0.5);
  const toCam = new THREE.Vector3().subVectors(cameraPos, mid).normalize();
  const yAxis = new THREE.Vector3().crossVectors(toCam, dirNorm).normalize();
  const zAxis = new THREE.Vector3().crossVectors(dirNorm, yAxis).normalize();

  const basis = new THREE.Matrix4().makeBasis(
    dirNorm.clone().multiplyScalar(visibleLen),
    yAxis.multiplyScalar(width),
    zAxis,
  );
  mesh.matrixAutoUpdate = false;
  mesh.matrix.copy(basis);
  mesh.matrix.setPosition(start);
  mesh.material.uniforms.uLength.value = visibleLen;
  mesh.material.uniforms.uWidth.value = width;
}

/**
 * Critically damped spring tracker pre-warmed over 2 full cycles for organic inertia and 100% seamless loop.
 */
function buildPeriodicSpringTrack(sampleTarget, totalFrames, fps, stiffness, damping) {
  const dt = 1 / fps;
  let pos = sampleTarget(0).clone();
  let vel = new THREE.Vector3();
  const step = (target) => {
    const acc = target.clone().sub(pos).multiplyScalar(stiffness).addScaledVector(vel, -damping);
    vel.addScaledVector(acc, dt);
    pos.addScaledVector(vel, dt);
  };
  for (let pass = 0; pass < 2; pass++) {
    for (let i = 0; i < totalFrames; i++) {
      step(sampleTarget(i / fps));
    }
  }
  const samples = Array.from({ length: totalFrames }, () => {
    return null;
  });
  for (let i = 0; i < totalFrames; i++) {
    step(sampleTarget(i / fps));
    samples[i] = pos.clone();
  }
  return samples;
}

function sampleLoopTrack(samples, timeSec) {
  const total = samples.length;
  const exact = (((timeSec % DURATION) + DURATION) % DURATION) * FPS;
  const i0 = Math.floor(exact) % total;
  const i1 = (i0 + 1) % total;
  const frac = exact - Math.floor(exact);
  return new THREE.Vector3().lerpVectors(samples[i0], samples[i1], frac);
}

export async function createForwardScene({
  canvas,
  theme = "dark",
  variant = "wide",
  platesBase = "./plates",
}) {
  const pal = PALETTES[theme];
  if (!pal) throw new Error(`Unknown theme: ${theme}`);
  const cfg = VARIANTS[variant];
  if (!cfg) throw new Error(`Unknown variant: ${variant}`);

  const base = `${platesBase}/${theme}`;
  const [sceneQuads, barImg, navImg, photoImg] = await Promise.all([
    fetch(`${base}/scene.json`).then((r) => r.json()),
    loadImage(`${base}/dashboard.webp`),
    loadImage(`${base}/nav-bar.webp`),
    loadImage("./jellyfish.webp"),
  ]);

  const findQuad = (role) => {
    const q = sceneQuads.find((item) => item.role === role);
    if (!q) throw new Error(`Missing role ${role} in scene.json`);
    return q;
  };
  const screenQuad = findQuad("screen");
  const navQuad = findQuad("nav-bar");
  const barQuad = findQuad("dashboard");

  const renderer = new THREE.WebGLRenderer({
    canvas,
    antialias: true,
    alpha: false,
    preserveDrawingBuffer: true,
    powerPreference: "high-performance",
  });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  renderer.toneMapping = THREE.NoToneMapping;
  const maxAniso = renderer.capabilities.getMaxAnisotropy();

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(cfg.fov, canvas.width / canvas.height, 0.05, 80);

  // Simple achromatic 3D environment: sky cyclorama + plain matte floor
  scene.add(createSkyDome(pal));
  const floorMesh = createPlainFloor(pal, [cfg.gameObjPos[0], cfg.gameObjPos[2]]);
  scene.add(floorMesh);

  // 3D-arranged nyaw panel rig
  const rig = new THREE.Group();
  rig.position.set(-0.36, 0.05, 0.04);
  rig.rotation.y = 0.21;
  scene.add(rig);

  // nyaw anchors the nav-bar quad top edge to the visible bottom edge of its owner panel
  // (`anchor = screen.pos - up * (screen.height / 2 - face_margin)`). Derive `faceMargin`
  // directly from `scene.json` so the blog panel never overlaps the nav-bar regardless of
  // whether the captured screen quad included `PANEL_MARGIN`.
  const screenQuat = new THREE.Quaternion(...screenQuad.orientation);
  const screenUp = new THREE.Vector3(0, 1, 0).applyQuaternion(screenQuat);
  const navPos = new THREE.Vector3(...navQuad.position);
  const screenPos = new THREE.Vector3(...screenQuad.position);
  const navTopAlongUp = navPos.clone().sub(screenPos).dot(screenUp) + navQuad.height / 2;
  const rawMargin = Math.max(0, navTopAlongUp + screenQuad.height / 2);
  const maxMargin = Math.min(screenQuad.width, screenQuad.height) * 0.25;
  const faceMargin = Math.min(rawMargin, maxMargin);
  const visibleW = screenQuad.width - faceMargin * 2;
  const visibleH = screenQuad.height - faceMargin * 2;
  const blog = createBlogCanvas(theme, pal, photoImg, visibleW / visibleH);
  const blogTex = new THREE.CanvasTexture(blog.canvas);
  blogTex.colorSpace = THREE.SRGBColorSpace;
  blogTex.anisotropy = maxAniso;

  const panelPlaneW = visibleW * (1 + blog.padFracX * 2);
  const panelPlaneH = visibleH * (1 + blog.padFracY * 2);

  const screenMesh = new THREE.Mesh(
    new THREE.PlaneGeometry(panelPlaneW, panelPlaneH),
    new THREE.MeshBasicMaterial({ map: blogTex, transparent: true }),
  );
  screenMesh.position.set(...screenQuad.position);
  screenMesh.quaternion.set(...screenQuad.orientation);
  screenMesh.renderOrder = 4;
  rig.add(screenMesh);

  // 2. Native 60 FPS nyaw nav-bar morph
  const navBarUI = createNavBarCanvas(navImg, pal);
  const navTex = new THREE.CanvasTexture(navBarUI.canvas);
  navTex.colorSpace = THREE.SRGBColorSpace;
  navTex.anisotropy = maxAniso;

  const navMesh = new THREE.Mesh(
    new THREE.PlaneGeometry(navQuad.width, navQuad.height),
    new THREE.MeshBasicMaterial({ map: navTex, transparent: true, depthWrite: false }),
  );
  navMesh.position.set(...navQuad.position);
  navMesh.quaternion.set(...navQuad.orientation);
  navMesh.renderOrder = 6;
  rig.add(navMesh);

  // 3. Real nyaw dashboard bar (tilted 30° toward HMD)
  const barTex = new THREE.Texture(barImg);
  barTex.colorSpace = THREE.SRGBColorSpace;
  barTex.anisotropy = maxAniso;
  barTex.needsUpdate = true;

  const barMesh = new THREE.Mesh(
    new THREE.PlaneGeometry(barQuad.width, barQuad.height),
    new THREE.MeshBasicMaterial({ map: barTex, transparent: true, depthWrite: false }),
  );
  barMesh.position.set(...barQuad.position);
  barMesh.quaternion.set(...barQuad.orientation);
  barMesh.renderOrder = 8;
  rig.add(barMesh);

  // 4. In-world VR game spawned frameless rounded jellyfish photo (Transfer #1 destination)
  const spawnedPhoto = createSpawnedPhotoObject(photoImg, theme);
  spawnedPhoto.setAnisotropy(maxAniso);
  const gameObjPos = new THREE.Vector3(...cfg.gameObjPos);
  spawnedPhoto.mesh.position.copy(gameObjPos);
  spawnedPhoto.mesh.rotation.y = -0.22;
  scene.add(spawnedPhoto.mesh);

  // 5. In-world VR game input field UI (Transfer #2 destination — instant paste!)
  const gameInput = createGameInputPanel(theme, pal);
  gameInput.setAnisotropy(maxAniso);
  gameInput.mesh.position.set(...cfg.gameInputPos);
  gameInput.mesh.rotation.y = -0.22;
  scene.add(gameInput.mesh);

  // 6. Exact nyaw panel cursor (placed in world space so it works seamlessly on both the blog panel & game input panel)
  const cursorCanvas = createCursorCanvas();
  const cursorTex = new THREE.CanvasTexture(cursorCanvas);
  cursorTex.colorSpace = THREE.SRGBColorSpace;
  const cursorMesh = new THREE.Mesh(
    new THREE.PlaneGeometry(0.026, 0.026),
    new THREE.MeshBasicMaterial({ map: cursorTex, transparent: true, depthWrite: false }),
  );
  cursorMesh.renderOrder = 25;
  scene.add(cursorMesh);

  // 7. Exact nyaw laser beam
  const laserMesh = createNyawLaser(theme);
  scene.add(laserMesh);

  // 8. Exact nyaw DragLayer ("Release to send" dead-center on pointer tip)
  const dragCardUI = createDragCardCanvas(photoImg);
  const dragCardTex = new THREE.CanvasTexture(dragCardUI.canvas);
  dragCardTex.colorSpace = THREE.SRGBColorSpace;
  dragCardTex.anisotropy = maxAniso;
  const dragCardMesh = new THREE.Mesh(
    new THREE.PlaneGeometry(0.648, 0.648),
    new THREE.MeshBasicMaterial({
      map: dragCardTex,
      transparent: true,
      depthWrite: false,
      depthTest: false,
    }),
  );
  dragCardMesh.renderOrder = 40;
  scene.add(dragCardMesh);

  // Screen & Game Input plane math
  rig.updateMatrixWorld(true);
  screenMesh.updateMatrixWorld(true);
  gameInput.mesh.updateMatrixWorld(true);
  const screenWorldMatrixInv = new THREE.Matrix4().copy(screenMesh.matrixWorld).invert();
  const screenWorldQuat = screenMesh.getWorldQuaternion(new THREE.Quaternion());
  const screenWorldNormal = new THREE.Vector3(0, 0, 1).applyQuaternion(screenWorldQuat);
  const screenPlane = new THREE.Plane().setFromNormalAndCoplanarPoint(
    screenWorldNormal,
    screenMesh.getWorldPosition(new THREE.Vector3()),
  );

  const gameInputInv = new THREE.Matrix4().copy(gameInput.mesh.matrixWorld).invert();
  const gameInputQuat = gameInput.mesh.getWorldQuaternion(new THREE.Quaternion());
  const gameInputNormal = new THREE.Vector3(0, 0, 1).applyQuaternion(gameInputQuat);
  const gameInputPlane = new THREE.Plane().setFromNormalAndCoplanarPoint(
    gameInputNormal,
    gameInput.mesh.getWorldPosition(new THREE.Vector3()),
  );

  function panelUVToWorld(u, v, zOffset = 0) {
    const localX = (u - 0.5) * visibleW;
    const localY = (0.5 - v) * visibleH;
    return screenMesh.localToWorld(new THREE.Vector3(localX, localY, zOffset));
  }

  function worldToPanelUV(worldPoint) {
    const local = worldPoint.clone().applyMatrix4(screenWorldMatrixInv);
    return {
      u: local.x / visibleW + 0.5,
      v: 0.5 - local.y / visibleH,
    };
  }

  function worldToGameInputUV(worldPoint) {
    const local = worldPoint.clone().applyMatrix4(gameInputInv);
    return {
      u: local.x / gameInput.planeW + 0.5,
      v: 0.5 - local.y / gameInput.planeH,
    };
  }

  // Exact 3D world position of the bottom-right submit button on the VR game input panel
  const gameBtnWorld = gameInput.mesh.localToWorld(
    new THREE.Vector3(
      (gameInput.btnCenterUV.u - 0.5) * gameInput.planeW,
      (0.5 - gameInput.btnCenterUV.v) * gameInput.planeH,
      0,
    ),
  );

  // Key 3D waypoints
  const restWorld = panelUVToWorld(0.68, 0.88, 0);
  const imgWorld = panelUVToWorld(blog.imageCenterUV.u, blog.imageCenterUV.v, 0);
  const imgEdgeWorld = panelUVToWorld(1.04, blog.imageCenterUV.v - 0.03, 0);
  const imgDropWorld = new THREE.Vector3(...cfg.imgDropWorld);

  const textStartWorld = panelUVToWorld(blog.textStartUV.u, blog.textStartUV.v, 0);
  const textEndWorld = panelUVToWorld(blog.textEndUV.u, blog.textEndUV.v, 0);
  const textMidWorld = panelUVToWorld(blog.textMidUV.u, blog.textMidUV.v, 0);
  const textEdgeWorld = panelUVToWorld(1.04, blog.textMidUV.v - 0.04, 0);
  const textDropWorld = new THREE.Vector3(...cfg.textDropWorld);

  // 指先の動きを、区間（終わりの時刻）ごとに並べる。上から最初に当たった区間を使う
  const pointerSegments = [
    [T1_IMG_ARRIVE, arc(restWorld, imgWorld, 0, T1_IMG_ARRIVE, 0.05, -0.025)],
    [T1_DRAG_START, hold(imgWorld)],
    [T1_EXIT_PANEL, arc(imgWorld, imgEdgeWorld, T1_DRAG_START, T1_EXIT_PANEL, 0, 0.02)],
    [T1_RELEASE, settle(imgEdgeWorld, imgDropWorld, T1_EXIT_PANEL)],
    [T1_RETURN_START, hold(imgDropWorld)],
    [
      T2_SEL_START - 0.17,
      arc(imgDropWorld, textStartWorld, T1_RETURN_START, T2_SEL_START - 0.17, 0, -0.045),
    ],
    [T2_SEL_START, hold(textStartWorld)],
    // Smooth horizontal drag across the blog text line
    [T2_SEL_END, arc(textStartWorld, textEndWorld, T2_SEL_START, T2_SEL_END, 0, 0)],
    // Brief natural beat at the end of selection so spring cursor reaches the last character cleanly
    [T2_SEL_LOCK, hold(textEndWorld)],
    [T2_GRAB_READY, arc(textEndWorld, textMidWorld, T2_SEL_LOCK, T2_GRAB_READY, 0, 0.016)],
    [T2_DRAG_START, hold(textMidWorld)],
    [T2_EXIT_PANEL, arc(textMidWorld, textEdgeWorld, T2_DRAG_START, T2_EXIT_PANEL, 0, 0.02)],
    [T2_RELEASE, settle(textEdgeWorld, textDropWorld, T2_EXIT_PANEL)],
    [T2_BTN_MOVE_START, hold(textDropWorld)],
    // Smoothly move pointer onto the bottom-right button of the VR game input panel
    [T2_BTN_ARRIVE, arc(textDropWorld, gameBtnWorld, T2_BTN_MOVE_START, T2_BTN_ARRIVE, 0, -0.015)],
    // Hold steady on the button to press & close the input panel
    [T2_LOOP_RETURN, hold(gameBtnWorld)],
    [Infinity, arc(gameBtnWorld, restWorld, T2_LOOP_RETURN, DURATION, 0, -0.05)],
  ];

  function rawPointerTarget(t) {
    const p = new THREE.Vector3();
    pointerSegments.find(([end]) => t < end)[1](p, t);
    return p;
  }

  // Precompute spring-smoothed periodic tracks for organic pointer & trailing HMD gaze
  const TOTAL_FRAMES = Math.round(DURATION * FPS);
  const pointerTrack = buildPeriodicSpringTrack(rawPointerTarget, TOTAL_FRAMES, FPS, 150, 24.5);

  const gazeTrack = buildPeriodicSpringTrack(
    (t) => {
      const ptr = sampleLoopTrack(pointerTrack, t);
      if (variant === "about") {
        return new THREE.Vector3(aboutFocusX(t), lerp(-0.08, ptr.y, 0.2), -1.3);
      }
      return new THREE.Vector3(lerp(-0.14, ptr.x, 0.24), lerp(-0.1, ptr.y, 0.18), -1.3);
    },
    TOTAL_FRAMES,
    FPS,
    cfg.gazeStiffness,
    cfg.gazeDamping,
  );

  // Precompute per-frame nav-bar state and EXACT cursor-locked text selection character counts
  const navTrack = new Float32Array(TOTAL_FRAMES);
  const selTrack = new Int32Array(TOTAL_FRAMES);

  function computeHandOrigin(tipWorld, headSwayX, headSwayY) {
    return new THREE.Vector3(
      0.26 + (tipWorld.x + 0.1) * 0.12 + headSwayX * 0.5,
      cfg.handY + (tipWorld.y + 0.05) * 0.08 + headSwayY * 0.5,
      cfg.handZ,
    );
  }

  function computeHitUVAt(t) {
    const phase = (t / DURATION) * Math.PI * 2;
    const headSwayX = Math.sin(phase) * 0.01 + Math.sin(phase * 3 + 0.6) * 0.0035;
    const headSwayY = Math.cos(phase * 2) * 0.005 + Math.sin(phase * 4 + 1.1) * 0.002;
    const tipWorld = sampleLoopTrack(pointerTrack, t);
    const handOrigin = computeHandOrigin(tipWorld, headSwayX, headSwayY);
    const rayDir = new THREE.Vector3().subVectors(tipWorld, handOrigin).normalize();
    const hitPoint = new THREE.Vector3();
    const hitsPlane =
      new THREE.Ray(handOrigin, rayDir).intersectPlane(screenPlane, hitPoint) !== null;
    if (!hitsPlane) return null;
    return worldToPanelUV(hitPoint);
  }

  // Warm up nav-bar state over 1 full cycle for seamless loop
  let navState = 0;
  const navRate = 1 / (NAV_MORPH_SEC * FPS);
  const stepNav = (t) => {
    const uv = computeHitUVAt(t);
    const carrying = (t >= T1_CARD_IN && t < T1_RELEASE) || (t >= T2_CARD_IN && t < T2_RELEASE);
    const onScreen = !carrying && uv !== null && uv.u >= 0 && uv.u <= 1 && uv.v >= 0 && uv.v <= 1;
    navState = onScreen ? Math.min(1, navState + navRate) : Math.max(0, navState - navRate);
    return navState;
  };
  for (let i = 0; i < TOTAL_FRAMES; i++) stepNav(i / FPS);

  // Compute exact cursor-locked character selection across the cycle
  for (let i = 0; i < TOTAL_FRAMES; i++) {
    const t = i / FPS;
    navTrack[i] = stepNav(t);

    if (t < T2_SEL_START || t >= T2_RELEASE + 0.3) {
      selTrack[i] = 0;
    } else if (t <= T2_SEL_LOCK) {
      const uv = computeHitUVAt(t);
      selTrack[i] = uv ? blog.cursorUToCharCount(uv.u) : 0;
    } else {
      selTrack[i] = BLOG_DRAG_TEXT.length;
    }
  }

  let lastSelChars = -1;
  let lastHadGhost = false;
  let lastNavOpen = -1;

  // 頭の揺れと視線から、HMD のカメラの姿勢を決める
  function poseCamera(t) {
    const phase = (t / DURATION) * Math.PI * 2;
    const headSwayX = Math.sin(phase) * 0.01 + Math.sin(phase * 3 + 0.6) * 0.0035;
    const headSwayY = Math.cos(phase * 2) * 0.005 + Math.sin(phase * 4 + 1.1) * 0.002;
    const lookTarget = sampleLoopTrack(gazeTrack, t);

    camera.position.set(
      (lookTarget.x + 0.14) * cfg.cameraFollowX + headSwayX,
      0.01 + headSwayY,
      cfg.cameraZ,
    );
    camera.lookAt(lookTarget);
    camera.updateMatrixWorld(true);
    return { headSwayX, headSwayY };
  }

  // 指先と手の位置からレーザーの向きを決め、ブログのパネルに当たる所を求める
  function aimLaser(t, { headSwayX, headSwayY }) {
    const tipWorld = sampleLoopTrack(pointerTrack, t);
    const handOrigin = computeHandOrigin(tipWorld, headSwayX, headSwayY);

    const rayDir = new THREE.Vector3().subVectors(tipWorld, handOrigin);
    const tipDist = Math.max(rayDir.length(), 0.05);
    rayDir.divideScalar(tipDist);

    const hitPoint = new THREE.Vector3();
    const hitsPlane =
      new THREE.Ray(handOrigin, rayDir).intersectPlane(screenPlane, hitPoint) !== null;
    const hitUV = hitsPlane ? worldToPanelUV(hitPoint) : null;
    const onPanel = hitUV !== null && hitUV.u >= 0 && hitUV.u <= 1 && hitUV.v >= 0 && hitUV.v <= 1;
    return { tipWorld, handOrigin, rayDir, tipDist, hitPoint, hitUV, onPanel };
  }

  // Blog panel update (pixel-locked character selection + real OS translucent drag ghost inside panel)
  function updateBlog(t, frameIdx, hitUV) {
    const selChars = selTrack[frameIdx];
    const imgGhostAlpha =
      smoothstep(T1_DRAG_START, T1_DRAG_START + 0.08, t) *
      (1 - smoothstep(T1_EXIT_PANEL, T1_CARD_IN + 0.06, t));
    const txtGhostAlpha =
      smoothstep(T2_DRAG_START, T2_DRAG_START + 0.08, t) *
      (1 - smoothstep(T2_EXIT_PANEL, T2_CARD_IN + 0.06, t));
    const ghostAlpha = Math.max(imgGhostAlpha, txtGhostAlpha);
    const dragGhost =
      ghostAlpha > 0.004 && hitUV
        ? {
            mode: imgGhostAlpha >= txtGhostAlpha ? "image" : "text",
            u: hitUV.u,
            v: hitUV.v,
            alpha: ghostAlpha,
          }
        : null;

    if (selChars !== lastSelChars || dragGhost !== null || lastHadGhost) {
      lastSelChars = selChars;
      lastHadGhost = dragGhost !== null;
      blog.draw({ selectedChars: selChars, dragGhost });
      blogTex.needsUpdate = true;
    }
  }

  // Native 60 FPS nyaw nav-bar morph
  function updateNavBar(frameIdx, nextIdx, frac) {
    const navOpen = lerp(navTrack[frameIdx], navTrack[nextIdx], frac);
    if (Math.abs(navOpen - lastNavOpen) > 0.0005) {
      lastNavOpen = navOpen;
      navBarUI.draw(navOpen);
      navTex.needsUpdate = true;
    }
  }

  // nyaw DragLayer (Transfer #1 = Jellyfish photo, Transfer #2 = Selected text). 返り値は不透明度
  function updateDragCard(t, tipWorld) {
    const imgIn = smoothstep(T1_CARD_IN, T1_CARD_IN + 0.2, t);
    const imgOut = 1 - smoothstep(T1_RELEASE, T1_RELEASE + 0.2, t);
    const imgAlpha = imgIn * imgOut;

    const txtIn = smoothstep(T2_CARD_IN, T2_CARD_IN + 0.2, t);
    const txtOut = 1 - smoothstep(T2_RELEASE, T2_RELEASE + 0.2, t);
    const txtAlpha = txtIn * txtOut;

    const dragAlpha = Math.max(imgAlpha, txtAlpha);
    const dragMode = imgAlpha >= txtAlpha ? "image" : "text";

    if (dragAlpha > 0.004) {
      dragCardMesh.visible = true;
      dragCardMesh.position.copy(tipWorld);
      dragCardMesh.quaternion.copy(camera.quaternion);
      dragCardUI.draw({ mode: dragMode, opacity: dragAlpha });
      dragCardTex.needsUpdate = true;
    } else {
      dragCardMesh.visible = false;
    }
    return dragAlpha;
  }

  // VR Game Transfer #1: Spawned 3D jellyfish photo in VR world space. 返り値は不透明度
  function updateSpawnedPhoto(t) {
    const spawnIn = smoothstep(T1_RELEASE + 0.04, T1_RELEASE + 0.3, t);
    const spawnOut = 1 - smoothstep(T1_SPAWN_FADE_OUT, T1_SPAWN_FADE_OUT + 0.34, t);
    const spawnAlpha = spawnIn * spawnOut;
    spawnedPhoto.setOpacity(spawnAlpha);
    if (spawnAlpha > 0.004) {
      const s = lerp(0.92, 1.0, easeOutCubic(spawnIn));
      spawnedPhoto.mesh.scale.setScalar(s);
      spawnedPhoto.mesh.position.set(
        gameObjPos.x,
        gameObjPos.y + Math.sin((t - T1_RELEASE) * 1.8) * 0.005,
        gameObjPos.z,
      );
    }
    return spawnAlpha;
  }

  // ゲームの入力欄にレーザーが当たる所（欄・ボタンの中に収まっているか）を求める
  function aimGameInput(uiAlpha, handOrigin, rayDir) {
    const point = new THREE.Vector3();
    const hits =
      uiAlpha > 0.05 &&
      new THREE.Ray(handOrigin, rayDir).intersectPlane(gameInputPlane, point) !== null;
    const uv = hits ? worldToGameInputUV(point) : null;
    const onInput = uv !== null && uv.u >= 0.03 && uv.u <= 0.97 && uv.v >= 0.08 && uv.v <= 0.92;
    const { uMin, uMax, vMin, vMax } = gameInput.btnUVRect;
    const onButton = uv !== null && uv.u >= uMin && uv.u <= uMax && uv.v >= vMin && uv.v <= vMax;
    return { point, onInput, onButton };
  }

  // VR Game Transfer #2: In-world game text input field + instant paste + button press to close
  function updateGameInput(t, uiAlpha, uiOut, onButton) {
    if (uiAlpha <= 0.004) {
      gameInput.mesh.visible = false;
      return;
    }
    gameInput.mesh.visible = true;
    gameInput.mesh.scale.setScalar(lerp(0.95, 1.0, uiOut));
    const pasted = t >= T2_RELEASE + 0.03;
    const pasteElapsed = t - (T2_RELEASE + 0.03);
    const caretVisible = pasted
      ? pasteElapsed < 0.55 || Math.floor(pasteElapsed * 2) % 2 === 0
      : Math.floor(t * 2) % 2 === 0;
    const btnHover = onButton && t >= T2_BTN_ARRIVE - 0.14 && t < T2_GAME_UI_OUT + 0.25;
    const btnPressed = t >= T2_BTN_PRESS && t < T2_BTN_RELEASE;
    gameInput.draw({ opacity: uiAlpha, pasted, caretVisible, btnHover, btnPressed });
  }

  // Exact nyaw panel cursor (on blog panel OR on VR game input panel when clicking its button)
  function updateCursor(t, laser, game, dragAlpha, uiAlpha) {
    let cursorHit = null;
    if (laser.onPanel) {
      cursorHit = {
        point: laser.hitPoint,
        normal: screenWorldNormal,
        quat: screenWorldQuat,
        alpha: 1 - dragAlpha,
      };
    } else if (game.onInput && t >= T2_RELEASE + 0.12) {
      cursorHit = {
        point: game.point,
        normal: gameInputNormal,
        quat: gameInputQuat,
        alpha: Math.min(1 - dragAlpha, uiAlpha),
      };
    }

    if (cursorHit && cursorHit.alpha > 0.01) {
      cursorMesh.visible = true;
      cursorMesh.material.opacity = cursorHit.alpha;
      cursorMesh.position.copy(cursorHit.point).addScaledVector(cursorHit.normal, 0.005);
      cursorMesh.quaternion.copy(cursorHit.quat);
      const hmdDist = cursorHit.point.distanceTo(camera.position);
      cursorMesh.scale.setScalar(hmdDist);
    } else {
      cursorMesh.visible = false;
    }
    return cursorHit;
  }

  function renderAt(t, frameIdx, nextIdx, frac) {
    const sway = poseCamera(t);
    const laser = aimLaser(t, sway);
    updateBlog(t, frameIdx, laser.hitUV);
    updateNavBar(frameIdx, nextIdx, frac);
    const dragAlpha = updateDragCard(t, laser.tipWorld);
    const spawnAlpha = updateSpawnedPhoto(t);

    const uiIn = smoothstep(T2_GAME_UI_IN, T2_GAME_UI_IN + 0.32, t);
    const uiOut = 1 - smoothstep(T2_GAME_UI_OUT, T2_GAME_UI_OUT + 0.28, t);
    const uiAlpha = uiIn * uiOut;
    const game = aimGameInput(uiAlpha, laser.handOrigin, laser.rayDir);
    updateGameInput(t, uiAlpha, uiOut, game.onButton);

    // Update grounded shadow under right-side VR game object / input panel
    floorMesh.material.uniforms.uGameShadow.value = Math.max(spawnAlpha, uiAlpha);

    const cursorHit = updateCursor(t, laser, game, dragAlpha, uiAlpha);

    // Exact nyaw laser
    const targetDist = cursorHit ? cursorHit.point.distanceTo(laser.handOrigin) : laser.tipDist;
    const visibleLen = Math.min(Math.max(targetDist - 0.03, 0.05), 1.25);
    orientLaserRibbon(
      laserMesh,
      laser.handOrigin,
      laser.rayDir,
      visibleLen,
      camera.position,
      0.0046,
    );

    renderer.render(scene, camera);
  }

  function renderFrame(frame) {
    const frameIdx = ((Math.round(frame) % TOTAL_FRAMES) + TOTAL_FRAMES) % TOTAL_FRAMES;
    renderAt(frameIdx / FPS, frameIdx, frameIdx, 0);
  }

  function render(timeSec) {
    const t = ((timeSec % DURATION) + DURATION) % DURATION;
    const frameIdx = Math.floor(t * FPS) % TOTAL_FRAMES;
    const nextIdx = (frameIdx + 1) % TOTAL_FRAMES;
    const frac = t * FPS - Math.floor(t * FPS);
    renderAt(t, frameIdx, nextIdx, frac);
  }

  renderFrame(0);

  return { render, renderFrame, duration: DURATION, fps: FPS, posterTime: POSTER_TIME };
}
