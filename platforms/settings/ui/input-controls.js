// 四個輸入設定頁共用的控制項。預覽只用設定值和固定範例，不送按鍵給引擎。
(function () {
  'use strict';

  window.ZcInputControls = function ({ h, labels, candidates, isMac, resume, glass, styleChoice }) {
    const tabs = new Set(['toggle-key', 'start-mode', 'mode-memory',
      'candidate-layout', 'candidate-rows', 'candidate-size', 'style-page-size', 'selection', 'candidate-cursor', 'dayi-keys']);
    const dropdown = new Set(['keyboard-layout', 'selection-keys', 'shift-symbol-halfwidth', 'cjk-latin-space']);
    const label = (item, value) => item.value_labels?.[value] || labels[value] || value;
    let lastTap = null;
    let fullPage = false;

    // 只在這個按鈕上量時間，不攔截實體 Shift 或其他程式的快捷鍵。
    function trial(key, disabled) {
      const result = h('div', { class: 'trial-result', role: 'status' });
      const button = h('button', {
        type: 'button', class: 'trial-key', disabled, 'data-focus': 'shift-trial',
        'aria-label': '按住再放開，模擬單按 ' + key,
      }, '⇧ ', key);
      const help = '按住左邊按鈕再放開，或在按鈕上按住空白鍵。';
      const node = h('div', { class: 'setting-preview trial' }, button, result);
      let active = null;
      let started, limit;
      function show(ms) {
        limit = ms;
        if (active !== null) return;
        if (lastTap === null) {
          result.replaceChildren(h('strong', {}, '試按看看　'), help);
          return;
        }
        const ok = lastTap <= ms;
        result.replaceChildren('上次按了 ' + (lastTap / 1000).toFixed(3) + ' 秒　',
          h('strong', { class: ok ? 'status-ok' : 'status-warn' }, ok ? '會切換中英' : '超過時限，不切換'),
          h('div', {}, '調整時限就能比較同一次按壓的結果。'));
      }
      function start(id) {
        if (active !== null || disabled) return;
        active = id;
        started = performance.now();
        button.classList.add('holding');
        window.addEventListener('blur', cancel);
        result.textContent = '按住中… 放開看看結果。';
      }
      function finish(id, save) {
        if (active === null || id !== active) return;
        if (save) lastTap = Math.round(performance.now() - started);
        active = null;
        window.removeEventListener('blur', cancel);
        button.classList.remove('holding');
        show(limit);
        resume();
      }
      function cancel() { finish(active, false); }
      button.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || !e.isPrimary) return;
        button.setPointerCapture(e.pointerId);
        start(e.pointerId);
      });
      button.addEventListener('pointerup', (e) => finish(e.pointerId, true));
      button.addEventListener('lostpointercapture', (e) => finish(e.pointerId, false));
      button.addEventListener('blur', cancel);
      button.addEventListener('keydown', (e) => {
        if (e.key !== ' ' && e.key !== 'Enter') return;
        e.preventDefault();
        if (!e.repeat) start(e.key);
      });
      button.addEventListener('keyup', (e) => finish(e.key, true));
      return { node, show };
    }

    function timing(item, shown, attrs, commit, toggle, step) {
      const values = item.values;
      const name = toggle && toggle.value !== 'both' ? label(toggle, toggle.value) : 'Shift';
      const test = item.disabled ? null : trial(name, attrs.disabled);
      const { host, input, current } = glass.slider({
        key: item.key, value: shown, disabled: attrs.disabled, title: attrs.title,
        min: Number(values[0]), max: Number(values[values.length - 1]), step, display, commit, resume,
      });
      function choose(value) {
        input.focus();
        if (value !== shown) commit(value);
      }
      const ticks = values.map((value) => h('button', {
        type: 'button', tabindex: '-1', disabled: attrs.disabled, 'aria-label': label(item, value),
        onclick: () => choose(value),
      }, String(Number(value) / 1000)));
      function display(value) {
        input.setAttribute('aria-valuetext', label(item, value));
        ticks.forEach((tick, i) => tick.classList.toggle('current', value === values[i]));
        test?.show(Number(value));
      }
      display(current);
      return h('div', { class: 'tap-control' },
        h('div', { class: 'tap-scale' }, host, h('div', { class: 'tap-ticks' }, ...ticks)),
        test?.node);
    }

    function choice(item, shown, disabled, copy, commit, items) {
      const { key, values = [] } = item;
      const group = { 'aria-labelledby': 'label-' + key, disabled, title: copy };
      const attrs = { ...group, name: key, 'data-focus': key };
      if (tabs.has(key) || dropdown.has(key) || key.startsWith('style-')) {
        const options = values.map((value) => ({ value, label: label(item, value) }));
        const props = { key, label: item.label || key, value: shown, disabled, title: copy, options };
        if (tabs.has(key)) return glass.tabs({ ...props, commit });
        return styleChoice({ ...props, onValueChange: (value) => {
          if (!disabled && value !== shown) commit(value);
        } });
      }
      // 只有等距且遞增的數值才用滑桿。新舊契約的其他選項照原樣列出。
      if (key === 'shift-tap-ms' && values.includes(shown)) {
        const step = Number(values[1]) - Number(values[0]);
        if (Number.isInteger(step) && step > 0 && values.every((v, i) => v === String(Number(values[0]) + i * step))) {
          return timing(item, shown, attrs, commit, items.find((other) => other.key === 'toggle-key'), step);
        }
      }
      return h('fieldset', { ...group, class: 'choices' },
        ...values.map((value) => h('label', {},
          h('input', {
            type: 'radio', name: key, value, checked: shown === value, 'data-focus': key + ':' + value,
            onclick: copy ? (e) => { e.preventDefault(); if (value !== shown) commit(value); } : null,
            onchange: () => commit(value),
          }), h('span', {}, label(item, value)))));
    }

    // 同核心：選字鍵分在鍵盤幾排時每排四個。
    const fourPerRow = ['1234qweras', 'qwerasdfzx', 'asdfzxcvbn'];

    function candidatePreview(items) {
      const get = (key) => {
        const item = items.find((i) => i.key === key);
        return item?.effective || item?.value;
      };
      const keys = get('selection-keys') || '1234567890';
      const layout = get('candidate-layout');
      const size = get('candidate-size');
      const perPage = Number(get('style-page-size')) || 10;
      const rows = layout === 'grid' ? Number(get('candidate-rows')) || 2 : 2;
      // 四排以上時每兩排共用一組選字鍵，每頁 8 個的鍵排成 4＋4。
      const columns = fourPerRow.includes(keys) || (rows > 2 && perPage === 8) ? 4 : 5;
      const count = rows > 2 ? rows * columns : perPage;
      const keyed = rows > 2 ? Math.min(perPage, columns * 2) : perPage;
      const list = h('div', { class: 'candidate-example' });
      if (isMac()) list.classList.add('macos');
      list.classList.add(layout === 'grid' ? (columns === 4 ? 'four' : 'five') : layout === 'horizontal' ? 'across' : 'down');
      if (size === 'large' || size === 'extra-large') list.classList.add(size);
      const button = h('button', {
        type: 'button', class: 'link', 'data-focus': 'candidate-preview',
        onclick: () => { fullPage = !fullPage; draw(); },
      });
      function draw() {
        const n = fullPage || layout === 'grid' ? count : layout === 'horizontal' ? 5 : 3;
        button.textContent = fullPage ? '收合預覽' : '看整頁';
        button.setAttribute('aria-expanded', String(fullPage));
        // 讓 CSS 以同頁最寬的鍵標對齊，未標鍵的候選字也保留相同縮排。
        const pageKeys = keys.slice(0, Math.min(n, keyed));
        const letters = Array.from(pageKeys.replace(/[0-9]/g, '')).join('\n');
        const numbers = Array.from(pageKeys.replace(/[^0-9]/g, '')).join('\n');
        list.replaceChildren(...Array.from(candidates().slice(0, n), (c, i) => {
          const key = pageKeys[i] || '';
          return h('span', {}, h('i', { 'aria-hidden': 'true', 'data-letters': letters, 'data-numbers': numbers }),
            h('small', { class: /^[0-9]$/.test(key) ? 'number' : null }, key), c);
        }));
      }
      draw();
      return h('div', { class: 'setting-preview candidate-preview' },
        h('div', { class: 'candidate-caption' }, '排列預覽', layout !== 'grid' ? button : null),
        h('div', { class: 'candidate-scroll' }, list));
    }

    return { choice, candidatePreview };
  };
})();
