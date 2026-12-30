import { flushSync } from 'react-dom'
import { createRoot, type Root } from 'react-dom/client'
import { GlassTabs } from './components/liquid-glass/glass-tabs'
import { RangeSlider } from './components/liquid-glass/controls/RangeSlider'

type Setting = {
  key: string
  value: string
  disabled: boolean
  title?: string
  commit: (value: string) => void
}

type Timing = Setting & {
  min: number
  max: number
  step: number
  display: (value: string) => void
  resume: () => void
}

type Choice = Setting & { label: string; options: { value: string; label: string }[] }

// 沿用畫布，儲存中先顯示剛選的值，完成後以設定檔回傳的值為準。
const fields = new Map<string, { host: HTMLDivElement; root: Root; pending?: string }>()

function fieldFor({ key, title, disabled }: Setting) {
  if (!fields.has(key)) {
    const host = document.createElement('div')
    fields.set(key, { host, root: createRoot(host) })
  }
  const field = fields.get(key)!
  field.host.title = title || ''
  field.host.inert = disabled
  if (!disabled) field.pending = undefined
  return field
}

function tabs(props: Choice) {
  const { key, label, options, value, disabled, commit } = props
  const field = fieldFor(props)
  const { host, root } = field
  host.className = 'shift-tabs'
  flushSync(() => root.render(
    <GlassTabs
      aria-label={label}
      size="lg"
      options={options.map(({ value, label }) => ({
        value, label: label.replace(/\s*Shift/g, ' ⇧').trim(), 'aria-label': label,
      }))}
      value={field.pending ?? value}
      onValueChange={(next) => {
        if (disabled || next === value) return
        field.pending = next
        queueMicrotask(() => commit(next))
      }}
    />
  ))
  host.querySelectorAll<HTMLButtonElement>('[role="radio"]').forEach((button, index) => {
    const option = options[index].value
    button.dataset.focus = option === (field.pending ?? value) ? key : key + ':' + option
    button.disabled = disabled
  })
  return host
}

function slider(props: Timing) {
  const { key, value, disabled, min, max, step, display, commit, resume } = props
  const field = fieldFor(props)
  const { host, root } = field
  // 拖曳只更新讀數與試按結果，放開才寫入。鍵盤每次移動直接儲存。
  let current = field.pending ?? value
  let pointer: number | null = null

  function save() {
    if (disabled || current === value) return
    field.pending = current
    const next = current
    queueMicrotask(() => commit(next))
  }

  function finish(id: number) {
    if (pointer !== id) return
    pointer = null
    host.classList.remove('holding')
    save()
    resume()
  }

  flushSync(() => root.render(
    <div
      onPointerDownCapture={(event) => {
        if (disabled || event.button !== 0 || !event.isPrimary || pointer !== null) return
        if (!(event.target as Element).closest('[data-slot="slider-track"]')) return
        pointer = event.pointerId
        host.classList.add('holding')
      }}
      onPointerUp={(event) => finish(event.pointerId)}
      onPointerCancel={(event) => finish(event.pointerId)}
      onLostPointerCapture={(event) => finish(event.pointerId)}
    >
      <RangeSlider
        label=""
        showValue={false}
        min={min}
        max={max}
        step={step}
        theme={matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'}
        value={Number(current)}
        color={getComputedStyle(document.documentElement).getPropertyValue('--accent').trim()}
        onChange={(next) => {
          if (disabled || String(next) === current) return
          current = String(next)
          display(current)
          if (pointer === null) save()
        }}
      />
    </div>
  ))
  const input = host.querySelector<HTMLInputElement>('input[type="range"]')!
  input.name = key
  input.dataset.focus = key
  input.setAttribute('aria-labelledby', 'label-' + key)
  input.disabled = disabled
  return { host, input, current }
}

function releaseUnused() {
  for (const [key, field] of fields) {
    if (field.host.isConnected) continue
    field.root.unmount()
    fields.delete(key)
  }
}

export const shiftControls = { tabs, slider, releaseUnused }
