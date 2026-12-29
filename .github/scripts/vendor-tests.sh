#!/usr/bin/env bash
# ワークスペースに含まれない packages/libpanther/vendor/ のクレートのテストを実行する。
# 引数: <クレート名（`packages/libpanther/vendor/` のディレクトリーの名前）> [cargo test に追加する引数...]
set -euo pipefail
crate=$1
shift
root=$(cd "$(dirname "$0")/../../packages/libpanther" && pwd)
cd "$root/vendor/$crate"
# 依存バージョンを統一するため、ワークスペースの Cargo.lock を起点にする
options=(--features test-support)
if [ "$crate" = gpui ]; then
  # `gpui` 自身には patch が不要。ライブラリーのテストのみ実行する（examples は複製していない）
  options+=(--lib)
else
  for name in gpui gpui_renderer_d3d11; do
    if [ "$name" != "$crate" ]; then options+=(--config "patch.crates-io.$name.path=\"../$name\""); fi
  done
fi
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$root/target/vendor-tests}
placed=()
cleanup() {
  rm -f "$root/vendor/$crate/Cargo.lock" ${placed[@]+"${placed[@]}"}
  rmdir "$root/vendor/gpui/examples/image" "$root/vendor/gpui/examples" \
    "$root/assets/fonts/ibm-plex-sans" "$root/assets/fonts/lilex" "$root/assets/fonts" "$root/assets" 2> /dev/null || true
}
trap cleanup EXIT
cp ../../Cargo.lock .

# `gpui` のテストはコンパイル時に上流の素材を読み込む。素材は複製せず、複製元と同じコミット（v0.3.0）から配置する
if [ "$crate" = gpui ]; then
  upstream=https://raw.githubusercontent.com/zed-industries/gpui/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9
  place() { # place <上流のパス> <配置先>
    mkdir -p "${2%/*}"
    placed+=("$2")
    curl --proto '=https' --tlsv1.2 --retry 5 --location --silent --show-error --fail "$upstream/$1" --output "$2"
  }
  place crates/gpui/examples/image/exif-orientation-rotate-180.jpg \
    "$root/vendor/gpui/examples/image/exif-orientation-rotate-180.jpg"
  for font in ibm-plex-sans/IBMPlexSans-Regular.ttf lilex/Lilex-Regular.ttf; do
    place "assets/fonts/$font" "$root/assets/fonts/$font"
  done
fi

# gpui_renderer_wgpu のテストは並列で実行すると停止することがあり、gpui_platform_windows のテストはクリップボードなどの OS の状態を
# 共有するため、直列に実行する
cargo test "${options[@]}" "$@" -- --test-threads=1
