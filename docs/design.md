# 設計書: 画像エンコードWebアプリ

状態: ドラフト（2026-12-30）。技術的な根拠は[feasibility.md](feasibility.md)を参照。

## 1. 目的と範囲

ブラウザから画像をアップロードし、画質の劣化を極力抑えて別形式へ変換し、ダウンロードできるアプリを作る。

**対象**

- 入力: PNG、JPEG、WebP、AVIF、TIFF、HEIC（静止画のみ）
- 出力: JPEG（デフォルト）、PNG、WebP、AVIF、JXL（可逆・非可逆選択式）

| 出力 | 可逆 | 非可逆 |
|---|---|---|
| JPEG | - | 可（デフォルト）。JPEG入力からは不可 |
| PNG | 可 | - |
| WebP、AVIF、JXL | 可（形式を選んだときの初期値） | 可 |

- 環境: macOS、Ubuntu、WSL2
- 利用形態: サーバーで起動し、LAN内で使う

**対象外（初期版）**

- リサイズなどの編集、アニメーション、CMYK画像
- JPEGからJPEGへの変換（再圧縮で必ず劣化するため）
- ユーザー認証、インターネット公開、変換履歴の永続化

## 2. 「可逆圧縮時無劣化」の定義

可逆モードでは、次を満たすことを無劣化とする。非可逆モードは§2.1に従う。

1. 出力をデコードした画素が、入力をデコードした画素と**全チャンネルで完全に一致**する。透明画素のRGBも含む。
2. ビット深度を下げない。
3. ICCプロファイルを保持する。

基準は「入力をデコードした画素」であり、JPEGの作成時に失われた情報は復元できない。JPEG→JXLの再圧縮だけは、元のJPEGファイルをバイト単位で復元できることを基準とする。

条件を満たせない組み合わせは、**暗黙に変換せずエラーにする**。

| 入力 | PNG | WebP | AVIF | JXL |
|---|---|---|---|---|
| 8bit | 可 | 可 | 可 | 可 |
| 10/12bit（AVIF入力） | 可（16bitで格納） | エラー | 可（元の深度のまま） | 可（16bitで格納） |
| 16bit | 可 | エラー | エラー | 可 |
| 一辺が16383px超 | 可 | エラー | 65,536pxまで可 | 可 |
| JPEG | 可（サイズ増の警告） | 可（同左） | 可（同左） | 可（再圧縮） |

10/12bitの値は、内部では16bitへ引き伸ばして扱う。四捨五入で正確に元へ戻せるので、劣化はない。

JPEG→JXLの再圧縮は、復元したファイルが元と一致することを確認してから返す。一致しない場合や、libjxlが扱えないJPEGの場合は、画素をJXLで可逆圧縮し、他の形式と同じくサイズ増を警告する。

HEICは、デコーダがRGBに変換した結果を「入力をデコードした画素」とする。10bitのHEICは変換時に16bitへ拡大されるため、16bitとして扱う。HDRゲインマップと深度情報は引き継がない。

### 2.1 非可逆モード

画素の一致は保証しない。代わりに次を守る。

- 画質は1〜100で指定し、初期値は95とする。
- JPEGとAVIFは色情報を間引かない（YUV 4:4:4）。WebPの非可逆は形式の仕様で4:2:0になる。
- ICCとEXIFの扱いは可逆モードと同じ。
- 失われるものは黙って捨てず、下表のとおり扱う。

| 状況 | 扱い |
|---|---|
| 10bit以上 → JPEG / WebP | 8bitに変換し、警告 `BIT_DEPTH_REDUCED` を返す |
| 16bit → AVIF | 10bitに変換し、同じ警告を返す（12bitは表示できる環境が少ないため）。10/12bitの入力は元の深度を保つ |
| 透明部分のある画像 → JPEG | 背景色の指定がなければエラー。画面では背景色（初期値は白）を選んでもらう |
| 背景色と入力画像のICCが異なる色空間 | 背景色はsRGB値として合成する。背景色を入力ICCへ色変換しない |
| アルファはあるが全画素が不透明 → JPEG | アルファを外して変換 |
| JPEG → JPEG | エラー `JPEG_TO_JPEG_NOT_ALLOWED` |
| 上記以外で、JPEG / HEICなど非可逆の入力 → 非可逆の出力 | 変換し、警告 `GENERATION_LOSS`（再圧縮による劣化）を返す |
| 一辺が形式の上限を超える（JPEG 65,500px、WebP 16,383px、AVIF 65,536px） | エラー |

