---
name: agy-worker
description: 並列調査・ドキュメント整理・別視点のコードレビューや設計検討を Antigravity CLI (agy) に委譲するスキル
---

# Antigravity CLI (agy) 連携ルール

調査・比較検討・ドキュメント作成・別視点のレビューなどのタスクを Antigravity CLI（`agy`）に委譲するときは、Bashツールで非対話実行すること。

## 基本的な使い方
```bash
# 基本のタスク委譲（調査・設計相談・レビューなど）
agy "指示内容"

# 例: Rustコードの設計レビューや改善案を出させる
agy "src/ 以下のコードを読み、Rustらしい設計やエラーハンドリングの改善案を列挙して"
