import { Menu } from "@base-ui/react/menu";
import { CaretDown } from "@phosphor-icons/react/dist/csr/CaretDown";
import { Check } from "@phosphor-icons/react/dist/csr/Check";
import { Desktop } from "@phosphor-icons/react/dist/csr/Desktop";
import { GameController } from "@phosphor-icons/react/dist/csr/GameController";
import { Goggles } from "@phosphor-icons/react/dist/csr/Goggles";
import { Hand } from "@phosphor-icons/react/dist/csr/Hand";
import { animate } from "animejs";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";

import {
  DEVICE_VALUES,
  type DocDevice,
  ENV_AXES,
  type DocEnv,
  type DocOs,
  type DocRuntime,
  type DocWm,
  type EnvAxis,
  OS_VALUES,
  RUNTIME_VALUES,
  setDocEnv,
  useDocEnv,
  WM_VALUES,
} from "@/docs/docEnv";
import { useT } from "@/i18n/index";
import { duration } from "@/motion/duration";
import { reducedMotion } from "@/motion/reducedMotion";
import { OS_LOGOS } from "@/ui/osLogos";
import { MenuPopup } from "@/ui/Popup";
import { cx, menuItemClass } from "@/ui/variants";

function OsGlyph({ os, className }: { os: DocOs; className?: string }) {
  const logo = OS_LOGOS.find((item) => item.id === os) ?? OS_LOGOS[0];
  return (
    <svg aria-hidden viewBox={logo.viewBox} fill="currentColor" className={className}>
      <path d={logo.d} />
    </svg>
  );
}

type Option<V extends string> = {
  value: V;
  /** チップに表示する短い名前 */
  short: string;
  /** メニューに表示する詳しい名前 */
  label: string;
  icon?: ReactNode;
};

function EnvChip<K extends EnvAxis>({
  axis,
  ariaLabel,
  value,
  options,
  icon,
  osOnly,
}: {
  axis: K;
  ariaLabel: string;
  value: DocEnv[K];
  options: readonly Option<DocEnv[K]>[];
  icon: ReactNode;
  /** 指定した OS のときだけ表示する（例: WM は Linux のときだけ） */
  osOnly?: DocOs;
}) {
  const [open, setOpen] = useState(false);
  const caretRef = useRef<HTMLSpanElement>(null);
  const mounted = useRef(false);
  const current = options.find((opt) => opt.value === value) ?? options[0]!;

  useLayoutEffect(() => {
    const el = caretRef.current;
    if (!el) return;
    if (!mounted.current || reducedMotion()) {
      mounted.current = true;
      el.style.transform = open ? "rotate(180deg)" : "";
      return;
    }
    const anim = animate(el, {
      rotate: open ? 180 : 0,
      duration: duration("normal"),
      ease: "out(3)",
    });
    return () => {
      anim.cancel();
    };
  }, [open]);

  return (
    <div data-env-os={osOnly} className="inline-flex">
      <Menu.Root open={open} onOpenChange={setOpen} modal={false}>
        <Menu.Trigger
          aria-label={`${ariaLabel}: ${current.short}`}
          data-env-trigger={axis}
          className={cx(
            CHIP,
            "cursor-pointer",
            "transition-colors duration-(--duration-slow) ease-out hover:bg-control-on-background data-popup-open:bg-control-on-background motion-reduce:transition-none",
            // モバイルでも 40px 以上のタップ領域を確保する
            "after:absolute after:-inset-y-1 after:inset-x-0",
          )}
        >
          <span className="inline-flex shrink-0 text-neutral-text-low">{icon}</span>
          <span>{current.short}</span>
          <span ref={caretRef} className="inline-flex shrink-0 text-neutral-text-low">
            <CaretDown aria-hidden size={12} weight="bold" />
          </span>
        </Menu.Trigger>
        <MenuPopup open={open} align="start" className="min-w-52">
          <Menu.RadioGroup
            value={value}
            onValueChange={(next) => setDocEnv(axis, next as DocEnv[K])}
          >
            {options.map((opt) => (
              <Menu.RadioItem
                key={opt.value}
                value={opt.value}
                closeOnClick
                className={menuItemClass}
              >
                {opt.icon && <span className="inline-flex shrink-0">{opt.icon}</span>}
                <span className="grow">{opt.label}</span>
                <Menu.RadioItemIndicator>
                  <Check size={16} weight="bold" />
                </Menu.RadioItemIndicator>
              </Menu.RadioItem>
            ))}
          </Menu.RadioGroup>
        </MenuPopup>
      </Menu.Root>
    </div>
  );
}

/** 環境軸ごとの選択肢（チップとメニューの名前、アイコン） */
function useEnvOptions() {
  const t = useT("docs");
  const osOptions: readonly Option<DocOs>[] = OS_VALUES.map((value) => ({
    value,
    short: value === "windows" ? "Windows" : "Linux",
    label: value === "windows" ? "Windows" : "Linux",
    icon: <OsGlyph os={value} className="size-3.5" />,
  }));

  const wmLabels: Record<DocWm, { short: string; label: string }> = {
    kde: { short: "KDE Plasma", label: "KDE Plasma (Wayland)" },
    gnome: { short: "GNOME", label: "GNOME (Wayland)" },
    wlroots: { short: "wlroots", label: "wlroots (sway / Hyprland / niri)" },
    x11: { short: "X11", label: "X11" },
  };
  const wmOptions: readonly Option<DocWm>[] = WM_VALUES.map((value) => ({
    value,
    ...wmLabels[value],
  }));

  const runtimeLabels: Record<DocRuntime, { short: string; label: string }> = {
    steamvr: { short: "SteamVR", label: "SteamVR (OpenVR)" },
    openxr: { short: "OpenXR", label: "OpenXR (Monado / WiVRn)" },
  };
  const runtimeOptions: readonly Option<DocRuntime>[] = RUNTIME_VALUES.map((value) => ({
    value,
    ...runtimeLabels[value],
  }));

  const deviceLabels: Record<DocDevice, { short: string; label: string }> = {
    touch: { short: t("env_device_touch_short"), label: t("env_device_touch") },
    index: { short: "Valve Index", label: "Valve Index" },
    vive: { short: "HTC VIVE", label: "HTC VIVE" },
    "steam-frame": { short: "Steam Frame", label: "Steam Frame" },
    hand: { short: t("env_device_hand"), label: t("env_device_hand") },
  };
  const deviceOptions: readonly Option<DocDevice>[] = DEVICE_VALUES.map((value) => ({
    value,
    ...deviceLabels[value],
  }));

  return { osOptions, wmOptions, runtimeOptions, deviceOptions };
}

