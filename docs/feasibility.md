# 実現可能性調査

調査日: 2026-12-30

## 結論

**実現可能。** 可逆モードでは、PNG・WebP・AVIF・JPEG XL (JXL) のすべてで、Rustからエンコードした画像をデコードし、元の画素と完全に一致することを実測で確認した。

ただし「無劣化」には形式ごとの条件がある。設定を誤るとエラーなしで劣化するため、アプリ側で出力を毎回検証する設計とする（[design.md](design.md)）。

非可逆のJPEG出力とHEIC入力も動作を確認した（[追加調査](#追加調査-jpeg出力とheic入力)）。

未確認: 実測はmacOS (Apple Silicon) のみ。UbuntuとWSL2でのビルドは未検証で、最初のマイルストーンでCIを用意して確認する。

## 実測結果

環境: macOS arm64 / 8コア、Rust 1.101.0、releaseビルド。画像は1024×768の合成画像（グラデーション + 微小ノイズ）。

| 出力 | 使用クレート | 入力 | サイズ (byte) | 時間 | 画素の完全一致 |
|---|---|---|---:|---:|---|
| PNG | `image` + `oxipng` (preset 4) | RGBA 8bit | 601,364 | 1.25秒 | 一致（ICCも保持） |
| PNG | `image` + `oxipng` (preset 2) | RGB 16bit | 72,046 | - | 一致 |
| WebP | `webp` (libwebp)、`exact=1` | RGBA 8bit | 486,788 | 0.53秒 | 一致 |
| WebP | `webp` (libwebp)、`exact=0` | RGBA 8bit | 392,322 | 0.51秒 | **不一致**（透明画素のRGBが変化） |
| WebP | `image-webp` (純Rust) | RGBA 8bit | 937,848 | - | 一致 |
| AVIF | `libavif-sys` + aom、identity行列 | RGBA 8bit | 749,482 | 0.23秒 | 一致（10/12bitも一致） |
| AVIF | 同上、BT.601行列 | RGBA 8bit | 695,133 | 0.24秒 | **不一致**（quality 100でも劣化） |
| JXL | `jpegxl-rs` (libjxl) | RGBA 8bit | 577,134 | 0.16秒 | 一致 |
| JXL | 同上 | RGB 16bit | 186,125 | - | 一致 |
| JXL | 同上、JPEG再圧縮 | JPEG 96,697 | 61,890 | - | **元のJPEGをバイト単位で復元** |

RGBA 8bitの非圧縮サイズは3,145,728 byte。サイズは合成画像1種の値で、形式の優劣を示すものではない（AVIFだけテスト画像のアルファも少し異なる）。写真やスクリーンショットでの比較は実装時に行う。

## 追加調査: JPEG出力とHEIC入力

設計変更（非可逆の選択、JPEG出力、HEIC入力）に伴う実測。環境は上と同じ。

**JPEGエンコーダ**: macOS付属の壁紙1枚を1600×1600に縮小して使用。

| 設定 | mozjpeg | PSNR | turbojpeg | PSNR |
|---|---:|---:|---:|---:|
| 画質90、4:4:4 | 126,078 byte / 223 ms | 48.57 dB | 175,271 byte / 8 ms | 48.38 dB |
| 画質90、4:2:0 | 90,366 byte / 115 ms | 46.60 dB | 128,502 byte / 4 ms | 46.54 dB |
| 画質95、4:4:4 | 193,553 byte / 276 ms | 49.38 dB | 303,878 byte / 9 ms | 49.29 dB |
| 画質95、4:2:0 | 124,347 byte / 167 ms | 47.32 dB | 227,789 byte / 5 ms | 47.33 dB |

mozjpegは遅いが、同程度のPSNRで約28〜45%小さい。4:4:4は4:2:0より約2 dB高い。また、JPEGの可逆最適化では、画素を変えずに227,789 → 214,689 byteになった。

**HEIC入力** (`heic-decoder` 0.1.1): 4032×4032、8bitのHEIC（macOSの`sips`で作成）を0.12秒でデコードし、ICCとEXIFも取得できた。Appleのデコーダとの差は、78.2%の値が一致、99.8%が±2以内、最大36。色情報の補間方法の違いなどが考えられるが、最大値の原因は未調査。途中で切れたファイルと無関係なデータは、どちらもエラーになった。iPhoneの実写真と10bitは未確認。

## 形式ごとの条件と制約（可逆）

| 形式 | 無劣化の条件 | 制約 | ブラウザ表示 |
|---|---|---|---|
| PNG | 特になし | サイズは大きめ | すべて |
| WebP | `lossless=1` かつ `exact=1` | 8bitまで、最大16383×16383 | 主要ブラウザ |
| AVIF | YUV 4:4:4 + identity行列 + full range + quality 100 | 12bitまで | 主要ブラウザ |
| JXL | lossless指定、元の色プロファイルを使用 | 表示環境が限られる | Chrome 155以降、Firefox 158以降、Safari 17以降（部分対応）。Edgeは未対応 |

JXLの対応状況はcaniuseによる。Firefoxについては、Mozillaの告知は157からとしており、資料間で差がある。

### JPEG入力の注意点

- JPEGは作成時点で劣化済みで、失われた情報は戻らない。保証できるのは「これ以上劣化させない」ことである。
- JPEGをPNGなどの可逆形式にすると、通常はファイルが**大きくなる**。
- JPEGを劣化なしで小さくできるのは、JXLへの再圧縮である（上の実測では約36%減）。

## クレートの選定

| 用途 | 採用 | 理由・補足 |
|---|---|---|
| HTTP | `axum` 0.8 + `tokio` 1 + `tower-http` 0.7 | 利用実績が多く、型安全 |
| デコード | `image` 0.25 | PNG/JPEG/WebP/TIFFなどに対応。寸法とメモリの上限を設定できる |
| PNG | `oxipng` 10 | 可逆の最適化に特化 |
| WebP | `webp` 0.3 | 実測で`image-webp`の約半分のサイズ。Cコンパイラが必要 |
| AVIF | `libavif-sys` 0.18 (`codec-aom`) | 可逆設定を実測で確認。unsafeなFFIのため薄いラッパーを書く |
| JPEG | `mozjpeg` 0.10 | サイズで優位。x86_64でSIMDを使うにはnasmが必要。`turbojpeg`とは同時にリンクしない |
| HEIC入力 | `heic-decoder` 0.1 | 純Rust、MIT/Apache-2.0。2026年10月公開で実績が浅い。代替は`libheif-rs`（本体はLGPL） |
| AVIF入力 | `libavif-sys` | 出力と同じライブラリを使う |
| JXL | `jpegxl-src` + 自作FFI | GPLを避けるため（下記）。M3で実装し、往復とJPEG復元を確認した |

不採用: `ravif`（rav1eベースのAVIFエンコーダ）。非可逆圧縮向けで、APIに可逆モードが見当たらない。

### JXLのライセンス

`jpegxl-rs`と`jpegxl-sys`は**GPL-3.0-or-later**で、リンクしたアプリを配布するとアプリ全体にGPLの条件が及ぶ。純Rustの`jxl-encoder`もAGPLまたは商用ライセンスである。一方、本体のlibjxlとビルド用の`jpegxl-src`はBSD-3-Clauseなので、必要な関数だけ自作FFIで呼べばGPLを避けられる。**この方針を採用する。** 上の実測は`jpegxl-rs`経由だが、内部で使うlibjxlは同じである。

`jpegxl-src` 0.13.0は、`Cargo.toml`とLICENSEがBSD-3-Clauseである一方、`src/lib.rs`の冒頭にGPLの表記が残っている。著作権者が「古い定型文の残り」としてBSD-3-Clauseに訂正済みで（[jpegxl-rs PR #229](https://github.com/inflation/jpegxl-rs/pull/229)、2026-12-28）、次の公開版に入る見込み。このため使用してよいと判断した。訂正を含む版が出たら更新する。

## ビルド要件

| 対象 | 必要なもの |
|---|---|
| JPEG、PNG、WebP、HEIC入力 | Rust、Cコンパイラ（x86_64ではnasmも推奨） |
| AVIF、JXL | 上記 + C++コンパイラ、CMake。x86_64ではnasmも必要になる見込み |
| フロントエンド | Node.js（ビルド時のみ） |

ネイティブライブラリは静的リンクでき、macOSではOS標準ライブラリ以外への実行時依存がないことを確認した。クリーンビルドは、3つを並列実行した状態でAVIFが約1分40秒、JXLが約2分20秒かかった。2回目以降は差分ビルドになる。

## 主なリスク

| リスク | 対策 |
|---|---|
| 設定ミスによる気づかない劣化 | 変換のたびにデコードして元画素と比較し、不一致なら結果を返さない |
| 展開すると巨大になる画像によるメモリ枯渇 | アップロード量、寸法、確保メモリ、同時実行数に上限を設ける |
| Cライブラリの脆弱性 | 入力のデコードはAVIFを除きRust製デコーダを使い、`cargo audit`と依存更新をCIに組み込む |
| `heic-decoder`の成熟度不足 | iPhoneの実写真でテストし、問題があれば`libheif-rs`に切り替えられる構造にする |
| HEVCの特許（HEIC） | 配布や商用化の前に専門家へ確認する |
| Ubuntu / WSL2でのビルド失敗 | 最初にCIを用意し、早期に検出する |

## 参考資料

- [WebP FAQ](https://developers.google.com/speed/webp/faq)（最大寸法、`exact`の挙動）
- [avifenc manual](https://man.archlinux.org/man/extra/libavif/avifenc.1.en)、[libavif: identity行列と4:4:4](https://aomedia.googlesource.com/libavif/+/4f402994f02a651fbdd073ce4c172bdea4ae0cc2)
- [Shipping JPEG XL in Chrome](https://developer.chrome.com/blog/jpeg-xl-in-chrome)、[Mozilla: Intent to ship JPEG XL](https://groups.google.com/a/mozilla.org/g/dev-platform/c/3YMV4MS34KA)、[caniuse: JPEG XL](https://caniuse.com/jpegxl)
- [libheif](https://github.com/strukturag/libheif)、[HEVC Advance](https://accessadvance.com/hevc/)（HEVCの特許プール）
- [WSLのネットワーク](https://learn.microsoft.com/en-us/windows/wsl/networking)
- [axum DefaultBodyLimit](https://docs.rs/axum/latest/axum/extract/struct.DefaultBodyLimit.html)
- クレートのバージョンとライセンスは[crates.io](https://crates.io)で2026-12-30に確認
