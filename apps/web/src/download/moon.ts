// Meeus『天文計算アルゴリズム』第48章の近似式。J2000.0 からの日数で平均離角と両天体の平均近点角を求める。
export function moonPhase(now: number) {
  const days = (now - Date.UTC(2000, 0, 1, 12)) / 86_400_000;
  const rad = Math.PI / 180;
  const d = (297.8502 + 12.19074912 * days) * rad;
  const sun = (357.5291 + 0.98560028 * days) * rad;
  const moon = (134.9634 + 13.06499295 * days) * rad;
  const angle =
    d +
    rad *
      (6.289 * Math.sin(moon) -
        2.1 * Math.sin(sun) +
        1.274 * Math.sin(2 * d - moon) +
        0.658 * Math.sin(2 * d) +
        0.214 * Math.sin(2 * moon) +
        0.11 * Math.sin(d));
  return { waxing: Math.sin(angle) >= 0, illuminated: (1 - Math.cos(angle)) / 2 };
}
