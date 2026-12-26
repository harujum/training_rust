# 06 AI インターフェース

AI が関わる場面は2つある。

| 場面 | 仕組み |
|---|---|
| **アプリを使う AI**（分析を頼む） | MCP サーバー、JSON 出力の CLI |
| **アプリを作る AI**（開発を頼む） | [AGENTS.md](../../AGENTS.md)、分割した設計書 |

## 設計方針

| AI が起こしやすい問題 | 対策 |
|---|---|
| 指標の意味や単位を推測する | カタログを検索できるツール。単位を ID に含める |
| 古いデータを最新と思い込む | 全応答に基準日と遅れを入れる |
| 欠損を0や良い値と解釈する | `null` と理由コードを返す |
| 大量のデータで文脈があふれる | 要約を既定とし、件数と大きさに上限を設ける |
| 計算を間違える | 計算はアプリ側で済ませ、AI には結果を渡す |
| 根拠のない説明をする | 判定に使った値、件数の推移、`run_id` を返す |
| 入力を間違えて止まる | エラーに候補と修正例を付ける |

## MCP サーバー

`kabu mcp` を AI クライアントが子プロセスとして起動し、stdio で通信する。ポートは開かない。

```json
{ "mcpServers": { "kabu": { "command": "kabu", "args": ["mcp"] } } }
```

### ツール

数を絞り、すべてに読み取り専用の印と出力スキーマを付ける。

| ツール | 使う場面 | 主な入力 |
|---|---|---|
| `get_data_status` | 最初に、データの基準日と使えない項目を確認する | なし |
| `search_tickers` | 会社名やコードから銘柄を特定する | `query`, `limit` |
| `describe_metrics` | 指標の意味、単位、計算式を調べる | `query` または `ids` |
| `screen_stocks` | 条件に合う銘柄を探す | [05](05-metrics-and-screening.md) の条件、または `preset` |
| `explain_screen` | ある銘柄が条件に合う・合わない理由を調べる | `code`, 条件 |
| `get_stock_snapshot` | 1〜10銘柄の指標を並べて比べる | `codes`, `as_of`, `categories` |
| `get_price_history` | 値動きを見る | `code`, `from`, `to`, `interval`（既定は週足） |
| `get_financials` | 業績と予想の推移を見る | `code`, `periods`（既定8） |

ツールの説明文には「いつ使うか」と「代わりに何を使うか」を書く。例えば `screen_stocks` には「指標 ID が不明なら、先に `describe_metrics` を呼ぶ」と記す。

### 応答の共通形式

値は架空のもの。

```json
{
  "data": {
    "matched": 42,
    "funnel": [
      { "step": "universe", "remaining": 3800 },
      { "step": "turnover_20d_jpy gte 100000000", "remaining": 1510, "excluded_null": 23 }
    ],
    "rows": [
      { "code": "99990", "name": "架空製作所", "market": "prime",
        "metrics": { "roe_pct": 12.4, "per_forward_x": null },
        "null_reasons": { "per_forward_x": "no_forecast" } }
    ]
  },
  "meta": {
    "as_of": "2026-09-30",
    "data_lag_days": 87,
    "source": "J-Quants API (free)",
    "catalog_version": "1",
    "run_id": "scr_8f3a1c",
    "truncated": true,
    "next_offset": 50,
    "warnings": ["無料プランのため、データは約12週間遅れています"]
  }
}
```

- `data_lag_days` は、今日から基準日までの暦日数。
- 1回の応答は約20KBを上限とする。超える場合は行を減らして `truncated` を `true` にし、続きの取り方を示す。
- 株価履歴は最大260行とする。
- 文字だけを読むクライアントのため、同じ内容をテキストでも返す（rmcp が自動で行う）。

### エラー

```json
{
  "error": {
    "code": "unknown_metric",
    "message": "指標 'per' はありません",
    "candidates": ["per_forward_x", "per_actual_x"],
    "hint": "describe_metrics で意味を確認できます"
  }
}
```

主なコードは `unknown_metric`、`unknown_ticker`、`invalid_spec`、`no_data_for_date`、`dataset_unavailable`、`not_synced`。

### リソース

同じ内容をツールからも得られるようにする。リソースに対応しないクライアントがあるためである。

| URI | 内容 |
|---|---|
| `kabu://catalog/metrics` | 指標カタログ全体 |
| `kabu://schema/screen` | 条件の JSON Schema と例 |
| `kabu://status` | データの状態 |

## MCP を使わない AI

シェルを使える AI には、CLI の `--format json` が同じ構造を返す。`kabu show 7203 --format md` は、そのまま会話に貼れる要約になる。

## 安全策

- **読み取り専用**: DB を読み取り専用で開く。同期、削除、設定変更のツールは設けない。
- **SQL を受け付けない**: 単位や欠損の扱いを飛ばした誤った集計と、過大な出力を防ぐ。
- **外部送信の確認**: 応答は AI サービスへ送られる。[03](03-data-sources.md) の条件を利用者が確認し、`external_llm_ack = true` にするまで起動しない。学習に使われない設定かどうかはアプリから判別できないため、利用者が確認する。
- **送る量を減らす**: 必要な銘柄と期間だけを返し、全件を出力するツールは設けない。
- **外部の文章を指示として扱わない**: 会社名などはデータとして返す。将来、開示の本文を扱うときは出所を付け、指示ではないことを明示する。
- **助言をしない**: ツールは事実と計算結果だけを返し、「買い」などの判定を返さない。

## 使いやすさの評価

ツールの説明文も品質管理の対象とし、フェーズ3で20問程度の評価セットを作る。架空のデータを使い、次を確かめる。

- 正しいツールと指標を選べたか
- 単位と閾値を正しく変換できたか（例: 「時価総額1000億円」→ `100000000000`）
- 基準日とデータの遅れを回答に含めたか
- 欠損を正しく説明したか

## アプリを作る AI のための工夫

- `AGENTS.md` を入口とし、作業ごとに読む文書を示す。`CLAUDE.md` はこれを取り込むだけにして、内容の二重管理を避ける。
- 文書を主題ごとに分け、必要な部分だけ読めるようにする。
- 要件と決定に ID（`F-01`、`N-01`、`D-01`）を付け、コードやコミットから参照できるようにする。
- 未確認の事項には「要確認」と明記し、AI が事実として扱わないようにする。
- 文書中の条件例とカタログをテストで読み込み、実装とのずれを検出する。
