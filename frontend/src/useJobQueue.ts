import { useEffect, useState, useSyncExternalStore } from 'react'
import { JobQueue, type QueueSnapshot } from './jobQueue'

export function useJobQueue(): [JobQueue, QueueSnapshot] {
  const [queue] = useState(() => new JobQueue())
  const snapshot = useSyncExternalStore(queue.subscribe, queue.getSnapshot)
  useEffect(() => {
    queue.start()
    return () => queue.stop()
  }, [queue])
  return [queue, snapshot]
}
