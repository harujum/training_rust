export type ConversionMode = 'lossless' | 'lossy'
export type Effort = 'fast' | 'balanced' | 'max'

export interface FormatInfo {
  format: string
  modes: ConversionMode[]
  default_mode: ConversionMode
  max_dimension: number | null
}

export interface ServerLimits {
  max_upload_bytes: number
  max_pixels: number
  max_jobs_per_client: number
  result_ttl_seconds: number
}

export interface ServerInfo {
  formats: FormatInfo[]
  limits: ServerLimits
}

export interface ApiErrorBody {
  code: string
  message: string
}

export interface JobInput {
  format: string
  bytes: number
  width: number | null
  height: number | null
  bit_depth: number | null
}

export interface JobOutput {
  format: string
  mode: ConversionMode
  quality: number | null
  bytes: number
  filename: string
}

export interface JobResponse {
  id: string
  status: 'queued' | 'running' | 'succeeded' | 'failed'
  input: JobInput
  output: JobOutput | null
  verification: string | null
  warnings: string[]
  error: ApiErrorBody | null
}

/** 画面で選んでいる設定。使わない項目の値も保持する。 */
export interface Settings {
  format: string
  mode: ConversionMode
  quality: number
  effort: Effort
  background: string
  stripExif: boolean
}

export const DEFAULT_SETTINGS: Settings = {
  format: 'jpeg',
  mode: 'lossy',
  quality: 95,
  effort: 'balanced',
  background: '#ffffff',
  stripExif: false,
}

export type ItemStatus =
  | 'ready' // 追加しただけで、まだ送っていない
  | 'waiting' // 送信の順番待ち
  | 'uploading'
  | 'queued'
  | 'running'
  | 'succeeded'
  | 'failed'
  | 'expired'

export interface Item {
  id: string
  file: File
  isJpeg: boolean
  status: ItemStatus
  /** 送信時点の設定。未送信ならnull。 */
  settings: Settings | null
  jobId: string | null
  result: JobResponse | null
  error: ApiErrorBody | null
  /** 結果をダウンロードできなくなるおおよその時刻(ミリ秒)。 */
  expiresAt: number | null
  deleting: boolean
}
