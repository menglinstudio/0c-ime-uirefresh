// 僅由 preview.py 注入。所有操作都留在這份頁面的記憶體，重新載入即可重設。
(() => {
  'use strict';
  const settings = window.ZC_PREVIEW;
  const initial = structuredClone(settings);
  window.ZC_PRODUCT = settings.product;
  const profiles = settings.profiles;
  const fields = new Map(settings.items.map(item => [item.key, item]));
  const get = key => fields.get(key)?.value;
  const ok = {ok: true, apply: {state: 'applied'}};
  const fail = message => ({ok: false, error: {message}});
  const now = () => Math.floor(Date.now() / 1000);
  const status = {
    schema: settings.schema, installed: '0.9.12-dev.1', mode: 'auto',
    features: {...settings.features, update_mode: true, update_notes: true},
    runtime: {state: 'running', version: '0.9.12-dev.1'},
    update: {state: 'never_checked'},
  };

  // 讓示範一開始就能操作 Shift 時限，也保留內建習慣的唯讀與複製流程。
  function select(profile) {
    profiles.active = profiles.running = profile.id;
    profiles.pending = false;
    for (const item of settings.items) {
      if (Object.hasOwn(profile.values, item.key)) {
        item.value = profile.values[item.key];
        item.locked = profile.builtin;
      }
    }
    sync();
  }

  function profileCommand({action, id, name}) {
    let profile = profiles.items.find(p => p.id === id);
    if (!profile) return fail('找不到這個輸入習慣。');
    if (action === 'copy' || action === 'rename') {
      if (!name || profiles.items.some(p => p.name === name && (action === 'copy' || p.id !== id)))
        return fail('請使用其他名稱。');
    }
    if (action === 'copy') {
      profile = {...structuredClone(profile), id: crypto.randomUUID(), name, builtin: false, source: id};
      profiles.items.push(profile);
      select(profile);
    } else if (action === 'select') select(profile);
    else if (action === 'rename' && !profile.builtin) profile.name = name;
    else if (action === 'delete' && !profile.builtin && id !== profiles.active)
      profiles.items = profiles.items.filter(p => p.id !== id);
    else return fail('目前無法執行這個操作。');
    return {...ok, profiles};
  }

  function sync() {
    const layout = get('keyboard-layout');
    const active = profiles.items.find(p => p.id === profiles.active);
    for (const item of settings.items) {
      item.running = item.value;
      item.pending = false;
      item.disabled = false;
      delete item.disabled_reason;
      delete item.disabled_by;
      delete item.effective;
      if (!active.builtin && Object.hasOwn(active.values, item.key)) active.values[item.key] = item.value;
    }
    function block(key, by, reason, effective) {
      const item = fields.get(key);
      if (!item || item.disabled) return;
      Object.assign(item, {disabled:true, disabled_by:by, disabled_reason:reason, effective});
    }
    if (get('toggle-key') === 'none') {
      block('start-mode', 'toggle-key', '不用 Shift 切換時固定從注音開始', 'zhuyin');
      block('shift-tap-ms', 'toggle-key', '不用 Shift 切換時不作用');
    }
    if (get('shift-symbol-halfwidth') === 'all') {
      block('ctrl-punctuation', 'shift-symbol-halfwidth', '全部符號鍵打半形時固定開啟', 'on');
      if (!['pinyin', 'xiaohe'].includes(layout))
        block('toneless', 'shift-symbol-halfwidth', '全部符號鍵打半形時關閉');
    }
    if (get('style-punctuation') !== '0c') block('toneless', 'style-punctuation', '標點操作不是靈犀時關閉');
    if (layout === 'hsu') block('toneless', 'keyboard-layout', '許氏排列時關閉');
    if (layout === 'eten') {
      block('emoji-shortcut', 'keyboard-layout', '倚天 41 鍵時關閉');
      block('emoji-equals-first', 'keyboard-layout', '倚天 41 鍵時關閉');
    }
    if (layout !== 'standard') block('mixed-input', 'keyboard-layout', '目前的鍵盤排列不支援中英混打');
    if (get('style-shift-space') === 'fullwidth') block('mixed-input', 'style-shift-space', 'Shift＋空白切換寬度時關閉');
    if (get('style-tab') === 'segment') block('mixed-input', 'style-tab', 'Tab 調整斷詞時關閉');
    if (['commit', 'lower'].includes(get('style-shift-letter')))
      block('mixed-input', 'style-shift-letter', 'Shift＋英文字母的操作與中英混打衝突');
    if (get('toneless') === 'on' && !fields.get('toneless')?.disabled) {
      block('mixed-input', 'toneless', '不打聲調時關閉');
      if (!['pinyin', 'xiaohe'].includes(layout)) block('zhuyin-error-hint', 'toneless', '不打聲調時關閉');
    }
    if (get('mixed-input') === 'on' && !fields.get('mixed-input')?.disabled) {
      block('space-selects', 'mixed-input', '中英混打時按 ↓ 選字');
      block('zhuyin-error-hint', 'mixed-input', '中英混打時關閉');
    }
  }

  const base = profiles.items.find(p => p.id === profiles.active);
  const demo = {...structuredClone(base), id:'preview', name:'預覽用自訂習慣', builtin:false, summary:[]};
  demo.values['toggle-key'] = 'both';
  profiles.items.push(demo);
  select(demo);

  function save(pairs) {
    for (const [key, value] of pairs) {
      const item = fields.get(key);
      if (!item || !item.values?.includes(value)) return fail('沒有這個設定選項。');
    }
    for (const [key, value] of pairs) fields.get(key).value = value;
    sync();
    return ok;
  }

  // 預覽資料與正式輸入法的個人詞庫完全分開。
  const words = [{word:'預覽', readings:['ㄩˋ ㄌㄢˇ']}, {word:'LiquidGlass', readings:[]}];
  const phrases = [{id:1, text:'謝謝你的回覆。'}, {id:2, text:'收到，我會再確認。'}];
  let learned = [{word:'設定', reading:'ㄕㄜˋ ㄉㄧㄥˋ', kind:'word'}];
  let forgotten = ['範例'];
  const batches = [];
  const undo = new Map();
  let version = 1, phraseID = 2;
  const readings = {預:'ㄩˋ', 覽:'ㄌㄢˇ', 設:'ㄕㄜˋ', 定:'ㄉㄧㄥˋ', 中:'ㄓㄨㄥ', 文:'ㄨㄣˊ',
    測:'ㄘㄜˋ', 試:'ㄕˋ', 你:'ㄋㄧˇ', 好:'ㄏㄠˇ', 台:'ㄊㄞˊ', 臺:'ㄊㄞˊ', 灣:'ㄨㄢ', 注:'ㄓㄨˋ', 音:'ㄧㄣ'};
  function vocab(req) {
    const {op, texts = [], ids = []} = req;
    const result = extra => structuredClone({ok:true, version, count:words.length, limit:10000,
      phrases, forgotten_count:forgotten.length, ...extra});
    switch (op) {
      case 'status': return result({enabled:true});
      case 'list': {
        const list = words.filter(w => w.word.toLowerCase().includes((req.query || '').toLowerCase()));
        const start = req.offset || 0;
        return result({total:list.length, words:list.slice(start, start + (req.limit || 100))});
      }
      case 'batches': return result(req.batch ? {batch:batches.find(b => b.id === req.batch)} : {batches});
      case 'phrases': return result({phrases});
      case 'learned': return result({learned:learned.map(w => ({...w, vocab:words.some(x => x.word === w.word)}))});
      case 'forgotten': return result({forgotten});
      case 'annotate':
        return result({annotations:texts.map(text => ({text, chars:[...text].map(char => ({
          char, reading:readings[char] || '', options:readings[char] ? [readings[char]] : [],
        }))}))});
      case 'rank': return result({ranks:texts.map(word => ({word, rank:1, total:1}))});
      case 'undo':
      case 'learned-undo': {
        const id = req.batch || req.undo;
        const restore = undo.get(id);
        if (!restore) return fail('這筆預覽操作已復原。');
        restore();
        undo.delete(id);
        const batch = batches.find(b => b.id === id);
        if (batch) batch.undone = true;
        version++;
        return result({batch});
      }
    }

    const changes = [];
    const before = structuredClone({words, phrases, learned, forgotten});
    function add(w) {
      const i = words.findIndex(x => x.word === w.word);
      const after = {word:w.word, readings:w.readings || []};
      changes.push({before:words[i], after});
      if (i < 0) words.unshift(after);
      else words[i] = after;
    }
    switch (op) {
      case 'add': req.words.forEach(add); break;
      case 'readings': add({word:req.text, readings:req.readings}); break;
      case 'remove':
        for (const text of texts) {
          const i = words.findIndex(w => w.word === text);
          if (i >= 0) changes.push({before:words.splice(i, 1)[0]});
        }
        break;
      case 'phrase-add':
        for (const text of texts) {
          const phrase = {id:++phraseID, text};
          phrases.push(phrase);
          changes.push({phrase_after:phrase});
        }
        break;
      case 'phrase-remove':
        for (const id of ids) {
          const i = phrases.findIndex(p => p.id === id);
          if (i >= 0) changes.push({phrase_before:phrases.splice(i, 1)[0]});
        }
        break;
      case 'phrase-move': {
        const i = phrases.findIndex(p => p.id === req.id);
        if (i < 0) return fail('找不到片語。');
        phrases.splice(req.to, 0, phrases.splice(i, 1)[0]);
        return result({version:++version});
      }
      case 'keep':
        learned.filter(x => texts.includes(x.word)).forEach(x => add({word:x.word, readings:[x.reading]}));
        break;
      case 'forget':
      case 'unlearn':
        learned = learned.filter(x => !texts.includes(x.word));
        if (op === 'forget') forgotten = [...new Set([...forgotten, ...texts])];
        break;
      case 'relearn': forgotten = forgotten.filter(x => !texts.includes(x)); break;
      default: return fail('未知的詞彙操作。');
    }
    const id = ++version;
    undo.set(id, () => {
      words.splice(0, words.length, ...before.words);
      phrases.splice(0, phrases.length, ...before.phrases);
      learned = before.learned;
      forgotten = before.forgotten;
    });
    const preview = changes.map(c => (c.after || c.before)?.word || (c.phrase_after || c.phrase_before)?.text);
    const batch = {id, time:now(), source:op === 'keep' ? 'learned' : 'settings',
      op:op === 'keep' ? 'add' : op, count:changes.length, preview, changes};
    if (changes.length) batches.unshift(batch);
    return result({batch, undo:id, changed:texts.length});
  }

  const api = {enabled:false, state:'off', addr:'127.0.0.1:8768'};
  function apiCommand({action, port}) {
    if (action === 'enable') {
      api.enabled = true;
      api.state = 'listening';
      if (port) api.addr = '127.0.0.1:' + port;
    }
    if (action === 'disable') { api.enabled = false; api.state = 'off'; }
    if (action === 'regen' || action === 'regenerate' || (api.enabled && !api.token)) {
      api.token = 'preview-' + crypto.randomUUID();
      api.token_created = now();
    }
    return {...ok, ...api, test:{ok:api.enabled, count:words.length}};
  }

  const models = {schema:1, can_download:true, runtime:{ok:true}, source:'none', need:'download',
    models:[{role:'select', label:'神經選字', size:180000000}, {role:'punct', label:'補標點', size:82000000}]};
  function modelCommand(action) {
    if (action === 'download') models.operation = {phase:'downloading', total_bytes:262000000, done_bytes:0};
    if (action === 'cancel') delete models.operation;
    if (action === 'remove') { models.source = 'none'; models.need = 'download'; }
    if (models.operation) {
      models.operation.done_bytes += 65500000;
      if (models.operation.done_bytes >= models.operation.total_bytes) {
        delete models.operation;
        models.source = 'user';
        models.need = 'none';
      }
    }
    const ready = models.source === 'user';
    for (const model of models.models) model.state = ready ? 'ready' : 'not_installed';
    status.runtime.selection_state = ready ? 'ready' : 'not_installed';
    status.runtime.punctuation_state = status.runtime.selection_state;
    return models;
  }

  function exportText(name, text) {
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([text], {type:'text/plain;charset=utf-8'}));
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
    return {path:'瀏覽器下載／' + name};
  }

  async function invoke(command, args = {}) {
    switch (command) {
      case 'app_info': return {platform:'macos/arm64', version:'本機預覽', mcp_present:true, mcp_path:'0c-mcp-preview'};
      case 'get_settings': return settings;
      case 'get_status': return status;
      case 'set_settings':
        if (args.repair) {
          Object.assign(settings.file, initial.file);
          return ok;
        }
        return save(args.pairs);
      case 'profile_command': return profileCommand(args);
      case 'set_update_mode': status.mode = args.mode; return {...ok, mode:status.mode};
      case 'check_update':
        status.update = {state:'update_available', stage:'found', checked_at:now(),
          target:{version:'0.9.13-dev.1', kind:'shell', sha256:'0'.repeat(64), size:240000000}};
        return {...ok, update:status.update};
      case 'download_update':
        status.update.stage = 'prepared';
        return {...ok, update:status.update};
      case 'install_update':
        status.installed = status.runtime.version = args.version;
        status.update = {state:'up_to_date', checked_at:now()};
        return {...ok, update:status.update};
      case 'update_notes':
        return {ok:true, notes:{kind:status.update.target ? 'update' : 'current', system:'macOS',
          versions:[{version:status.update.target?.version || status.installed, all:['本機預覽：可操作設定選項與切換輸入習慣。']}]}};
      case 'models_command': return modelCommand(args.action);
      case 'vocab_watch':
      case 'vocab_unwatch': return;
      case 'vocab_request': return vocab(args.request);
      case 'api_command': return apiCommand(args);
      case 'personal_command': learned = []; forgotten = []; undo.clear(); version++; return ok;
      case 'export_vocab': return exportText('預覽詞彙.txt', args.text);
      case 'export_summary': return exportText('預覽摘要.json', JSON.stringify({status, settings}, null, 2));
      case 'open_url': {
        const url = new URL(args.url);
        if (url.protocol === 'https:') window.open(url.href, '_blank', 'noopener,noreferrer');
        return;
      }
      default: throw new Error('預覽無法辨識操作：' + command);
    }
  }

  window.__TAURI__ = {core:{invoke:async (...args) => structuredClone(await invoke(...args))}};
  document.addEventListener('DOMContentLoaded', () => {
    const reset = document.createElement('button');
    reset.type = 'button';
    reset.className = 'link small';
    reset.textContent = '重設預覽';
    reset.onclick = () => location.reload();
    const note = document.createElement('div');
    note.className = 'muted small';
    note.append('本機模擬，重新整理即還原。', reset);
    document.querySelector('aside')?.append(note);
  });
})();
