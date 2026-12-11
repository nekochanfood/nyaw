import { useSyncExternalStore } from "react";

import type { OsId } from "@/ui/osLogos";

/** ドキュメントで内容が分岐する 4 つの環境軸 */
export const ENV_AXES = ["os", "wm", "runtime", "device"] as const;
export type EnvAxis = (typeof ENV_AXES)[number];

export const OS_VALUES = ["windows", "linux"] as const satisfies readonly OsId[];
export const WM_VALUES = ["kde", "gnome", "wlroots", "x11"] as const;
export const RUNTIME_VALUES = ["steamvr", "openxr"] as const;
export const DEVICE_VALUES = ["touch", "index", "vive", "steam-frame", "hand"] as const;

export type DocOs = (typeof OS_VALUES)[number];
export type DocWm = (typeof WM_VALUES)[number];
export type DocRuntime = (typeof RUNTIME_VALUES)[number];
export type DocDevice = (typeof DEVICE_VALUES)[number];

export type DocEnv = {
  os: DocOs;
  wm: DocWm;
  runtime: DocRuntime;
  device: DocDevice;
};

export const DEFAULT_ENV: DocEnv = {
  os: "windows",
  wm: "kde",
  runtime: "steamvr",
  device: "touch",
};

const STORAGE_KEYS: Record<EnvAxis, string> = {
  os: "nyaw-os",
  wm: "nyaw-wm",
  runtime: "nyaw-runtime",
  device: "nyaw-device",
};

const VALID: { [K in EnvAxis]: readonly DocEnv[K][] } = {
  os: OS_VALUES,
  wm: WM_VALUES,
  runtime: RUNTIME_VALUES,
  device: DEVICE_VALUES,
};

/**
 * User-Agent から既定の表示対象 OS を判定する。Android の User-Agent にも Linux が含まれるため除外する。
 * Linux デスクトップ以外は Windows を既定とする
 */
export function detectOs(ua: string): DocOs {
  return !/Android/.test(ua) && /Linux/.test(ua) ? "linux" : "windows";
}

/**
 * 描画の前に、保存した対象環境（OS が未保存なら User-Agent からの推定）を `<html data-os data-wm data-runtime data-device>`
 * に反映する（`<head>` に埋め込む）。CSS がこれらの属性で非選択環境の記述を隠すため、描画時のちらつきが起きない
 */
export const envScript = `try{var d=document.documentElement.dataset,g=function(k,v,f){try{var x=localStorage.getItem(k);return v.indexOf(x)>=0?x:f}catch(e){return f}},u=navigator.userAgent||"";d.os=g("${STORAGE_KEYS.os}",["windows","linux"],!/Android/.test(u)&&/Linux/.test(u)?"linux":"windows");d.wm=g("${STORAGE_KEYS.wm}",["kde","gnome","wlroots","x11"],"${DEFAULT_ENV.wm}");d.runtime=g("${STORAGE_KEYS.runtime}",["steamvr","openxr"],"${DEFAULT_ENV.runtime}");d.device=g("${STORAGE_KEYS.device}",["touch","index","vive","steam-frame","hand"],"${DEFAULT_ENV.device}")}catch(e){}`;

function readAxis<K extends EnvAxis>(axis: K): DocEnv[K] {
  const raw = document.documentElement.dataset[axis];
  if (raw && (VALID[axis] as readonly string[]).includes(raw)) return raw as DocEnv[K];
  if (axis === "os") {
    return detectOs(typeof navigator === "undefined" ? "" : navigator.userAgent) as DocEnv[K];
  }
  return DEFAULT_ENV[axis];
}

// useSyncExternalStore のスナップショットは値が変わらない限り同一参照を返す必要がある
let cached: DocEnv = DEFAULT_ENV;

/** 現在の対象環境。ブラウザーでだけ呼べる */
export function currentDocEnv(): DocEnv {
  const os = readAxis("os");
  const wm = readAxis("wm");
  const runtime = readAxis("runtime");
  const device = readAxis("device");
  if (
    cached.os === os &&
    cached.wm === wm &&
    cached.runtime === runtime &&
    cached.device === device
  ) {
    return cached;
  }
  cached = { os, wm, runtime, device };
  return cached;
}

function subscribe(notify: () => void) {
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, {
    attributeFilter: ["data-os", "data-wm", "data-runtime", "data-device"],
  });
  return () => observer.disconnect();
}

/** 現在の対象環境。サーバーでは既定値（Windows / KDE / SteamVR / Touch）を返す */
export function useDocEnv(): DocEnv {
  return useSyncExternalStore(subscribe, currentDocEnv, () => DEFAULT_ENV);
}

/** 指定した軸の対象環境を切り替えて保存する */
export function setDocEnv<K extends EnvAxis>(axis: K, value: DocEnv[K]) {
  document.documentElement.dataset[axis] = value;
  try {
    localStorage.setItem(STORAGE_KEYS[axis], value);
  } catch {
    // 保存できない環境（プライベートブラウズなど）では、このページの間だけ切り替える
  }
}
