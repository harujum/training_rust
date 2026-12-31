#!/usr/bin/env bash
# 画面を内蔵した実行ファイルをビルドし、配布物を dist/ に作る。
set -euo pipefail
cd "$(dirname "$0")/.."

(cd frontend && npm ci && npm run build)
[[ -f frontend/dist/index.html ]] || { echo "エラー: 画面のビルド結果がありません。" >&2; exit 1; }
cargo build --release --locked -p server

binary=${CARGO_TARGET_DIR:-target}/release/server
version=$("$binary" --version)
version=${version##* }
os=$(uname -s | tr '[:upper:]' '[:lower:]')
[[ $os == darwin ]] && os=macos
name=image-converter-$version-$os-$(uname -m)

rm -rf "dist/$name"
mkdir -p "dist/$name"
install -m 0755 "$binary" "dist/$name/image-converter"
install -m 0644 README.md "dist/$name/README.md"
node scripts/licenses.mjs "dist/$name/THIRD_PARTY_LICENSES.txt"
# Rustの標準ライブラリも実行ファイルに含まれる。
install -m 0644 "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "dist/$name/RUST_LIBRARY_LICENSES.html"
if [[ $os == linux ]]; then
  install -m 0755 deploy/install.sh deploy/uninstall.sh "dist/$name/"
  install -m 0644 deploy/image-converter.service deploy/image-converter.env "dist/$name/"
fi

tar -C dist -czf "dist/$name.tar.gz" "$name"
rm -rf "dist/$name"
if command -v sha256sum >/dev/null; then
  (cd dist && sha256sum "$name.tar.gz" >"$name.tar.gz.sha256")
else
  (cd dist && shasum -a 256 "$name.tar.gz" >"$name.tar.gz.sha256")
fi
echo "作成しました: dist/$name.tar.gz"
