import { createRoot } from 'react-dom/client'
import { flushSync } from 'react-dom'
import { createInputController } from '@ui-sdk/react/input'
import { GlassBadge } from './components/liquid-glass/glass-badge'
import { GlassInput } from './components/liquid-glass/glass-input'
import { modeSwitches } from './mode-switches'

const field = createInputController()
const root = createRoot(document.getElementById('sidebar-search')!)

function SearchIcon() {
  return (
    <svg aria-hidden="true" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round">
      <circle cx="7" cy="7" r="4.5" />
      <path d="M10.5 10.5 14 14" />
    </svg>
  )
}

// 原版徽章即使速度為零仍會重複畫字。讓靜態文字決定寬度，玻璃鋪滿底層。
function SearchShortcut({ mac }: { mac: boolean }) {
  return (
    <kbd id="search-key" className="search-key" aria-hidden="true">
      <GlassBadge
        speed={0}
        tint={1}
        dotColor="transparent"
        className="absolute inset-0 -z-10 w-full! bg-neutral-200"
      >{''}</GlassBadge>
      {mac ? '⌘F' : 'Ctrl F'}
    </kbd>
  )
}

// 平台資訊可能晚於第一次繪製，更新快捷鍵時沿用同一個輸入框。
function renderSearch(mac: boolean) {
  flushSync(() => root.render(
    <GlassInput
      id="search-input"
      controller={field}
      type="search"
      placeholder="搜尋設定"
      aria-controls="search-results"
      aria-keyshortcuts={mac ? 'Meta+F' : 'Control+F'}
      autoComplete="off"
      autoCapitalize="off"
      autoCorrect="off"
      spellCheck={false}
      enterKeyHint="search"
      maxLength={60}
      clearLabel="清除搜尋"
      className="w-full"
      inputClassName="search-input"
      start={<SearchIcon />}
      end={<SearchShortcut mac={mac} />}
    />
  ))
}

window.ZcModeSwitches = modeSwitches
window.ZcSidebarSearch = {
  render: renderSearch,
  setValue: (value: string) => field.setValue(value),
}
