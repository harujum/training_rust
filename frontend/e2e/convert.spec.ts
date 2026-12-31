import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { deflateSync } from 'node:zlib'
import { expect, test as base, type Page } from '@playwright/test'

/** コンソールのエラー(CSP違反を含む)があれば失敗にする。 */
const test = base.extend<{ cleanConsole: void }>({
  cleanConsole: [
    async ({ page }, use) => {
      const problems: string[] = []
      page.on('console', (message) => {
        // 受付を断られた応答(415)は、画面が正しく扱っていてもChromiumが記録する。
        const refused = message.text().includes('status of 415')
        if (message.type() === 'error' && !refused) problems.push(message.text())
      })
      page.on('pageerror', (error) => problems.push(String(error)))
      await use()
      expect(problems).toEqual([])
    },
    { auto: true },
  ],
})

function crc32(data: Buffer): number {
  let crc = ~0
  for (const byte of data) {
    crc ^= byte
    for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0)
  }
  return ~crc >>> 0
}

function chunk(type: string, data: Buffer): Buffer {
  const body = Buffer.concat([Buffer.from(type), data])
  const length = Buffer.alloc(4)
  length.writeUInt32BE(data.length)
  const crc = Buffer.alloc(4)
  crc.writeUInt32BE(crc32(body))
  return Buffer.concat([length, body, crc])
}

function png(width = 64, height = 48, alpha = 255): Buffer {
  const header = Buffer.alloc(13)
  header.writeUInt32BE(width, 0)
  header.writeUInt32BE(height, 4)
  header.set([8, 6], 8)
  const rows = Buffer.alloc(height * (1 + width * 4))
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      rows.set([x * 4, y * 5, 120, alpha], y * (1 + width * 4) + 1 + x * 4)
    }
  }
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(rows)),
    chunk('IEND', Buffer.alloc(0)),
  ])
}

const image = (name: string, buffer: Buffer) => ({ name, mimeType: 'image/png', buffer })
const picker = (page: Page) => page.getByLabel(/画像を選択/)
const item = (page: Page, name: string) => page.getByRole('listitem').filter({ hasText: name })

async function add(page: Page, ...files: ReturnType<typeof image>[]) {
  await picker(page).setInputFiles(files)
  await expect(item(page, files[0].name)).toBeVisible()
}

async function convert(page: Page) {
  await page.getByRole('button', { name: /件を変換する/ }).click()
}

async function download(page: Page, name: string) {
  const started = page.waitForEvent('download')
  await item(page, name).getByRole('link', { name: /ダウンロード/ }).click()
  const file = await started
  return { name: file.suggestedFilename(), bytes: readFileSync(await file.path()) }
}

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByLabel('出力形式')).toBeEnabled()
})

test('converts PNG to JPEG and back out again', async ({ page }) => {
  await add(page, image('旅行 写真.png', png()))
  await convert(page)
  await expect(item(page, '旅行 写真.png')).toContainText('非可逆（画質95）')
  const jpeg = await download(page, '旅行 写真.png')
  expect(jpeg.name).toBe('旅行 写真.jpg')
  expect(jpeg.bytes.subarray(0, 3).toString('hex')).toBe('ffd8ff')

  // 得られたJPEGは、拡張子を変えてもJPEGへは変換できず、別の形式なら変換できる。
  await add(page, image('renamed.png', jpeg.bytes))
  const renamed = item(page, 'renamed.png')
  await expect(renamed).toContainText('JPEGからJPEGには変換できません')
  await expect(page.getByRole('button', { name: '変換する' })).toBeDisabled()
  await page.getByLabel('出力形式').selectOption('png')
  await expect(page.getByText(/サイズが増えやすく/)).toBeVisible()
  await convert(page)
  await expect(renamed).toContainText('無劣化を確認済み')
})

test('confirms a lossless WebP', async ({ page }) => {
  await page.getByLabel('出力形式').selectOption('webp')
  await add(page, image('a.png', png()))
  await convert(page)
  await expect(item(page, 'a.png')).toContainText('無劣化を確認済み')
  const webp = await download(page, 'a.png')
  expect(webp.name).toBe('a.webp')
  expect(webp.bytes.subarray(8, 12).toString()).toBe('WEBP')
})

