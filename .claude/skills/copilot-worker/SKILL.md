---
name: copilot-worker
description: コマンドの提案・シェル操作の補助・短いコード解説やスニペット生成を GitHub Copilot CLI (gh copilot) に委譲するスキル
---

# GitHub Copilot CLI (gh copilot) 連携ルール

ターミナル操作のコマンド提案や、既存コマンドの意味・オプション解説、ちょっとした補助スニペットの作成を GitHub Copilot CLI に委譲するときは、Bashツールで実行すること。

## 基本的な使い方
```bash
# やりたいことからコマンドを提案させる
gh copilot suggest "指示内容"

# 例: シェルコマンドを絞って提案させる
gh copilot suggest -t shell "training_rust内の巨大なtargetキャッシュを確認するコマンド"

# コマンドやエラーの意味を解説させる
gh copilot explain "コマンドやオプション"
