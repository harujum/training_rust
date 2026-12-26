# 05 指標とスクリーニング

## 指標カタログ

指標の定義は `catalog/metrics.toml` に集約する。実行ファイルに埋め込み、次のものをここから生成する。

- `metrics_daily` の列
- 条件の検証と、入力ミスへの候補提示
- MCP の `describe_metrics` と `kabu metrics describe` の説明
- Web 画面の条件入力欄と表の見出し（フェーズ4）

計算の実装は Rust に書く。カタログの ID と実装が1対1で対応することをテストで保証する。

```toml
version = "1"

[[metric]]
id = "per_forward_x"
name = "予想PER"
aliases = ["PER", "株価収益率", "forward PE"]
category = "valuation"
unit = "x"
decimals = 1          # 表示時の小数の桁数
description = "株価が、会社予想の1株当たり利益の何倍かを示す。"
formula = "株価 / 予想EPS（J-Quants の FwdPER）"
interpretation = "低いほど利益に対して割安。業種差が大きいので、同業種内の順位も見る。"
caveats = ["一時的な利益で低く見えることがある", "予想を出さない会社は計算できない"]
requires = ["valuations_daily"]
null_when = ["negative_base", "no_forecast", "source_null"]
```

**単位は ID の末尾に入れる。** AI が 0.15 と 15% を取り違えるのを防ぐためである。

| 末尾 | 意味 | 例 |
|---|---|---|
| `_pct` | パーセント。12.5 は 12.5% | `roe_pct` |
| `_x` | 倍 | `per_forward_x` |
| `_jpy` | 円 | `market_cap_jpy` |
| `_score` | 0〜100の指数 | `rsi_14_score` |

## 初期版の指標

「n日」はすべて営業日。株価は調整済みの値を使う。

### 株価と流動性

| ID | 定義 |
|---|---|
| `close_jpy` | 終値（未調整） |
| `return_1m_pct` `return_3m_pct` `return_6m_pct` `return_12m_pct` | 21、63、126、252日前からの騰落率 |
| `momentum_12_1_pct` | 252日前から21日前までの騰落率 |
| `sma25_gap_pct` `sma75_gap_pct` `sma200_gap_pct` | 移動平均からの乖離率 |
| `high_52w_gap_pct` | 過去252日の高値からの下落率（0以下） |
| `volatility_60d_pct` | 日次対数収益率60日分の標準偏差 × √252 |
| `rsi_14_score` | RSI 14日（Wilder 方式、最初の14日は単純平均） |
| `turnover_20d_jpy` | 売買代金の20日平均 |
| `volume_ratio_x` | 5日平均出来高 ÷ 60日平均出来高 |
| `excess_return_6m_pct` | `return_6m_pct` − TOPIX の同期間の騰落率（Light 以上） |

### 割安さ

配当利回り以外は、J-Quants が計算した株価指標（`/equities/valuation`）を使い、単位だけをそろえる。

| ID | 定義 |
|---|---|
| `market_cap_jpy` | `MktCap` × 1,000,000。自己株式を除く |
| `per_actual_x` | `PER`（直近12か月の実績） |
| `per_forward_x` | `FwdPER`（会社予想） |
| `pbr_x` | `PBR` |
| `dividend_yield_forward_pct` | 予想年間配当 ÷ 終値（自前で計算） |

### 収益性と安全性

| ID | 定義 |
|---|---|
| `roe_pct` | `ROE` × 100。純利益（TTM） ÷ 自己資本の期首期末平均（J-Quants が計算） |
| `op_margin_pct` | 営業利益（TTM） ÷ 売上高（TTM） |
| `equity_ratio_pct` | 自己資本 ÷ 総資産 |
| `cfo_margin_pct` | 営業キャッシュフロー ÷ 売上高（直近の本決算） |

### 成長と業績予想

