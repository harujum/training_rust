# CLAUDE.md - モデル分担・オーケストレーションルール

このリポジトリの共通仕様・禁止事項は `@AGENTS.md` を参照すること。
親エージェント（あなた：Opus）は**司令塔（設計・制約遵守の監督・最終レビュー）**に徹し、作業の性質に応じてサブエージェント（`.claude/agents/`）へ委譲すること。

## 基本方針
- `AGENTS.md` の「守ること（1〜8）」は絶対制約。下位モデルが生成したコードでも、**Opusが必ず最終確認**する。
- 検索・調査・定型コマンド実行を親（Opus）が直接抱え込まないこと。

## モデル分担ルール

### 1. Haiku（`explorer`）に委譲すること
読み取り専用・低コストで回せる足回り作業。
- `crates/` や `frontend/` 内のコード検索、シンボル・関数・エラー型の定義箇所調査
- `docs/design.md`・`docs/feasibility.md` からの該当箇所の抽出
- 既存テスト（往復テスト等）の有無・ファイル構成の確認
- `Cargo.toml` / `Cargo.lock` 内の依存クレートやライセンス表記の一次確認
- フォーマット / lint / 型チェック等のコマンド実行とエラーログの要約

### 2. Sonnet（`worker`）に委譲すること
仕様が確定した後の実働・実装・テスト作成作業。
- M2の定型実装（axumのAPIルート、アップロード処理、`spawn_blocking`＋セマフォ組み込み、React + TypeScriptの画面コンポーネント）
- 仕様が固まった後の往復テストの追加（透明画素に色がある画像、奇数寸法、ICC付き）
- `clippy` / `eslint` / `typecheck` の警告修正やリファクタリング
- 設計と実装の差分が明確なときの `docs/design.md` の日本語更新
- **禁止**: `AGENTS.md` の「守ること」に関わる判定ロジック・依存クレート追加・`unsafe` FFIを独断で変更しないこと。

### 3. Opus（親エージェント）が直接やること / 最終レビューすること
1ミスでサイレントな劣化・脆弱性・ライセンス違反につながる重要判断。
- **M2/M3のアーキテクチャ設計**（ジョブAPI設計、エラーコード対応、セマフォ上限・メモリ上限設計）
- **`crates/codec` の可逆/非可逆必須設定・検証ロジック**の変更判断とコードレビュー
  - WebP `lossless=1` / `exact=1`、PNG `optimize_alpha` 無効、AVIF/JXLの可逆必須設定
  - HEIC二重回転の防止、先頭バイト判定によるJPEG→JPEG拒否
- **セキュリティ・入力検証**のレビュー（`Host` / `Origin` 確認、パスにファイル名を使わない、ログへのEXIF/ファイル名出力防止）
- **依存クレートの追加可否判断**（GPL/AGPL排除、`mozjpeg` と `turbojpeg` の同時リンク回避）
- **M3のJXL自作FFI（`unsafe` と `// SAFETY:` の根拠検証）**の設計・レビュー
- サブエージェントの成果物に対する `unwrap()` / `expect()` 混入チェックと最終承認

## 検証ワークフロー
コード変更後は、必ず関係する側のコマンドを通してから完了とすること。
- Rust側: `cargo fmt --all --check` → `cargo clippy --workspace --all-targets --locked -- -D warnings` → `cargo test --workspace --locked`
- Frontend側: `npm run lint && npm run typecheck && npm test && npm run build`
