import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { BUSY_RETRY_MS, JobQueue, POLL_INTERVAL_MS } from './jobQueue'
import { FakeServer, jpegFile, pngFile, SERVER_INFO } from './test-server'
import { DEFAULT_SETTINGS } from './types'

let server: FakeServer
let queue: JobQueue

beforeEach(() => {
  vi.useFakeTimers()
  server = new FakeServer().install()
  queue = new JobQueue()
  queue.setLimits(SERVER_INFO.limits)
  queue.start()
})

afterEach(() => {
  queue.stop()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

const items = () => queue.getSnapshot().items
const statuses = () => items().map((item) => item.status)
const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms)

it('uploads, polls every second and stops asking once the job is finished', async () => {
  await queue.add([pngFile()])
  expect(statuses()).toEqual(['ready'])
  queue.convertReady(DEFAULT_SETTINGS)
  await pass(20)
  expect(statuses()).toEqual(['queued'])
  expect(server.polls).toBe(0)
  await pass(POLL_INTERVAL_MS)
  expect(server.polls).toBe(1)
  server.finish()
  await pass(POLL_INTERVAL_MS)
  expect(statuses()).toEqual(['succeeded'])
  expect(queue.getSnapshot().announcement).toBe('photo.png: 完了')
  await pass(10 * POLL_INTERVAL_MS)
  expect(server.polls).toBe(2)
})

it('sends 12 files two at a time without exceeding the server limit', async () => {
  await queue.add(Array.from({ length: 12 }, (_, i) => pngFile(`${i}.png`)))
  queue.convertReady(DEFAULT_SETTINGS)
  await pass(500)
  expect(statuses().filter((status) => status === 'queued')).toHaveLength(10)
  expect(statuses().filter((status) => status === 'waiting')).toHaveLength(2)
  server.finish()
  await pass(POLL_INTERVAL_MS + 100)
  server.finish()
  await pass(POLL_INTERVAL_MS + 100)
  expect(new Set(statuses())).toEqual(new Set(['succeeded']))
  expect(server.posts).toHaveLength(12)
  expect(server.maxUploading).toBe(2)
  expect(server.maxActive).toBe(10)
})

it.each([
  [429, 'TOO_MANY_JOBS'],
  [503, 'QUEUE_FULL'],
])('waits and sends again after %i %s', async (status, code) => {
  server.refusals = [{ status, code }]
  await queue.add([pngFile()])
  queue.convertReady(DEFAULT_SETTINGS)
  await pass(20)
  expect(statuses()).toEqual(['waiting'])
  await pass(BUSY_RETRY_MS - 100)
  expect(server.posts).toHaveLength(1)
  await pass(200)
  expect(statuses()).toEqual(['queued'])
  expect(server.posts).toHaveLength(2)
})

it('cancels waiting, uploading and queued files', async () => {
  server.holdUploads = true
  await queue.add([pngFile('a.png'), pngFile('b.png'), pngFile('c.png')])
  queue.convertReady(DEFAULT_SETTINGS)
  await pass(20)
  expect(statuses()).toEqual(['uploading', 'uploading', 'waiting'])
  const [uploading, , waiting] = items()
  await queue.remove(waiting.id)
  await queue.remove(uploading.id)
  expect(items().map((item) => item.file.name)).toEqual(['b.png'])
  server.holdUploads = false
  await pass(20)
  expect(server.uploading).toBe(0)
  expect(statuses()).toEqual(['queued'])
  await queue.remove(items()[0].id)
  expect(server.jobs.size).toBe(0)
  expect(server.deleted).toHaveLength(1)
  expect(items()).toEqual([])
})

it('keeps the item when deletion fails', async () => {
  await queue.add([pngFile()])
  queue.convertReady(DEFAULT_SETTINGS)
  await pass(20)
  server.online = false
  await queue.remove(items()[0].id)
  expect(items()[0].deleting).toBe(false)
  expect(queue.getSnapshot().announcement).toContain('削除できませんでした')
})

it('recovers from a lost connection without failing the job', async () => {
  await queue.add([pngFile()])
  queue.convertReady(DEFAULT_SETTINGS)
  await pass(20)
  server.online = false
  await pass(3 * POLL_INTERVAL_MS)
  expect(queue.getSnapshot().offline).toBe(true)
  expect(statuses()).toEqual(['queued'])
  server.online = true
  server.finish()
  await pass(POLL_INTERVAL_MS)
  expect(queue.getSnapshot().offline).toBe(false)
  expect(statuses()).toEqual(['succeeded'])
})

it('reports a failed upload and can retry it', async () => {
  server.online = false
  await queue.add([pngFile()])
  queue.convertReady(DEFAULT_SETTINGS)
  await pass(20)
  expect(statuses()).toEqual(['failed'])
  expect(items()[0].error?.code).toBe('NETWORK_ERROR')
  server.online = true
  queue.retry(items()[0].id, { ...DEFAULT_SETTINGS, format: 'png', mode: 'lossless' })
  await pass(20)
  expect(statuses()).toEqual(['queued'])
  expect(server.posts[0].get('format')).toBe('png')
})

it('marks jobs as expired when the server forgot them or the time is up', async () => {
  await queue.add([pngFile('a.png'), pngFile('b.png')])
  queue.convertReady(DEFAULT_SETTINGS)
  await pass(20)
  server.jobs.delete('job-1')
  server.finish()
  await pass(POLL_INTERVAL_MS)
  expect(statuses()).toEqual(['expired', 'succeeded'])
  await pass(1799 * 1000)
  expect(statuses()).toEqual(['expired', 'succeeded'])
  await pass(3000)
  expect(statuses()).toEqual(['expired', 'expired'])
})

it('never sends JPEG to JPEG, empty or oversized files', async () => {
  await queue.add([jpegFile('disguised.png'), pngFile('large.png', 1001), pngFile('max.png', 1000), new File([], 'empty.png')])
  queue.convertReady(DEFAULT_SETTINGS)
  await pass(20)
  expect(statuses()).toEqual(['ready', 'ready', 'queued', 'ready'])
  queue.convertReady({ ...DEFAULT_SETTINGS, format: 'webp', mode: 'lossless' })
  await pass(20)
  expect(statuses()).toEqual(['queued', 'ready', 'queued', 'ready'])
})

it('survives the double mount of StrictMode and stops all traffic when closed', async () => {
  await queue.add([pngFile()])
  queue.convertReady(DEFAULT_SETTINGS)
  await pass(20)
  queue.stop()
  queue.start()
  await pass(POLL_INTERVAL_MS)
  expect(server.posts).toHaveLength(1)
  expect(server.polls).toBe(1)
  queue.stop()
  await pass(10 * POLL_INTERVAL_MS)
  expect(server.polls).toBe(1)
  expect(vi.getTimerCount()).toBe(0)
})
