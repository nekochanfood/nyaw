// TrueType フォントを読み、文字列を SVG のパスにする。
// GitHub の README に貼る SVG は外部のフォントを読めないため、アプリと同じ書体の字形を図に埋め込む。
// 対応するのは、このリポジトリの Manrope と BIZ UDGothic を描くのに必要な範囲（cmap の format 4 と 12、
// glyf、GPOS の kern）に限る。

import { readFileSync } from "node:fs";

export function loadFont(url) {
  const data = readFileSync(url);
  const u16 = (o) => data.readUInt16BE(o);
  const i16 = (o) => data.readInt16BE(o);
  const u32 = (o) => data.readUInt32BE(o);

  const tables = {};
  for (let i = 0; i < u16(4); i++) {
    const record = 12 + 16 * i;
    tables[data.toString("latin1", record, record + 4)] = u32(record + 8);
  }

  const unitsPerEm = u16(tables.head + 18);
  const longLoca = i16(tables.head + 50) === 1;
  const metrics = u16(tables.hhea + 34);
  const capHeight = i16(tables["OS/2"] + 88);

  // ---- 文字から字形 ----

  // format 12 は全面、format 4 は基本多言語面を扱う。両方あれば 12 を使う
  let groups, segments;
  for (let i = 0; i < u16(tables.cmap + 2); i++) {
    const subtable = tables.cmap + u32(tables.cmap + 8 + 8 * i);
    if (u16(subtable) === 12) groups = subtable;
    if (u16(subtable) === 4) segments = subtable;
  }
  if (!groups && !segments) throw new Error("cmap に format 4 と 12 の表がない");

  const segmentGlyph = (codePoint) => {
    const size = u16(segments + 6);
    for (let at = segments + 14; at < segments + 14 + size; at += 2) {
      if (codePoint > u16(at)) continue;
      const start = u16(at + size + 2);
      if (codePoint < start) return 0;
      const delta = u16(at + 2 * size + 2);
      const rangeAt = at + 3 * size + 2;
      const range = u16(rangeAt);
      if (!range) return (codePoint + delta) & 0xffff;
      const glyph = u16(rangeAt + range + 2 * (codePoint - start));
      return glyph && (glyph + delta) & 0xffff;
    }
    return 0;
  };

  const glyphId = (codePoint) => {
    if (!groups) {
      const glyph = codePoint <= 0xffff && segmentGlyph(codePoint);
      if (glyph) return glyph;
      throw new Error(`フォントにない文字: ${String.fromCodePoint(codePoint)}`);
    }
    let low = 0;
    let high = u32(groups + 12) - 1;
    while (low <= high) {
      const mid = (low + high) >> 1;
      const group = groups + 16 + 12 * mid;
      if (codePoint < u32(group)) high = mid - 1;
      else if (codePoint > u32(group + 4)) low = mid + 1;
      else return u32(group + 8) + codePoint - u32(group);
    }
    throw new Error(`フォントにない文字: ${String.fromCodePoint(codePoint)}`);
  };

  const advance = (glyph) => u16(tables.hmtx + 4 * Math.min(glyph, metrics - 1));

  // ---- 字形の輪郭 ----

  const glyphRange = (glyph) => {
    const at = (i) => (longLoca ? u32(tables.loca + 4 * i) : 2 * u16(tables.loca + 2 * i));
    return [tables.glyf + at(glyph), tables.glyf + at(glyph + 1)];
  };

  // 輪郭ごとの点の列（フォントの座標）を返す。合成字形は部品を変換して集める。
  const contours = (glyph) => {
    const [start, end] = glyphRange(glyph);
    if (start === end) return [];
    const count = i16(start);
    return count >= 0 ? simpleContours(start, count) : compositeContours(start);
  };

  const simpleContours = (start, count) => {
    const ends = Array.from({ length: count }, (_, i) => u16(start + 10 + 2 * i));
    const points = count ? ends[count - 1] + 1 : 0;
    let o = start + 10 + 2 * count;
    o += 2 + u16(o);
    const flags = [];
    while (flags.length < points) {
      const flag = data[o++];
      flags.push(flag);
      if (flag & 8) for (let n = data[o++]; n > 0; n--) flags.push(flag);
    }
    const axis = (short, same) => {
      let value = 0;
      return flags.map((flag) => {
        if (flag & short) value += flag & same ? data[o++] : -data[o++];
        else if (!(flag & same)) {
          value += i16(o);
          o += 2;
        }
        return value;
      });
    };
    const xs = axis(2, 16);
    const ys = axis(4, 32);
    return ends.map((last, i) => {
      const first = i ? ends[i - 1] + 1 : 0;
      return Array.from({ length: last - first + 1 }, (_, j) => ({
        x: xs[first + j],
        y: ys[first + j],
        on: (flags[first + j] & 1) === 1,
      }));
    });
  };

  const compositeContours = (start) => {
    const result = [];
    let o = start + 10;
    let flags;
    do {
      flags = u16(o);
      const part = u16(o + 2);
      o += 4;
      if (!(flags & 2)) throw new Error("点の番号で位置を指定する合成字形には対応しない");
      let dx, dy;
      if (flags & 1) {
        [dx, dy] = [i16(o), i16(o + 2)];
        o += 4;
      } else {
        [dx, dy] = [data.readInt8(o), data.readInt8(o + 1)];
        o += 2;
      }
      const f2 = () => {
        const value = i16(o) / 16384;
        o += 2;
        return value;
      };
      let [a, b, c, d] = [1, 0, 0, 1];
      if (flags & 8) a = d = f2();
      else if (flags & 64) [a, d] = [f2(), f2()];
      else if (flags & 128) [a, b, c, d] = [f2(), f2(), f2(), f2()];
      for (const contour of contours(part)) {
        result.push(
          contour.map(({ x, y, on }) => ({
            x: Math.round(a * x + c * y + dx),
            y: Math.round(b * x + d * y + dy),
            on,
          })),
        );
      }
    } while (flags & 32);
    return result;
  };

  // y 軸を下向きにした、パスの d を返す。
  const pathData = (glyph) =>
    contours(glyph)
      .map((points) => {
        const middle = (p, q) => ({ x: (p.x + q.x) / 2, y: (p.y + q.y) / 2, on: true });
        // 曲線上の点から始まるように並べ替える。曲線上の点がなければ中点を足す
        const at = points.findIndex((p) => p.on);
        const ring =
          at >= 0
            ? [...points.slice(at), ...points.slice(0, at)]
            : [middle(points.at(-1), points[0]), ...points];
        const xy = (p) => `${p.x} ${-p.y}`;
        let d = `M${xy(ring[0])}`;
        for (let i = 1; i <= ring.length; i++) {
          const p = ring[i % ring.length];
          if (p.on) {
            d += `L${xy(p)}`;
            continue;
          }
          const next = ring[(i + 1) % ring.length];
          if (next.on) {
            d += `Q${xy(p)} ${xy(next)}`;
            i++;
          } else d += `Q${xy(p)} ${xy(middle(p, next))}`;
        }
        return `${d}Z`;
      })
      .join("");

  // ---- カーニング（GPOS の kern） ----

  const bits = (n) => n.toString(2).replaceAll("0", "").length;

  const coverageIndex = (table, glyph) => {
    const format = u16(table);
    for (let i = 0; i < u16(table + 2); i++) {
      if (format === 1) {
        if (u16(table + 4 + 2 * i) === glyph) return i;
      } else {
        const range = table + 4 + 6 * i;
        if (glyph >= u16(range) && glyph <= u16(range + 2))
          return u16(range + 4) + glyph - u16(range);
      }
    }
    return -1;
  };

  const classOf = (table, glyph) => {
    if (u16(table) === 1) {
      const i = glyph - u16(table + 2);
      return i >= 0 && i < u16(table + 4) ? u16(table + 6 + 2 * i) : 0;
    }
    for (let i = 0; i < u16(table + 2); i++) {
      const range = table + 4 + 6 * i;
      if (glyph >= u16(range) && glyph <= u16(range + 2)) return u16(range + 4);
    }
    return 0;
  };

  // 表がこの組み合わせを扱わなければ null、扱うなら左の字形の送り幅の調整量を返す
  const pairAdjust = (table, left, right) => {
    const format = u16(table);
    const index = coverageIndex(table + u16(table + 2), left);
    if (index < 0) return null;
    const [first, second] = [u16(table + 4), u16(table + 6)];
    const size = 2 * (bits(first) + bits(second));
    const xAdvance = (record) => (first & 4 ? i16(record + 2 * bits(first & 3)) : 0);
    if (format === 1) {
      const set = table + u16(table + 10 + 2 * index);
      for (let i = 0; i < u16(set); i++) {
        const record = set + 2 + (2 + size) * i;
        if (u16(record) === right) return xAdvance(record + 2);
      }
      return null;
    }
    const class1 = classOf(table + u16(table + 8), left);
    const class2 = classOf(table + u16(table + 10), right);
    return xAdvance(table + 16 + size * (class1 * u16(table + 14) + class2));
  };

  const kernLookups = (() => {
    if (!tables.GPOS) return [];
    const features = tables.GPOS + u16(tables.GPOS + 6);
    const list = tables.GPOS + u16(tables.GPOS + 8);
    const indices = new Set();
    for (let i = 0; i < u16(features); i++) {
      const record = features + 2 + 6 * i;
      if (data.toString("latin1", record, record + 4) !== "kern") continue;
      const feature = features + u16(record + 4);
      for (let j = 0; j < u16(feature + 2); j++) indices.add(u16(feature + 4 + 2 * j));
    }
    return [...indices].map((index) => {
      const lookup = list + u16(list + 2 + 2 * index);
      return Array.from({ length: u16(lookup + 4) }, (_, i) => {
        let table = lookup + u16(lookup + 6 + 2 * i);
        let type = u16(lookup);
        if (type === 9) {
          type = u16(table + 2);
          table += u32(table + 4);
        }
        return type === 2 ? table : null;
      }).filter((table) => table !== null);
    });
  })();

  const kern = (left, right) =>
    kernLookups.reduce((sum, subtables) => {
      for (const table of subtables) {
        const value = pairAdjust(table, left, right);
        if (value !== null) return sum + value;
      }
      return sum;
    }, 0);

  // 文字列の字形と位置、全体の幅を、フォントの座標で返す
  const layout = (text) => {
    const ids = [...text].map((char) => glyphId(char.codePointAt(0)));
    let x = 0;
    const glyphs = ids.map((glyph, i) => {
      const item = { glyph, x };
      x += advance(glyph) + (i + 1 < ids.length ? kern(glyph, ids[i + 1]) : 0);
      return item;
    });
    return { glyphs, width: x };
  };

  return { unitsPerEm, capHeight, layout, pathData };
}
