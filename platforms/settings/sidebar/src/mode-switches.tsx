import { useSyncExternalStore } from 'react'
import { flushSync } from 'react-dom'
import { createRoot, type Root } from 'react-dom/client'
import { Switch } from './components/liquid-glass/controls/Switch'

type ModeSwitch = {
  key: string
  checked: boolean
  disabled: boolean
  title: string
  onChange: (next: boolean) => void
}

// 設定頁每次儲存都重建整列。沿用同一個畫布，讓滑動動畫跨過儲存期間。
const fields = new Map<string, { host: HTMLSpanElement; root: Root; pending?: boolean }>()
const dark = matchMedia('(prefers-color-scheme: dark)')

function followTheme(update: () => void) {
  dark.addEventListener('change', update)
  return () => dark.removeEventListener('change', update)
}

function ModeToggle({ checked, disabled, onChange }: Pick<ModeSwitch, 'checked' | 'disabled' | 'onChange'>) {
  const isDark = useSyncExternalStore(followTheme, () => dark.matches)
  return (
    <Switch
      label=""
      theme={isDark ? 'dark' : 'light'}
      color={isDark ? '#737373' : '#262626'}
      checked={checked}
      disabled={disabled}
      onChange={onChange}
    />
  )
}

function mount({ key, checked, disabled, title, onChange }: ModeSwitch) {
  if (!fields.has(key)) {
    const host = document.createElement('span')
    host.className = 'mode-switch'
    fields.set(key, { host, root: createRoot(host) })
  }
  const field = fields.get(key)!
  if (!disabled) field.pending = undefined
  flushSync(() => field.root.render(
    <ModeToggle
      checked={field.pending ?? checked}
      disabled={disabled}
      onChange={(next) => {
        if (next === checked) return
        field.pending = next
        onChange(next)
      }}
    />
  ))
  // 原版 Switch 的屬性只提供內建標籤，這裡沿用設定列的名稱與焦點識別碼。
  const button = field.host.querySelector('button')!
  button.dataset.focus = key
  button.setAttribute('aria-labelledby', 'label-' + key)
  button.removeAttribute('aria-describedby')
  button.title = title
  return field.host
}

function releaseUnused() {
  for (const [key, field] of fields) {
    if (field.host.isConnected && !field.host.closest('[hidden]')) continue
    field.root.unmount()
    fields.delete(key)
  }
}

export const modeSwitches = { mount, releaseUnused }
