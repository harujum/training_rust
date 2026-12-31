import { ApiError, createJob, deleteJob, getJob } from './api'
import { STATUS_LABELS } from './messages'
import type { Item, JobResponse, ServerLimits, Settings } from './types'

export const MAX_PARALLEL_UPLOADS = 2
export const POLL_INTERVAL_MS = 1000
export const BUSY_RETRY_MS = 3000

export interface QueueSnapshot {
  items: readonly Item[]
  /** 状態の取得に失敗している間true。 */
  offline: boolean
  /** スクリーンリーダー向けの、直近の状態変化。 */
  announcement: string
}

/** 送信しても必ず断られる理由。なければnull。 */
export type BlockReason = 'jpeg' | 'too-large' | 'empty'

export function blockReason(
  item: Pick<Item, 'file' | 'isJpeg'>,
  format: string,
  limits: ServerLimits | null,
): BlockReason | null {
  if (item.file.size === 0) return 'empty'
  if (limits && item.file.size > limits.max_upload_bytes) return 'too-large'
  if (item.isJpeg && format === 'jpeg') return 'jpeg'
  return null
}

async function startsLikeJpeg(file: File): Promise<boolean> {
  try {
    const head = new Uint8Array(await file.slice(0, 3).arrayBuffer())
    return head[0] === 0xff && head[1] === 0xd8 && head[2] === 0xff
  } catch {
    return false // 読めないファイルは、送信時にエラーになる
  }
}

const isActive = (item: Item) =>
  item.status === 'uploading' || item.status === 'queued' || item.status === 'running'

/**
 * ファイルごとの送信、状態の取得、削除を受け持つ。
 * Reactの再描画や二重マウントに左右されないよう、画面の外で状態を持つ。
 */
export class JobQueue {
  private snapshot: QueueSnapshot = { items: [], offline: false, announcement: '' }
  private readonly listeners = new Set<() => void>()
  private limits: ServerLimits | null = null
  private nextId = 1
  private running = false
  private readonly uploads = new Map<string, AbortController>()
  private pollAbort = new AbortController()
  private pollTimer: ReturnType<typeof setTimeout> | undefined
  private polling = false
  private busyTimer: ReturnType<typeof setTimeout> | undefined

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  readonly getSnapshot = (): QueueSnapshot => this.snapshot

  start(): void {
    this.running = true
    this.pollAbort = new AbortController()
    this.sendNext()
    this.schedulePoll()
  }

  /** 画面を離れるとき。通信とタイマーをすべて止める。 */
  stop(): void {
    this.running = false
    clearTimeout(this.pollTimer)
    clearTimeout(this.busyTimer)
    this.pollTimer = undefined
    this.busyTimer = undefined
    this.pollAbort.abort()
    for (const upload of this.uploads.values()) upload.abort()
  }

  setLimits(limits: ServerLimits): void {
    this.limits = limits
  }

  async add(files: readonly File[]): Promise<void> {
    const added = await Promise.all(
      files.map(async (file): Promise<Item> => ({
        id: `item-${this.nextId++}`,
        file,
        isJpeg: await startsLikeJpeg(file),
        status: 'ready',
        settings: null,
        jobId: null,
        result: null,
        error: null,
        expiresAt: null,
        deleting: false,
      })),
    )
    this.update({ items: [...this.snapshot.items, ...added] })
  }

  /** 未変換のうち、送信できるものをすべて送る。 */
  convertReady(settings: Settings): void {
    this.enqueue(settings, (item) => item.status === 'ready')
  }

  retry(id: string, settings: Settings): void {
    this.enqueue(
      settings,
      (item) => item.id === id && (item.status === 'failed' || item.status === 'expired'),
    )
  }

  async remove(id: string): Promise<void> {
    const item = this.find(id)
    if (!item || item.deleting) return
    this.uploads.get(id)?.abort()
    if (item.jobId === null || item.status === 'expired') {
      this.drop(id)
      return
    }
    this.patch(id, { deleting: true })
    try {
      await deleteJob(item.jobId)
      this.drop(id)
    } catch {
      this.patch(id, { deleting: false })
      this.update({ announcement: `${item.file.name}を削除できませんでした。もう一度お試しください。` })
    }
  }

  private enqueue(settings: Settings, matches: (item: Item) => boolean): void {
    this.update({
      items: this.snapshot.items.map((item) =>
        matches(item) && blockReason(item, settings.format, this.limits) === null
          ? {
              ...item,
              status: 'waiting',
              settings: { ...settings },
              jobId: null,
              result: null,
              error: null,
              expiresAt: null,
            }
          : item,
      ),
    })
    this.sendNext()
  }

  private sendNext(): void {
    // 満杯と言われたあとは、少し待ってから再開する。
    if (!this.running || this.busyTimer !== undefined) return
    const allowance = this.limits?.max_jobs_per_client ?? 1
    while (
      this.uploads.size < MAX_PARALLEL_UPLOADS &&
      this.snapshot.items.filter(isActive).length < allowance
    ) {
      const next = this.snapshot.items.find((item) => item.status === 'waiting')
      if (!next?.settings) return
      void this.upload(next, next.settings)
    }
  }

