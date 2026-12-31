import { Blob as NodeBlob } from 'node:buffer'
import { vi } from 'vitest'
import type { JobResponse, ServerInfo } from './types'

export const SERVER_INFO: ServerInfo = {
  formats: [
    { format: 'jpeg', modes: ['lossy'], default_mode: 'lossy', max_dimension: 65500 },
    { format: 'png', modes: ['lossless'], default_mode: 'lossless', max_dimension: null },
    { format: 'webp', modes: ['lossless', 'lossy'], default_mode: 'lossless', max_dimension: 16383 },
    { format: 'avif', modes: ['lossless', 'lossy'], default_mode: 'lossless', max_dimension: 65536 },
    { format: 'jxl', modes: ['lossless', 'lossy'], default_mode: 'lossless', max_dimension: null },
  ],
  limits: {
    max_upload_bytes: 1000,
    max_pixels: 50_000_000,
    max_jobs_per_client: 10,
    result_ttl_seconds: 1800,
  },
}

function fileStartingWith(head: number[], name: string, size: number): File {
  const bytes = new Uint8Array(size)
  bytes.set(head)
  const file = new File([bytes], name)
  // jsdomのBlobにはarrayBufferがない。
  file.slice = (start, end) => new NodeBlob([bytes.slice(start, end)]) as unknown as Blob
  return file
}

export function pngFile(name = 'photo.png', size = 100): File {
  return fileStartingWith([0x89, 0x50, 0x4e, 0x47], name, size)
}

export function jpegFile(name = 'photo.jpg'): File {
  return fileStartingWith([0xff, 0xd8, 0xff, 0xe0], name, 100)
}

/** API契約どおりに応答する、fetchの代わり。 */
export class FakeServer {
  readonly jobs = new Map<string, JobResponse>()
  readonly posts: FormData[] = []
  readonly deleted: string[] = []
  online = true
  /** /api/formatsの応答。 */
  info = SERVER_INFO
  uploading = 0
  maxUploading = 0
  maxActive = 0
  polls = 0
  /** 次の投稿に返すエラー。空なら受け付ける。 */
  refusals: { status: number; code: string }[] = []
  /** trueの間、投稿の応答を返さない。 */
  holdUploads = false

  install(): this {
    vi.stubGlobal('fetch', vi.fn(this.fetch))
    return this
  }

  finish(changes: Partial<JobResponse> = {}, id?: string): void {
    for (const job of this.jobs.values()) {
      if (id !== undefined && job.id !== id) continue
      if (job.status !== 'queued' && job.status !== 'running') continue
      this.jobs.set(job.id, {
        ...job,
        status: 'succeeded',
        input: { ...job.input, width: 40, height: 30, bit_depth: 8 },
        output: { format: 'jpeg', mode: 'lossy', quality: 95, bytes: 50, filename: 'photo.jpg' },
        verification: 'decodable',
        ...changes,
      })
    }
  }

  private readonly fetch = async (path: string, init: RequestInit = {}): Promise<Response> => {
    if (!this.online) throw new TypeError('Failed to fetch')
    if (path === '/api/formats') return Response.json(this.info)
    if (path === '/api/jobs' && init.method === 'POST') return this.post(init)
    const id = path.split('/')[3]
    const job = this.jobs.get(id)
    if (init.method === 'DELETE') this.deleted.push(id)
    else this.polls += 1
    if (!job) return error(404, 'JOB_NOT_FOUND')
    if (init.method === 'DELETE') {
      this.jobs.delete(id)
      return new Response(null, { status: 204 })
    }
    return Response.json(job)
  }

  private async post(init: RequestInit): Promise<Response> {
    this.posts.push(init.body as FormData)
    const id = `job-${this.posts.length}`
    this.uploading += 1
    this.maxUploading = Math.max(this.maxUploading, this.uploading)
    try {
      await new Promise<void>((resolve, reject) => {
        const timer = setInterval(() => {
          if (this.holdUploads) return
          clearInterval(timer)
          resolve()
        }, 5)
        init.signal?.addEventListener('abort', () => {
          clearInterval(timer)
          reject(new DOMException('aborted', 'AbortError'))
        })
      })
    } finally {
      this.uploading -= 1
    }
    const refusal = this.refusals.shift()
    if (refusal) return error(refusal.status, refusal.code)
    const job: JobResponse = {
      id,
      status: 'queued',
      input: { format: 'png', bytes: 100, width: null, height: null, bit_depth: null },
      output: null,
      verification: null,
      warnings: [],
      error: null,
    }
    this.jobs.set(id, job)
    const active = [...this.jobs.values()].filter((other) => other.status === 'queued').length
    this.maxActive = Math.max(this.maxActive, active)
    return Response.json(job, { status: 202 })
  }
}

function error(status: number, code: string): Response {
  return Response.json({ error: { code, message: `${code}の説明` } }, { status })
}
