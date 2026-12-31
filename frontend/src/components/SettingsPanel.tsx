import { EFFORT_LABELS, formatLabel, JXL_SUPPORT_NOTICE, MODE_LABELS } from '../messages'
import type { Effort, FormatInfo, Settings } from '../types'

interface Props {
  formats: FormatInfo[]
  settings: Settings
  onChange: (settings: Settings) => void
}

export function SettingsPanel({ formats, settings, onChange }: Props) {
  const modes = formats.find((info) => info.format === settings.format)?.modes ?? [settings.mode]
  const set = (changes: Partial<Settings>) => onChange({ ...settings, ...changes })

  const changeFormat = (format: string) => {
    const info = formats.find((candidate) => candidate.format === format)
    if (info) set({ format, mode: info.default_mode })
  }

  return (
    <fieldset className="settings" disabled={formats.length === 0}>
      <legend>変換の設定</legend>
      <div className="field">
        <label htmlFor="format">出力形式</label>
        <select
          id="format"
          value={settings.format}
          aria-describedby={settings.format === 'jxl' ? 'format-help' : undefined}
          onChange={(event) => changeFormat(event.target.value)}
        >
          {formats.length === 0 && <option value={settings.format}>{formatLabel(settings.format)}</option>}
          {formats.map(({ format }) => (
            <option key={format} value={format}>
              {formatLabel(format)}
            </option>
          ))}
        </select>
        {settings.format === 'jxl' && (
          <span id="format-help" className="muted">
            {JXL_SUPPORT_NOTICE}
          </span>
        )}
      </div>

      <div className="field" role="radiogroup" aria-labelledby="mode-label">
        <span id="mode-label" className="field-label">モード</span>
        {modes.length === 1 ? (
          <span className="fixed-value">{MODE_LABELS[modes[0]]}のみ</span>
        ) : (
          <span className="choices">
            {modes.map((mode) => (
              <label key={mode} className="choice">
                <input
                  type="radio"
                  name="mode"
                  checked={settings.mode === mode}
                  onChange={() => set({ mode })}
                />
                {MODE_LABELS[mode]}
              </label>
            ))}
          </span>
        )}
      </div>

      {settings.mode === 'lossy' && (
        <div className="field">
          <label htmlFor="quality">画質（1〜100）</label>
          <span className="choices">
            <input
              id="quality"
              type="range"
              min={1}
              max={100}
              value={settings.quality}
              onChange={(event) => set({ quality: Number(event.target.value) })}
            />
            {/* スライダー自体が値を読み上げるので、数字は見た目だけ。 */}
            <span className="quality-value" aria-hidden="true">{settings.quality}</span>
          </span>
        </div>
      )}

      <div className="field">
        <label htmlFor="effort">圧縮の手間</label>
        <select
          id="effort"
          value={settings.effort}
          onChange={(event) => set({ effort: event.target.value as Effort })}
        >
          {Object.entries(EFFORT_LABELS).map(([effort, label]) => (
            <option key={effort} value={effort}>
              {label}
            </option>
          ))}
        </select>
      </div>

      {settings.format === 'jpeg' && (
        <div className="field">
          <label htmlFor="background">透明部分の背景色</label>
          <input
            id="background"
            type="color"
            value={settings.background}
            onChange={(event) => set({ background: event.target.value })}
          />
        </div>
      )}

      <label className="choice field-wide">
        <input
          type="checkbox"
          checked={settings.stripExif}
          onChange={(event) => set({ stripExif: event.target.checked })}
        />
        EXIF（撮影日時や位置情報など）を削除する
      </label>
    </fieldset>
  )
}