test('confirms a lossless AVIF and reads it back', async ({ page }) => {
  await page.getByLabel('出力形式').selectOption('avif')
  await add(page, image('a.png', png()))
  await convert(page)
  await expect(item(page, 'a.png')).toContainText('無劣化を確認済み')
  const avif = await download(page, 'a.png')
  expect(avif.name).toBe('a.avif')
  expect(avif.bytes.subarray(4, 12).toString()).toBe('ftypavif')

  await page.getByLabel('出力形式').selectOption('png')
  await add(page, { name: 'round.avif', mimeType: 'image/avif', buffer: avif.bytes })
  await convert(page)
  await expect(item(page, 'round.avif')).toContainText('無劣化を確認済み')
  const restored = await download(page, 'round.avif')
  expect(restored.name).toBe('round.png')
})

test('recompresses a JPEG into a smaller, reconstructible JXL', async ({ page }) => {
  await add(page, image('source.png', png(256, 192)))
  await convert(page)
  await expect(item(page, 'source.png')).toContainText('非可逆（画質95）')
  const jpeg = await download(page, 'source.png')

  await page.getByLabel('出力形式').selectOption('jxl')
  await add(page, { name: 'again.jpg', mimeType: 'image/jpeg', buffer: jpeg.bytes })
  await expect(page.getByText(/サイズが増えやすく/)).toHaveCount(0)
  await convert(page)
  await expect(item(page, 'again.jpg')).toContainText('元のJPEGに戻せることを確認済み')
  const jxl = await download(page, 'again.jpg')
  expect(jxl.bytes.length).toBeLessThan(jpeg.bytes.length)
})

test('confirms a lossless JXL', async ({ page }) => {
  await page.getByLabel('出力形式').selectOption('jxl')
  await add(page, image('a.png', png()))
  await convert(page)
  await expect(item(page, 'a.png')).toContainText('無劣化を確認済み')
})

test('handles several files, including transparent, HEIC and broken ones', async ({ page }) => {
  const heic = readFileSync(join(import.meta.dirname, '../../crates/codec/tests/fixtures/rgb8.heic'))
  await add(
    page,
    image('transparent.png', png(20, 20, 100)),
    image('phone.heic', heic),
    image('broken.png', png().subarray(0, 60)),
    image('notes.png', Buffer.from('not an image')),
  )
  await convert(page)
  await expect(item(page, 'transparent.png')).toContainText('完了')
  await expect(item(page, 'phone.heic')).toContainText('元の画像より画質が落ちています')
  await expect(item(page, 'broken.png')).toContainText('破損している可能性')
  await expect(item(page, 'notes.png')).toContainText('対応していません')
})

test('processes more files than the server accepts at once', async ({ page }) => {
  await add(page, ...Array.from({ length: 13 }, (_, i) => image(`many-${i}-.png`, png())))
  await convert(page)
  await expect(page.getByRole('link', { name: /ダウンロード/ })).toHaveCount(13)
})

test('deletes a finished file on the server too', async ({ page, request }) => {
  await add(page, image('a.png', png()))
  await convert(page)
  const link = item(page, 'a.png').getByRole('link')
  const url = (await link.getAttribute('href')) ?? ''
  expect((await request.get(url)).status()).toBe(200)
  await page.getByRole('button', { name: 'a.pngを削除' }).click()
  await expect(item(page, 'a.png')).toHaveCount(0)
  expect((await request.get(url)).status()).toBe(404)
})

test('works with the keyboard alone', async ({ page }) => {
  await page.keyboard.press('Tab')
  await expect(picker(page)).toBeFocused()
  const chooser = page.waitForEvent('filechooser')
  await page.keyboard.press('Enter')
  await (await chooser).setFiles([image('a.png', png())])
  await expect(item(page, 'a.png')).toBeVisible()
  await page.keyboard.press('Tab')
  await expect(page.getByLabel('出力形式')).toBeFocused()
  await page.keyboard.press('w')
  await expect(page.getByLabel('出力形式')).toHaveValue('webp')
  const button = page.getByRole('button', { name: '1件を変換する' })
  for (let i = 0; i < 6 && !(await button.evaluate((node) => node === document.activeElement)); i++) {
    await page.keyboard.press('Tab')
  }
  await expect(button).toBeFocused()
  await page.keyboard.press('Enter')
  const link = item(page, 'a.png').getByRole('link')
  await expect(link).toBeVisible()
  await page.keyboard.press('Tab')
  await expect(link).toBeFocused()
})

test('fits a 320px wide screen', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 640 })
  await add(page, image(`${'long-name-'.repeat(12)}.png`, png()))
  await convert(page)
  await expect(page.getByRole('link', { name: /ダウンロード/ })).toBeVisible()
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  )
  expect(overflow).toBe(0)
})