/** 軸のチップに添えるアイコン。OS は選んだ OS のロゴ、コントローラは手かコントローラ */
function axisIcon(axis: EnvAxis, value: string) {
  switch (axis) {
    case "os":
      return <OsGlyph os={value as DocOs} className="size-3.5" />;
    case "wm":
      return <Desktop aria-hidden size={14} weight="bold" />;
    case "runtime":
      return <Goggles aria-hidden size={14} weight="bold" />;
    case "device":
      return value === "hand" ? (
        <Hand aria-hidden size={14} weight="bold" />
      ) : (
        <GameController aria-hidden size={14} weight="bold" />
      );
  }
}

/** チップの形（スイッチャーと、対象環境の表示で共通） */
const CHIP =
  "relative inline-flex min-h-8 items-center gap-1 rounded-full bg-card px-2.5 py-1 text-xs font-semibold whitespace-nowrap text-neutral-text select-none sm:gap-1.5 sm:px-3";

/**
 * ページ内で違いが出る環境軸（OS / WM / VR ランタイム / コントローラ）だけを表示するスイッチャーバー。
 * 選んだ値は `localStorage` に保存され、ドキュメント全体で同期する。
 * WM は Linux を選んだときだけ表示し、Windows 利用者に無関係な選択肢を見せない
 */
export function EnvBar({ axes, className }: { axes: readonly EnvAxis[]; className?: string }) {
  const t = useT("docs");
  const env = useDocEnv();
  const { osOptions, wmOptions, runtimeOptions, deviceOptions } = useEnvOptions();
  if (axes.length === 0) return null;

  return (
    <div data-env-bar className={cx("flex flex-wrap items-center gap-1.5", className)}>
      <span className="sr-only">{t("env_label")}</span>
      {axes.includes("os") && (
        <EnvChip
          axis="os"
          ariaLabel={t("env_os")}
          value={env.os}
          options={osOptions}
          icon={axisIcon("os", env.os)}
        />
      )}
      {axes.includes("wm") && (
        <EnvChip
          axis="wm"
          ariaLabel={t("env_wm")}
          value={env.wm}
          options={wmOptions}
          icon={axisIcon("wm", env.wm)}
          osOnly="linux"
        />
      )}
      {axes.includes("runtime") && (
        <EnvChip
          axis="runtime"
          ariaLabel={t("env_runtime")}
          value={env.runtime}
          options={runtimeOptions}
          icon={axisIcon("runtime", env.runtime)}
        />
      )}
      {axes.includes("device") && (
        <EnvChip
          axis="device"
          ariaLabel={t("env_device")}
          value={env.device}
          options={deviceOptions}
          icon={axisIcon("device", env.device)}
        />
      )}
    </div>
  );
}

/**
 * ページが対象にする環境（frontmatter の `target`）を、スイッチャーと同じ形のチップで示す。選べないので、
 * キャレットとメニューは付けない
 */
export function EnvTarget({ target }: { target: Partial<DocEnv> }) {
  const t = useT("docs");
  const options = useEnvOptions();
  const lists = {
    os: options.osOptions,
    wm: options.wmOptions,
    runtime: options.runtimeOptions,
    device: options.deviceOptions,
  } as const;
  const chips = ENV_AXES.flatMap((axis) => {
    const value = target[axis];
    const option =
      value && (lists[axis] as readonly Option<string>[]).find((o) => o.value === value);
    return option ? [{ axis, value: option.value, short: option.short }] : [];
  });
  if (chips.length === 0) return null;
  return (
    <div data-env-target className="flex flex-wrap items-center gap-1.5">
      <span className="sr-only">{t("env_target")}</span>
      {chips.map(({ axis, value, short }) => (
        <span key={axis} className={CHIP}>
          <span className="inline-flex shrink-0 text-neutral-text-low">
            {axisIcon(axis, value)}
          </span>
          <span>{short}</span>
        </span>
      ))}
    </div>
  );
}

/**
 * 選択中の対象環境（OS / WM / VR ランタイム / コントローラ）に一致するときだけ表示する領域。
 * 各属性にはスペース区切りで複数値を指定でき（OR 条件）、複数属性の同時指定は AND 条件になる。
 * CSS の属性セレクタで非一致要素を `display: none` にするため、ノイズが一切表示されずちらつきも起きない
 */
export function Env({
  os,
  wm,
  runtime,
  device,
  inline = false,
  children,
}: {
  os?: string;
  wm?: string;
  runtime?: string;
  device?: string;
  inline?: boolean;
  children?: ReactNode;
}) {
  const attrs = {
    "data-env-os": os,
    "data-env-wm": wm,
    "data-env-runtime": runtime,
    "data-env-device": device,
  };
  if (inline) {
    return <span {...attrs}>{children}</span>;
  }
  return (
    <div {...attrs} className="docs-env-block">
      {children}
    </div>
  );
}