### メタデータ

- ICCは常に保持する。色の見え方が変わるため、削除の選択肢は設けない。XMP、解像度情報（PNGのpHYs、JPEGのDPI）、テキストチャンクなど、ICCとEXIF以外のメタデータは引き継がない。EXIF内サムネイルの向きは画素の回転に合わせて変更しない。
- EXIFは既定で保持し、位置情報などを消したい場合のために削除を選べる。
- HEICは、デコーダがファイル側の回転情報を適用済みの画素を返す。二重に回転しないよう、EXIFの回転情報は適用せず、タグだけ「回転なし」に直す。
- PNGの`cICP`チャンクは、ICC（`iCCP`）がなく`primaries`がBT.709(1)でも未指定(2)でもない場合、または`transfer`がPQ(16)/HLG(18)の場合にエラー（`UNSUPPORTED_INPUT`）とする。`cICP`がsRGB相当（primaries=1, transfer=13, matrix=0, full_range=1）であれば警告を出さない。それ以外の`cICP`がある場合、または`cICP`/`sRGB`/`iCCP`がなく`gAMA`または`cHRM`がある場合、色情報の一部が出力に引き継がれないため `COLOR_METADATA_DROPPED` を警告する（可逆モードも含む）。
- それ以外の形式のEXIF回転情報は、画素を90度単位で並べ替えて反映し、タグを「回転なし」に直す。並べ替えなので劣化はない。検証時は回転後の画素を基準とする。JPEG→JXLの可逆再圧縮では元ファイルを変えないため、この処理をしない（向きはJXLの情報としても記録され、表示時に反映される）。
- JPEG→JXLの可逆でEXIF削除を選んだ場合は、再圧縮せず、画素をJXLで可逆圧縮する。再圧縮すると、元のJPEGを復元するデータの中にEXIFが残るためである。サイズは増えやすい。
- 再圧縮したJXLには、XMPなどを含む元のJPEGの内容がすべて残る。
- AVIFは、ファイル側の切り抜き（`clap`）、回転（`irot`）、反転（`imir`）をこの順に1回だけ適用する。HEICと同じく、EXIFの回転情報は適用せず、タグだけ直す。
- ICCのないAVIFの色情報（CICP）は、PNGの`cICP`と同じ基準で判定する。アニメーション、乗算済みアルファ、正方形でない画素のAVIFは`UNSUPPORTED_INPUT`とする。
- 非可逆のJXLでは、libjxlがICCを近い色空間の記述に置き換えることがある。元のICCをそのまま残す設定にする。

## 3. 構成

```
LAN内のブラウザ (React)
   │  HTTP / JSON・バイナリ
   ▼
axumサーバー ── 静的ファイル配信（フロントエンドをバイナリに内蔵）
   │
   ├─ ジョブ管理（メモリ上の状態 + 一時ディレクトリ）
   │
   ▼
変換処理（ブロッキング用スレッド、同時実行数を制限）
   デコード → 条件確認 → エンコード → 検証 → 保存
```

| 層 | 技術 | 理由 |
|---|---|---|
| サーバー | Rust、axum、tokio | 要件。非同期I/Oと重い変換処理を分離しやすい |
| フロントエンド | React 19、TypeScript、Vite | 利用者と情報が多く、長期保守しやすい |
| 配布 | `rust-embed`で1バイナリ化 | 実行時にNode.jsが不要になり、3環境で同じ手順になる |

変換はすべてサーバーで行う。データベースは使わない。

### ディレクトリ

```
Cargo.toml              ワークスペース
rust-toolchain.toml     Rustのバージョン固定
crates/
  codec/                変換と検証。HTTPに依存しない
  jxl/                  libjxlの自作FFIと安全なラッパー
  server/               axum、ジョブ管理、設定
frontend/               React + Vite
docs/
```

`codec`を独立させるのは、無劣化の保証をHTTPなしで単体テストするためである。

## 4. 変換処理

