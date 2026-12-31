import { useEffect, useState, type DragEvent } from 'react'
import { formatBytes } from '../messages'

const ACCEPT =
  'image/png,image/jpeg,image/webp,image/avif,image/tiff,image/heic,image/heif,.png,.jpg,.jpeg,.webp,.avif,.tif,.tiff,.heic,.heif'

interface Props {
  maxBytes: number | null
  onAdd: (files: File[]) => void
}

export function FilePicker({ maxBytes, onAdd }: Props) {
  const [dragging, setDragging] = useState(false)

  // 枠の外に落としても、ブラウザが画像を開いて画面が消えないようにする。
  useEffect(() => {
    const ignore = (event: Event) => event.preventDefault()
    window.addEventListener('dragover', ignore)
    window.addEventListener('drop', ignore)
    return () => {
      window.removeEventListener('dragover', ignore)
      window.removeEventListener('drop', ignore)
    }
  }, [])

  const drop = (event: DragEvent) => {
    event.preventDefault()
    setDragging(false)
    const files = Array.from(event.dataTransfer.files)
    if (files.length > 0) onAdd(files)
  }

  return (
    <label
      className={dragging ? 'picker picker-active' : 'picker'}
      onDragOver={() => setDragging(true)}
      onDragLeave={() => setDragging(false)}
      onDrop={drop}
    >
      <input
        type="file"
        className="visually-hidden"
        multiple
        accept={ACCEPT}
        aria-describedby="picker-help"
        onChange={(event) => {
          const files = Array.from(event.target.files ?? [])
          event.target.value = '' // 同じファイルをもう一度選べるようにする
          if (files.length > 0) onAdd(files)
        }}
      />
      <span className="picker-title">画像を選択</span>
      <span id="picker-help" className="muted">
        ここにドロップしても追加できます。PNG・JPEG・WebP・AVIF・TIFF・HEIC
        {maxBytes !== null && `、1ファイル${formatBytes(maxBytes)}まで`}
      </span>
    </label>
  )
}
