// 「我的詞彙」頁「靈犀學到的」清單底下的「清除學習紀錄」（#301）。不是開關：按了先確認，確認後呼叫 0c-update personal reset -json
// （Rust 的 personal_command）；引擎在跑時由它清空並存檔，沒在跑時直接刪檔，升級前保存的個人詞庫備份一起刪。
// 自訂詞彙不動。只在 settings -json 的 features.personal_reset 為 true（0.2.12 起的 0c-update）時出現（vocab.js 決定）。
// 「我的詞彙」的 DOM 只建一次（vocab.js），這張卡畫在 vocab.js 給的固定容器裡、自己重畫，不靠整頁重畫。
(function () {
  'use strict';

  const TEXT = {
    label: '清除學習紀錄',
    desc: '清掉靈犀從你打字學到的選字習慣。你加的詞與片語不受影響。',
    ask: '清除後，選字會回到剛安裝時的樣子：學到的詞、你選過的寫法、「不再學」的詞與最近用過的符號都會清掉，升級前保存的備份也一併刪除，無法復原。你加的詞與片語不受影響。',
    done: '已清除學習紀錄，選字回到剛安裝時的樣子。',
    busy: '輸入法正在切換，請稍後再試。',
  };

  // 0c-update personal reset -json 的結果 → 提示文字與語氣。
  function resultText(result) {
    if (result && result.ok) return [TEXT.done, 'ok'];
    const error = (result && result.error) || {};
    if (error.code === 'busy') return [TEXT.busy, 'warn'];
    return ['沒有清除完成：' + (error.message || '發生未知的錯誤。'), 'error'];
  }

  window.ZcPersonalResetLogic = { TEXT, resultText };

  // ctx：h、clear、invoke、toast；onDone() 在清除成功後呼叫（vocab.js 重新讀「靈犀學到的」與「不再學的詞」）。
  window.ZcPersonalReset = function (ctx) {
    const { h, clear, invoke, toast } = ctx;
    const copy = ctx.rootWords ? {
      label: TEXT.label,
      desc: '清除常用詞的補全偏好，保留自訂詞彙。',
      ask: '會刪除學習紀錄與升級前的備份，無法復原。手動加入的詞會保留。',
      done: '已清除學習紀錄，自訂詞彙已保留。',
    } : TEXT;
    let root = null;
    let pending = false;

    // 重畫詞彙時保留原本的按鈕，關閉確認視窗後焦點才能回到原處。
    function mount(container) {
      if (root === container) return;
      root = container;
      clear(root);
      const desc = h('div', { class: 'desc' }, copy.desc);
      const trigger = window.ZcVocabButtons.mount({
        class: 'secondary', 'data-focus': 'personal-reset', 'data-k': 'personal-reset',
        'aria-labelledby': 'label-personal-reset', 'aria-haspopup': 'dialog', onclick: requestReset,
      }, '清除…');
      const host = h('div', {});
      root.append(h('div', { class: 'card' }, h('div', { class: 'row' },
        h('div', {}, h('div', { class: 'label', id: 'label-personal-reset' }, copy.label), desc),
        trigger)), host);
      const button = trigger.firstElementChild;
      const confirm = window.ZcResetDialog.mount(host, copy, button);

      async function requestReset() {
        // 確認視窗開啟到指令完成前只接受一次，避免快速連按重複排入清除。
        if (pending) return;
        pending = true;
        try {
          if (!(await confirm())) return;
          window.ZcVocabButtons.update(trigger, { disabled: true, label: '清除中…' });
          desc.textContent = copy.desc;
          const [text, kind] = resultText(await invoke('personal_command', { action: 'reset' }));
          toast(kind === 'ok' ? copy.done : text, kind);
          if (kind !== 'ok') return;
          desc.textContent = copy.done;
        } catch (error) {
          toast('沒有清除完成：' + error, 'error');
          return;
        } finally {
          pending = false;
          window.ZcVocabButtons.update(trigger, { disabled: false, label: '清除…' });
          button.focus();
        }
        if (ctx.onDone) ctx.onDone();
      }
    }

    return { mount };
  };
})();