```rust
pub enum Mode {
    Lossless,
    Lossy { quality: Quality }, // 1..=100
}

pub trait Encoder {
    /// 指定の条件で変換できなければエラー、情報が失われるなら警告を返す
    fn check(&self, image: &SourceImage, options: &EncodeOptions) -> Result<Vec<Warning>, Unsupported>;
    /// optionsはMode、Effort、背景色を持つ
    fn encode(&self, image: &SourceImage, options: &EncodeOptions) -> Result<Vec<u8>, EncodeError>;
    /// 検証用に自分の出力をデコードする
    fn decode(&self, bytes: &[u8]) -> Result<PixelBuffer, DecodeError>;
}
```

1. 拡張子ではなく先頭バイトで形式を判定する。
2. 寸法とメモリの上限をかけてデコードする。
3. `check`で、指定のモードで変換できるか確認する。
4. エンコードする。
5. 出力をデコードして検証する。
   - 可逆: 寸法・ビット深度・画素・ICCが元と一致すること
   - 非可逆: 正常にデコードでき、寸法・ICCが元と一致すること
6. 検証に通った場合だけ結果を保存する。通らなければ`VERIFICATION_FAILED`とし、**ファイルは返さない**。

検証はどちらのモードでも省略できない仕様とする。処理時間とメモリは増えるが、可逆モードの保証と壊れたファイルの検出を優先する。

入力のデコーダ:

| 入力 | デコーダ |
|---|---|
| PNG、JPEG、WebP、TIFF | `image`（Rust製） |
| HEIC | `heic-decoder`（Rust製）。デコード前に`probe`で寸法を確認する |
| AVIF | libavif + aom（C製）。画素を展開する前に寸法とメモリを確認し、AV1データ側の寸法にもlibavifで上限をかける |

可逆モードの必須設定:

| 形式 | 設定 |
|---|---|
| PNG | `oxipng`。透明画素を書き換える`optimize_alpha`は無効 |
| WebP | `lossless=1`、`exact=1` |
| AVIF | aom、YUV 4:4:4、identity行列、full range、color/alphaともquality 100 |
| JXL | lossless、`uses_original_profile`。JPEG入力ではJPEG再構成データを保存 |

非可逆モードの設定:

| 形式 | 設定 |
|---|---|
| JPEG | `mozjpeg`、4:4:4、プログレッシブ |
| WebP | libwebp、`lossless=0` |
| AVIF | aom、4:4:4、BT.601行列、full range。アルファは可逆 |
| JXL | 画質をlibjxlの関数でdistanceに換算。解像度を下げる処理は無効。アルファは可逆 |

ユーザーは形式、モード、画質（非可逆のみ）、圧縮の手間（`fast` / `balanced` / `max`）を選べる。非可逆のJXLの`max`は、libjxlのeffort 7までとする。それより上は1画素あたり約250バイトのメモリを使い、実測ではファイルも小さくならなかった。画質の数値は形式ごとに意味が異なり、同じ値でも同じ見た目にはならない。

`mozjpeg`と`turbojpeg`は同じ関数名のCライブラリを含み、同時にリンクすると片方しか使われないため、併用しない。

## 5. API

変換が長引いてもHTTP接続を保持せずに済むよう、ジョブ方式とする。

| メソッド | パス | 内容 |
|---|---|---|
| `POST` | `/api/jobs` | multipartで下表の項目を送る。`202`とジョブIDを返す |
| `GET` | `/api/jobs/{id}` | 状態と結果の情報 |
| `GET` | `/api/jobs/{id}/result` | 変換後のファイル |
| `DELETE` | `/api/jobs/{id}` | 待機中なら取り消し、完了後ならファイルを削除。変換中は中断できないため、ジョブをすぐに消し、結果は変換の終了時に破棄する（枠は終了まで占有する） |
| `GET` | `/api/formats` | 利用できる出力形式と制約 |
| `GET` | `/api/health` | 稼働確認 |

| 項目 | 値 | 省略時 |
|---|---|---|
| `file` | 画像 | 必須 |
| `format` | `jpeg` / `png` / `webp` / `avif` / `jxl` | `jpeg` |
| `mode` | `lossless` / `lossy` | `jpeg`は`lossy`、ほかは`lossless` |
| `quality` | 1〜100。`lossy`のみ | 95 |
| `effort` | `fast` / `balanced` / `max` | `balanced` |
| `background` | `#RRGGBB`。`jpeg`のみ | なし |
| `strip_exif` | `true` / `false` | `false` |

