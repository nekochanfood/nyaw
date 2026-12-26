import { type Size, type Strip, stripLayout } from "@/about/strip";

/*
  縦結合スプライト画像をデコードし、1フレームずつ分割する。WebKit の `createImageBitmap` は切り出しのたびに
  呼び出し元スレッドを数十 ms ブロックする（1枚で合計1秒を超える）ため、ワーカーで実行する
*/
async function split(sheetBlob: Blob, full: Size): Promise<Strip> {
  const sheet = await createImageBitmap(sheetBlob);
  const { count, share } = stripLayout(sheet, full);
  const height = sheet.height / count;
  const frames = await Promise.all(
    Array.from({ length: count }, (_, i) =>
      createImageBitmap(sheet, 0, i * height, sheet.width, height),
    ),
  );
  sheet.close();
  return { frames, share };
}

addEventListener("message", ({ data }: MessageEvent<{ sheet: Blob; full: Size }>) => {
  split(data.sheet, data.full).then(
    (strip) => postMessage(strip, { transfer: strip.frames }),
    // 呼び出し元の `error` イベントには Promise の reject が伝播しない
    () => postMessage(null),
  );
});
