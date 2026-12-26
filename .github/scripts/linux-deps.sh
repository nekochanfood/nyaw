#!/usr/bin/env bash
# アプリの Linux のビルドに必要な開発パッケージを導入する（ci.yml と coverage.yml）。
# `test` を指定すると、テストの実行に必要なものも用意する。
set -euo pipefail
# ランナーに含まれる cmake、C++ コンパイラ、pkg-config は除く。
# libx11-dev は OpenXR ローダーの cmake 構成、libclang-dev は PipeWire のバインディング生成、libfcitx5core-dev と
# fcitx5-modules-dev は候補の説明を分ける fcitx5 のアドオン（libpanther/subsystems/ime の build.rs）に使用する
packages=(libasound2-dev libclang-dev libfcitx5core-dev fcitx5-modules-dev libfontconfig1-dev libfreetype-dev
  libpipewire-0.3-dev libx11-dev libxkbcommon-dev)
# mesa-vulkan-drivers は GPU のないランナーで描画テストを動かすソフトウェア実装（lavapipe）。
# `dbus` は `media` のテストが起動する `dbus-daemon`。GTK の Python、sway、Xwayland、wtype は、ドラッグ＆ドロップのテスト
# （desktop の tests/linux_drag.sh）が使う
if [ "${1-}" = test ]; then
  packages+=(mesa-vulkan-drivers dbus xvfb python3-gi gir1.2-gtk-3.0 sway xwayland wtype)
fi
sudo apt-get update
sudo apt-get install -y --no-install-recommends "${packages[@]}"
# wlroots のテストが Wayland のソケットを置く場所（ランナーでの設定に依存しないよう指定する）
if [ "${1-}" = test ]; then
  install -d -m 700 "$RUNNER_TEMP/xdg-runtime"
  echo "XDG_RUNTIME_DIR=$RUNNER_TEMP/xdg-runtime" >> "$GITHUB_ENV"
fi
