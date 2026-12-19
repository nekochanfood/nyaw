import url from "./intro.webp?url";
import { WIPE_FROM, SWEEP } from "./brandWipe";

// 連番の時計は Lottie に一本化する。WebP は同じ絵を 1 コマにまとめるので、添字ではなく時刻で引く。
// 先読みは 4 コマまで。間に合わないときや未対応の環境では、その時刻の SVG をそのまま見せる。
export function bakedIntro(stage: HTMLElement, svg: SVGSVGElement) {
  // 原寸の 3 倍で書き出した画像より表示が大きい場合は、ベクターのまま描く。
  if (
    !("ImageDecoder" in window) ||
    !matchMedia("(pointer: coarse)").matches ||
    window.devicePixelRatio <= 1 ||
    innerWidth * 0.72 * window.devicePixelRatio > 352.49 * 3
  )
    return;
  const canvas = document.createElement("canvas");
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const abort = new AbortController();
  let decoder: ImageDecoder | undefined;
  const queue: VideoFrame[] = [];
  let index = 0;
  let decoding = false;
  let last = -1;

  function close() {
    if (abort.signal.aborted) return;
    abort.abort();
    decoder?.close();
    decoder = undefined;
    for (const image of queue.splice(0)) image.close();
    canvas.remove();
    svg.style.display = "";
  }

  async function fill() {
    if (decoding) return;
    decoding = true;
    try {
      while (
        decoder &&
        queue.length < 4 &&
        index < (decoder.tracks.selectedTrack?.frameCount ?? 0)
      ) {
        const { image } = await decoder.decode({ frameIndex: index++ });
        if (abort.signal.aborted) image.close();
        else queue.push(image);
      }
    } catch {
      close();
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
  void load().catch(close);

  return {
    close,
    draw(frame: number) {
      const time = ((frame - WIPE_FROM) * 1e6) / SWEEP.fps;
      if (time < 0 || abort.signal.aborted) return;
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
