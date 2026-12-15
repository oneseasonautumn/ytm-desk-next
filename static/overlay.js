(function () {
  const byId = id => document.getElementById(id);
  const originalEl = byId('original');
  const romanizedEl = byId('romanized');
  const translatedEl = byId('translated');
  const hintEl = byId('hint');
  const toolbarEl = byId('edit-toolbar');
  const dragPillEl = byId('drag-pill');
  const lyricContentEl = byId('lyric-content');
  const appearancePanel = byId('appearance-panel');

  const widthInput = byId('width-range');
  const widthOut = byId('width-out');
  const opacityInput = byId('opacity-range');
  const opacityOut = byId('opacity-out');
  const bgOpacityInput = byId('bg-opacity-range');
  const bgOpacityOut = byId('bg-opacity-out');
  const colorPick = byId('color-pick');
  const layoutSel = byId('layout-sel');
  const alignSel = byId('align-sel');
  const chkTrans = byId('chk-trans');
  const chkRom = byId('chk-rom');
  const offsetValEl = byId('offset-val');
  const swatches = [...document.querySelectorAll('.swatch')];

  const invoke = (cmd, args) => {
    const fn =
      (window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke) ||
      (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke);
    return fn ? fn(cmd, args || {}) : Promise.resolve();
  };

  const i18nOverlay = {
    'zh-CN': {
      drag: '拖动以移动位置', center: '居中', done: '完成', close: '关闭',
      appearance: '外观设置', hint: '方向键1px · Esc锁定', width: '窗口宽度',
      widthLess: '减小窗口宽度', widthMore: '增大窗口宽度',
      horiz: '横排', vert: '竖排', left: '靠左', right: '靠右',
      fontLess: '减小字号', fontMore: '增大字号',
      opacity: '字体透明度', bgOpacity: '背景透明度', rom: '罗马音', trans: '译文',
      offsetTip: '调整当前曲目歌词时间轴', offsetMinus: '歌词延后 0.5 秒', offsetReset: '点击归零', offsetPlus: '歌词提前 0.5 秒',
    },
    'zh-TW': {
      drag: '拖動以移動位置', center: '置中', done: '完成', close: '關閉',
      appearance: '外觀設定', hint: '方向鍵1px · Esc鎖定', width: '視窗寬度',
      widthLess: '減小視窗寬度', widthMore: '增大視窗寬度',
      horiz: '橫排', vert: '直排', left: '靠左', right: '靠右',
      fontLess: '減小字級', fontMore: '增大字級',
      opacity: '字體透明度', bgOpacity: '背景透明度', rom: '羅馬音', trans: '譯文',
      offsetTip: '調整目前曲目歌詞時間軸', offsetMinus: '歌詞延後 0.5 秒', offsetReset: '點擊歸零', offsetPlus: '歌詞提前 0.5 秒',
    },
    'en': {
      drag: 'Drag to move', center: 'Center', done: 'Done', close: 'Close',
      appearance: 'Appearance', hint: 'Arrows 1px · Esc lock', width: 'Width',
      widthLess: 'Decrease width', widthMore: 'Increase width',
      horiz: 'Horizontal', vert: 'Vertical', left: 'Left', right: 'Right',
      fontLess: 'Smaller font', fontMore: 'Larger font',
      opacity: 'Text opacity', bgOpacity: 'Background opacity', rom: 'Romanized', trans: 'Translation',
      offsetTip: 'Adjust lyric timing offset', offsetMinus: 'Delay 0.5s', offsetReset: 'Click to reset', offsetPlus: 'Advance 0.5s',
    },
    'ja': {
      drag: 'ドラッグで移動', center: '中央', done: '完了', close: '閉じる',
      appearance: '外観設定', hint: '矢印1px · Escでロック', width: 'ウィンドウ幅',
      widthLess: '幅を狭くする', widthMore: '幅を広くする',
      horiz: '横書き', vert: '縦書き', left: '左揃え', right: '右揃え',
      fontLess: '文字を小さく', fontMore: '文字を大きく',
      opacity: '文字の不透明度', bgOpacity: '背景の不透明度', rom: 'ローマ字', trans: '翻訳',
      offsetTip: '歌詞タイミングを調整', offsetMinus: '0.5秒遅らせる', offsetReset: 'クリックでリセット', offsetPlus: '0.5秒早める',
    },
    'ko': {
      drag: '드래그하여 이동', center: '가운데', done: '완료', close: '닫기',
      appearance: '모양 설정', hint: '방향키 1px · Esc 잠금', width: '창 너비',
      widthLess: '너비 줄이기', widthMore: '너비 늘리기',
      horiz: '가로', vert: '세로', left: '왼쪽', right: '오른쪽',
      fontLess: '글꼴 작게', fontMore: '글꼴 크게',
      opacity: '글자 투명도', bgOpacity: '배경 투명도', rom: '로마자', trans: '번역',
      offsetTip: '가사 싱크 조절', offsetMinus: '0.5초 늦추기', offsetReset: '클릭하여 초기화', offsetPlus: '0.5초 앞당기기',
    },
    'ms': {
      drag: 'Seret untuk alih', center: 'Tengah', done: 'Selesai', close: 'Tutup',
      appearance: 'Penampilan', hint: 'Anak panah 1px · Esc kunci', width: 'Lebar',
      widthLess: 'Kurangkan lebar', widthMore: 'Tambah lebar',
      horiz: 'Mendatar', vert: 'Menegak', left: 'Kiri', right: 'Kanan',
      fontLess: 'Kecilkan fon', fontMore: 'Besarkan fon',
      opacity: 'Kelegapan teks', bgOpacity: 'Kelegapan latar', rom: 'Romanisasi', trans: 'Terjemahan',
      offsetTip: 'Laras masa lirik', offsetMinus: 'Lewatkan 0.5s', offsetReset: 'Klik untuk set semula', offsetPlus: 'Awalkan 0.5s',
    },
  };

  function applyOverlayI18n() {
    let loc = 'zh-CN';
    try { loc = localStorage.getItem('next-language') || 'zh-CN'; } catch {}
    const d = i18nOverlay[loc] || i18nOverlay['zh-CN'];
    if (dragPillEl) dragPillEl.textContent = d.drag;
    const setTxt = (sel, txt) => { const el = document.querySelector(sel); if (el) el.textContent = txt; };
    setTxt('#reset-pos', d.center);
    setTxt('#lock', d.done);
    setTxt('#close-btn', d.close);
    const sum = document.querySelector('#appearance-panel summary');
    if (sum && sum.firstChild) sum.firstChild.textContent = d.appearance + ' ';
    setTxt('#appearance-panel .panel-hint', d.hint);
    const wt = document.querySelector('.width-title');
    if (wt && wt.firstChild) wt.firstChild.textContent = d.width + ' ';
    byId('width-less')?.setAttribute('aria-label', d.widthLess);
    byId('width-more')?.setAttribute('aria-label', d.widthMore);
    setTxt('#layout-sel option[value="horizontal"]', d.horiz);
    setTxt('#layout-sel option[value="vertical"]', d.vert);
    setTxt('#align-sel option[value="left"]', d.left);
    setTxt('#align-sel option[value="center"]', d.center);
    setTxt('#align-sel option[value="right"]', d.right);
    byId('font-less')?.setAttribute('title', d.fontLess);
    byId('font-more')?.setAttribute('title', d.fontMore);
    const sliders = document.querySelectorAll('.slider-inline span');
    if (sliders[0]) sliders[0].textContent = d.opacity;
    if (sliders[1]) sliders[1].textContent = d.bgOpacity;
    const chks = document.querySelectorAll('.chk-group .chk');
    if (chks[0] && chks[0].lastChild) chks[0].lastChild.textContent = ' ' + d.rom;
    if (chks[1] && chks[1].lastChild) chks[1].lastChild.textContent = ' ' + d.trans;
    document.querySelector('.offset-group')?.setAttribute('title', d.offsetTip);
    byId('offset-minus')?.setAttribute('title', d.offsetMinus);
    byId('offset-val')?.setAttribute('title', d.offsetReset);
    byId('offset-plus')?.setAttribute('title', d.offsetPlus);
  }
  applyOverlayI18n();
  window.addEventListener('storage', e => { if (e.key === 'next-language') applyOverlayI18n(); });

  let state = null;
  let receivedAt = 0;
  let signature = '';
  let patchTimer = null;
  let viewportSig = '';
  let rafScheduled = false;

  function setSliderTrack(input) {
    if (!input) return;
    const min = Number(input.min || 0);
    const max = Number(input.max || 100);
    const val = Number(input.value || min);
    const pct = max > min ? ((val - min) / (max - min)) * 100 : 0;
    input.style.setProperty('--pct', Math.max(0, Math.min(100, pct)).toFixed(1) + '%');
  }

  function updateViewportVars(vp) {
    if (!vp || !Number.isFinite(vp.width)) return;
    const nextSig = `${vp.left}|${vp.top}|${vp.width}|${vp.height}`;
    if (nextSig === viewportSig) return;
    viewportSig = nextSig;
    const st = document.documentElement.style;
    st.setProperty('--viewport-left', Math.round(vp.left) + 'px');
    st.setProperty('--viewport-top', Math.round(vp.top) + 'px');
    st.setProperty('--viewport-width', Math.round(vp.width) + 'px');
    st.setProperty('--viewport-height', Math.round(vp.height) + 'px');
  }

  function applyVisualVars(cfg) {
    if (!cfg) return;
    const st = document.documentElement.style;
    st.setProperty('--lyric-size', (cfg.fontSize || 32) + 'px');
    st.setProperty('--lyric-color', cfg.color || '#ffffff');
    st.setProperty('--lyric-opacity', String((cfg.opacity ?? 100) / 100));
    st.setProperty('--lyric-bg-alpha', String(((cfg.bgOpacity ?? 0) / 100).toFixed(2)));
    st.setProperty('--lyric-align', cfg.align || 'center');
    document.body.dataset.align = (cfg.align === 'left' || cfg.align === 'right') ? cfg.align : 'center';
  }

  function defaultCfg() {
    return {
      enabled: true,
      fontSize: 32,
      opacity: 100,
      bgOpacity: 0,
      color: '#ffffff',
      width: 900,
      layout: 'horizontal',
      align: 'center',
      showTranslation: true,
      showRomanization: true,
    };
  }

  function patchConfig(partial, debounceMs) {
    const cur = (state && state.config) ? state.config : defaultCfg();
    const next = { ...cur, ...partial };
    if (state) state.config = next;
    applyVisualVars(next);
    if (patchTimer) {
      clearTimeout(patchTimer);
      patchTimer = null;
    }
    if (debounceMs > 0) {
      patchTimer = setTimeout(() => {
        patchTimer = null;
        void invoke('overlay_config', { patch: next }).catch(() => {});
      }, debounceMs);
    } else {
      void invoke('overlay_config', { patch: next }).catch(() => {});
    }
  }

  function currentPos() {
    if (!state) return 0;
    const base = Number(state.position || 0);
    if (!state.playing || state.editing) return base;
    const rate = Number(state.rate || 1);
    return base + Math.max(0, (performance.now() - receivedAt) / 1000) * rate;
  }

  function findLineIndex(lines, pos) {
    if (!lines || !lines.length) return -1;
    let active = -1;
    for (let i = 0; i < lines.length; i++) {
      if (Number(lines[i].time) <= pos + 0.12) active = i;
      else break;
    }
    return active;
  }

  function syncToolbar(cfg) {
    if (!cfg) return;
    const activeEl = document.activeElement;
    if (activeEl !== widthInput) {
      widthInput.value = String(cfg.width || 900);
      widthOut.textContent = (cfg.width || 900) + ' px';
      setSliderTrack(widthInput);
    }
    if (activeEl !== opacityInput) {
      opacityInput.value = String(cfg.opacity ?? 100);
      opacityOut.textContent = (cfg.opacity ?? 100) + '%';
      setSliderTrack(opacityInput);
    }
    if (activeEl !== bgOpacityInput) {
      const bgOp = cfg.bgOpacity ?? 0;
      bgOpacityInput.value = String(bgOp);
      bgOpacityOut.textContent = bgOp + '%';
      setSliderTrack(bgOpacityInput);
    }
    const col = String(cfg.color || '#ffffff').toLowerCase();
    colorPick.value = col;
    for (const s of swatches) {
      s.classList.toggle('active', (s.dataset.color || '').toLowerCase() === col);
    }
    layoutSel.value = cfg.layout === 'vertical' ? 'vertical' : 'horizontal';
    alignSel.value = (cfg.align === 'left' || cfg.align === 'right') ? cfg.align : 'center';
    chkTrans.checked = cfg.showTranslation !== false;
    chkRom.checked = cfg.showRomanization !== false;
    const off = Number(state?.offset || 0);
    offsetValEl.textContent = (off > 0 ? '+' : '') + off.toFixed(1) + ' s';
  }

  function render() {
    if (!state) return;
    const cfg = state.config || {};
    applyVisualVars(cfg);
    document.body.classList.toggle('editing', !!state.editing);
    document.body.classList.toggle('vertical', cfg.layout === 'vertical');
    document.body.classList.toggle('paused', !!state.title && !state.playing && !state.editing);
    toolbarEl.hidden = !state.editing;
    if (state.editing) {
      syncToolbar(cfg);
    }

    let text = '';
    let roman = '';
    let trans = '';
    let note = '';
    let words = [];
    let romWords = [];

    const lines = Array.isArray(state.lines) ? state.lines : [];
    const pos = currentPos();
    const idx = state.synced ? findLineIndex(lines, pos) : -1;
    const line = idx >= 0 ? lines[idx] : null;
    const nextLineTime = idx >= 0 && idx + 1 < lines.length && Number.isFinite(lines[idx + 1]?.time) ? lines[idx + 1].time : NaN;

    if (state.editing) {
      text = '让音乐，陪你进入下一场';
      roman = cfg.showRomanization !== false ? 'Ràng yīnyuè péi nǐ jìnrù xià yī chǎng' : '';
      trans = cfg.showTranslation !== false ? 'Music stays with you.' : '';
      note = '';
    } else if (state.title) {
      if (line) {
        text = line.text || '';
        const rawWords = Array.isArray(line.words) ? line.words : [];
        words = rawWords.length >= 2 ? rawWords : [];
        roman = cfg.showRomanization !== false ? (line.romanization || '') : '';
        const rawRomWords = roman && Array.isArray(line.romanizationWords) ? line.romanizationWords : [];
        romWords = rawRomWords.length >= 2 ? rawRomWords : [];
        trans = cfg.showTranslation !== false ? (line.translation || '') : '';
      } else {
        text = state.title;
        note = state.synced ? (state.artist ? '前奏 · ' + state.artist : '前奏准备中…') : (state.artist || '无时间轴歌词');
      }
    }

    const sig = JSON.stringify([text, roman, trans, note, words.length, romWords.length, idx, !!state.editing, cfg.fontSize, cfg.layout, cfg.align, cfg.showTranslation, cfg.showRomanization]);
    if (sig !== signature) {
      signature = sig;
      originalEl.replaceChildren();
      if (words.length >= 2) {
        words.forEach((w, wi) => {
          const span = document.createElement('span');
          span.className = 'word';
          span.dataset.start = String(w.start);
          span.dataset.end = String(w.end > w.start ? w.end : '');
          const nextW = words[wi + 1]?.start;
          const fallbackEnd = Number.isFinite(nextW) ? nextW : (Number.isFinite(nextLineTime) && nextLineTime > w.start ? nextLineTime : '');
          span.dataset.next = String(fallbackEnd);
          span.dataset.text = w.text;
          span.textContent = w.text;
          originalEl.appendChild(span);
        });
      } else {
        originalEl.textContent = text;
      }

      romanizedEl.replaceChildren();
      if (romWords.length >= 2) {
        romWords.forEach((w, wi) => {
          if (wi > 0) romanizedEl.appendChild(document.createTextNode(' '));
          const span = document.createElement('span');
          span.className = 'rom-word';
          span.dataset.start = String(w.start);
          span.dataset.end = String(w.end > w.start ? w.end : '');
          const nextW = romWords[wi + 1]?.start;
          const fallbackEnd = Number.isFinite(nextW) ? nextW : (Number.isFinite(nextLineTime) && nextLineTime > w.start ? nextLineTime : '');
          span.dataset.next = String(fallbackEnd);
          span.dataset.text = w.text;
          span.textContent = w.text;
          romanizedEl.appendChild(span);
        });
      } else {
        romanizedEl.textContent = roman;
      }
      translatedEl.textContent = trans;
      hintEl.textContent = note;
    }

    const spans = document.querySelectorAll('.word, .rom-word');
    for (const el of spans) {
      const s = Number(el.dataset.start);
      const rawEnd = el.dataset.end ? Number(el.dataset.end) : NaN;
      const next = el.dataset.next ? Number(el.dataset.next) : NaN;
      const e = Number.isFinite(rawEnd) && rawEnd > s ? rawEnd : (Number.isFinite(next) && next > s ? next : s + 0.45);
      const prog = e > s ? Math.max(0, Math.min(1, (pos - s) / (e - s))) : (pos >= s ? 1 : 0);
      el.style.setProperty('--wfill', `${(prog * 100).toFixed(1)}%`);
    }
    if (state.playing && spans.length > 0 && !rafScheduled) {
      rafScheduled = true;
      requestAnimationFrame(() => {
        rafScheduled = false;
        render();
      });
    }
  }

  // A mouse drag needs only begin/end IPC. Keep pointer capture for release and touch fallback.
  function attachDrag(handle) {
    let pointer = null;
    let frame = null;
    let pending = Promise.resolve();
    let updating = false;
    let native = false;
    let lastPt = { x: 0, y: 0 };

    const send = (phase, origin) =>
      invoke('overlay_drag', {
        phase,
        originX: origin ? origin.x : lastPt.x,
        originY: origin ? origin.y : lastPt.y,
      }).then(vp => {
        if (phase === 'mouse') native = vp?.native === true;
        if (phase === 'end' && vp) window.__ytmOverlaySetEdge(false, vp);
      }).catch(() => { native = false; });

    const enqueue = (phase, origin) => {
      pending = pending.then(() => send(phase, origin));
    };

    const finish = () => {
      if (pointer === null) return;
      const id = pointer;
      pointer = null;
      if (frame !== null) {
        cancelAnimationFrame(frame);
        frame = null;
      }
      if (handle.hasPointerCapture && handle.hasPointerCapture(id)) {
        try { handle.releasePointerCapture(id); } catch {}
      }
      enqueue('end');
    };

    handle.addEventListener('pointerdown', e => {
      if (!state?.editing || e.button !== 0 || pointer !== null) return;
      if (e.target && e.target.closest('button, input, select, option, label, summary, a')) return;
      e.preventDefault();
      pointer = e.pointerId;
      lastPt = { x: e.screenX, y: e.screenY };
      try {
        handle.setPointerCapture(pointer);
      } catch {
        pointer = null;
        return;
      }
      native = e.pointerType === 'mouse';
      enqueue(native ? 'mouse' : 'begin', lastPt);
    });

    handle.addEventListener('pointermove', e => {
      if (e.pointerId !== pointer) return;
      lastPt = { x: e.screenX, y: e.screenY };
      if (native || frame !== null || updating) return;
      frame = requestAnimationFrame(() => {
        frame = null;
        if (pointer !== null) {
          updating = true;
          enqueue('update', lastPt);
          pending = pending.finally(() => { updating = false; });
        }
      });
    });

    for (const ev of ['pointerup', 'pointercancel', 'lostpointercapture']) {
      handle.addEventListener(ev, e => {
        if (e.pointerId === pointer) finish();
      });
    }
    return { finish, settled: () => pending };
  }

  const overlayDrag = attachDrag(byId('overlay'));
  window.addEventListener('blur', () => {
    overlayDrag.finish();
  });

  window.__ytmOverlaySetEdge = function (_nearTop, nextViewport) {
    if (!nextViewport) return;
    if (state) state.viewport = nextViewport;
    updateViewportVars(nextViewport);
  };

  window.__ytmOverlaySetState = function (next) {
    if (!next) return;
    const prevEditing = state ? !!state.editing : null;
    if (next.viewport) updateViewportVars(next.viewport);
    state = next;
    receivedAt = performance.now();
    if (prevEditing !== !!next.editing) {
      signature = '';
      if (next.editing) {
        appearancePanel.open = false;
      }
    }
    render();
  };

  async function lockOverlay() {
    overlayDrag.finish();
    await overlayDrag.settled();
    await invoke('overlay_lock', { toolbarHeight: 0 });
  }

  document.addEventListener('keydown', e => {
    if (!state?.editing) return;
    if (e.target && /^(INPUT|SELECT|TEXTAREA)$/.test(e.target.tagName)) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      void lockOverlay();
      return;
    }
    const step = e.shiftKey ? 10 : 1;
    const map = {
      ArrowLeft: [-step, 0],
      ArrowRight: [step, 0],
      ArrowUp: [0, -step],
      ArrowDown: [0, step],
    };
    const delta = map[e.key];
    if (delta) {
      e.preventDefault();
      void invoke('overlay_nudge', { dx: delta[0], dy: delta[1] });
    }
  });

  widthInput.oninput = () => {
    widthOut.textContent = widthInput.value + ' px';
    setSliderTrack(widthInput);
  };
  widthInput.onchange = () => patchConfig({ width: Number(widthInput.value) }, 0);
  byId('width-less').onclick = () => {
    const v = Math.max(240, Number(widthInput.value) - 20);
    widthInput.value = String(v);
    widthOut.textContent = v + ' px';
    setSliderTrack(widthInput);
    patchConfig({ width: v }, 0);
  };
  byId('width-more').onclick = () => {
    const v = Math.min(1400, Number(widthInput.value) + 20);
    widthInput.value = String(v);
    widthOut.textContent = v + ' px';
    setSliderTrack(widthInput);
    patchConfig({ width: v }, 0);
  };

  opacityInput.oninput = () => {
    opacityOut.textContent = opacityInput.value + '%';
    setSliderTrack(opacityInput);
    patchConfig({ opacity: Number(opacityInput.value) }, 60);
  };
  opacityInput.onchange = () => patchConfig({ opacity: Number(opacityInput.value) }, 0);

  bgOpacityInput.oninput = () => {
    bgOpacityOut.textContent = bgOpacityInput.value + '%';
    setSliderTrack(bgOpacityInput);
    patchConfig({ bgOpacity: Number(bgOpacityInput.value) }, 60);
  };
  bgOpacityInput.onchange = () => patchConfig({ bgOpacity: Number(bgOpacityInput.value) }, 0);

  byId('font-less').onclick = () => {
    const cur = state?.config?.fontSize || 32;
    patchConfig({ fontSize: Math.max(18, cur - 2) }, 0);
  };
  byId('font-more').onclick = () => {
    const cur = state?.config?.fontSize || 32;
    patchConfig({ fontSize: Math.min(64, cur + 2) }, 0);
  };

  colorPick.oninput = () => patchConfig({ color: colorPick.value }, 50);
  colorPick.onchange = () => patchConfig({ color: colorPick.value }, 0);
  for (const s of swatches) {
    s.onclick = () => patchConfig({ color: s.dataset.color || '#ffffff' }, 0);
  }
  layoutSel.onchange = () => patchConfig({ layout: layoutSel.value === 'vertical' ? 'vertical' : 'horizontal' }, 0);
  alignSel.onchange = () => patchConfig({ align: alignSel.value }, 0);
  chkTrans.onchange = () => patchConfig({ showTranslation: chkTrans.checked }, 0);
  chkRom.onchange = () => patchConfig({ showRomanization: chkRom.checked }, 0);

  byId('offset-minus').onclick = () => void invoke('overlay_offset_delta', { delta: -0.5 });
  byId('offset-plus').onclick = () => void invoke('overlay_offset_delta', { delta: 0.5 });
  offsetValEl.onclick = () => void invoke('overlay_offset_delta', { delta: 0 });

  byId('reset-pos').onclick = () => void invoke('overlay_reset');
  byId('lock').onclick = () => void lockOverlay();
  byId('close-btn').onclick = () => void invoke('overlay_close');

  void invoke('overlay_ready').then(payload => {
    if (payload) window.__ytmOverlaySetState(payload);
  }).catch(() => {});

  setInterval(() => { if (!state?.editing) render(); }, 80);
})();
