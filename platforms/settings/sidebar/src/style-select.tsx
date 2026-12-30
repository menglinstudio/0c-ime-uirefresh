import { flushSync } from 'react-dom'
import { createRoot, type Root } from 'react-dom/client'
import { GlassSelect, type GlassSelectOption } from './components/liquid-glass/glass-select'

type Choice = {
  key?: string
  label?: string
  title?: string
  options: GlassSelectOption[]
  value: string | null
  disabled: boolean
  onValueChange: (value: string) => void
}

const menus = new Map<string, { host: HTMLDivElement; root: Root }>()
let closing: MutationObserver | null = null

// UI SDK 在收合動畫結束、清單卸載後才移除 aria-controls。
function deferUntilClosed(resume: () => void) {
  const trigger = document.querySelector('.style-card button[aria-controls], .shortcut-select button[aria-controls]')
  if (!trigger) return false
  if (!closing) {
    closing = new MutationObserver(() => {
      if (trigger.hasAttribute('aria-controls')) return
      closing?.disconnect()
      closing = null
      resume()
    })
    closing.observe(trigger, { attributes: true, attributeFilter: ['aria-controls'] })
  }
  return true
}

// 設定頁會定期重畫，沿用同一個選單以保留展開狀態與鍵盤焦點。
function mount({ key = 'style-choice', label = '輸入風格', title, options, value, disabled, onValueChange }: Choice) {
  if (!menus.has(key)) {
    const host = document.createElement('div')
    menus.set(key, { host, root: createRoot(host) })
  }
  const { host, root } = menus.get(key)!
  const shortcut = key !== 'style-choice'
  host.className = shortcut ? 'shortcut-select' : ''
  host.title = title || ''
  closing?.disconnect()
  closing = null
  flushSync(() => root.render(
    <GlassSelect
      key={value}
      label={label}
      surface="frosted"
      tempo="quick"
      className={shortcut ? 'w-full! [&>:first-child]:sr-only' : 'w-full!'}
      options={options}
      defaultValue={value}
      disabled={disabled}
      onValueChange={(next) => {
        if (next !== null) onValueChange(next)
      }}
    />
  ))
  host.querySelector('button')!.dataset.focus = key
  return host
}

function releaseUnused() {
  for (const [key, { host, root }] of menus) {
    if (host.isConnected && !host.closest('[hidden]')) continue
    closing?.disconnect()
    closing = null
    root.unmount()
    menus.delete(key)
  }
}

export const styleSelect = { mount, releaseUnused, deferUntilClosed }
