import type { JobResponse, ServerInfo, Settings } from './types'

export class ApiError extends Error {
  readonly status: number
  readonly code: string

  constructor(status: number, code: string, message: string) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.code = code
  }

  get isNetworkError(): boolean {
    return this.code === 'NETWORK_ERROR'
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

async function readError(response: Response): Promise<ApiError> {
  const body: unknown = await response.json().catch(() => null)
  if (isRecord(body) && isRecord(body.error)) {
    const { code, message } = body.error
    if (typeof code === 'string' && typeof message === 'string') {
      return new ApiError(response.status, code, message)
    }
  }
  return new ApiError(response.status, `HTTP_${response.status}`, '')
}

/** 失敗はすべてApiErrorにする。中断だけは元のAbortErrorのまま投げる。 */
async function request(path: string, init: RequestInit): Promise<Response> {
  let response: Response
  try {
    response = await fetch(path, { cache: 'no-store', ...init })
  } catch (error) {
    if (init.signal?.aborted) throw error
    throw new ApiError(0, 'NETWORK_ERROR', 'サーバーに接続できませんでした。')
  }
  if (!response.ok) throw await readError(response)
  return response
}

async function requestJson(path: string, init: RequestInit): Promise<Record<string, unknown>> {
  const response = await request(path, init)
  const body: unknown = await response.json().catch(() => null)
  if (init.signal?.aborted) throw new DOMException('aborted', 'AbortError')
  if (!isRecord(body)) {
    throw new ApiError(response.status, 'INVALID_RESPONSE', 'サーバーの応答を読み取れませんでした。')
  }
  return body
}

export async function fetchServerInfo(signal?: AbortSignal): Promise<ServerInfo> {
  const body = await requestJson('/api/formats', { signal })
  if (!Array.isArray(body.formats) || body.formats.length === 0 || !isRecord(body.limits)) {
    throw new ApiError(200, 'INVALID_RESPONSE', 'サーバーの応答を読み取れませんでした。')
  }
  return body as unknown as ServerInfo
}

export function buildForm(file: File, settings: Settings): FormData {
  const form = new FormData()
  // 設定を先に送ると、誤りがあるときにサーバーが早く気づける。
  form.append('format', settings.format)
  form.append('mode', settings.mode)
  if (settings.mode === 'lossy') form.append('quality', String(settings.quality))
  form.append('effort', settings.effort)
  if (settings.format === 'jpeg') form.append('background', settings.background)
  form.append('strip_exif', String(settings.stripExif))
  form.append('file', file, file.name)
  return form
}

export async function createJob(
  file: File,
  settings: Settings,
  signal: AbortSignal,
): Promise<JobResponse> {
  const body = await requestJson('/api/jobs', {
    method: 'POST',
    body: buildForm(file, settings),
    signal,
  })
  return body as unknown as JobResponse
}

export async function getJob(id: string, signal: AbortSignal): Promise<JobResponse> {
  return (await requestJson(jobPath(id), { signal })) as unknown as JobResponse
}

/** すでに消えているジョブの削除は成功とみなす。 */
export async function deleteJob(id: string): Promise<void> {
  try {
    await request(jobPath(id), { method: 'DELETE' })
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 404)) throw error
  }
}

function jobPath(id: string): string {
  return `/api/jobs/${encodeURIComponent(id)}`
}

export function resultUrl(id: string): string {
  return `${jobPath(id)}/result`
}
