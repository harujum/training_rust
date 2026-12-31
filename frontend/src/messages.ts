import type { ApiErrorBody, ConversionMode, Effort, ItemStatus, JobResponse, Settings } from './types'

const FORMAT_LABELS: Record<string, string> = {
  jpeg: 'JPEG',
  png: 'PNG',
  webp: 'WebP',
  avif: 'AVIF',
  jxl: 'JXL',
  tiff: 'TIFF',
  heic: 'HEIC',
}

export const MODE_LABELS: Record<ConversionMode, string> = {
  lossless: '可逆（無劣化）',
  lossy: '非可逆',
}

export const EFFORT_LABELS: Record<Effort, string> = {
  fast: '速い',
  balanced: '標準',
  max: '最小サイズ',
}

export const STATUS_LABELS: Record<ItemStatus, string> = {
  ready: '未変換',
  waiting: '順番待ち',
  uploading: 'アップロード中',
  queued: '変換待ち',
  running: '変換中',
  succeeded: '完了',
  failed: '失敗',
  expired: '期限切れ',
}

const WARNING_MESSAGES: Record<string, string> = {
  BIT_DEPTH_REDUCED: '出力形式の制限により、ビット深度を8bitに下げて変換しました。',
  GENERATION_LOSS: '非可逆形式の画像を再び非可逆で圧縮したため、元の画像より画質が落ちています。',
  SIZE_MAY_INCREASE: 'JPEGを可逆形式に変換したため、元のファイルよりサイズが増えることがあります。',
  COLOR_METADATA_DROPPED: '一部の色情報メタデータが出力形式に引き継がれませんでした。',
  EXIF_DROPPED: 'EXIF情報は、破損しているかサイズが大きすぎるため、引き継げませんでした。',
}

const ERROR_MESSAGES: Record<string, string> = {
  INVALID_OPTIONS: '変換設定の組み合わせが正しくありません。設定を確認してやり直してください。',
  FILE_TOO_LARGE: 'ファイルサイズが上限を超えているため、変換できません。',
  UNSUPPORTED_INPUT: 'このファイル形式または内容には対応していません。',
  JPEG_TO_JPEG_NOT_ALLOWED: 'JPEGからJPEGには変換できません。別の出力形式を選んでください。',
  TOO_MANY_JOBS: 'この端末から同時に変換できる数の上限に達しています。',
  QUEUE_FULL: 'サーバーの変換待ちが上限に達しています。',
  STORAGE_FULL: 'サーバーの一時保存領域がいっぱいです。不要な結果を削除してから再試行してください。',
  UPLOAD_TIMEOUT: 'アップロードがタイムアウトしました。通信環境を確認して再試行してください。',
  JOB_NOT_FOUND: '結果の保持期限が切れたか、すでに削除されています。',
  RESULT_NOT_READY: 'まだ変換結果の準備ができていません。',
  INTERNAL_ERROR: 'サーバー内部でエラーが発生しました。しばらくしてから再試行してください。',
  SHUTTING_DOWN: 'サーバーが終了処理中です。再起動後にもう一度お試しください。',
  NETWORK_ERROR: 'サーバーに接続できず、送信できませんでした。接続を確認して再試行してください。',
  HOST_NOT_ALLOWED: 'このホスト名からのアクセスは許可されていません。',
  ORIGIN_NOT_ALLOWED: 'この送信元からのリクエストは許可されていません。',
  NOT_FOUND: '要求されたリソースが見つかりません。',
  DIMENSIONS_TOO_LARGE: '画像のサイズ（縦横または画素数）が上限を超えているため変換できません。',
  LOSSLESS_NOT_POSSIBLE:
    'この画像は指定した形式で無劣化のまま保存できません。別の形式を選ぶか、非可逆モードをお試しください。',
  BACKGROUND_REQUIRED: '透明部分がある画像をJPEGに変換するには背景色の指定が必要です。',
  DECODE_FAILED: '画像の読み込みに失敗しました。ファイルが破損している可能性があります。',
  ENCODE_FAILED: '画像の変換処理に失敗しました。',
  VERIFICATION_FAILED: '変換後の検証に失敗したため、ファイルを返せませんでした。',
}

/** JXLを出力できないサーバーでは、JXLを勧めない。 */
export function jpegBlockedMessage(jxlAvailable: boolean): string {
  const message =
    'JPEGからJPEGには変換できません（再圧縮で必ず劣化するため）。別の出力形式を選ぶと変換できます。'
  return jxlAvailable
    ? `${message}元より小さくしたい場合はJXL（可逆）が向いています。元のJPEGに完全に戻せます。`
    : message
}

export const JXL_SUPPORT_NOTICE = 'JXLは、表示できるブラウザやアプリが限られます。'

export const JPEG_TO_LOSSLESS_NOTICE =
  'JPEGのファイルがあります。可逆形式に変換すると、元のファイルよりサイズが増えやすくなります。'

export function formatLabel(format: string): string {
  return FORMAT_LABELS[format] ?? format.toUpperCase()
}

export function warningMessage(code: string): string {
  return WARNING_MESSAGES[code] ?? `警告（${code}）`
}

export function errorMessage(error: ApiErrorBody): string {
  return ERROR_MESSAGES[error.code] || error.message || `エラーが発生しました（${error.code}）`
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  const units = ['KiB', 'MiB', 'GiB']
  let value = bytes / 1024
  let unit = 0
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024
    unit += 1
  }
  return `${value.toFixed(value >= 100 ? 0 : 1)} ${units[unit]}`
}

export function formatChange(before: number, after: number): string {
  const percent = ((after - before) / before) * 100
  if (Math.abs(percent) < 0.05) return '±0%'
  return `${percent > 0 ? '+' : '−'}${Math.abs(percent).toFixed(1)}%`
}

export function describeSettings(settings: Settings): string {
  const parts = [
    formatLabel(settings.format),
    settings.mode === 'lossless' ? '可逆' : `非可逆・画質${settings.quality}`,
    EFFORT_LABELS[settings.effort],
  ]
  if (settings.stripExif) parts.push('EXIF削除')
  return parts.join('・')
}

/** 劣化がないことを確認できた検証結果かどうか。 */
export function isLosslessVerification(verification: string | null): boolean {
  return verification === 'pixel_exact' || verification === 'jpeg_reconstructible'
}

export function describeVerification(job: JobResponse): string {
  if (job.verification === 'pixel_exact') return '無劣化を確認済み'
  if (job.verification === 'jpeg_reconstructible') return '元のJPEGに戻せることを確認済み'
  const quality = job.output?.quality
  return quality == null ? '非可逆' : `非可逆（画質${quality}）`
}
