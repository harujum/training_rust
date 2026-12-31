#!/usr/bin/env bash
# 画像変換サーバーを、systemdのサービスとして導入または更新する。
set -euo pipefail
cd "$(dirname "$0")"

fail() {
  echo "エラー: $*" >&2
  exit 1
}

[[ $EUID -eq 0 ]] || fail "sudo ./install.sh のように、管理者権限で実行してください。"
[[ -d /run/systemd/system ]] || fail "systemdが動いていません。WSL2での有効化はREADMEを参照してください。"
[[ -x ./image-converter ]] || fail "image-converter が見つかりません。配布物を展開した場所で実行してください。"
# CPUの種類やOSの版が合わないときは、置き換える前にここで止まる。
version=$(./image-converter --version) || fail "このOSでは実行できません。このマシンでビルドした配布物を使ってください。"

install -m 0755 image-converter /usr/local/bin/image-converter
install -m 0644 image-converter.service /etc/systemd/system/image-converter.service
if [[ ! -e /etc/image-converter.env ]]; then
  install -m 0644 image-converter.env /etc/image-converter.env
fi

systemctl daemon-reload
systemctl enable --quiet image-converter
systemctl reset-failed image-converter 2>/dev/null || true
systemctl restart image-converter || true
sleep 2
if ! systemctl is-active --quiet image-converter; then
  journalctl --unit image-converter --lines 20 --no-pager >&2
  fail "サービスを起動できませんでした。上のログを確認してください。"
fi

echo "$version を導入し、起動しました。"
echo "設定: /etc/image-converter.env（LAN内の別端末から開くには、ALLOWED_HOSTSの設定が必要です）"
echo "ログ: journalctl -u image-converter"
