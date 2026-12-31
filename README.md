# 画像変換

LAN内で使う、画像をできるだけ劣化させずに別形式へ変換するWebアプリです。サーバーはRustとaxum、画面はReactとTypeScriptで構成します。

## 現在の状態

**ブラウザから画像を変換できます**（M4まで実装済み）。

- 入力: PNG、JPEG、WebP、AVIF、TIFF、HEIC
- 出力: JPEG（非可逆）、PNG（可逆）、WebP・AVIF・JXL（可逆・非可逆）
- JPEGをJXL（可逆）にすると、元のJPEGへ完全に戻せる形で小さくなります。
- 必ず劣化するため、JPEGからJPEGへは変換できません。

変換結果はサーバーに一時保存し、完了から30分後、またはサーバーの終了時に削除します。

## 使い始める

1. 下の「準備」を済ませ、配布物を作ります。画面を内蔵した1つの実行ファイルなので、動かすだけならRustもNode.jsもいりません。

   ```sh
   scripts/package.sh
   ```

   `dist/image-converter-<版>-<OS>-<CPU>.tar.gz`ができます。初回は数分かかります。同じ種類のCPUで、OSの版が同じか新しいマシンへ持っていけます。

2. 展開して起動します。

   ```sh
   tar xzf image-converter-*.tar.gz
   cd image-converter-*/
   ./image-converter
   ```

3. ブラウザで <http://localhost:3000> を開きます。終了は`Ctrl+C`です。

LAN内の別端末から開くときは、ブラウザに入力するIPアドレスや名前を指定して起動します。

```sh
ALLOWED_HOSTS=192.168.1.20 ./image-converter
```

配布物には、使っているライブラリのライセンス文（`THIRD_PARTY_LICENSES.txt`と`RUST_LIBRARY_LICENSES.html`）が入っています。このリポジトリ自体のライセンスは未設定です。HEICの読み込みに関わるHEVCには特許があるため、第三者へ配る前に専門家へ確認してください。

## Ubuntuで常駐させる

配布物を展開した場所で実行します。OSの起動時に自動で立ち上がり、異常終了したときは再起動します。

```sh
sudo ./install.sh
```

| したいこと | 操作 |
|---|---|
| 設定を変える | `/etc/image-converter.env`を編集し、`sudo systemctl restart image-converter` |
| 状態を見る | `systemctl status image-converter` |
| ログを見る | `journalctl -u image-converter` |
| 更新する | 新しい配布物で`sudo ./install.sh`（設定は残ります） |
| 削除する | `sudo ./uninstall.sh`（設定も消すなら`--purge`を付けます） |

LAN内の別端末から使うには、次の2つが必要です。

1. `/etc/image-converter.env`の`ALLOWED_HOSTS`に、ブラウザに入力するIPアドレスや名前を書いて再起動します。
2. `ufw`を使っている場合は、LANからの接続を許可します。アドレス範囲は環境に合わせてください。

   ```sh
   sudo ufw allow from 192.168.1.0/24 to any port 3000 proto tcp
   ```

サービスは専用の一時的なユーザーで動き、書き込めるのは`/var/cache/image-converter`だけです。通信できる相手も、プライベートアドレスに限っています。メモリはOS全体の80%までで、超えると再起動し、変換中の画像と結果は失われます。

## WSL2で使う

1. リポジトリは`/mnt/c`ではなくLinux側（`~/`の下など）に置きます。
2. 手順はUbuntuと同じです。Windows側のブラウザから <http://localhost:3000> で開けます。
3. 常駐させるにはsystemdが必要です。`install.sh`が「systemdが動いていません」と表示したら、`/etc/wsl.conf`に次を書き、PowerShellで`wsl --shutdown`を実行してから開き直します。

   ```ini
   [boot]
   systemd=true
   ```

4. LAN内の別端末から使うには、Windows側の設定も必要です。Windows 11 22H2以降なら、`%UserProfile%\.wslconfig`に次を書いて`wsl --shutdown`を実行し、Windowsのファイアウォール（Hyper-V）で3000番の受信を許可します。

   ```ini
   [wsl2]
   networkingMode=mirrored
   ```

WSL2はWindowsを再起動しても自動では立ち上がりません。常時使うサーバーにはUbuntuを勧めます。**WSL2の手順は、まだ実機で確認していません。**

## 準備

配布物を作るときと、開発するときに必要です。

Rustはrustupで導入してください。使用するバージョンは`rust-toolchain.toml`に固定しています。

- macOS: Xcode Command Line Tools、`brew install cmake nasm node`
- Ubuntu: `sudo apt install build-essential cmake nasm pkg-config`、Node.js 26
- WSL2: Ubuntuと同じです。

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

## 一部の形式を外す

AVIFとJXLのライブラリ（C/C++）が不要なら、次のように外せます。CMakeもいりません。片方だけ使うときは`--features avif`か`--features jxl`を足します。

```sh
(cd frontend && npm ci && npm run build)
cargo build -p server --release --no-default-features
./target/release/server
```

画面は`frontend/dist`からバイナリに埋め込まれるため、先にビルドします。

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
