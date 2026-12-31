# AGENTS.md

画像を、劣化を極力抑えて別形式に変換するLAN内向けWebアプリ。可逆と非可逆を選べ、既定の出力はJPEG（非可逆）。サーバーはRust (axum)、フロントエンドはReact + TypeScript。

- 設計: [docs/design.md](docs/design.md)
- 技術調査と実測結果: [docs/feasibility.md](docs/feasibility.md)

**現状: M4（配布物とUbuntuでの常駐）まで実装済み。** 出力は JPEG・PNG・WebP・AVIF・JXL、入力は PNG/JPEG/WebP/AVIF/TIFF/HEIC。

## 守ること

1. **劣化を黙って起こさない。** 可逆モードで無劣化にできない入力（例: 16bit→WebP）は、変換せずエラーにする。可逆から非可逆へ自動で切り替えない。非可逆モードで失われる情報（8bit化、再圧縮など）は警告で返す。
2. **検証を省略しない。** エンコード結果は必ずデコードする。可逆は元画素との完全一致、非可逆は寸法とICCの一致を確認し、通らなければファイルを返さない。省略するオプションも作らない。
3. **可逆モードの必須設定を変えない。** いずれも、外すとエラーなしで画素が変わりうる。
   - WebP: `lossless=1` と `exact=1`
   - AVIF: YUV 4:4:4、identity行列、full range、quality 100（color/alpha）
   - PNG: `oxipng`の`optimize_alpha`は無効
   - JXL: losslessと`uses_original_profile`、`KEEP_INVISIBLE`。アルファ付きはチャンネル数を明示する
   - JPEG→JXL（可逆）: 復元したファイルと元のJPEGの一致を確認する
4. **入力を信用しない。** デコード前に寸法とメモリの上限を設定する。ユーザーのファイル名をパスに使わない。認証なしでLANに公開するため、`Host` / `Origin`の確認とジョブ数の上限を外さない。
5. **GPL/AGPLの依存を追加しない。** JXLは`jpegxl-src`（BSD）と自作FFIで実装し、`jpegxl-rs`のコードも写さない。該当するため使えないクレートの例: `jpegxl-rs`、`jpegxl-sys`、`jxl-encoder`、`heic`、`zenjpeg`、`jpegli-rs`。
6. **`mozjpeg`と`turbojpeg`を同時にリンクしない。** 関数名が衝突し、エラーなしで片方しか使われない。
7. **HEICとAVIFを二重に回転させない。** 回転はファイル側の情報で1回だけ適用し、EXIFの回転情報は適用しない。
8. **JPEG→JPEGの変換を許可しない。** 先頭バイトで判定し、APIで拒否する。画面側の制御だけに頼らない。

## 構成

| パス | 役割 |
|---|---|
| `crates/codec` | 出力形式と可逆/非可逆対応。HTTPに依存させない |
| `crates/codec/src/avif.rs`、`crates/jxl` | libavifとlibjxlの安全なラッパー。`unsafe`はここだけに置く。`crates/jxl/src/ffi.rs`は自作の宣言で、libjxlを更新したらヘッダーと照合する |
| `crates/server` | axum。`handlers`（API）、`jobs`（待ち行列と上限）、`storage`（一時ファイル）、`security`（Host/Origin）、`config`（環境変数） |
| `deploy` | systemdのユニット、導入・削除スクリプト。権限の制限を緩めない |
| `scripts` | 配布物の作成（`package.sh`）と、CIでの導入テスト（`test-package.sh`） |
| `frontend/src` | React + Vite。送信と状態取得は`jobQueue.ts`、文言は`messages.ts` |
| `frontend/e2e` | Playwrightのブラウザテスト |

## コマンド

```sh
cargo run -p server                                        # サーバー起動 (ポート3000)
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
scripts/package.sh                                         # 配布物を dist/ に作る

cd frontend
npm ci
npm run dev                                                # 開発サーバー
npm run lint && npm run typecheck && npm test && npm run build
npx playwright install chromium                            # 初回だけ
npm run e2e                                                # npm run build の後に実行
```

ロックファイルはリポジトリに含める。開発サーバーではRustサーバーを先に起動し、Viteの`/api`プロキシを利用する。本番用では`npm run build`を先に実行してからサーバーをビルドする。

変更後は、関係する側のフォーマット、lint、テストをすべて通す。

## 実装の決まり

- 一時ファイルは`StoredFile`、受付枠は`Slot`で持ち、破棄されたときに自動で解放させる。手動で解放しない。
- 変換はCPU負荷が高い。asyncタスク内で直接実行せず、`spawn_blocking`とセマフォを使う。
- サーバーとライブラリのコードで`unwrap()` / `expect()`を使わない（テストは可）。
- `unsafe`はFFIラッパーのモジュールに閉じ込め、`// SAFETY:`で根拠を書く。
- エラーは型で表し、APIでは`docs/design.md`のエラーコードに対応させる。
- エンコーダを追加・変更したら往復テストも追加する。透明画素に色がある画像、奇数寸法、ICC付きを必ず含める。
- macOS、Ubuntu、WSL2で動くこと。OS固有のパスやコマンドに依存しない。
- 画像の内容、EXIF、元のファイル名をログに出さない。

## 文書とGit

- 文書と画面の文言は日本語、コードの識別子は英語。
- 設計と異なる実装をする場合は、同じ変更で`docs/design.md`を更新する。
- コミットとプッシュは、ユーザーに頼まれたときだけ行う。
