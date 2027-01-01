import { flushSync } from 'react-dom'
import { createRoot } from 'react-dom/client'
import { GlassButton } from './components/liquid-glass/glass-button'
import { GlassCard } from './components/liquid-glass/glass-card'
import {
  createToaster, GlassToast, GlassToastClose, GlassToaster, GlassToastTitle,
} from './components/liquid-glass/glass-toast'

const toaster = createToaster()
const root = createRoot(document.getElementById('settings-notifications')!)
flushSync(() => root.render(
  <GlassToaster
    toaster={toaster}
    aria-label="設定通知"
    labels={{ less: '收合', clear: '全部清除' }}
    maxVisible={1}
    gather={false}
    className="settings-notifications"
  >
    {(item) => (
      <GlassToast className="settings-toast">
        <GlassToastTitle className="min-w-0 flex-1">
          <span id="toast">{item.title}</span>
        </GlassToastTitle>
        <GlassToastClose>關閉</GlassToastClose>
      </GlassToast>
    )}
  </GlassToaster>
))

function toast(message: string, kind: string) {
  // 固定識別碼：更新畫面上的訊息並重新計時，避免操作連續觸發時堆疊。
  toaster({
    id: 'settings-notice',
    title: message,
    type: kind === 'error' ? 'error' : kind === 'warn' ? 'warning' : 'success',
    priority: 'polite',
    duration: kind === 'ok' ? 5000 : 12000,
  })
}

// 復原列跟著詞彙頁顯示、隱藏。倒數與操作仍由 vocab.js 管理，其他通知不會蓋掉它。
function mountUndo(host: HTMLElement) {
  const root = createRoot(host)
  return (message?: string, onUndo?: () => void) => {
    // 刪除項目後，呼叫端會立即把鍵盤焦點交給「復原」。
    flushSync(() => root.render(onUndo ? (
      <GlassCard className="relative flex items-center gap-4 rounded-[22px] py-2 pr-3 pl-5">
        <span className="min-w-0 [overflow-wrap:anywhere]">{message}</span>
        <GlassButton size="sm" surface="frosted" material="tinted" className="w-fit bg-black text-white" onClick={onUndo}>復原</GlassButton>
      </GlassCard>
    ) : null))
    return host.querySelector('button')
  }
}

export const notifications = { toast, mountUndo }
