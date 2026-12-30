import { useCallback, useEffect, useState } from 'react'

type HealthState = 'checking' | 'connected' | 'disconnected'

export default function App() {
  const [health, setHealth] = useState<HealthState>('checking')

  const checkHealth = useCallback(async (signal?: AbortSignal): Promise<HealthState> => {
    try {
      const response = await fetch('/api/health', { signal })
      if (!response.ok) throw new Error('health request failed')
      const result: unknown = await response.json()
      if (typeof result !== 'object' || result === null || !('status' in result) || result.status !== 'ok') {
        throw new Error('invalid health response')
      }
      return 'connected'
    } catch (error) {
      if (error instanceof DOMException && error.name === 'AbortError') return 'checking'
      return 'disconnected'
    }
  }, [])

  useEffect(() => {
    const controller = new AbortController()
    void checkHealth(controller.signal).then(setHealth)
    return () => controller.abort()
  }, [checkHealth])

  const message = {
    checking: '確認中',
    connected: '接続できています',
    disconnected: '接続できません',
  }[health]

  return (
    <main className="page">
      <section className="card" aria-labelledby="page-title">
        <p className="eyebrow">LAN 内画像変換</p>
        <h1 id="page-title">画像変換</h1>
        <p className="description">画像を、画質の劣化を抑えて別の形式に変換するアプリです。</p>
        <div className="status-panel">
          <h2>サーバーの状態</h2>
          <p className="status" aria-live="polite">{message}</p>
          <button type="button" onClick={() => { setHealth('checking'); void checkHealth().then(setHealth) }}>再試行</button>
        </div>
        <p className="coming-soon">画像の変換機能は準備中です。</p>
      </section>
    </main>
  )
}
