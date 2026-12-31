#!/usr/bin/env bash
# 作成した配布物を導入して起動を確認する（.github/workflows/linux.yml）。システムを変更するため、使い捨ての環境で実行する。
# 引数: <形式（appimage / tar / deb / rpm / pacman）> <配布物のあるディレクトリー>
set -euo pipefail
format=$1
dist=$(cd "$2" && pwd)
scripts=$(cd "$(dirname "$0")/../../../packages/libpanther/subsystems/update/src/linux" && pwd)
sudo=$(command -v sudo || true)
work=$(mktemp -d)

# 確認に使うツール（GPU のない環境で描画する Vulkan の実装と、仮想モニター）を導入する。
# パッケージは依存関係の宣言も確認するため、nyaw が使うライブラリーは AppImage と `tar.gz` の場合にだけ指定する
# shellcheck disable=SC1091
. /etc/os-release
libraries=()
case $ID in
  debian | ubuntu)
    $sudo apt-get update
    add_packages() { $sudo apt-get install -y --no-install-recommends "$@"; }
    tools=(mesa-vulkan-drivers xvfb xauth)
    alsa=libasound2 pipewire=libpipewire-0.3-0
    if apt-cache show libasound2t64 > /dev/null 2>&1; then
      alsa=libasound2t64 pipewire=libpipewire-0.3-0t64
    fi
    libraries=("$alsa" "$pipewire" libxkbcommon0 libvulkan1 libx11-6 libxcursor1 libwayland-client0 libwayland-cursor0)
    ;;
  fedora)
    add_packages() { $sudo dnf install -y --setopt=install_weak_deps=False "$@"; }
    tools=(mesa-vulkan-drivers xorg-x11-server-Xvfb xorg-x11-xauth findutils diffutils)
    ;;
  arch)
    $sudo pacman -Syu --noconfirm
    add_packages() { $sudo pacman -S --noconfirm --needed "$@"; }
    tools=(vulkan-swrast xorg-server-xvfb xorg-xauth)
    ;;
  *)
    echo "unsupported distribution: $ID" >&2
    exit 2
    ;;
esac
add_packages "${tools[@]}"

one() { # one <ファイル名のパターン>: 一致するファイルが1つであることを確認する
  # `$1` はパターンとして展開する
  # shellcheck disable=SC2206
  local found=("$dist"/$1)
  [ "${#found[@]}" = 1 ] && [ -f "${found[0]}" ] || {
    echo "expected exactly one $1 in $dist" >&2
    return 1
  }
  echo "${found[0]}"
}

# check_info <update-info のファイル> <アセット名のパターンの末尾>: 同梱の更新情報の内容を確認する
check_info() {
  echo "update information: $(cat "$1")"
  grep -x -E "gh-releases\|[^|]+\|nyaw\|latest(-all)?\|nyaw-\*-$2" "$1"
}

