import { flushSync } from 'react-dom'
import { createRoot, type Root } from 'react-dom/client'
import { Button } from '@ui-sdk/react/button'
import { GlassLayer, GlassSwap } from './components/liquid-glass/glass-layer'

const buttons = new Map<HTMLSpanElement, Root>()

type ButtonAttrs = {
  class: string
  onclick: () => void
  disabled?: boolean
  'data-focus'?: string
  'aria-label'?: string
  'aria-describedby'?: string
}

function mount({ class: _variant, onclick, ...attrs }: ButtonAttrs, label: string) {
  const host = document.createElement('span')
  host.className = 'inline-flex align-middle'
  const root = createRoot(host)
  buttons.set(host, root)
  flushSync(() => root.render(
    <Button
      data-glass-host=""
      className="inline-flex h-10 items-center justify-center rounded-full bg-yellow-500 px-5 text-sm text-neutral-900 font-medium whitespace-nowrap cursor-pointer select-none focus-visible:ring-2 focus-visible:ring-[#3291FF] focus-visible:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-40 aria-disabled:opacity-40"
      onClick={() => { onclick() }}
      {...attrs}
    >
      <GlassLayer material="clear" surface="frosted" tint={1} look={{ color: 'var(--color-yellow-500)' }} />
      <GlassSwap>{label}</GlassSwap>
    </Button>
  ))
  return host
}

function releaseUnused() {
  for (const [host, root] of buttons) {
    if (host.isConnected) continue
    root.unmount()
    buttons.delete(host)
  }
}

export const overviewButtons = { mount, releaseUnused }
