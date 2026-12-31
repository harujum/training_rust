#!/usr/bin/env bash
# 画像変換サーバーを削除する。設定ファイルは、--purge を付けたときだけ削除する。
set -euo pipefail

if [[ $EUID -ne 0 ]]; then
  echo "エラー: sudo ./uninstall.sh のように、管理者権限で実行してください。" >&2
  exit 1
fi
if [[ $# -gt 1 || ( $# -eq 1 && $1 != --purge ) ]]; then
  echo "使い方: sudo ./uninstall.sh [--purge]" >&2
  exit 2
fi

if [[ -e /etc/systemd/system/image-converter.service ]]; then
  systemctl disable --now --quiet image-converter
  # 起動に失敗した状態のままだと、次のcleanが拒否される。
  systemctl reset-failed image-converter 2>/dev/null || true
  # 一時ファイルの置き場所を削除する。
  systemctl clean --what=cache image-converter
  rm /etc/systemd/system/image-converter.service
  systemctl daemon-reload
fi
rm -f /usr/local/bin/image-converter
if [[ ${1:-} == --purge ]]; then
  rm -f /etc/image-converter.env
fi
echo "削除しました。"
