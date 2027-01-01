#!/usr/bin/env bash
# Linux の配布物を作成する。`cargo nyaw build --release --features-include="updater" --bundle-plugins="plugins/extras"` の後に実行する（CI は .github/workflows/linux.yml）。
# 引数は作成する形式（appimage、tar、deb、rpm、pacman）。省略した場合はすべて作成する。
# C++17と Vulkan の開発パッケージが必要。必要なコマンドは `curl`、`tar`、`objdump`（`binutils`）と、AppImage の場合は `mksquashfs`（`squashfs-tools`）、
# zsyncmake（zsync）、readelf。同梱の方針と更新情報は AGENT.md の「Linux の配布」。
# 出力は target/installer/ の次のファイル:
#   nyaw-<バージョン>-x86_64.AppImage、同 .AppImage.zsync、同 .tar.gz、同 .rpm、同 .pkg.tar.zst、nyaw-<バージョン>-amd64.deb
# ファイル名は、アプリの更新が配布形式の判別に使う（libpanther/subsystems/update の Package）
set -euo pipefail
umask 022

# AppImage の先頭に結合するランタイム（AppImage/type2-runtime）。静的リンクのため、実行する環境に libfuse2 は不要
RUNTIME_VERSION=20251108
RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
# deb、rpm、pkg.tar.zst を作成する（goreleaser/nfpm）
NFPM_VERSION=2.49.0
NFPM_SHA256=2afaa5ffb5e3493402e31e7c67a5a1fb42133e3f66fc315ca0051934125561c7

installer=$(cd "$(dirname "$0")" && pwd)
app=$(dirname "$installer")
root=$(cd "$app/../.." && pwd)
target=${CARGO_TARGET_DIR:-$app/target}
output=$target/installer
formats=("$@")
if [ "${#formats[@]}" = 0 ]; then
  formats=(appimage tar deb rpm pacman)
fi
for format in "${formats[@]}"; do
  case $format in
    appimage | tar | deb | rpm | pacman) ;;
    *)
      echo "unknown format: $format" >&2
      exit 2
      ;;
  esac
done
tools=$target/installer-tools
# バージョンはリリースワークフローがタグから渡す（NYAW_VERSION）。未設定であれば Cargo.toml の値
version=${NYAW_VERSION:-$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "$app/Cargo.toml")}
repository=$(sed -n 's|^repository = "https://github.com/\([^"]*\)".*|\1|p' "$app/Cargo.toml")

