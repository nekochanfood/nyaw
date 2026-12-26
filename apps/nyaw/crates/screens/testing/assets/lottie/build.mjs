// Noto Animated Emoji の全件を配布元から取得し、noto.zip にまとめる。
// 使い方: node build.mjs [取得済みの JSON のフォルダー]（フォルダーには api.json と <コードポイント>.json を置く）
import { readFile, writeFile } from "node:fs/promises";
import { crc32, deflateRawSync } from "node:zlib";

const CATALOG = "https://googlefonts.github.io/noto-emoji-animation/data/api.json";
const FILES = "https://fonts.gstatic.com/s/e/notoemoji/latest";
const folder = process.argv[2];

/** 取得した内容。配布元の一覧にあってもファイルがないもの（404）は `null` */
async function get(name, url) {
  if (folder) return readFile(`${folder}/${name}`).catch((e) => (e.code === "ENOENT" ? null : Promise.reject(e)));
  const response = await fetch(url);
  if (response.status === 404) return null;
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  return Buffer.from(await response.arrayBuffer());
}

const { icons } = JSON.parse(await get("api.json", CATALOG));
const files = new Array(icons.length);
let next = 0;
await Promise.all(
  Array.from({ length: 16 }, async () => {
    while (next < icons.length) {
      const n = next++;
      const code = icons[n].codepoint;
      files[n] = await get(`${code}.json`, `${FILES}/${code}/lottie.json`);
    }
  }),
);

const found = icons.map((icon, n) => ({ icon, data: files[n] })).filter(({ data }) => data);
const index = found
  .map(({ icon }) => `${icon.codepoint}\t${(icon.tags[0] ?? icon.codepoint).replace(/^:|:$/g, "")}\n`)
  .join("");
const entries = [
  { name: "index.tsv", data: Buffer.from(index) },
  ...found.map(({ icon, data }) => ({ name: `${icon.codepoint}.json`, data })),
];

// 同じ素材からは同じ zip ができるよう、日時は zip の最初の日（1980-01-01）にする
const DATE = 0x21;
const body = [];
const directory = [];
let offset = 0;
for (const { name, data } of entries) {
  const packed = deflateRawSync(data, { level: 9 });
  // バージョン2.0、フラグなし、deflate、時刻、日付、CRC、圧縮後と元の大きさ、名前の長さ、拡張の長さ
  const common = Buffer.alloc(26);
  common.writeUInt16LE(20, 0);
  common.writeUInt16LE(8, 4);
  common.writeUInt16LE(DATE, 8);
  common.writeUInt32LE(crc32(data), 10);
  common.writeUInt32LE(packed.length, 14);
  common.writeUInt32LE(data.length, 18);
  common.writeUInt16LE(name.length, 22);
  body.push(Buffer.from("PK\x03\x04"), common, Buffer.from(name), packed);
  // 目録の項目は、上の項目に、作成したバージョンと、ファイルの位置などを足したもの
  const rest = Buffer.alloc(14);
  rest.writeUInt32LE(offset, 10);
  directory.push(Buffer.from("PK\x01\x02\x14\x00"), common, rest, Buffer.from(name));
  offset += 4 + common.length + name.length + packed.length;
}
const central = Buffer.concat(directory);
const end = Buffer.alloc(18);
end.writeUInt16LE(entries.length, 4);
end.writeUInt16LE(entries.length, 6);
end.writeUInt32LE(central.length, 8);
end.writeUInt32LE(offset, 12);
const zip = Buffer.concat([...body, central, Buffer.from("PK\x05\x06"), end]);
await writeFile(new URL("noto.zip", import.meta.url), zip);
console.log(`${found.length} 件、${(zip.length / 1e6).toFixed(1)} MB（一覧にあって取得できないもの: ${icons.length - found.length} 件）`);
