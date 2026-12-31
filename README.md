# 画像変換

LAN内で使う、画像をできるだけ劣化させずに別形式へ変換するWebアプリです。サーバーはRustとaxum、画面はReactとTypeScriptで構成します。

## 現在の状態

**ブラウザから画像を変換できます**（M3まで実装済み）。

- 入力: PNG、JPEG、WebP、AVIF、TIFF、HEIC
- 出力: JPEG（非可逆）、PNG（可逆）、WebP・AVIF・JXL（可逆・非可逆）
- JPEGをJXL（可逆）にすると、元のJPEGへ完全に戻せる形で小さくなります。
- 必ず劣化するため、JPEGからJPEGへは変換できません。

変換結果はサーバーに一時保存し、完了から30分後、またはサーバーの終了時に削除します。

## 準備

Rustはrustupで導入してください。使用するバージョンは`rust-toolchain.toml`に固定しています。

- macOS: Xcode Command Line Tools、`brew install cmake nasm node`
- Ubuntu: `sudo apt install build-essential cmake nasm pkg-config`、Node.js 26
- WSL2: Ubuntuと同じ準備をします。リポジトリは`/mnt/c`ではなくLinux側に置いてください。Windows側のブラウザから`localhost:3000`で開けます。

UbuntuとWSL2の手順は未検証です。WSL2の標準ネットワークではLAN内の別端末から接続できません。必要なら設計書のWSL2ネットワーク設定を確認してください。

## 開発

ターミナル1でAPIサーバーを起動します。

```sh
cargo run -p server
```

ターミナル2でViteを起動します。

```sh
cd frontend
npm ci
npm run dev
```

表示されたViteのURLを開きます。`/api`は`127.0.0.1:3000`へプロキシされます。Viteはブラウザの`Host`と`Origin`をそのまま転送し、サーバー側で一致を確認します。

## 本番用ビルド

フロントエンドを先にビルドしてからRustサーバーを起動します。生成された`frontend/dist`はサーバーバイナリに埋め込まれます。

```sh
cd frontend
npm ci
npm run build
cd ..
cargo build -p server --release
./target/release/server
```

AVIFとJXLのライブラリ（C/C++）もビルドするため、初回は数分かかります。不要なら`--no-default-features`を付けると外せ、CMakeもいりません。片方だけ使うときは`--features avif`か`--features jxl`を足します。

## 環境変数

| 変数 | 既定値 | 説明 |
|---|---|---|
| `BIND_ADDR` | `0.0.0.0:3000` | 待ち受けアドレス |
| `ALLOWED_HOSTS` | `localhost,127.0.0.1` | カンマ区切りの許可ホスト名。localhostと127.0.0.1は常に許可 |
| `MAX_UPLOAD_BYTES` | `104857600`（100 MiB） | 1ファイルの上限 |
| `MAX_PIXELS` | `50000000` | 1画像の画素数の上限 |
| `MAX_DECODE_BYTES` | `536870912`（512 MiB） | デコード時のメモリの上限 |
| `MAX_CONCURRENT_JOBS` | `2` | 同時に変換する数 |
| `MAX_QUEUED_JOBS` | `20` | アップロード中と待機中の合計の上限 |
| `MAX_JOBS_PER_CLIENT` | `10` | 1端末（IPアドレス）が同時に持てる未完了のジョブ数 |
| `MAX_STORAGE_BYTES` | `5368709120`（5 GiB） | 一時ファイルの合計の上限 |
| `RESULT_TTL_SECONDS` | `1800`（30分） | 結果の保持時間 |
| `TEMP_DIR` | OSの一時ディレクトリ | 一時ファイルの置き場所。この下に`image-converter`を作る |

メモリは、48MP（4,800万画素）のAVIF出力で1枚あたり約2.6 GBを使います。メモリの少ない環境では`MAX_CONCURRENT_JOBS=1`にしてください。

数値が正しくないときや、同じ`TEMP_DIR`を別のサーバーが使っているときは、理由を表示して起動を中止します。

LAN内の別端末からアクセスするときは、ブラウザが使うサーバーのIPアドレスまたは名前を追加します。たとえば`ALLOWED_HOSTS=localhost,127.0.0.1,192.168.1.20,imageserver.local`です。ファイアウォールも信頼できるLANからの接続に制限してください。

## 確認

Rust:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
```

フロントエンド:

```sh
cd frontend
npm run lint
npm run typecheck
npm test
npm run build
```

ブラウザテスト（`npm run build`の後に実行。サーバーは自動で起動します）:

```sh
cd frontend
npx playwright install chromium   # 初回だけ
npm run e2e
```

CIはUbuntuとmacOSで上記のチェックを行い、起動したサーバーの`/api/health`と`/`の確認、ブラウザテストも行います。
