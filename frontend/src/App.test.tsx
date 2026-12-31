import { StrictMode } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import App from './App'
import { errorMessage, warningMessage } from './messages'
import { FakeServer, jpegFile, pngFile, SERVER_INFO } from './test-server'

let server: FakeServer

beforeEach(() => {
  server = new FakeServer().install()
})

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

async function open() {
  // acceptによる絞り込みはブラウザの補助にすぎないので、テストでは無効にする。
  const user = userEvent.setup({ applyAccept: false })
  render(<StrictMode><App /></StrictMode>)
  await waitFor(() => expect(screen.getByLabelText('出力形式')).toBeEnabled())
  await screen.findByRole('option', { name: 'WebP' })
  return user
}

const picker = () => screen.getByLabelText(/画像を選択/)
const convertButton = () => screen.getByRole('button', { name: /変換する/ })
const LATER = { timeout: 3000 }

it('starts with JPEG at quality 95', async () => {
  await open()
  expect(screen.getByLabelText('出力形式')).toHaveValue('jpeg')
  expect(screen.getByLabelText(/画質/)).toHaveValue('95')
  expect(screen.getByLabelText('圧縮の手間')).toHaveValue('balanced')
  expect(screen.getByLabelText('透明部分の背景色')).toHaveValue('#ffffff')
  expect(screen.getByRole('checkbox')).not.toBeChecked()
  expect(convertButton()).toBeDisabled()
})

it('switches the mode with the format and hides unused settings', async () => {
  const user = await open()
  await user.selectOptions(screen.getByLabelText('出力形式'), 'webp')
  expect(screen.getByRole('radio', { name: /^可逆/ })).toBeChecked()
  expect(screen.queryByLabelText(/画質/)).toBeNull()
  expect(screen.queryByLabelText('透明部分の背景色')).toBeNull()
  await user.click(screen.getByRole('radio', { name: '非可逆' }))
  expect(screen.getByLabelText(/画質/)).toBeInTheDocument()
  await user.selectOptions(screen.getByLabelText('出力形式'), 'png')
  expect(screen.queryByRole('radio')).toBeNull()
  expect(screen.getByText('可逆（無劣化）のみ')).toBeInTheDocument()
})

it('converts a file once and offers the download', async () => {
  const user = await open()
  await user.upload(picker(), pngFile())
  await user.dblClick(await screen.findByRole('button', { name: '1件を変換する' }))
  await screen.findByText('変換待ち')
  expect(server.posts).toHaveLength(1)
  expect(Object.fromEntries(server.posts[0])).toMatchObject({
    format: 'jpeg', mode: 'lossy', quality: '95', effort: 'balanced', background: '#ffffff', strip_exif: 'false',
  })
  server.finish({ warnings: ['BIT_DEPTH_REDUCED'] })
  const link = await screen.findByRole('link', { name: 'photo.jpgをダウンロード' }, LATER)
  expect(link).toHaveAttribute('href', '/api/jobs/job-1/result')
  expect(link).toHaveAttribute('download', 'photo.jpg')
  expect(screen.getByText('非可逆（画質95）')).toBeInTheDocument()
  expect(screen.getByText(/100 B → 50 B（−50.0%）/)).toBeInTheDocument()
  expect(screen.getByText(/8bitに下げて/)).toBeInTheDocument()
  expect(screen.getByRole('status')).toHaveTextContent('photo.png: 完了')
})

it('sends only the settings that apply to a lossless format', async () => {
  const user = await open()
  await user.selectOptions(screen.getByLabelText('出力形式'), 'webp')
  await user.click(screen.getByRole('checkbox'))
  await user.upload(picker(), pngFile())
  await user.click(await screen.findByRole('button', { name: '1件を変換する' }))
  await screen.findByText('変換待ち')
  const form = server.posts[0]
  expect(form.get('mode')).toBe('lossless')
  expect(form.get('strip_exif')).toBe('true')
  expect(form.has('quality')).toBe(false)
  expect(form.has('background')).toBe(false)
  server.finish({
    verification: 'pixel_exact',
    output: { format: 'webp', mode: 'lossless', quality: null, bytes: 150, filename: 'photo.webp' },
  })
  expect(await screen.findByText('無劣化を確認済み', undefined, LATER)).toBeInTheDocument()
  expect(screen.getByText(/\+50.0%/)).toBeInTheDocument()
})

