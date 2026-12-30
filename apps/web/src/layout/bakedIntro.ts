import url from "./intro.webp?url";

/** 連番の最初のフレーム（`scripts/bake-intro.mjs`）。描画が重くなるのはここから後なので、手前は SVG で描く */
const FIRST_FRAME = 90;
const FPS = 60;

// 連番は、呼び出し側が決めたフレームに合わせる。WebP は同じ画像を1フレームにまとめるため、添字ではなく時刻で引く。
// 先読みは4フレームまで。間に合わないときや未対応の環境では、その時刻の SVG をそのまま表示する。
export function bakedIntro(stage: HTMLElement, svg: SVGSVGElement) {
  // 原寸の3倍で書き出した画像より表示が大きい場合は、ベクターのまま描画する。再生中に画面を回転したときも再判定する。
  const fits = () =>
    window.devicePixelRatio > 1 && innerWidth * 0.72 * window.devicePixelRatio <= 352.49 * 3;
  if (!("ImageDecoder" in window) || !matchMedia("(pointer: coarse)").matches || !fits()) return;
  const canvas = document.createElement("canvas");
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const abort = new AbortController();
  let decoder: ImageDecoder | undefined;
  const queue: VideoFrame[] = [];
  let index = 0;
  let decoding = false;
  let last = -1;
  // 表示中に続きを使えなくなったら、次の draw() まで canvas を残す。呼び出し側がその時刻へ SVG を進めてから外すため。
  let failed = false;

  function close() {
    if (abort.signal.aborted) return;
    abort.abort();
    decoder?.close();
    decoder = undefined;
    for (const image of queue.splice(0)) image.close();
    canvas.remove();
    svg.style.display = "";
  }

  function fail() {
    if (canvas.parentNode) failed = true;
    else close();
  }

  addEventListener(
    "resize",
    () => {
      if (!fits()) fail();
    },
    { signal: abort.signal },
  );

  async function fill() {
    if (decoding) return;
    decoding = true;
    try {
      while (
        !failed &&
        decoder &&
        queue.length < 4 &&
        index < (decoder.tracks.selectedTrack?.frameCount ?? 0)
      ) {
        const { image } = await decoder.decode({ frameIndex: index++ });
        if (abort.signal.aborted) image.close();
        else queue.push(image);
      }
    } catch {
      fail();
    } finally {
      decoding = false;
    }
  }

  async function load() {
    const response = await fetch(url, { signal: abort.signal });
    if (!response.ok) return;
    const data = await response.arrayBuffer();
    if (abort.signal.aborted) return;
    decoder = new ImageDecoder({ data, type: "image/webp" });
    await decoder.tracks.ready;
    await fill();
  }
  void load().catch(fail);

  return {
    close,
    draw(frame: number) {
      const time = ((frame - FIRST_FRAME) * 1e6) / FPS;
      if (time < 0 || abort.signal.aborted) return;
      if (failed) {
        close();
        return;
      }
      while (queue.length && queue[0].timestamp + (queue[0].duration ?? 0) <= time)
        queue.shift()!.close();
      void fill();
      const image = queue[0];
      if (!image || image.timestamp > time) {
        canvas.remove();
        svg.style.display = "";
        return;
      }
      if (last === image.timestamp && canvas.parentNode) return true;
      last = image.timestamp;
      if (!canvas.parentNode) {
        canvas.width = image.displayWidth;
        canvas.height = image.displayHeight;
        canvas.style.cssText = "width:100%;height:100%;display:block";
        stage.append(canvas);
        svg.style.display = "none";
      }
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      ctx.drawImage(image, 0, 0);
      return true;
    },
  };
}
