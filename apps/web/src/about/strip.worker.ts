import { type Size, type Strip, stripLayout } from "@/about/strip";

/*
  縦に並べた移り変わりの絵を展開し、1 コマずつに分ける。WebKit の createImageBitmap は、切り分けるたびに呼んだスレッドを
  数十 ms 止める（1 枚で合わせて 1 秒を超える）ので、ワーカーで行う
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
    // 呼んだ側の error イベントには、Promise の失敗は届かない
    () => postMessage(null),
  );
});