it('explains JPEG to JPEG and converts the other files', async () => {
  const user = await open()
  await user.upload(picker(), [jpegFile('disguised.png'), pngFile('ok.png')])
  expect(await screen.findByText(/JPEGからJPEGには変換できません/)).toHaveTextContent(
    'JXL（可逆）が向いています。元のJPEGに完全に戻せます。',
  )
  await user.click(screen.getByRole('button', { name: '1件を変換する' }))
  await screen.findByText('変換待ち')
  expect((server.posts[0].get('file') as File).name).toBe('ok.png')

  await user.selectOptions(screen.getByLabelText('出力形式'), 'png')
  expect(screen.queryByText(/JPEGからJPEGには変換できません/)).toBeNull()
  expect(screen.getByText(/サイズが増えやすく/)).toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: '1件を変換する' }))
  await waitFor(() => expect(server.posts).toHaveLength(2))
})

it('accepts AVIF input', async () => {
  await open()
  expect(picker().getAttribute('accept')?.split(',')).toEqual(
    expect.arrayContaining(['image/avif', '.avif']),
  )
  expect(picker()).toHaveAccessibleDescription(/AVIF/)
})

it('does not mention JXL when the server cannot produce it', async () => {
  server.info = {
    ...SERVER_INFO,
    formats: SERVER_INFO.formats.filter(({ format }) => format !== 'jxl'),
  }
  const user = await open()
  expect(screen.queryByRole('option', { name: 'JXL' })).toBeNull()
  await user.upload(picker(), jpegFile())
  expect(await screen.findByText(/JPEGからJPEGには変換できません/)).not.toHaveTextContent('JXL')
})

it('does not warn about size growth when JPEG goes to JXL', async () => {
  const user = await open()
  await user.upload(picker(), jpegFile())
  await screen.findByText('photo.jpg')
  await user.selectOptions(screen.getByLabelText('出力形式'), 'avif')
  expect(screen.getByText(/サイズが増えやすく/)).toBeInTheDocument()
  await user.selectOptions(screen.getByLabelText('出力形式'), 'jxl')
  expect(screen.getByRole('radio', { name: /^可逆/ })).toBeChecked()
  expect(screen.getByRole('button', { name: '1件を変換する' })).toBeEnabled()
  expect(screen.queryByText(/サイズが増えやすく/)).toBeNull()
  // EXIFを消すと元のJPEGには戻せないので、再圧縮されない。
  await user.click(screen.getByRole('checkbox'))
  expect(screen.getByText(/サイズが増えやすく/)).toBeInTheDocument()
})

it('shows that the original JPEG can be restored', async () => {
  const user = await open()
  await user.selectOptions(screen.getByLabelText('出力形式'), 'jxl')
  await user.upload(picker(), jpegFile())
  await user.click(await screen.findByRole('button', { name: '1件を変換する' }))
  await screen.findByText('変換待ち')
  server.finish({
    verification: 'jpeg_reconstructible',
    output: { format: 'jxl', mode: 'lossless', quality: null, bytes: 80, filename: 'photo.jxl' },
  })
  const verified = await screen.findByText('元のJPEGに戻せることを確認済み', undefined, LATER)
  expect(verified).toHaveClass('item-verified')
})

it('notes the limited support for JXL next to the format', async () => {
  const user = await open()
  const format = screen.getByLabelText('出力形式')
  const note = 'JXLは、表示できるブラウザやアプリが限られます。'
  expect(screen.queryByText(note)).toBeNull()
  await user.selectOptions(format, 'jxl')
  expect(format).toHaveAccessibleDescription(note)
  await user.selectOptions(format, 'avif')
  expect(screen.queryByText(note)).toBeNull()
  expect(format).not.toHaveAttribute('aria-describedby')
})

