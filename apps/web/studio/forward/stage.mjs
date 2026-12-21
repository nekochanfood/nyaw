import * as THREE from "/three/three.module.js";
export const FPS = 60;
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
  const duration = total / FPS;
  const exact = (((timeSec % duration) + duration) % duration) * FPS;
  const i0 = Math.floor(exact) % total;
  const i1 = (i0 + 1) % total;
  const frac = exact - Math.floor(exact);
  return new THREE.Vector3().lerpVectors(samples[i0], samples[i1], frac);
}

function createStage(canvas, theme, fov, gameObjPos = [0, 0, 0]) {
  const pal = PALETTES[theme];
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
  const camera = new THREE.PerspectiveCamera(fov, canvas.width / canvas.height, 0.05, 80);

  // Simple achromatic 3D environment: sky cyclorama + plain matte floor
  scene.add(createSkyDome(pal));
  const floorMesh = createPlainFloor(pal, [gameObjPos[0], gameObjPos[2]]);
  scene.add(floorMesh);

  return { renderer, scene, camera, floorMesh, maxAniso };
}
function createCursor() {
  const cursorCanvas = createCursorCanvas();
  const cursorTex = new THREE.CanvasTexture(cursorCanvas);
  cursorTex.colorSpace = THREE.SRGBColorSpace;
  const cursorMesh = new THREE.Mesh(
    new THREE.PlaneGeometry(0.026, 0.026),
    new THREE.MeshBasicMaterial({ map: cursorTex, transparent: true, depthWrite: false }),
  );
  cursorMesh.renderOrder = 25;
  return cursorMesh;
}
function headSway(t, duration) {
  const phase = (t / duration) * Math.PI * 2;
  const headSwayX = Math.sin(phase) * 0.01 + Math.sin(phase * 3 + 0.6) * 0.0035;
  const headSwayY = Math.cos(phase * 2) * 0.005 + Math.sin(phase * 4 + 1.1) * 0.002;
  return { headSwayX, headSwayY };
}
export {
  clamp01,
  lerp,
  smoothstep,
  easeInOutCubic,
  easeOutCubic,
  PALETTES,
  loadImage,
  createStage,
  createCursor,
  createNyawLaser,
  orientLaserRibbon,
  buildPeriodicSpringTrack,
  sampleLoopTrack,
  headSway,
};