`jpeg`と`lossless`、`png`と`lossy`のように成り立たない組み合わせは`INVALID_OPTIONS`とする。未知の項目、重複した項目、`lossless`での`quality`、`jpeg`以外での`background`も同じ扱いにする。項目の順序は問わない。

JPEGを入力する場合、`format`を省略すると`jpeg`になりエラーとなるため、別の形式を明示する。入力がJPEGかどうかは拡張子ではなく先頭バイトで判定し、ジョブを作る前に拒否する。

```json
{
  "id": "0b9c…",
  "status": "succeeded",
  "input":  { "format": "png", "width": 1024, "height": 768, "bit_depth": 8, "bytes": 1209898 },
  "output": { "format": "webp", "mode": "lossless", "quality": null, "bytes": 486788, "filename": "photo.webp" },
  "verification": "pixel_exact",
  "warnings": [],
  "error": null
}
```

- `status`: `queued` / `running` / `succeeded` / `failed`
- `input`の寸法とビット深度、`output`、`verification`は、成功するまで`null`。`error`は失敗時だけ`{ "code", "message" }`になる
- `verification`: `pixel_exact` / `jpeg_reconstructible` / `decodable`（非可逆。画素の一致は保証しない）

エラーは`{ "error": { "code": "...", "message": "..." } }`に統一する。

| 発生時点 | コード | HTTP |
|---|---|---|
| 受付時 | `INVALID_OPTIONS` | 400 |
| 受付時 | `UPLOAD_TIMEOUT`（30秒間データが届かない） | 408 |
| 受付時 | `FILE_TOO_LARGE` | 413 |
| 受付時 | `UNSUPPORTED_INPUT` | 415 |
| 受付時 | `JPEG_TO_JPEG_NOT_ALLOWED` | 422 |
| 受付時 | `TOO_MANY_JOBS`（1端末あたりの上限） | 429 |
| 受付時 | `QUEUE_FULL`、`STORAGE_FULL`、`SHUTTING_DOWN` | 503 |
| 取得・削除時 | `JOB_NOT_FOUND`（期限切れを含む） | 404 |
| 結果の取得時 | `RESULT_NOT_READY` | 409 |
| すべて | `INTERNAL_ERROR` | 500 |
| 変換中 | `DIMENSIONS_TOO_LARGE`、`LOSSLESS_NOT_POSSIBLE`、`BACKGROUND_REQUIRED`、`DECODE_FAILED`、`ENCODE_FAILED`、`VERIFICATION_FAILED`、`STORAGE_FULL` | ジョブの`failed`として返す |

## 6. 画面

1画面で完結させる。

1. ドラッグ&ドロップまたはファイル選択（複数可。1ファイル = 1ジョブ）
2. 出力形式、モード、画質、圧縮の手間、EXIF削除を選択。初期状態はJPEG・画質95
3. 一覧に状態、変換前後のサイズ、増減率、可逆なら「無劣化を確認済み」、非可逆なら「非可逆（画質95）」のように表示
4. 個別にダウンロード

- 出力がJPEGのときにJPEGファイルを追加したら、そのファイルは変換せず、理由を示して別の形式を選んでもらう。同時に追加した他のファイルは変換できる。元のサイズより小さくしたい場合の候補としてJXLを案内する。
- JPEGからJXL以外の可逆形式を選ぶと、サイズが増えやすいことを事前に知らせる。JXLでもEXIFを削除するときは知らせる。
- JXLを選んだときは、表示できるブラウザやアプリが限られることを知らせる。
- 警告（再圧縮による劣化、8bit化など）は一覧に文章で表示する。
- LAN内ではHTTPで開くため、HTTPSか`localhost`でしか使えないブラウザ機能（クリップボードAPI、`crypto.randomUUID`など）に依存しない。
- 出力がブラウザで表示できない形式でも、ダウンロードはできるようにする。
- 状態は1秒間隔で取得する。
- 送信は同時に2件まで。1端末の上限を超える分は「順番待ち」とし、枠が空いたら自動で送る。`TOO_MANY_JOBS`と`QUEUE_FULL`は失敗にせず、間隔を空けて送り直す。
- キーボードだけで操作でき、状態を色だけに頼らず文字でも示す。

