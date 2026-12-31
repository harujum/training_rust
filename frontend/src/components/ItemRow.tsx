import { resultUrl } from '../api'
import { blockReason, type BlockReason } from '../jobQueue'
import {
  describeSettings,
  describeVerification,
  errorMessage,
  formatBytes,
  formatChange,
  isLosslessVerification,
  jpegBlockedMessage,
  STATUS_LABELS,
  warningMessage,
} from '../messages'
import type { Item, ServerLimits, Settings } from '../types'

interface Props {
  item: Item
  settings: Settings
  limits: ServerLimits | null
  jxlAvailable: boolean
  onRemove: (id: string) => void
  onRetry: (id: string) => void
}

function blockMessage(
  reason: BlockReason,
  limits: ServerLimits | null,
  jxlAvailable: boolean,
): string {
  switch (reason) {
    case 'jpeg':
      return jpegBlockedMessage(jxlAvailable)
    case 'empty':
      return '空のファイルは変換できません。'
    case 'too-large':
      return `サイズの上限（${formatBytes(limits?.max_upload_bytes ?? 0)}）を超えているため変換できません。`
  }
}

const IN_PROGRESS = ['waiting', 'uploading', 'queued', 'running']

export function ItemRow({ item, settings, limits, jxlAvailable, onRemove, onRetry }: Props) {
  const { file, status, result } = item
  const done = status === 'succeeded' ? result : null
  const retryable = status === 'failed' || status === 'expired'
  const blocked = status === 'ready' || retryable ? blockReason(item, settings.format, limits) : null
  const removeLabel = IN_PROGRESS.includes(status) ? '取り消し' : '削除'

  return (
    <li className="item">
      <div className="item-head">
        <span className="item-name">{file.name}</span>
        <span className={`badge badge-${status}`}>{STATUS_LABELS[status]}</span>
      </div>

      <p className="item-detail">
        {done?.output ? (
          <>
            {formatBytes(file.size)} → {formatBytes(done.output.bytes)}（
            {formatChange(file.size, done.output.bytes)}）
          </>
        ) : (
          formatBytes(file.size)
        )}
        {done && ` ・ ${done.input.width}×${done.input.height}`}
        {item.settings && ` ・ ${describeSettings(item.settings)}`}
      </p>

      {done && (
        <p className={isLosslessVerification(done.verification) ? 'item-verified' : 'item-detail'}>
          {describeVerification(done)}
        </p>
      )}
      {done && done.warnings.length > 0 && (
        <ul className="item-warnings">
          {done.warnings.map((code) => (
            <li key={code}>注意: {warningMessage(code)}</li>
          ))}
        </ul>
      )}
      {status === 'failed' && item.error && (
        <p className="item-error">{errorMessage(item.error)}</p>
      )}
      {status === 'expired' && (
        <p className="item-error">保持期限が過ぎたため、結果は削除されました。</p>
      )}
      {blocked && <p className="item-error">{blockMessage(blocked, limits, jxlAvailable)}</p>}

      <div className="item-actions">
        {done && item.jobId && (
          <a
            className="button button-primary"
            href={resultUrl(item.jobId)}
            download={done.output?.filename}
            aria-label={`${done.output?.filename}をダウンロード`}
          >
            ダウンロード
          </a>
        )}
        {retryable && (
          <button
            type="button"
            disabled={blocked !== null || limits === null}
            onClick={() => onRetry(item.id)}
            aria-label={`${file.name}を今の設定で再試行`}
          >
            今の設定で再試行
          </button>
        )}
        <button
          type="button"
          disabled={item.deleting}
          onClick={() => onRemove(item.id)}
          aria-label={`${file.name}を${removeLabel}`}
        >
          {removeLabel}
        </button>
        {done && item.expiresAt !== null && (
          <span className="muted">
            {new Date(item.expiresAt).toLocaleTimeString('ja-JP', {
              hour: '2-digit',
              minute: '2-digit',
            })}
            ごろに自動で削除されます
          </span>
        )}
      </div>
    </li>
  )
}