it('explains a failure and retries with the current settings', async () => {
  const user = await open()
  await user.upload(picker(), pngFile())
  await user.click(await screen.findByRole('button', { name: '1件を変換する' }))
  await screen.findByText('変換待ち')
  server.finish({ status: 'failed', output: null, error: { code: 'DECODE_FAILED', message: '' } })
  expect(await screen.findByText(/読み込みに失敗しました/, undefined, LATER)).toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'photo.pngを今の設定で再試行' }))
  await waitFor(() => expect(server.posts).toHaveLength(2))
})

it('shows size problems before sending', async () => {
  const user = await open()
  await user.upload(picker(), [pngFile('large.png', 1001), new File([], 'empty.png')])
  expect(await screen.findByText(/上限（1000 B）を超えている/)).toBeInTheDocument()
  expect(screen.getByText(/空のファイル/)).toBeInTheDocument()
  expect(convertButton()).toBeDisabled()
})

it('accepts dropped files and ignores drops elsewhere', async () => {
  await open()
  fireEvent.drop(picker().closest('label')!, { dataTransfer: { files: [pngFile('dropped.png')] } })
  expect(await screen.findByText('dropped.png')).toBeInTheDocument()
  // preventDefaultされるとfalseが返る。
  expect(fireEvent.drop(document.body)).toBe(false)
  expect(fireEvent.dragOver(document.body)).toBe(false)
})

it('can add the same file again after removing it', async () => {
  const user = await open()
  await user.upload(picker(), pngFile())
  const item = (await screen.findByText('photo.png')).closest('li')!
  await user.click(within(item).getByRole('button', { name: 'photo.pngを削除' }))
  expect(screen.queryByText('photo.png')).toBeNull()
  await user.upload(picker(), pngFile())
  expect(await screen.findByText('photo.png')).toBeInTheDocument()
})

it('reports an unreachable server and recovers', async () => {
  server.online = false
  render(<App />)
  const alert = await screen.findByRole('alert')
  expect(alert).toHaveTextContent('接続できません')
  expect(convertButton()).toBeDisabled()
  server.online = true
  await userEvent.click(within(alert).getByRole('button', { name: '再試行' }))
  await screen.findByRole('option', { name: 'WebP' })
  expect(screen.queryByRole('alert')).toBeNull()
})

it('has Japanese text for every documented code and falls back to the server message', () => {
  const japanese = /[ぁ-ん]/
  for (const code of [
    'INVALID_OPTIONS', 'FILE_TOO_LARGE', 'UNSUPPORTED_INPUT', 'JPEG_TO_JPEG_NOT_ALLOWED', 'TOO_MANY_JOBS',
    'QUEUE_FULL', 'STORAGE_FULL', 'UPLOAD_TIMEOUT', 'JOB_NOT_FOUND', 'INTERNAL_ERROR', 'SHUTTING_DOWN',
    'DIMENSIONS_TOO_LARGE', 'LOSSLESS_NOT_POSSIBLE', 'BACKGROUND_REQUIRED', 'DECODE_FAILED', 'ENCODE_FAILED',
    'VERIFICATION_FAILED',
  ]) {
    expect(errorMessage({ code, message: '' }), code).toMatch(japanese)
    expect(errorMessage({ code, message: '' }), code).not.toContain(code)
  }
  for (const code of ['BIT_DEPTH_REDUCED', 'GENERATION_LOSS', 'SIZE_MAY_INCREASE', 'COLOR_METADATA_DROPPED', 'EXIF_DROPPED']) {
    expect(warningMessage(code), code).not.toContain(code)
  }
  expect(errorMessage({ code: 'NEW', message: '新しい説明' })).toBe('新しい説明')
})