args=()
case $format in
  appimage)
    add_packages "${libraries[@]}"
    nyaw=$(one 'nyaw-*-x86_64.AppImage')
    chmod +x "$nyaw"
    echo "update information: $("$nyaw" --appimage-updateinformation)"
    "$nyaw" --appimage-updateinformation | grep -E '^gh-releases-zsync\|[^|]+\|nyaw\|latest(-all)?\|nyaw-\*-x86_64\.AppImage\.zsync$'
    zsync=$(one 'nyaw-*-x86_64.AppImage.zsync')
    grep -a -x "URL: $(basename "$nyaw")" "$zsync"
    grep -a -x "SHA-1: $(sha1sum "$nyaw" | cut -d' ' -f1)" "$zsync"
    # コンテナでは FUSE を使えないため、展開して実行する
    [ -e /dev/fuse ] || args=(--appimage-extract-and-run)
    ;;
  tar)
    add_packages "${libraries[@]}"
    tar -xzf "$(one 'nyaw-*-x86_64.tar.gz')" -C "$work"
    check_info "$work/nyaw/update-info" 'x86_64\.tar\.gz'
    nyaw=$work/nyaw/nyaw
    ;;
  deb | rpm | pacman)
    case $format in
      deb) suffix=amd64.deb ;;
      rpm) suffix=x86_64.rpm ;;
      pacman) suffix=x86_64.pkg.tar.zst ;;
    esac
    package=$(one "nyaw-*-$suffix")
    # アプリの更新が root で実行するスクリプトで導入し、依存関係の解決とあわせて確認する
    name=$(basename "$package")
    sha=$(sha256sum "$package" | cut -d' ' -f1)
    # 内容が SHA-256 と一致しないパッケージは導入しない
    if $sudo sh "$scripts/install-package.sh" "$package" "$name" "${sha//[0-9a-f]/0}" "$format"; then
      echo "a package with a wrong checksum was installed" >&2
      exit 1
    fi
    [ ! -e /usr/bin/nyaw ]
    $sudo sh "$scripts/install-package.sh" "$package" "$name" "$sha" "$format"
    # パッケージマネージャーが認識するバージョン。プレリリースは同じ番号の正式版より古いバージョンになる表記とする
    version=${name#nyaw-}
    version=${version%"-$suffix"}
    case $format in
      deb) installed=$(dpkg-query -W -f='${Version}' nyaw) expected=${version/-/\~} ;;
      rpm) installed=$(rpm -q --qf '%{VERSION}' nyaw) expected=${version/-/\~} ;;
      pacman) installed=$(pacman -Q nyaw | cut -d' ' -f2) expected=${version//-/}-1 ;;
    esac
    echo "installed version: $installed"
    [ "$installed" = "$expected" ]
    check_info /usr/lib/nyaw/update-info "${suffix//./\\.}"
    [ "$(readlink -f /usr/bin/nyaw)" = /usr/lib/nyaw/nyaw ]
    # プラグインのパッケージ（.nyawplugin）を nyaw で開く関連付け
    [ -f /usr/share/mime/packages/nyaw-plugin.xml ]
    [ -f /usr/share/icons/hicolor/scalable/mimetypes/application-x-nyaw-plugin.svg ]
    grep -qx 'MimeType=application/x-nyaw-plugin;' /usr/share/applications/nyaw.desktop
    nyaw=/usr/bin/nyaw
    ;;
  *)
    echo "unknown format: $format" >&2
    exit 2
    ;;
esac

# ほかのアプリの入力欄で変換するためのアドオン（`desktop-ime`）。作れなくてもビルドは止まらないので、入っていることを確認する。
# AppImage は、tar.gz と同じビルドから作る
if [ "$format" != appimage ]; then
  [ -f "$(dirname "$(readlink -f "$nyaw")")/fcitx5-panther-desktop.so" ] || {
    echo "the fcitx5 addon for other apps is missing" >&2
    exit 1
  }
fi

# VR ランタイムのない環境では、エラーをログに記録して終了コード1で終了する。起動と動的リンクを確認する
echo "== without a VR runtime"
status=0
timeout 120 "$nyaw" "${args[@]}" > "$work/no-runtime.log" 2>&1 || status=$?
cat "$work/no-runtime.log"
[ "$status" = 1 ]
grep -q 'cannot show an error dialog' "$work/no-runtime.log"

# 更新の機能（`updater`）はビルドの引数で指定する。指定を忘れてもビルドは成功し、その版のユーザーは以後アプリから更新できなくなるので、
# 更新できるビルドであることを確認する。接続できない取得元を指定し、リリースの一覧を取得しようとして失敗することを見る
echo "== updater"
status=0
NYAW_UPDATE_URL=http://127.0.0.1:1/releases timeout 60 "$nyaw" "${args[@]}" --update > "$work/update.log" 2>&1 || status=$?
cat "$work/update.log"
if [ "$status" != 1 ] || ! grep -q 'cannot reach http://127\.0\.0\.1:1/releases' "$work/update.log"; then
  echo 'the release build cannot update itself (is --features-include="updater" missing?)' >&2
  exit 1