## 7. 制限と安全性

初期値。環境変数で変更できるようにする。

| 項目 | 初期値 |
|---|---|
| 待ち受けアドレス | `0.0.0.0:3000`（開発時は`127.0.0.1:3000`） |
| 許可するホスト名 | `localhost`と`127.0.0.1`。LANで使うIPアドレスや名前は`ALLOWED_HOSTS`で追加 |
| アップロード | 1ファイル100 MiB |
| 画素数 | 5,000万画素 |
| デコード時のメモリ確保 | 512 MiB |
| 同時変換数 | 2 |
| 待機ジョブ数 | 全体で20、1端末（IPアドレス）あたり10 |
| 一時ファイルの合計 | 5 GiB |
| 結果の保持 | 完了から30分 |

- 16bit RGBAの5,000万画素は1枚で約400 MBになる。検証時は元と復元後の2枚を持つため、2並列では最大約1.6 GBに加えてエンコーダの作業領域が必要になる。
- 実測で最も多かったのはAVIF出力で、48MPの1枚に約2.6 GBを使った（JXLは約0.8 GB、JPEG→JXLは約1.3 GB）。既定の2並列では約5 GBを見込む。メモリの少ない環境では`MAX_CONCURRENT_JOBS=1`にする。
- 保存先のファイル名はサーバーが生成し、元のファイル名はパスに使わない。ダウンロード名はエスケープする。
- 外部サイトから操作されないよう、`Host`が許可済みで、`Origin`が自分自身であることを確認する。CORSは許可しない。
- ジョブIDは推測できない乱数（UUID v4）とし、ジョブの一覧APIは設けない。他の利用者の画像を見つけられないようにするためである。
- 結果は`X-Content-Type-Options: nosniff`付きの添付ファイルとして返す。
- 終了時と起動時に、アプリ専用の一時ディレクトリ内の残存ファイルを削除する。対象は、`TEMP_DIR`の下の`image-converter`にある、アプリが命名した通常ファイルだけとする。
- 専用ディレクトリはファイルロックで占有し、同じ場所を使う2つ目のサーバーは起動しない。
- 枠は本文を読む前に確保する。待機数にはアップロード中を含め、1端末の数にはアップロード中・待機中・変換中を含める。端末は接続元IPアドレスで識別し、`X-Forwarded-For`は使わない。
- 受付を断るときも、送信中の本文は最大30秒まで読み捨ててから応答する。途中で接続を切ると、ブラウザに理由が届かないためである。
- 終了の信号を受けたら新しい受付を止め、残った接続は約8秒で打ち切る。変換中のジョブは待たない。
- ログに画像の内容、EXIF、元のファイル名を出さない。

**LAN利用の前提**

- 認証がないため、LANに接続した人は誰でも使える。通信はHTTPで暗号化されず、同じLAN内で盗聴される可能性がある。信頼できるLANだけで使うことを前提とする（決定事項）。
- ルーターのポート開放やトンネルでインターネットに公開しない。公開する場合は認証とTLSを別途設計する。
- サーバーのファイアウォールで、LANのアドレス範囲からの接続だけを許可する。

## 8. 動作環境

| 環境 | 準備 |
|---|---|
| macOS | Xcode Command Line Tools、`brew install cmake nasm node` |
| Ubuntu / WSL2 | `apt install build-essential cmake nasm pkg-config`、Node.js 26 LTS |
| 共通 | rustupでRustを導入（版は`rust-toolchain.toml`で固定） |

- WSL2では、リポジトリを`/mnt/c`ではなくLinux側に置く（ファイルI/Oが遅いため）。Windows側のブラウザから`localhost:3000`で開く。
- WSL2で動かしたサーバーは、標準（NAT）ではLAN内の他の端末から接続できない。Windows 11 22H2以降なら`.wslconfig`で`networkingMode=mirrored`にし、Hyper-Vファイアウォールで3000番を許可する。それ以外は`netsh interface portproxy`で転送する。転送時は全端末が同じIPアドレスに見える場合があり、1端末あたりの上限を調整する。
- 常時稼働するサーバーにはUbuntuを推奨する。WSL2はWindowsの再起動後に自動で立ち上がらないなど、手間が増える。
- Ubuntuの手順は、CIで配布物を実際に導入して確認する。WSL2は実機での確認が必要。

