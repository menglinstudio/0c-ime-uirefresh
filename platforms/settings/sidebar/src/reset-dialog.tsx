import { flushSync } from 'react-dom'
import { createRoot } from 'react-dom/client'
import {
  createConfirm,
  GlassDialog,
  GlassDialogClose,
  GlassDialogContent,
  GlassDialogDescription,
  GlassDialogFooter,
  GlassDialogTitle,
} from './components/liquid-glass/glass-dialog'

type ResetPrompt = {
  label: string
  ask: string
}

// 「我的詞彙」保留同一張清除卡片。確認視窗跟著卡片掛載一次，只有「確認清除」回傳 true。
function mount(host: HTMLElement, copy: ResetPrompt, trigger: HTMLButtonElement) {
  const confirm = createConfirm()
  const root = createRoot(host)
  flushSync(() => root.render(
    <GlassDialog alert controller={confirm.controller}>
      <GlassDialogContent finalFocus={trigger}>
        <GlassDialogTitle className="m-0! text-inherit!">{copy.label}？</GlassDialogTitle>
        <GlassDialogDescription className="min-h-0 overflow-y-auto">{copy.ask}</GlassDialogDescription>
        <GlassDialogFooter>
          <GlassDialogClose data-focus="personal-reset-cancel" className="focus-visible:ring-2 focus-visible:ring-[#3291FF]">
            取消
          </GlassDialogClose>
          <GlassDialogClose data-focus="personal-reset-confirm" className="focus-visible:ring-2 focus-visible:ring-[#3291FF]" variant="solid" value="confirm">
            確認清除
          </GlassDialogClose>
        </GlassDialogFooter>
      </GlassDialogContent>
    </GlassDialog>
  ))
  return confirm
}

export const resetDialog = { mount }
