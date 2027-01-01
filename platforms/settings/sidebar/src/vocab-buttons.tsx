import { flushSync } from 'react-dom'
import { createRoot } from 'react-dom/client'
import { GlassTabs } from './components/liquid-glass/glass-tabs'
import { GlassButton } from './components/liquid-glass/glass-button'

type Options = {
  class: string
  disabled?: boolean
  onclick: () => void
  [key: string]: unknown
}

type State = { label?: string; disabled?: boolean }
const controls = new WeakMap<HTMLElement, { update?: (state: State) => void; unmount: () => void }>()

// 詞彙頁只重畫改動的區塊。排序時移動的列仍在頁面上，只有真正移除的控制項需要卸載。
const removed = new MutationObserver(records => {
  for (const record of records) {
    for (const node of record.removedNodes) {
      if (!(node instanceof HTMLElement) || node.isConnected) continue
      controls.get(node)?.unmount()
      for (const host of node.querySelectorAll<HTMLElement>('.vbtn, .vocab-tabs')) controls.get(host)?.unmount()
    }
  }
})

function mount({ class: kind, onclick, disabled, ...attrs }: Options, label = '') {
  const host = document.createElement('span')
  host.className = 'vbtn'
  host.dataset.variant = kind
  const root = createRoot(host)
  const state: State = { label, disabled }
  function update(next: State) {
    Object.assign(state, next)
    const solid = kind === 'primary' || kind === 'undo'
    const content = kind === 'disclosure'
      ? <><span aria-hidden="true">{attrs['aria-expanded'] === 'true' ? '▾' : '▸'}</span> {state.label}</>
      : state.label
    flushSync(() => root.render(
      <GlassButton
        {...attrs}
        data-variant={kind}
        size={kind === 'primary' ? 'md' : 'sm'}
        material={solid ? 'tinted' : 'clear'}
        surface={kind === 'undo' ? 'frosted' : undefined}
        className={`w-fit max-w-full ${solid ? 'bg-black text-white' : ''}`}
        disabled={state.disabled}
        onClick={() => { onclick() }}
      >
        {content}
      </GlassButton>
    ))
  }
  controls.set(host, { update, unmount: () => root.unmount() })
  update({})
  return host
}

function update(host: HTMLElement, state: State) {
  controls.get(host)?.update?.(state)
}

function mountTabs(host: HTMLElement, options: { value: string; label: string }[], onChange: (key: string) => void) {
  const root = createRoot(host)
  controls.set(host, { unmount: () => root.unmount() })
  // 先把頁面插入文件，再讓滑動鏡片量測各分類的實際寬度。
  return (value: string) => {
    flushSync(() => root.render(
      <GlassTabs
        aria-label="詞彙分類"
        surface="frosted"
        size="md"
        options={options}
        value={value}
        onValueChange={onChange}
      />
    ))
    host.querySelectorAll<HTMLElement>('[role="radio"]').forEach((item, i) => {
      const key = options[i].value
      item.id = 'vtab-' + key
      item.setAttribute('aria-controls', 'vpanel-' + key)
    })
  }
}

function observe(section: HTMLElement) {
  removed.observe(section, { childList: true, subtree: true })
}

export const vocabButtons = { mount, mountTabs, update, observe }