# fetch <保存先> <URL> <SHA-256>
fetch() {
  if [ ! -f "$1" ]; then
    mkdir -p "${1%/*}"
    curl -fsSL --retry 3 --connect-timeout 30 -o "$1.partial" "$2"
    mv "$1.partial" "$1"
  fi
  echo "$3  $1" | sha256sum --check --quiet
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$output"

# 明示 API Layer はアプリごとにユーザーが有効にする。システムには登録しない。
# 古いディストリビューションにはローダーとの交渉用のヘッダーがないためバージョンを固定する。
sdk=$tools/OpenXR-SDK-1.1.53.tar.gz
fetch "$sdk" "https://codeload.github.com/KhronosGroup/OpenXR-SDK/tar.gz/refs/tags/release-1.1.53" \
  3ccd6835e213e3226e828660b80b8e2178f1571ba743f16088c942ebce84f6ef
tar -xzf "$sdk" -C "$work" --strip-components=1 OpenXR-SDK-release-1.1.53/include
c++ -std=c++17 -I"$work/include" "$installer/openxr-qr/tests.cpp" -lvulkan -o "$work/test-openxr-qr"
"$work/test-openxr-qr"
layer=$work/openxr-qr
mkdir "$layer"
c++ -std=c++17 -O2 -fvisibility=hidden -fPIC -shared -I"$work/include" \
  "$installer/openxr-qr/layer.cpp" -lvulkan -o "$layer/libnyaw_qr.so"
install -m644 "$installer/openxr-qr/nyaw.json" "$layer/nyaw.json"

# すべての形式に含めるファイル
files=$work/files
install -Dm755 "$target/release/nyaw" "$files/nyaw"
# Steam Audio は audio の build.rs が実行ファイルの隣に配置し、実行時も隣から読み込む。ない場合はここで失敗する
install -m644 -t "$files" \
  "$target/release/libphonon.so" "$target/release/steamaudio-THIRDPARTY.md" \
  "$root/LICENSE-BRAND" "$root"/packages/libpanther/LICENSE-{MIT,APACHE} "$installer/nyaw.desktop" "$installer/nyaw-plugin.xml"
install -m644 "$app/LICENSE" "$files/LICENSE-MPL"
# fcitx5 のアドオン（`libpanther/subsystems/ime` の `build.rs`）。`fcitx5-panther` は候補の字と説明を分け、nyaw が起動する fcitx5 に
# 読み込ませる。候補の説明は fcitx5 5.1.9 からあるので、ビルドする環境の fcitx5 がそれより古ければ作られない（説明は字と一緒に出る）。
# `fcitx5-panther-desktop` は変換した文字をほかのアプリの入力欄へ出し、ユーザーの fcitx5 に読み込ませる。どちらも、生成されたときだけ含める
addons=()
for addon in fcitx5-panther.so fcitx5-panther-desktop.so; do
  if [ -f "$target/release/$addon" ]; then
    install -m644 -t "$files" "$target/release/$addon"
    addons+=("$addon")
  fi
done
# アイコンは Logo_Mini_Light.svg の clipPath を、切り抜き済みのパスに置き換えたもの。KDE などのアイコンを描く
# Qt SVG は clipPath に対応しないので、元のロゴのままでは背景の丸がロゴの外へはみ出す
# ponytail: 一度だけ手で変換した。ロゴを変えたら再生成する。頻繁に変わるなら、パッケージングの時に生成する
install -m644 "$root/assets/icons/nyaw.svg" "$files/nyaw.svg"
# プラグインのパッケージ（.nyawplugin）のファイルのアイコン（MIME の型の名前にする）
install -m644 "$root/assets/icons/nyaw-plugin.svg" "$files/application-x-nyaw-plugin.svg"
docs=(steamaudio-THIRDPARTY.md LICENSE-{MPL,BRAND,MIT,APACHE})

# 更新情報の対象とするリリースの範囲。`latest` は正式版だけを対象とするため、プレリリース版は
# 正式版とプレリリースの新しい方を対象とする `latest-all` にする
channel=latest
if [[ $version == *-* ]]; then
  channel=latest-all
fi
# package_info <アセット名のパターン>: AppImage 以外の形式に同梱する更新情報（libpanther/subsystems/update の UpdateInfo）
package_info() {
  echo "gh-releases|${repository%/*}|${repository#*/}|$channel|$1"
}

build_appimage() {
  runtime=$tools/runtime-$RUNTIME_VERSION-x86_64
  fetch "$runtime" \
    "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_VERSION/runtime-x86_64" "$RUNTIME_SHA256"
  dir=$work/nyaw.AppDir
  install -Dm755 -t "$dir/usr/bin" "$files/nyaw"
  install -Dm644 -t "$dir/usr/lib/nyaw/openxr-qr" "$layer"/*
  install -m644 -t "$dir/usr/bin" "$files/libphonon.so"
  for addon in "${addons[@]}"; do
    install -m644 -t "$dir/usr/bin" "$files/$addon"
  done
  for doc in "${docs[@]}"; do
    install -Dm644 -t "$dir/usr/share/doc/nyaw" "$files/$doc"
  done
  # ルート直下の .desktop、アイコン、.DirIcon は AppImage の仕様が要求する
  install -Dm644 -t "$dir/usr/share/applications" "$files/nyaw.desktop"
  install -Dm644 -t "$dir/usr/share/icons/hicolor/scalable/apps" "$files/nyaw.svg"
  install -Dm644 -t "$dir/usr/share/mime/packages" "$files/nyaw-plugin.xml"
  install -Dm644 -t "$dir/usr/share/icons/hicolor/scalable/mimetypes" "$files/application-x-nyaw-plugin.svg"
  install -m644 -t "$dir" "$files/nyaw.desktop" "$files/nyaw.svg"
  ln -s nyaw.svg "$dir/.DirIcon"
  # nyaw と子プロセスの環境変数を変えないよう、AppRun はスクリプトではなく実行ファイルへのリンクにする
  ln -s usr/bin/nyaw "$dir/AppRun"
  mksquashfs "$dir" "$work/nyaw.squashfs" -root-owned -noappend -no-xattrs -comp zstd -quiet -no-progress

  # 更新情報（AppImage の仕様）。AppImageUpdate などのツールは、ランタイムの .upd_info セクションから更新の取得先を読む
  update_info="gh-releases-zsync|${repository%/*}|${repository#*/}|$channel|nyaw-*-x86_64.AppImage.zsync"
  install -m755 "$runtime" "$work/runtime"
  read -r offset size < <(readelf -SW "$work/runtime" |
    awk '{ for (i = 1; i < NF; i++) if ($i == ".upd_info") print $(i + 3), $(i + 4) }')
  if [ "${#update_info}" -ge "$((16#$size))" ]; then
    echo "the update information does not fit in .upd_info: $update_info" >&2
    exit 1
  fi
  printf '%s' "$update_info" | dd of="$work/runtime" bs=1 seek="$((16#$offset))" conv=notrunc status=none

  appimage=nyaw-$version-x86_64.AppImage
  cat "$work/runtime" "$work/nyaw.squashfs" > "$work/$appimage"
  install -m755 "$work/$appimage" "$output/$appimage"
  # 差分更新の索引。取得先の URL は索引と同じ場所からの相対パスとする
  (cd "$output" && zsyncmake -u "$appimage" -o "$appimage.zsync" "$appimage" > /dev/null)
  echo "update information (appimage): $update_info"
}

