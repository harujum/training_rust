# 画像変換

LAN内で使う、画像をできるだけ劣化させずに別形式へ変換するWebアプリです。サーバーはRustとaxum、画面はReactとTypeScriptで構成します。

## 現在の状態

**M1 codec を実装済み**です。Rust の codec に JPEG・PNG・WebP 出力、PNG/JPEG/WebP/TIFF/HEIC 入力と往復検証を実装しています。画面からのアップロードとジョブAPIはM2で実装するため、現在はまだ画面から変換できません。AVIF と JXL は M3 対象です。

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

## 環境変数

| 変数 | 既定値 | 説明 |
|---|---|---|
| `BIND_ADDR` | `0.0.0.0:3000` | 待ち受けアドレス |
| `ALLOWED_HOSTS` | `localhost,127.0.0.1` | カンマ区切りの許可ホスト名。localhostと127.0.0.1は常に許可 |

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

CIはUbuntuとmacOSで上記のチェックを行い、起動したサーバーの`/api/health`と`/`も確認します。
