import { useEffect, useState } from 'react'
import { fetchServerInfo } from './api'
import type { ServerInfo } from './types'

interface ServerState {
  info: ServerInfo | null
  failed: boolean
}

const LOADING: ServerState = { info: null, failed: false }

/** 使える形式と上限を取得する。失敗したときはretryで取り直す。 */
export function useServerInfo(onLoad: (info: ServerInfo) => void) {
  const [state, setState] = useState(LOADING)
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    const controller = new AbortController()
    fetchServerInfo(controller.signal).then(
      (info) => {
        if (controller.signal.aborted) return
        onLoad(info)
        setState({ info, failed: false })
      },
      () => {
        if (!controller.signal.aborted) setState({ info: null, failed: true })
      },
    )
    return () => controller.abort()
  }, [attempt, onLoad])

  const retry = () => {
    setState(LOADING)
    setAttempt((count) => count + 1)
  }

  return { ...state, retry }
}
