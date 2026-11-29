#!/usr/bin/env bash
# ワークスペースに含まれない apps/nyaw/vendor/ のクレートのテストを実行する。
# 引数: <クレート名（gpui / gpui_windows / gpui_wgpu）> [cargo test に追加する引数...]
set -euo pipefail
crate=$1
shift
app=$(cd "$(dirname "$0")/../../apps/nyaw" && pwd)
cd "$app/vendor/$crate"
# 依存の版をアプリに揃えるため、ワークスペースの Cargo.lock を起点にする
patch='patch."https://github.com/zed-industries/zed".gpui.path="../gpui"'
options=(--features test-support)
if [ "$crate" = gpui ]; then
  # gpui 自身には patch が要らない。ライブラリのテストだけを実行する（examples は複製していない）
  options+=(--lib)
else
  options+=(--config "$patch")
fi
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$app/target/vendor-tests}
placed=()
cleanup() {
  rm -f "$app/vendor/$crate/Cargo.lock" ${placed[@]+"${placed[@]}"}
  rmdir "$app/vendor/gpui/examples/image" "$app/vendor/gpui/examples" \
    "$app/assets/fonts/ibm-plex-sans" "$app/assets/fonts/lilex" "$app/assets/fonts" "$app/assets" 2> /dev/null || true
}
trap cleanup EXIT
cp ../../Cargo.lock .

# gpui のテストはコンパイル時に上流の素材を読み込む。素材は複製せず、同じ版の cargo の取得先から配置する
if [ "$crate" = gpui ]; then
  cargo fetch --quiet
  rev=$(sed -n 's|.*zed-industries/zed.*rev = "\([0-9a-f]\{7\}\).*|\1|p; s|^rev = "\([0-9a-f]\{7\}\).*|\1|p' Cargo.toml | head -n 1)
  zed=
  for candidate in "${CARGO_HOME:-$HOME/.cargo}"/git/checkouts/zed-*/"$rev"; do
    if [ -d "$candidate/assets/fonts" ]; then zed=$candidate; fi
  done
  if [ -z "$zed" ]; then
    echo "the zed checkout of revision $rev was not found" >&2
    exit 1
  fi
  place() { # place <上流のパス> <配置先>
    mkdir -p "${2%/*}"
    cp "$zed/$1" "$2"
    placed+=("$2")
  }
  place crates/gpui/examples/image/exif-orientation-rotate-180.jpg \
    "$app/vendor/gpui/examples/image/exif-orientation-rotate-180.jpg"
  for font in ibm-plex-sans/IBMPlexSans-Regular.ttf lilex/Lilex-Regular.ttf; do
    place "assets/fonts/$font" "$app/assets/fonts/$font"
  done
fi

# gpui_wgpu のテストは並列で実行すると停止することがあり、gpui_windows のテストはクリップボードなどの OS の状態を
# 共有するため、直列に実行する
cargo test "${options[@]}" "$@" -- --test-threads=1
