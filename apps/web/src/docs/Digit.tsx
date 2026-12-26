import type { IconProps } from "@phosphor-icons/react";
import { NumberEight } from "@phosphor-icons/react/dist/csr/NumberEight";
import { NumberFive } from "@phosphor-icons/react/dist/csr/NumberFive";
import { NumberFour } from "@phosphor-icons/react/dist/csr/NumberFour";
import { NumberNine } from "@phosphor-icons/react/dist/csr/NumberNine";
import { NumberOne } from "@phosphor-icons/react/dist/csr/NumberOne";
import { NumberSeven } from "@phosphor-icons/react/dist/csr/NumberSeven";
import { NumberSix } from "@phosphor-icons/react/dist/csr/NumberSix";
import { NumberThree } from "@phosphor-icons/react/dist/csr/NumberThree";
import { NumberTwo } from "@phosphor-icons/react/dist/csr/NumberTwo";
import { NumberZero } from "@phosphor-icons/react/dist/csr/NumberZero";

const DIGITS = [
  NumberZero,
  NumberOne,
  NumberTwo,
  NumberThree,
  NumberFour,
  NumberFive,
  NumberSix,
  NumberSeven,
  NumberEight,
  NumberNine,
];

/**
 * 番号円（画像の注釈、本文のバッジ、手順の番号）の中の数字。視認性のため Phosphor の数字（Bold）で描画する。
 * 数字アイコンは0〜9のみのため、10以上はテキストで描画する
 */
export function Digit({
  n,
  svgFallback,
  ...props
}: {
  n: number;
  svgFallback?: { x: number; y: number; fill: string; fontSize: number };
} & IconProps) {
  const Icon = DIGITS[n];
  if (!Icon) {
    return svgFallback ? (
      <text
        {...svgFallback}
        aria-hidden
        fontWeight={700}
        textAnchor="middle"
        dominantBaseline="central"
      >
        {n}
      </text>
    ) : (
      <>{n}</>
    );
  }
  return (
    <>
      <Icon weight="bold" {...props} aria-hidden />
      {!svgFallback && <span className="sr-only">{n}</span>}
    </>
  );
}
