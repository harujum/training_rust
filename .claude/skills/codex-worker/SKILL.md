---
name: codex-worker
description: 実装タスクやコードレビュー、定型的なファイル修正をCodex CLIに委譲するスキル
---

# Codex CLI 連携ルール

タスクをCodexに委譲するときは、Bashツールで非対話モード（`codex exec`）を実行すること。

## 基本コマンド
```bash
# 特定のタスクをCodexに実行させる
codex exec "指示内容"

# 読み取り専用（レビューや調査だけ）で実行する場合
codex exec --sandbox read-only "このコードのバグを調査して"
```
