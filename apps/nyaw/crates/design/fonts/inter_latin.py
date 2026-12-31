"""Inter-Variable.ttf から、中国語の画面で使う InterLatin-Variable.ttf を作る。

使い方: python inter_latin.py（fontTools が必要。このフォルダーのファイルを読み書きする）

引用符「“”」や三点リーダー「…」などは Inter にもあるため、Inter を中国語のフォントより先に指定すると、全角で表示する
はずの約物まで Inter の幅の狭い字形になる。Noto Sans SC / TC が全角で描く文字と全角ダッシュ「—」を Inter から除き、
中国語のフォントで描かれるようにする。元の Inter と同時に登録するので、ファミリー名も変える。

Inter-Variable.ttf は Google Fonts の版（https://github.com/google/fonts/tree/main/ofl/inter）である。rsms/inter が配布する
InterVariable.ttf は、DirectWrite でのファミリー名が「Inter Variable Text」になり、Linux での名前と揃わない。
"""

from pathlib import Path

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont

FONTS = Path(__file__).parent


def full_width(path):
    font = TTFont(path)
    em, advances = font["head"].unitsPerEm, font["hmtx"]
    return {c for c, glyph in font.getBestCmap().items() if advances[glyph][0] == em}


inter = TTFont(FONTS / "Inter-Variable.ttf", recalcTimestamp=False)
excluded = {ord("—")}.union(*(full_width(FONTS / f"NotoSans{s}-Variable.ttf") for s in ("SC", "TC")))
options = Options(layout_features=["*"], name_IDs=["*"], notdef_outline=True)
subsetter = Subsetter(options)
subsetter.populate(unicodes=set(inter.getBestCmap()) - excluded)
subsetter.subset(inter)
for record in inter["name"].names:
    if record.nameID in (1, 3, 4, 6, 25):
        renamed = "Inter Latin" if record.nameID in (1, 4) else "InterLatin"
        record.string = record.toUnicode().replace("Inter", renamed)
inter.save(FONTS / "InterLatin-Variable.ttf")
