# 04 データモデルと同期

SQLite の1ファイルに保存する。WAL モードにし、書き込みは `kabu sync` だけが行う。参照側は読み取り専用で開く。

## 考え方

| 層 | 内容 | 失ったとき |
|---|---|---|
| 取得データ | API から得た事実。未調整のまま保存 | 再取得が必要 |
| 派生データ | 指標 | 取得データから作り直せる |
| 管理データ | 同期の状態 | 作り直せる |

共通の決まり:

- 日付は `YYYY-MM-DD` の文字列（日本時間）。
- 銘柄コードは5桁の文字列。`130A0` のような英字を含むコードがあるため、整数にしない。4桁の入力は末尾に `0` を付ける。
- 金額は円の整数、株価と比率は浮動小数点数。
- 値が無ければ `NULL`。

## テーブル

```sql
-- 銘柄。内容が変わったら新しい行を作り、過去時点の市場区分や上場廃止銘柄を再現できるようにする
CREATE TABLE listings (
  code          TEXT NOT NULL,
  valid_from    TEXT NOT NULL,
  valid_to      TEXT,              -- NULL なら現在も有効。この日を含まない
  name          TEXT NOT NULL,
  name_en       TEXT,
  market        TEXT NOT NULL,     -- prime | standard | growth | pro | other
  sector17      TEXT,
  sector33      TEXT,
  scale         TEXT,
  product       TEXT NOT NULL,     -- common_stock | etf | reit | other
  PRIMARY KEY (code, valid_from)
) WITHOUT ROWID;

-- 日足（未調整）。売買が無い日は四本値が NULL
CREATE TABLE daily_bars (
  code          TEXT NOT NULL,
  date          TEXT NOT NULL,
  open REAL, high REAL, low REAL, close REAL,
  volume        REAL,
  turnover_jpy  REAL,
  adj_factor    REAL NOT NULL,     -- AdjFactor
  ex_right_type INTEGER,           -- ExRT。1 分割、2 併合、3 ライツイシュー
  PRIMARY KEY (code, date)
) WITHOUT ROWID;
CREATE INDEX idx_daily_bars_date ON daily_bars(date);

-- 株価指標（J-Quants が計算した値を単位も含めてそのまま保存）
CREATE TABLE valuations_daily (
  code TEXT NOT NULL, date TEXT NOT NULL,
  eps REAL, fwd_eps REAL, bps REAL,
  roe REAL,                        -- 小数。0.2310 は 23.1%
  per REAL, fwd_per REAL, pbr REAL,
  mkt_cap_mil REAL,                -- 百万円
  PRIMARY KEY (code, date)
) WITHOUT ROWID;
CREATE INDEX idx_valuations_date ON valuations_daily(date);

CREATE TABLE index_bars (
  index_id TEXT NOT NULL, date TEXT NOT NULL,
  open REAL, high REAL, low REAL, close REAL,
  PRIMARY KEY (index_id, date)
) WITHOUT ROWID;

CREATE TABLE trading_calendar (
  date TEXT PRIMARY KEY, is_open INTEGER NOT NULL
) WITHOUT ROWID;

-- 財務の開示。1開示1行で、修正が出ても上書きせず追加する
CREATE TABLE disclosures (
  disc_no       TEXT PRIMARY KEY,  -- DiscNo
  code          TEXT NOT NULL,
  disclosed_at  TEXT NOT NULL,     -- DiscDate + DiscTime
  doc_type      TEXT NOT NULL,
  period_type   TEXT,              -- 1Q | 2Q | 3Q | FY など
  period_start  TEXT, period_end TEXT,   -- CurPerSt, CurPerEn
  fy_end        TEXT, next_fy_end TEXT,  -- CurFYEn, NxtFYEn
  sales INTEGER, op INTEGER, ordinary INTEGER, np INTEGER,       -- 期首からの累計
  total_assets INTEGER, equity INTEGER, cfo INTEGER,             -- equity は自己資本（ShEq）
  f_sales INTEGER, f_op INTEGER, f_np INTEGER, f_div REAL,       -- fy_end の期の予想
  nf_sales INTEGER, nf_op INTEGER, nf_np INTEGER, nf_div REAL,   -- next_fy_end の期の予想
  raw_json      TEXT NOT NULL      -- 全項目。列を増やすときに再取得しなくて済む
);
CREATE INDEX idx_disclosures_code ON disclosures(code, disclosed_at);

-- 指標。列はカタログから生成する（下は一部）。カタログ版が変われば作り直す
CREATE TABLE metrics_daily (
  date TEXT NOT NULL, code TEXT NOT NULL,
  close_jpy REAL, per_forward_x REAL, roe_pct REAL,
  null_reasons  TEXT NOT NULL DEFAULT '{}',   -- {"per_forward_x": "negative_base"}
  PRIMARY KEY (date, code)
) WITHOUT ROWID;

CREATE TABLE metric_builds (
  date TEXT PRIMARY KEY, catalog_version TEXT NOT NULL,
  data_version INTEGER NOT NULL, built_at TEXT NOT NULL
) WITHOUT ROWID;

-- データ種別ごとの状態
CREATE TABLE dataset_status (
  dataset TEXT PRIMARY KEY,
  state   TEXT NOT NULL,           -- ok | partial | unavailable | failed
  data_through TEXT,               -- ここまでの日付は揃っている
  cursor TEXT, last_success_at TEXT, last_error TEXT
) WITHOUT ROWID;

-- 全体で1つの値。key は data_version など
CREATE TABLE app_meta (
  key TEXT PRIMARY KEY, value TEXT NOT NULL
) WITHOUT ROWID;

-- 未取得、または再取得が必要な日付
CREATE TABLE sync_queue (
  dataset TEXT NOT NULL, date TEXT NOT NULL,
  reason TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (dataset, date)
) WITHOUT ROWID;
```

