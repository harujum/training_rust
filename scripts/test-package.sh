#!/usr/bin/env bash
# 配布物を展開し、READMEの手順どおりに動くことを確かめる。CI専用。
# Linuxでは、実際にサービスを導入・再起動・削除する。
set -euo pipefail
cd "$(dirname "$0")/.."
[[ ${CI:-} == true ]] || { echo "このスクリプトはシステムを変更するため、CIでだけ実行します。" >&2; exit 1; }

root=$PWD
url=http://127.0.0.1:3000
work=$(mktemp -d)
server_pid=
fail() {
  echo "失敗: $*" >&2
  if [[ -f $work/server.log ]]; then cat "$work/server.log" >&2; fi
  if [[ $(uname) == Linux ]]; then
    sudo journalctl --unit image-converter --lines 50 --no-pager >&2 || true
  fi
  exit 1
}
cleanup() {
  if [[ -n $server_pid ]]; then kill "$server_pid" 2>/dev/null || true; fi
  rm -rf "$work"
}
trap cleanup EXIT

wait_until_ready() {
  for _ in {1..30}; do
    if [[ $(curl --fail --silent "$url/api/health") == *'"status":"ok"'* ]]; then return; fi
    sleep 1
  done
  fail "サーバーが応答しません"
}

# convert <入力> <形式> <期待する検証結果>
convert() {
  local id job
  id=$(curl --silent --show-error -F "format=$2" -F "file=@$1" "$url/api/jobs" | sed -E 's/.*"id":"([^"]+)".*/\1/')
  for _ in {1..60}; do
    job=$(curl --silent "$url/api/jobs/$id")
    case $job in
      *'"status":"succeeded"'*)
        [[ $job == *"\"verification\":\"$3\""* ]] || fail "$2: $job"
        curl --fail --silent --output "$work/result.$2" "$url/api/jobs/$id/result" || fail "$2: 結果を取得できません"
        return
        ;;
      *'"status":"failed"'*) fail "$2: $job" ;;
    esac
    sleep 1
  done
  fail "$2: 変換が終わりません"
}

check_server() {
  wait_until_ready
  [[ $(curl --fail --silent "$url/") == *'<div id="root">'* ]] || fail "画面が内蔵されていません"
  [[ $(curl --silent --output /dev/null --write-out '%{http_code}' -H 'Host: evil.example' "$url/api/health") != 200 ]] ||
    fail "許可していないHostを受け付けました"
  local fixtures=$root/crates/codec/tests/fixtures
  convert "$fixtures/rgb8.heic" jpeg decodable
  convert "$fixtures/rgb8.png" png pixel_exact
  convert "$fixtures/rgb8.png" webp pixel_exact
  convert "$fixtures/rgb8.png" avif pixel_exact
  convert "$work/result.avif" jxl pixel_exact
  convert "$work/result.jpeg" jxl jpeg_reconstructible
}

archives=(dist/image-converter-*.tar.gz)
[[ ${#archives[@]} -eq 1 ]] || fail "dist/ の配布物が1つではありません"
tar -C "$work" -xzf "${archives[0]}"
cd "$work"/image-converter-*/
[[ -s THIRD_PARTY_LICENSES.txt ]] || fail "ライセンス文がありません"

if [[ $(uname) != Linux ]]; then
  BIND_ADDR=127.0.0.1:3000 ./image-converter >"$work/server.log" 2>&1 &
  server_pid=$!
  check_server
  kill "$server_pid"
  wait "$server_pid" || fail "正常に終了しませんでした"
  server_pid=
  exit
fi

systemd-analyze verify ./image-converter.service 2>&1 | grep 'image-converter.service' | grep -v 'not executable' && fail "ユニットファイルに問題があります"
sudo ./install.sh
check_server
[[ $(systemctl show --value --property NRestarts image-converter) == 0 ]] || fail "途中で再起動しました"
owner=$(ps -o user= -p "$(systemctl show --value --property MainPID image-converter)")
[[ $owner != root ]] || fail "rootで動いています"
systemd-analyze security --no-pager image-converter | tail -1

# 設定の変更が反映され、更新しても残る。
echo 'ALLOWED_HOSTS=imageserver.test' | sudo tee -a /etc/image-converter.env >/dev/null
sudo ./install.sh
wait_until_ready
curl --fail --silent --output /dev/null -H 'Host: imageserver.test' "$url/api/health" || fail "設定が反映されていません"

# 誤った設定では、再試行を続けずに止まり、理由がログに残る。
echo 'BIND_ADDR=nope' | sudo tee -a /etc/image-converter.env >/dev/null
if sudo ./install.sh; then fail "誤った設定で成功しました"; fi
sleep 25
[[ $(systemctl show --value --property ActiveState image-converter) == failed ]] || fail "再試行を続けています"
log=$(sudo journalctl --unit image-converter --all --no-pager --output cat)
[[ $log == *BIND_ADDR* ]] || fail "理由がログにありません"
[[ $log != *$'\x1b'* ]] || fail "ログに制御文字があります"

sudo ./uninstall.sh
[[ -e /etc/image-converter.env ]] || fail "設定ファイルが消えました"
sudo ./uninstall.sh --purge
for path in /usr/local/bin/image-converter /etc/systemd/system/image-converter.service /etc/image-converter.env /var/cache/image-converter /var/cache/private/image-converter; do
  if sudo test -e "$path"; then fail "$path が残っています"; fi
done
