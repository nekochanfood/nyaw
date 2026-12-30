"""QR コードリーダーの成功音と失敗音を、ダッシュボードを開閉する音を音源にして作る。

音源の頭の部分を、音の高さ（再生速度）を変えて並べ、メロディーにする。
    python qr_melody.py    # plugins/extras/qr-reader に success.wav と failure.wav を書く
"""

import struct
import wave
from pathlib import Path

HERE = Path(__file__).resolve().parent
OPEN = HERE / "dashboard_open.wav"
CLOSE = HERE / "dashboard_close.wav"
OUT = HERE.parents[3] / "plugins/extras/qr-reader"
RATE = 44100
# 音源から使う長さ（秒）と、終わりのフェードの長さ（秒）。
NOTE = 0.32
FADE = 0.12


def read(path):
    with wave.open(str(path)) as w:
        assert w.getsampwidth() == 2 and w.getframerate() == RATE
        ch = w.getnchannels()
        data = struct.unpack("<%dh" % (w.getnframes() * ch), w.readframes(w.getnframes()))
    return [sum(data[i : i + ch]) / ch for i in range(0, len(data), ch)]


def note(source, ratio):
    """`ratio` 倍の高さで、音源の頭を鳴らす（線形補間で読み飛ばす）。"""
    length = int(NOTE * RATE)
    out = []
    for i in range(length):
        t = i * ratio
        j = int(t)
        if j + 1 >= len(source):
            break
        out.append(source[j] + (source[j + 1] - source[j]) * (t - j))
    fade = int(FADE * RATE)
    for i in range(fade):
        out[-1 - i] *= i / fade
    return out


def render(source, notes, peak):
    """`notes`（開始の秒と高さの比）を重ねて鳴らし、最大値を `peak` にそろえる。"""
    end = max(int(at * RATE) for at, _ in notes) + int(NOTE * RATE)
    mix = [0.0] * end
    for at, ratio in notes:
        start = int(at * RATE)
        for i, v in enumerate(note(source, ratio)):
            mix[start + i] += v
    scale = peak / max(abs(v) for v in mix)
    return [int(v * scale) for v in mix]


def write(path, samples):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(struct.pack("<%dh" % len(samples), *samples))


def main():
    source = read(OPEN)
    peak = max(abs(v) for v in source)
    # 成功: 長調の分散和音で上がる（ド・ミ・ソ・ド）。
    up = [(0.0, 1.0), (0.07, 1.26), (0.14, 1.5), (0.21, 2.0)]
    write(OUT / "success.wav", render(source, up, peak))

    # 失敗: 閉じる音で「ミ・ド・ラ」と下がる。最後の音の前に少し間を置く。
    down = [(0.0, 2 ** (4 / 12)), (0.075, 1.0), (0.19, 2 ** (-3 / 12))]
    # 成功音と同じ -30.2 LUFS に合わせるため、ピークを 0.8 dB 下げる。
    write(OUT / "failure.wav", render(read(CLOSE), down, peak * 10 ** (-0.8 / 20)))


if __name__ == "__main__":
    main()