# 展開した `nyaw` ディレクトリーから起動する。`update-info` は、アプリが新しいリリースを確認するときに参照する
build_tar() {
  mkdir -p "$work/tar/nyaw"
  # tar.gz も自分で更新していた以前の nyaw は、直下のファイルを1つずつ置き換える。空でないディレクトリーは
  # 置き換えられないため、すべてのファイルを直下に置く
  cp -p "$layer"/* "$work/tar/nyaw/"
  cp -p "$files"/* "$work/tar/nyaw/"
  package_info 'nyaw-*-x86_64.tar.gz' > "$work/tar/nyaw/update-info"
  echo "update information (tar): $(cat "$work/tar/nyaw/update-info")"
  tar -czf "$output/nyaw-$version-x86_64.tar.gz" --owner=0 --group=0 -C "$work/tar" nyaw
}

# 要求する glibc のバージョンは、ビルドした環境で決まる。導入できても起動できない環境がないよう、バイナリが参照する
# 最も新しいバージョンを依存関係に記載する
glibc=$(objdump -T "$files/nyaw" | grep -oE 'GLIBC_[0-9]+\.[0-9]+(\.[0-9]+)?' | sed 's/GLIBC_//' | sort -Vu | tail -1)

# build_package <nfpm の形式> <update-info の名前> <アセット名の末尾>
build_package() {
  local nfpm_archive=$tools/nfpm-$NFPM_VERSION.tar.gz
  fetch "$nfpm_archive" \
    "https://github.com/goreleaser/nfpm/releases/download/v$NFPM_VERSION/nfpm_${NFPM_VERSION}_Linux_x86_64.tar.gz" \
    "$NFPM_SHA256"
  mkdir -p "$work/nfpm"
  tar -xzf "$nfpm_archive" -C "$work/nfpm" nfpm
  # nfpm の作業ファイルが `tar.gz` などに混ざらないよう、形式ごとのディレクトリーで作成する
  local dir=$work/package-$2
  mkdir -p "$dir"
  cp -r "$layer" "$dir/"
  cp -p "$files"/* "$dir/"
  package_info "nyaw-*-$3" > "$dir/update-info"
  sed "s/@GLIBC@/$glibc/g" "$installer/nfpm.yaml" > "$dir/nfpm.yaml"
  for addon in "${addons[@]}"; do
    sed -i "s|^contents:\$|contents:\\n  - src: ./$addon\\n    dst: /usr/lib/nyaw/$addon|" "$dir/nfpm.yaml"
  done
  # nfpm は pacman のパッケージではハイフン以降のプレリリースの表記を除くため、ハイフンを除いて渡す
  # （pacman は 2026.0.4beta.3 を 2026.0.4 より古いバージョンと判定する）
  local package_version=$version
  if [ "$1" = archlinux ]; then
    package_version=${version//-/}
  fi
  (cd "$dir" && NYAW_PACKAGE_VERSION=$package_version "$work/nfpm/nfpm" package -f nfpm.yaml -p "$1" -t "$output/nyaw-$version-$3")
  echo "update information ($2): $(cat "$dir/update-info")"
}

for format in "${formats[@]}"; do
  case $format in
    appimage) build_appimage ;;
    tar) build_tar ;;
    deb) build_package deb deb amd64.deb ;;
    rpm) build_package rpm rpm x86_64.rpm ;;
    pacman) build_package archlinux pacman x86_64.pkg.tar.zst ;;
  esac
done

ls -l "$output"
echo "required glibc: $glibc"