`data_version` は、取得データが変わるたびに1つ増やす番号。`app_meta` に保存する。

## 株価調整

調整済み株価は保存しない。株式分割があると過去の値がすべて変わり、差分取得では保存済みの値が古いまま残るためである。

`AdjFactor` は権利落ち日の行に入る（1株を2株に分割なら 0.5）。基準日 T から見た日付 d の値は次のとおり。

```text
価格係数(d, T)    = d より後、T 以前にある AdjFactor をすべて掛けた値
出来高係数(d, T)  = 同上。ただし ex_right_type = 3（ライツイシュー）の日は 1 とみなす
調整済み株価(d)   = 株価(d) × 価格係数(d, T)
調整済み出来高(d) = 出来高(d) ÷ 出来高係数(d, T)
```

T より後の分割は使わない。使うと、過去時点の再現に未来の情報が混ざる。売買代金は調整しない。

API の `AdjC` との照合には注意が2つある。

- `AdjC` は小数第1位までに丸められている。
- Free では直近12週間の分割を取得できないが、`AdjC` には反映済みである。このため、その間に分割した銘柄では値が一定の倍率でずれる。照合は「比が銘柄ごとに一定か」で行う。

## 財務データの読み方

- **累計を直近4四半期に直す**: FY はそのまま使う。1Q〜3Q は `今期累計 + 前期FY − 前年同期累計`。決算期変更で期間が12か月でない場合は計算しない。
- **予想の選び方**: まだ本決算が出ていない最も近い決算期を対象にし、その期の予想を新しい開示から順に探す。本決算の短信では翌期予想（`NxF*`）、それ以外では当期予想（`F*`）に入る。
- **1株あたりの予想配当**: 開示日より後の分割は、価格係数を掛けて反映する。期初から開示日までに分割があった場合、分割前後どちらの株数で書かれたかは会社によって異なり判断できないため、計算しない（`split_ambiguous`）。
- **開示の反映日**: 開示された日の**翌営業日**の指標から使う。J-Quants の株価指標も同じ扱いなので、両者の時点がそろう。取引終了後の開示を、その日の終値と組み合わせてしまうことも防げる。

## 同期の手順

```mermaid
flowchart TD
  A[カレンダー更新] --> B[銘柄一覧]
  B --> C[未取得日を sync_queue に登録]
  C --> D[日足・株価指標・財務を日付ごとに取得]
  D --> E{検査}
  E -- 合格 --> F[1日分を1トランザクションで保存<br/>queue から削除]
  E -- 不合格 --> G[保存せず記録]
  F --> H[指標を計算して保存]
```

- 銘柄一覧は、初回は月1日分、その後は毎営業日取得する。過去分の変更日は月単位の精度になる。
- **日付単位**で取得する。全銘柄を1日ずつ取るほうが、銘柄ごとに取るより要求回数が少ない。
- **何度実行しても同じ結果になる**よう、主キーで上書き保存する。
- 取得できる範囲の直近5営業日は毎回取り直し、後からの訂正を取り込む。財務の `cursor` による差分取得は Premium 専用なので使わない。
- 実行の目安は、Free では1日1回（時刻は問わない）。有料プランでは1日2回とし、18:30ごろに速報を、翌朝6:00ごろに確定した財務を取り込む。OS のスケジューラーから `kabu sync` を呼ぶ。
- 同時に2つ動かないよう、ロックファイルを使う。

保存前の検査:

| 検査 | 不合格のとき |
|---|---|
| 必須項目があり、型が合う | その日の取り込みを中止 |
| 営業日なのに0件 | 未公開とみなし、次回に再取得 |
| 銘柄数が前営業日から10%以上減った | `partial` とし、警告する |
| 安値 ≤ 始値・終値 ≤ 高値、出来高 ≥ 0 | 該当行を保存せず記録 |

## 規模の見積もり

4,000銘柄×5年相当（490万行）の架空データで、本設計より列の多い日足テーブルを試した。Python からの計測。

| 項目 | 結果 |
|---|---|
| ファイルサイズ | 約670MB |
| 1銘柄1年分の取得 | 1ミリ秒未満 |
| 直近260日×全銘柄（104万行）の読み出し | 約2.3秒 |
| 4,000行の指標表を3条件で絞り込み | 1ミリ秒未満 |

非機能要件 N-01、N-02 に対して、保存と読み出しには十分な余裕がある。
