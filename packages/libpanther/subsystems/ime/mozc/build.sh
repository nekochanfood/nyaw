#!/bin/sh
# panther-mozc.exe（main.cc）を Mozc のソースからビルドする（Windows。Git Bash で実行）。cargo build が build.rs から呼び出す。
# 必要なもの: Visual Studio 2022（C++ と ATL）。Python と bazelisk は、下のバージョンを作業ディレクトリーにダウンロードする。
# 使い方: build.sh <作業ディレクトリー> <出力先>
#   作業ディレクトリーには Mozc のソースと Bazel の中間ファイル（数 GB）を置く。パスは短いほうがよい。
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# バージョンを上げるときは、両方を変える。タグは付け替えられるので、コミットが同じことを確認する。
version=3.35.6354
commit=0136c35782536cb43d710575c311cd4185982738
mkdir -p "$1" "$2"
work=$(cd "$1" && pwd)
out=$(cd "$2" && pwd)

vswhere="$(cygpath -u "$(printenv 'ProgramFiles(x86)')")/Microsoft Visual Studio/Installer/vswhere.exe"
vs=$("$vswhere" -products '*' -version '[17,18)' -requires Microsoft.VisualStudio.Component.VC.ATL -property installationPath | tr -d '\r' | head -n 1)
if [ -z "$vs" ]; then
    echo "Visual Studio 2022 with C++ and ATL is required" >&2
    exit 1
fi

# fetch <URL> <SHA-256> <保存先>
fetch() {
    if [ ! -f "$3" ]; then
        curl -fsSL --retry 3 -o "$3.partial" "$1"
        echo "$2 *$3.partial" | sha256sum -c -
        mv "$3.partial" "$3"
    fi
}
# 取得したものは SHA-256 ごとに分けて置く。失敗した作業ディレクトリーを続きから使うときも、バージョンを上げていれば再取得する。
bazelisk_sha=19ec714cfaae7bffbf9379c4f19cf7f7b22fce7f2573950f6815cb0da977e398
python_sha=0eb85c2dfccccf1b17352de4c397f69194035b7d37149eacc16f1147d93de3b8
bazelisk=$work/bazelisk-$bazelisk_sha.exe
python=$work/python-$python_sha
fetch https://github.com/bazelbuild/bazelisk/releases/download/v1.31.0/bazelisk-windows-amd64.exe \
    "$bazelisk_sha" "$bazelisk"
fetch https://api.nuget.org/v3-flatcontainer/python/3.12.10/python.3.12.10.nupkg \
    "$python_sha" "$python.zip"
# Git for Windows には unzip が無いので、Windows に付いている tar（zip も読める）で展開する。
if [ ! -d "$python" ]; then
    rm -rf "$python.partial"
    mkdir -p "$python.partial"
    "$(cygpath -u "${SYSTEMROOT:-C:/Windows}")/System32/tar.exe" -xf "$(cygpath -m "$python.zip")" -C "$(cygpath -m "$python.partial")"
    mv "$python.partial" "$python"
fi
PATH=$python/tools:$PATH
BAZELISK_HOME=$(cygpath -m "$work/bh")
BAZEL_SH=$(cygpath -m /usr/bin/bash.exe)
# Bazel は指定がなければ最新の Visual Studio を使う。新しいバージョンが並んで入っていても、確認した2022を使わせる
BAZEL_VC=$(cygpath -m "$vs")/VC
export PATH BAZELISK_HOME BAZEL_SH BAZEL_VC

# バージョンを上げたときは、前のバージョンの取得したものを使わずに再取得する
if [ -d "$work/mozc" ] && [ "$(git -C "$work/mozc" rev-parse HEAD 2>/dev/null)" != "$commit" ]; then
    rm -rf "$work/mozc"
fi
[ -d "$work/mozc" ] || git clone --depth 1 --branch "$version" https://github.com/google/mozc.git "$work/mozc"
if [ "$(git -C "$work/mozc" rev-parse HEAD)" != "$commit" ]; then
    echo "$work/mozc is not $version ($commit)" >&2
    exit 1
fi
src=$work/mozc/src
mkdir -p "$src/panther"
cp "$here/main.cc" "$here/BUILD.bazel" "$src/panther/"
cd "$src"
# Qt、WiX、Ninja は Mozc の設定画面とインストーラーにだけ要る。
python build_tools/update_deps.py --noqt --nowix --noninja --nondk
# SessionHandler は Mozc の外のパッケージに公開されていないため、公開範囲の検査を外す。
# MSYS_NO_PATHCONV: Git Bash が `//panther` をパスとして書き換えないようにする。
# --batch: 常駐するサーバーを残さない。残ると、作業ディレクトリーを消せない。
MSYS_NO_PATHCONV=1 "$bazelisk" --batch --output_user_root="$(cygpath -m "$work/b")" build //panther:panther-mozc \
    --config release_build --features=static_link_msvcrt --check_visibility=false
cp -f bazel-bin/panther/panther-mozc.exe "$out/"
# Bazel の出力は読み取り専用なので、次に上書きできるようにする。
chmod 755 "$out/panther-mozc.exe"
# 配布時に添付する、Mozc、辞書、静的にリンクしたライブラリーのライセンス。
cp -f data/installer/credits_en.html "$out/panther-mozc-THIRDPARTY.html"
