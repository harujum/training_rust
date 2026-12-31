import { useCallback, useRef, useState } from 'react'
import { FilePicker } from './components/FilePicker'
import { ItemRow } from './components/ItemRow'
import { SettingsPanel } from './components/SettingsPanel'
import { blockReason } from './jobQueue'
import { JPEG_TO_LOSSLESS_NOTICE } from './messages'
import { DEFAULT_SETTINGS, type ServerInfo } from './types'
import { useJobQueue } from './useJobQueue'
import { useServerInfo } from './useServerInfo'

export default function App() {
  const [queue, { items, offline, announcement }] = useJobQueue()
  const [settings, setSettings] = useState(DEFAULT_SETTINGS)
  const listHeading = useRef<HTMLHeadingElement>(null)
  const applyLimits = useCallback((info: ServerInfo) => queue.setLimits(info.limits), [queue])
  const { info, failed, retry } = useServerInfo(applyLimits)
  const limits = info?.limits ?? null

  const ready = items.filter((item) => item.status === 'ready')
  const sendable = ready.filter((item) => blockReason(item, settings.format, limits) === null)
  // JXLの可逆はJPEGをそのまま再圧縮するので、小さくなる。EXIFを消すときは再圧縮できない。
  const willGrow =
    settings.mode === 'lossless' &&
    (settings.format !== 'jxl' || settings.stripExif) &&
    sendable.some((item) => item.isJpeg)
  const jxlAvailable = info?.formats.some(({ format }) => format === 'jxl') ?? false

  return (
    <main className="page">
      <header>
        <h1>画像変換</h1>
        <p className="muted">画質の劣化を抑えて、画像を別の形式に変換します。</p>
      </header>

      {(failed || offline) && (
        <div className="notice notice-error" role="alert">
          <p>
            サーバーに接続できません。
            {failed ? 'サーバーが起動しているか確認してください。' : '自動で接続し直しています。'}
          </p>
          {failed && (
            <button type="button" onClick={retry}>
              再試行
            </button>
          )}
        </div>
      )}

      <section className="card" aria-label="画像の追加と設定">
        <FilePicker
          maxBytes={limits?.max_upload_bytes ?? null}
          onAdd={(files) => void queue.add(files)}
        />
        <SettingsPanel formats={info?.formats ?? []} settings={settings} onChange={setSettings} />
        {willGrow && <p className="notice">{JPEG_TO_LOSSLESS_NOTICE}</p>}
        <button
          type="button"
          className="button-primary button-large"
          disabled={info === null || sendable.length === 0}
          onClick={() => {
            queue.convertReady(settings)
            // ボタンが無効になってもキーボードの位置を失わないようにする。
            listHeading.current?.focus()
          }}
        >
          {sendable.length > 0 ? `${sendable.length}件を変換する` : '変換する'}
        </button>
      </section>

      <section aria-labelledby="list-title">
        <h2 id="list-title" ref={listHeading} tabIndex={-1}>
          ファイル一覧
        </h2>
        {items.length === 0 ? (
          <p className="muted">追加した画像と変換結果がここに表示されます。</p>
        ) : (
          <ul className="items">
            {items.map((item) => (
              <ItemRow
                key={item.id}
                item={item}
                settings={settings}
                limits={limits}
                jxlAvailable={jxlAvailable}
                onRemove={(id) => {
                  void queue.remove(id)
                  listHeading.current?.focus()
                }}
                onRetry={(id) => queue.retry(id, settings)}
              />
            ))}
          </ul>
        )}
      </section>

      <p className="visually-hidden" role="status">
        {announcement}
      </p>
    </main>
  )
}
