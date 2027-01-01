import { createRoot } from 'react-dom/client'
import { flushSync } from 'react-dom'
import { createInputController } from '@ui-sdk/react/input'
import { GlassLayer } from './components/liquid-glass/glass-layer'
import { GlassInput } from './components/liquid-glass/glass-input'
import { styleSelect } from './style-select'
import { overviewButtons } from './overview-buttons'
import { settingsSwitches } from './mode-switches'
import { shiftControls } from './shift-controls'
import { notifications } from './notifications'
import { resetDialog } from './reset-dialog'
import { vocabButtons } from './vocab-buttons'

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

// 快捷鍵文字決定徽章寬度，GlassLayer 提供 hybrid 表面。
function SearchShortcut({ mac }: { mac: boolean }) {
  return (
    <kbd id="search-key" data-glass-host="" className="search-key rounded-full bg-neutral-300" aria-hidden="true">
      <GlassLayer surface="hybrid" swell={false} pull={false} />
      {mac ? '⌘F' : 'Ctrl F'}
    </kbd>
  )
}

// 平台資訊可能晚於第一次繪製，更新快捷鍵時沿用同一個輸入框。
function renderSearch(mac: boolean) {
  flushSync(() => root.render(
    <GlassInput
      surface="frosted"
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

window.ZcStyleSelect = styleSelect
window.ZcOverviewButtons = overviewButtons
window.ZcSettingsSwitches = settingsSwitches
window.ZcShiftControls = shiftControls
window.ZcNotifications = notifications
window.ZcResetDialog = resetDialog
window.ZcVocabButtons = vocabButtons
window.ZcSidebarSearch = {
  render: renderSearch,
  setValue: (value: string) => field.setValue(value),
}
