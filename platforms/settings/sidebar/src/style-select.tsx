import { flushSync } from 'react-dom'
import { createRoot } from 'react-dom/client'
import { GlassSelect, type GlassSelectOption } from './components/liquid-glass/glass-select'

type StyleChoice = {
  options: GlassSelectOption[]
  value: string | null
  disabled: boolean
  onValueChange: (value: string) => void
}

const host = document.createElement('div')
const root = createRoot(host)
let closing: MutationObserver | null = null

// UI SDK 在收合動畫結束、清單卸載後才移除 aria-controls。
function deferUntilClosed(resume: () => void) {
  const trigger = host.querySelector('button[aria-controls]')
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
function mount({ options, value, disabled, onValueChange }: StyleChoice) {
  closing?.disconnect()
  closing = null
  flushSync(() => root.render(
    <GlassSelect
      key={value}
      label="輸入風格"
      surface="frosted"
      tempo="quick"
      className="w-full!"
      options={options}
      defaultValue={value}
      disabled={disabled}
      onValueChange={(next) => {
        if (next !== null) onValueChange(next)
      }}
    />
  ))
  host.querySelector('button')!.dataset.focus = 'style-choice'
  return host
}

function releaseUnused() {
  if (!host.isConnected || host.closest('[hidden]')) {
    closing?.disconnect()
    closing = null
    root.render(null)
  }
}

export const styleSelect = { mount, releaseUnused, deferUntilClosed }