### 配布と常駐

- `scripts/package.sh`が、画面を内蔵した実行ファイル、README、第三者ライセンスを1つの`tar.gz`にまとめる。Linux版には、systemdのユニットと導入・削除用のスクリプトも入れる。
- 自分のサーバーへ入れるためのもので、一般公開はしない。公開する前に、リポジトリのライセンスを決め、HEVCの特許を確認する（§11）。
- 配布物はOSとCPUごとに作る。Linuxでは、ビルドした環境よりglibcが古いOSでは動かない。
- サービスは`DynamicUser`で動かし、権限をすべて外す。書き込み先は`/var/cache/image-converter`だけ。通信相手はプライベートアドレスに限る（ファイアウォールとの二重の備え）。
- メモリはOS全体の80%を上限とする。超えるとサービスだけが止まり、自動で再起動する。待機中のジョブと結果は失われる。
- 設定の誤りで起動できないときは、5回で再試行をやめる。

## 9. テスト

| 種類 | 内容 |
|---|---|
| 往復テスト（可逆） | 可逆対応の全形式 × 対応ビット深度 × グレー/RGB/RGBAで画素の完全一致を確認 |
| 非可逆 | 画質95でPSNRが基準値以上、寸法とICCの保持、警告、背景色の適用。基準値はM1で実画像から決める |
| 入力形式 | HEIC（8/10bit、回転、アルファ）とAVIFを、基準となる別のデコーダの結果と許容誤差内で比較 |
| 境界条件 | 透明画素に色がある画像、1×1、奇数寸法、ICC付き、EXIF回転8種、上限寸法 |
| プロパティテスト | `proptest`でランダム画素の往復を確認 |
| 失敗の検出 | わざと画素を変えた出力を検証が拒否すること |
| 不正入力 | 破損ファイル、拡張子の偽装、巨大な寸法を宣言した画像 |
| API | 正常系、成り立たない設定の組み合わせ、JPEG→JPEGの拒否（拡張子を偽装した場合と`format`省略時を含む）、各エラー、上限、期限切れ、不正な`Host` / `Origin` |
| E2E | Playwrightでアップロードからダウンロードまで |

CIはUbuntu (x86_64) とmacOS (arm64) で実行する。WSL2はUbuntuのCIで代替し、リリース前に実機で1回確認する。

## 10. 進め方

| 段階 | 内容 | 完了条件 |
|---|---|---|
| M0 | ワークスペース、CI、最小のサーバーと画面 | macOSとUbuntuのCIが通り、WSL2で起動する |
| M1 | `codec`にJPEG・PNG・WebP出力、AVIF以外の入力、検証処理 | 往復・非可逆・HEIC入力のテストが通る |
| M2 | ジョブAPIと画面 | LAN内の別端末から変換でき、E2Eが通る。**ここで実用可能** |
| M3 | AVIFの入出力とJXL出力 | 往復テストとJPEG復元テストが両OSで通る |
| M4 | 1バイナリ配布、Ubuntuでの常駐（systemd）、README整備 | 3環境で手順どおりに動く |

JPEG、PNG、WebPを先に作るのは、CMakeが不要でビルドが軽く、早く使える状態になるためである。AVIFとJXLはCargo feature（`avif`、`jxl`。既定で有効）で切り替えられる。無効にした形式は`/api/formats`に出ず、画面にも表示されない。

## 11. 決定事項

| 項目 | 決定 | 理由・補足 |
|---|---|---|
| JPEG→JPEG | 変換できないようにする | 再圧縮で必ず劣化するため |
| 利用形態 | 信頼できるLAN内のサーバーで利用し、認証とTLSは設けない | 前提が変わる場合は設計を見直す |
| JXLのライセンス | GPLを避け、BSDのlibjxlを`jpegxl-src`でビルドして自作FFIで呼ぶ | `jpegxl-rs`と`jpegxl-sys`はGPLのため使わない |
| HEIC入力 | 対応する | HEICが使うHEVCには特許プールがある。配布や商用化の前に専門家へ確認する |