  private async upload(item: Item, settings: Settings): Promise<void> {
    const controller = new AbortController()
    this.uploads.set(item.id, controller)
    this.patch(item.id, { status: 'uploading' })
    try {
      const job = await createJob(item.file, settings, controller.signal)
      this.applyJob(item.id, job)
    } catch (error) {
      if (controller.signal.aborted) {
        // 取り消しなら項目はもうない。画面を離れただけなら、戻ったときに送り直す。
        this.patch(item.id, { status: 'waiting' })
      } else if (
        error instanceof ApiError &&
        (error.code === 'TOO_MANY_JOBS' || error.code === 'QUEUE_FULL')
      ) {
        this.patch(item.id, { status: 'waiting' })
        this.pauseSending()
      } else {
        this.fail(item.id, error)
      }
    } finally {
      this.uploads.delete(item.id)
      this.sendNext()
      this.schedulePoll()
    }
  }

  private pauseSending(): void {
    if (!this.running) return
    clearTimeout(this.busyTimer)
    this.busyTimer = setTimeout(() => {
      this.busyTimer = undefined
      this.sendNext()
    }, BUSY_RETRY_MS)
  }

  private schedulePoll(): void {
    if (!this.running || this.polling || this.pollTimer !== undefined) return
    if (!this.needsPolling()) return
    this.pollTimer = setTimeout(() => {
      this.pollTimer = undefined
      void this.poll()
    }, POLL_INTERVAL_MS)
  }

  private needsPolling(): boolean {
    return this.snapshot.items.some(
      (item) => item.status === 'queued' || item.status === 'running' || item.status === 'succeeded',
    )
  }

  private async poll(): Promise<void> {
    this.polling = true
    const signal = this.pollAbort.signal
    this.expireOld()
    const pending = this.snapshot.items.filter(
      (item) => item.status === 'queued' || item.status === 'running',
    )
    const reached = await Promise.all(pending.map((item) => this.refresh(item, signal)))
    this.polling = false
    if (reached.length > 0 && !signal.aborted) {
      const offline = !reached.includes(true)
      if (offline !== this.snapshot.offline) this.update({ offline })
    } else if (reached.length === 0 && this.snapshot.offline) {
      this.update({ offline: false })
    }
    this.sendNext()
    this.schedulePoll()
  }

  /** サーバーから応答があればtrue。 */
  private async refresh(item: Item, signal: AbortSignal): Promise<boolean> {
    if (item.jobId === null) return true
    try {
      this.applyJob(item.id, await getJob(item.jobId, signal))
      return true
    } catch (error) {
      if (signal.aborted) return false
      if (error instanceof ApiError && error.code === 'JOB_NOT_FOUND') {
        this.patch(item.id, { status: 'expired' })
        return true
      }
      // 一時的な失敗とみなし、次の周期でもう一度確認する。
      return error instanceof ApiError && !error.isNetworkError
    }
  }

  private expireOld(): void {
    const now = Date.now()
    for (const item of this.snapshot.items) {
      if (item.status === 'succeeded' && item.expiresAt !== null && item.expiresAt <= now) {
        this.patch(item.id, { status: 'expired' })
      }
    }
  }

  private applyJob(id: string, job: JobResponse): void {
    const item = this.find(id)
    if (!item) {
      // 応答と入れ違いで取り消された。サーバー側にも残さない。
      void deleteJob(job.id).catch(() => undefined)
      return
    }
    const finished = job.status === 'succeeded'
    this.patch(id, {
      status: job.status,
      jobId: job.id,
      result: job,
      error: job.status === 'failed' ? (job.error ?? { code: 'INTERNAL_ERROR', message: '' }) : null,
      expiresAt: finished ? Date.now() + (this.limits?.result_ttl_seconds ?? 0) * 1000 : null,
    })
  }

  private fail(id: string, error: unknown): void {
    const { code, message } =
      error instanceof ApiError ? error : { code: 'INTERNAL_ERROR', message: '' }
    this.patch(id, { status: 'failed', error: { code, message } })
  }

  private find(id: string): Item | undefined {
    return this.snapshot.items.find((item) => item.id === id)
  }

  private drop(id: string): void {
    this.update({ items: this.snapshot.items.filter((item) => item.id !== id) })
    this.sendNext()
  }

  private patch(id: string, changes: Partial<Item>): void {
    const before = this.find(id)
    if (!before) return
    const settled =
      changes.status !== undefined &&
      changes.status !== before.status &&
      ['succeeded', 'failed', 'expired'].includes(changes.status)
    this.update({
      items: this.snapshot.items.map((item) => (item.id === id ? { ...item, ...changes } : item)),
      ...(settled && changes.status
        ? { announcement: `${before.file.name}: ${STATUS_LABELS[changes.status]}` }
        : {}),
    })
  }

  private update(changes: Partial<QueueSnapshot>): void {
    this.snapshot = { ...this.snapshot, ...changes }
    for (const listener of this.listeners) listener()
  }
}
