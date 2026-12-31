import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { defineConfig, devices } from '@playwright/test'

const address = '127.0.0.1:3100'

// 画面はビルド済みのものを使う。先に npm run build を実行すること。
export default defineConfig({
  testDir: './e2e',
  forbidOnly: Boolean(process.env.CI),
  // サーバーは1端末あたりの同時変換数を制限するため、直列で実行する。
  workers: 1,
  use: { baseURL: `http://${address}`, trace: 'retain-on-failure' },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
  webServer: {
    command: 'cargo run -p server --locked',
    cwd: '..',
    url: `http://${address}/api/health`,
    env: { BIND_ADDR: address, TEMP_DIR: join(tmpdir(), 'image-converter-e2e') },
    gracefulShutdown: { signal: 'SIGTERM', timeout: 10_000 },
    timeout: 300_000,
  },
})