fi

# エミュレーターは自分では終了しないため、時間切れ（終了コード124）まで動き続ければ成功とする。
# 音声は出力を破棄する ALSA のデバイスにして、同梱の Steam Audio を読み込めることも確認する
echo "== emulator"
export HOME=$work/home XDG_RUNTIME_DIR=$work/runtime
# 音声の初期化が終わった時点のログ（debug）で確認する。起動時の診断情報は初期化の完了を待たずに出力される
export NYAW_LOG=debug
install -d -m 700 "$HOME" "$XDG_RUNTIME_DIR"
printf 'pcm.!default { type null }\nctl.!default { type null }\n' > "$HOME/.asoundrc"
# 実行中に同じパッケージを再導入し、終了後に通常の起動先からもう一度起動する。
if [[ $format == deb || $format == rpm || $format == pacman ]]; then
  echo "== live package update"
  # shellcheck disable=SC2016
  xvfb-run -a bash -eu -c '
    "$1" --novr > "$0/live.log" 2>&1 &
    pid=$!
    trap "kill $pid 2>/dev/null || true" EXIT
    shift
    for _ in {1..300}; do
      grep -q "emulator compositing on GPU" "$0/live.log" && break
      sleep 0.1
    done
    grep -q "emulator compositing on GPU" "$0/live.log" || { cat "$0/live.log"; exit 1; }
    "$@"
    test -e "/proc/$pid/exe"
    if [[ /proc/$pid/exe -ef /usr/bin/nyaw ]]; then
      echo "reinstalling the package did not replace the executable" >&2
      exit 1
    fi
    kill "$pid"
    wait "$pid" || test "$?" -eq 143
    trap - EXIT
  ' "$work" "$nyaw" ${sudo:+"$sudo"} sh "$scripts/install-package.sh" "$package" "$name" "$sha" "$format"
  check_info /usr/lib/nyaw/update-info "${suffix//./\.}"
fi

# 展開して実行する AppImage では、timeout が親プロセスの終了だけで戻る。nyaw の終了より先に仮想ディスプレイが
# 閉じると nyaw がパニックするため、出力を cat に渡し、出力先を持つプロセスがすべて終わるまで待つ
# 引用符の中の変数は、内側の bash が展開する
# コンテナでは root で動き、そのままでは nyaw がプラグインを凍結する。同梱プラグインの読み込みを確認したいため、凍結しない引数を付ける
# shellcheck disable=SC2016
xvfb-run -a bash -c '{ timeout 30 "$@"; echo $? > "$0"; } 2>&1 | cat' "$work/status" "$nyaw" "${args[@]}" \
  --enable-plugins-if-you-know-what-youre-doing --novr \
  > "$work/novr.log" 2>&1
status=$(cat "$work/status")
cat "$work/novr.log"
[ "$status" = 124 ]
# `! grep` は失敗しても errexit の対象にならないため、条件として判定する
if grep -qi 'panic' "$work/novr.log"; then
  echo "nyaw panicked" >&2
  exit 1
fi
if grep 'level=error' "$work/novr.log" >&2; then
  echo "nyaw logged errors" >&2
  exit 1
fi
# エミュレーターのウィンドウが開き、GPU での合成を開始したこと（画面の内容は確認しない）
grep -q 'emulator compositing on GPU' "$work/novr.log"
grep -q 'spatializer=SteamAudio' "$work/novr.log"
# 同梱するプラグインはビルドの引数で指定する。指定を忘れてもビルドは成功するので、読み込まれたことを確認する
for id in net.chanfoo.nyaw.extras.now-playing net.chanfoo.nyaw.extras.qr-reader net.chanfoo.nyaw.extras.watch net.chanfoo.nyaw.extras.theme net.chanfoo.nyaw.extras.key-sound; do
  grep -q "plugin loaded.*plugin=$id " "$work/novr.log" || {
    echo "$id was not bundled" >&2
    exit 1
  }
done