| ID | 定義 |
|---|---|
| `sales_growth_pct` `op_growth_pct` `np_growth_pct` | 直近の累計と前年同期累計の比較 |
| `op_forecast_growth_pct` | 予想営業利益 ÷ 直近の本決算の営業利益 − 1 |
| `op_forecast_revision_pct` | 同じ期の最新予想 ÷ 最初の予想 − 1 |
| `op_progress_pct` | 営業利益の累計 ÷ 通期予想 |

## 欠損の扱い

計算できない値は `NULL` とし、理由を記録する。

| 理由コード | 意味 |
|---|---|
| `insufficient_history` | 上場から日が浅いなど、期間内の値動きが8割に満たない |
| `not_traded` | 直近5営業日に売買が無い |
| `no_statement` `no_forecast` | 決算、予想が無い |
| `negative_base` | 分母が0以下で、比率に意味が無い（赤字の PER など） |
| `irregular_period` | 決算期変更のため期間が揃わない |
| `split_ambiguous` | 予想配当に分割が反映済みか判断できない |
| `not_applicable` | 銀行の営業利益のように、項目自体が無い |
| `source_null` | J-Quants の値が空で、理由を特定できない |
| `dataset_unavailable` | プランの対象外 |

J-Quants の株価指標が空の場合、`EPS`（予想なら `FwdEPS`）が0以下なら `negative_base`、`FwdEPS` が空なら `no_forecast`、それ以外は `source_null` とする。

## 条件の書式

JSON と TOML は同じ構造にする。MCP では JSON、保存ファイルでは TOML を使う。

```json
{
  "as_of": "latest",
  "universe": { "markets": ["prime", "standard"], "exclude_sectors33": ["7050"] },
  "where": {
    "all": [
      { "metric": "turnover_20d_jpy", "op": "gte", "value": 100000000 },
      { "metric": "roe_pct", "op": "gte", "value": 10 },
      { "any": [
        { "metric": "per_forward_x", "op": "between", "value": [3, 15] },
        { "metric": "per_forward_x", "op": "lte", "value": 20, "as": "percentile", "within": "sector33" }
      ] }
    ]
  },
  "sort": [{ "metric": "op_growth_pct", "order": "desc" }],
  "columns": ["market_cap_jpy"],
  "limit": 50
}
```

| 項目 | 決まり |
|---|---|
| `as_of` | `latest` または日付。休場日なら直前の営業日を使い、そのことを応答に記す |
| `universe` | 省略時はプライム、スタンダード、グロースの普通株（判定方法は [03](03-data-sources.md)） |
| `where` | `all`（すべて満たす）と `any`（いずれか満たす）。深さ4、条件30個まで |
| `op` | `lt` `lte` `gt` `gte` `between`（両端を含む） |
| `as: "percentile"` | 値ではなく順位で比べる。0〜100で、値が大きいほど大きい。`within` は `universe`（既定）か `sector33` |
| `sort` | 欠損は常に最後。同順位は銘柄コード順 |
| `limit` | 既定50、最大200 |

評価の決まり:

- 欠損に対する条件は、常に「満たさない」とする。欠損が理由で落ちた件数は条件ごとに数えて返す。
- 順位は母集団のうち値がある銘柄だけで計算する。10銘柄未満の業種では計算せず、欠損とする。
- 未知の項目や指標はエラーにする。黙って無視しない。

## 結果に含めるもの

- 条件に使った指標の値（`columns` に書かなくても必ず含める）
- 件数の推移。例: 母集団 3,800 → 売買代金 1,500 → ROE 600 → PER 180
- 欠損で除かれた件数
- `run_id`。正規化した条件、基準日、データ版、カタログ版から計算するハッシュ値で、同じ入力なら同じになる

## 過去時点で使うときの注意

`as_of` に指定した日の終値と、**その前日までに開示された**情報を使う（[04](04-data-model.md) の「開示の反映日」）。指標は終値が決まった後に得られるので、バックテストを作る際は、翌営業日の価格で売買したとみなす。
