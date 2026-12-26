# 02 アーキテクチャ

## 全体像

```mermaid
flowchart LR
  JQ[J-Quants API V2] --> C[kabu-jquants<br/>取得・制限・再試行]
  C --> S[(SQLite)]
  S --> M[kabu-core<br/>指標計算・絞り込み]
  M --> S
  S --> U[kabu-app<br/>ユースケース]
  M --> U
  CAT[catalog/metrics.toml] --> M
  CAT --> U
  U --> CLI[CLI: 人・スクリプト]
  U --> MCP[MCP: AI]
```

処理は2段階に分ける。

1. **バッチ**（`kabu sync`）: 取得 → 保存 → 指標計算 → 保存。書き込むのはここだけ。
2. **参照**（`kabu screen`、`kabu mcp` など）: 計算済みの値を読むだけ。外部 API は呼ばない。

参照側が外部 API を呼ばないので、AI が何度問い合わせてもレート制限を消費しない。

## クレート構成

```text
training_rust/
├── AGENTS.md  CLAUDE.md
├── catalog/metrics.toml     指標の定義（唯一の情報源）
├── screens/*.toml           保存した条件（市場データは含めない）
├── crates/
│   ├── kabu-core/           型、株価調整、指標計算、条件の評価。I/O なし
│   ├── kabu-store/          SQLite の読み書き、マイグレーション
│   ├── kabu-jquants/        J-Quants クライアント、応答の変換
│   └── kabu-app/            ユースケース、CLI、MCP。実行ファイル `kabu`
└── docs/
```

依存の向きは `app → {store, jquants} → core` のみ。`core` に I/O が無いので、計算の正しさを DB やネットワーク抜きでテストできる。

## 使用するクレート

2026-12-26 時点の最新安定版。実装開始時に見直す。

| 用途 | クレート | 補足 |
|---|---|---|
| 非同期、HTTP | tokio 1.55、reqwest 0.13 | |
| DB | rusqlite 0.44（`bundled`、`jiff`） | SQLite を同梱するため導入作業が不要 |
| マイグレーション | rusqlite_migration 2.9 | |
| 日付 | jiff 1.1 | chrono は保守終了の勧告（RUSTSEC-2026-0543）があるため使わない |
| レート制限 | governor 0.10 | |
| CLI | clap 4.6 | |
| MCP | rmcp 3.17（既定機能を無効化） | 公式 SDK |
| スキーマ生成 | schemars 1.2 | MCP の入出力と CLI で共用 |
| 秘密情報 | secrecy 0.10 | ログへの誤出力を防ぐ |
| テスト | wiremock 0.6、insta 1.49 | |

rmcp は次の構成で、構造化出力と読み取り専用の印を付けたツールが stdio で動き、chrono が依存に入らないことを試作で確認した。

```toml
rmcp = { version = "3.17", default-features = false, features = ["base64", "macros", "server", "transport-io"] }
```

## CLI

| コマンド | 役割 |
|---|---|
| `kabu init` | 設定ファイルと DB を作る |
| `kabu sync [--dataset NAME] [--from DATE]` | 取得と指標計算。通常は引数なしで差分のみ |
| `kabu status` | データの基準日、欠け、使えないデータを表示 |
| `kabu screen (--preset NAME \| --file PATH) [--as-of DATE]` | スクリーニング |
| `kabu explain CODE --preset NAME` | その銘柄が条件に合う・合わない理由 |
| `kabu show CODE...` | 銘柄の要約。複数指定で比較 |
| `kabu metrics list \| describe ID \| build --date DATE` | 指標の説明、過去日の計算 |
| `kabu schema screen` | 条件の JSON Schema を出力 |
| `kabu mcp` | MCP サーバーを stdio で起動 |
| `kabu data purge --source jquants [--before DATE]` | 取得データと派生データの削除 |

- 参照系は `--format table|json|csv|md` に対応する。`json` は MCP と同じ構造を返す。
- 結果は標準出力、進捗とログは標準エラーに出す。`kabu mcp` では標準出力を通信に使うため、この区別は必須。
- 終了コード: 0 成功、1 実行時エラー、2 入力の誤り、3 データ不足または未同期。

## 設定

優先順位は、コマンド引数 → 環境変数 → `config.toml`。ファイルは OS 標準の設定ディレクトリに置く。

```toml
[jquants]
plan = "free"            # free | light | standard | premium
# API キーはここに書かず、環境変数 JQUANTS_API_KEY で渡す

[storage]
path = ""                # 空なら OS 標準のデータディレクトリ

[ai]
external_llm_ack = false # 03 の利用条件を確認したら true。false の間 `kabu mcp` は起動しない
```

## エラー処理

| 種類 | 例 | 動作 |
|---|---|---|
| 一時的 | 429、5xx、タイムアウト | 待ってから最大5回再試行。`Retry-After` があれば従う |
| 契約 | 403、プラン対象外 | 再試行せず「利用不可」と記録し、他の取得を続ける |
| 仕様変更 | 必須項目の欠落、型の不一致 | そのデータの取り込みを中止し、保存済みデータを守る |
| 入力 | 未知の指標、不正な条件 | 近い候補と直し方を添えて返す |

ライブラリ側は型付きのエラーを返し、表示方法は CLI と MCP がそれぞれ決める。
