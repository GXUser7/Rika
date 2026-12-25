(() => {
  'use strict';

  /* =====================================================================
     RUST IPC BRIDGE & EVENT LISTENERS
     ===================================================================== */
  let reqSeq = 1;
  const pending = new Map();

  function rika(method, params = {}) {
    return new Promise((resolve, reject) => {
      const id = reqSeq++;
      pending.set(id, { resolve, reject });
      window.ipc.postMessage(JSON.stringify({ id, method, params }));
    });
  }

  window.__rikaResolve = (msg) => {
    const slot = pending.get(msg.id);
    if (!slot) return;
    pending.delete(msg.id);
    if (msg.ok) slot.resolve(msg.data);
    else slot.reject(new Error(typeof msg.data === 'string' ? msg.data : 'Ошибка операции'));
  };

  let fsWatchTimer = null;
  window.__rikaFsChanged = (watchedPath) => {
    if (currentPath() !== watchedPath) return;
    clearTimeout(fsWatchTimer);
    fsWatchTimer = setTimeout(() => refreshCurrentDir(true), 220);
  };

  let lastOsDropKey = '';
  window.__rikaOsDrop = async (ev) => {
    const overlay = document.getElementById('osDropOverlay');
    const card = document.getElementById('osDropCard');
    if (!overlay || !card) return;
    if (ev.kind === 'leave') {
      overlay.classList.remove('show');
      lastOsDropKey = '';
      return;
    }
    const cur = currentPath();
    if (cur === '__SETTINGS__' || cur === '__PC__' || cur === '__TRASH__') {
      if (ev.kind === 'drop') {
        overlay.classList.remove('show');
        lastOsDropKey = '';
        showToast('Откройте папку или Google Диск для перетаскивания файлов');
      }
      return;
    }
    if (ev.kind === 'enter' || ev.kind === 'over') {
      const isCloud = isGDrivePath(cur);
      const label = isCloud
        ? `Загрузить в Google Диск (${baseNameOf(cur)})`
        : `Копировать в «${baseNameOf(cur)}»`;
      const key = (isCloud ? 'gd:' : 'fs:') + label;
      if (key !== lastOsDropKey) {
        lastOsDropKey = key;
        card.innerHTML = `${isCloud ? ICONS.gdrive : ICONS.upload} <span>${escapeHtml(label)}</span>`;
      }
      if (!overlay.classList.contains('show')) overlay.classList.add('show');
      return;
    }
    if (ev.kind === 'drop') {
      overlay.classList.remove('show');
      lastOsDropKey = '';
      const paths = ev.paths || [];
      if (!paths.length) return;
      if (isGDrivePath(cur)) {
        const fid = gdriveFolderIdOf(cur);
        showToast(`Загружаем в Google Диск (${paths.length})…`);
        try {
          const res = await rika('gdrive_upload', { paths, folder_id: fid });
          showToast(`Загружено на Google Диск: ${res.count}`);
          await refreshCurrentDir(true);
        } catch (err) { showToast(err.message); }
      } else {
        try {
          const res = await performCopyOrMoveWithConflicts({ sources: paths, targetDir: cur, isMove: false });
          if (!res) return;
          const created = res.created || [];
          state.selected = new Set(created);
          showToast(formatTransferToast(false, created.length, res.skipped || 0, null));
          await refreshCurrentDir(true);
        } catch (err) { showToast(err.message); }
      }
    }
  };

  window.__rikaTagsUpdated = (tagsState) => {
    if (!tagsState || typeof tagsState !== 'object') return;
    state.tagsState = {
      tags: Array.isArray(tagsState.tags) ? tagsState.tags : [],
      by_path: tagsState.by_path && typeof tagsState.by_path === 'object' ? tagsState.by_path : {}
    };
    if (isInTagView()) {
      const tid = tagIdOf(currentPath());
      if (!state.tagsState.tags.some(t => t.id === tid)) {
        navigateTo('__PC__');
        return;
      }
      refreshCurrentDir(true);
    } else if (!document.getElementById('modalBackdrop')?.classList.contains('open')) {
      render();
    }
  };

  window.__rikaUndoUpdated = (ev) => {
    state.undoLabel = ev && typeof ev.label === 'string' && ev.label ? ev.label : null;
  };

  window.addEventListener('rika:update', (e) => {
    if (!e || !e.detail) return;
    state.updater = { ...state.updater, ...e.detail };
    if (state.updater.current_version) state.appVersion = state.updater.current_version;
    updateUpdaterUiLive();
  });

  /* =====================================================================
     LIVE OPERATION PROGRESS TOASTS (HOSTED INSIDE .center-canvas)
     ===================================================================== */
  const opProgressCards = new Map();
  const dismissedOpIds = new Set();
  let opProgressStackEl = null;

  function getOpProgressStack() {
    if (!opProgressStackEl) {
      opProgressStackEl = document.getElementById('opProgressStack');
    }
    if (!opProgressStackEl) {
      opProgressStackEl = document.createElement('div');
      opProgressStackEl.className = 'op-progress-stack';
      opProgressStackEl.id = 'opProgressStack';
      opProgressStackEl.setAttribute('aria-live', 'polite');
    }
    return opProgressStackEl;
  }

  function mountOpProgressStack() {
    const stack = getOpProgressStack();
    if (!stack) return;
    const host = document.querySelector('#workspace .center-canvas') || document.getElementById('rikaApp');
    if (host && stack.parentElement !== host) {
      host.appendChild(stack);
    }
  }

  function iconForOpProgress(kind, status) {
    if (status === 'done') return ICONS.check;
    if (status === 'error') return ICONS.close;
    if (kind === 'move') return ICONS.moveFolder;
    if (kind === 'copy') return ICONS.copy;
    if (kind === 'compress' || kind === 'extract') return ICONS.fileArchive;
    return ICONS.refresh;
  }

  function dismissOpProgressCard(id, manual = false) {
    if (manual) dismissedOpIds.add(id);
    const rec = opProgressCards.get(id);
    if (!rec) return;
    if (rec.timer) { clearTimeout(rec.timer); rec.timer = null; }
    opProgressCards.delete(id);
    rec.el.classList.add('leaving');
    setTimeout(() => { rec.el.remove(); }, 200);
  }

  window.__rikaOpProgress = (ev) => {
    if (!ev || !ev.id) return;
    const status = ev.status || 'running';

    if (dismissedOpIds.has(ev.id)) {
      if (status === 'done' || status === 'error') {
        dismissedOpIds.delete(ev.id);
      }
      return;
    }

    const stack = getOpProgressStack();
    if (!stack) return;
    mountOpProgressStack();

    let rec = opProgressCards.get(ev.id);
    if (!rec) {
      const el = document.createElement('div');
      el.className = 'op-toast';
      el.innerHTML = `
        <div class="op-toast-head">
          <div class="op-toast-ico"></div>
          <div class="op-toast-meta">
            <div class="op-toast-title-row">
              <span class="op-toast-title"></span>
              <span class="op-toast-pct num"></span>
            </div>
            <div class="op-toast-sub num">
              <span class="op-toast-detail"></span>
              <span class="op-toast-bytes"></span>
            </div>
          </div>
          <div class="op-toast-actions">
            <button type="button" class="op-toast-tray" title="Свернуть Rika в трей (операция продолжится в фоне)">${ICONS.tray}</button>
            <button type="button" class="op-toast-close" title="Скрыть уведомление">${ICONS.close}</button>
          </div>
        </div>
        <div class="op-toast-track"><div class="op-toast-fill"></div></div>`;
      el.querySelector('.op-toast-tray').onclick = () => rika('win_to_tray').catch(() => {});
      el.querySelector('.op-toast-close').onclick = () => dismissOpProgressCard(ev.id, true);
      stack.appendChild(el);
      rec = {
        el,
        icoEl: el.querySelector('.op-toast-ico'),
        titleEl: el.querySelector('.op-toast-title'),
        pctEl: el.querySelector('.op-toast-pct'),
        subEl: el.querySelector('.op-toast-sub'),
        detailEl: el.querySelector('.op-toast-detail'),
        bytesEl: el.querySelector('.op-toast-bytes'),
        fillEl: el.querySelector('.op-toast-fill'),
        lastIconKey: '',
        timer: null
      };
      opProgressCards.set(ev.id, rec);
      requestAnimationFrame(() => el.classList.add('show'));
    }

    const kind = ev.kind || 'copy';
    rec.el.classList.toggle('done', status === 'done');
    rec.el.classList.toggle('error', status === 'error');

    const iconKey = `${kind}:${status}`;
    if (rec.lastIconKey !== iconKey) {
      rec.lastIconKey = iconKey;
      rec.icoEl.innerHTML = iconForOpProgress(kind, status);
    }

    rec.titleEl.textContent = ev.title || 'Операция';

    const hasPct = typeof ev.percent === 'number' && Number.isFinite(ev.percent);
    const pctClamped = hasPct ? Math.max(0, Math.min(100, Math.round(ev.percent))) : null;

    if (status === 'error') {
      rec.pctEl.textContent = 'Ошибка';
      rec.fillEl.classList.remove('indeterminate');
      rec.fillEl.style.width = '100%';
    } else if (status === 'done') {
      rec.pctEl.textContent = '100%';
      rec.fillEl.classList.remove('indeterminate');
      rec.fillEl.style.width = '100%';
    } else if (pctClamped !== null) {
      rec.pctEl.textContent = `${pctClamped}%`;
      rec.fillEl.classList.remove('indeterminate');
      rec.fillEl.style.width = `${pctClamped}%`;
    } else {
      rec.pctEl.textContent = '…';
      rec.fillEl.classList.add('indeterminate');
    }

    let detailText = ev.detail || '';
    let bytesText = '';
    if (status === 'running' && ev.total_bytes > 1024) {
      bytesText = `${formatSize(ev.done_bytes || 0)} / ${formatSize(ev.total_bytes)}`;
    } else if (status === 'error' && ev.error) {
      detailText = ev.error;
    }
    if (!detailText && !bytesText) {
      detailText = status === 'done' ? 'Готово' : 'Выполняется…';
    }
    rec.detailEl.textContent = detailText;
    rec.bytesEl.textContent = bytesText;
    rec.subEl.title = detailText && bytesText ? `${detailText} · ${bytesText}` : (detailText || bytesText);

    if (rec.timer) { clearTimeout(rec.timer); rec.timer = null; }
    if (status === 'done') {
      dismissedOpIds.delete(ev.id);
      rec.timer = setTimeout(() => dismissOpProgressCard(ev.id, false), 2200);
    } else if (status === 'error') {
      dismissedOpIds.delete(ev.id);
      rec.timer = setTimeout(() => dismissOpProgressCard(ev.id, false), 4500);
    }
  };

  /* =====================================================================
     CONSTANTS: LOGO, M3E ACCENT PRESETS (5x2 WITH WINDOWS), CLEAN SVGS
     ===================================================================== */
  function makeRikaLogoSvg(maskId = 'rika-logo-cut') {
    const pentD = 'M14.1 2.7 Q16.2 1.15 18.3 2.7 L27.9 9.7 Q30.0 11.2 29.2 13.7 L25.55 24.95 Q24.75 27.4 22.15 27.4 L10.25 27.4 Q7.65 27.4 6.85 24.95 L3.2 13.7 Q2.4 11.2 4.5 9.7 Z';
    return `<svg viewBox="0 0 64 52" fill="none" xmlns="http://www.w3.org/2000/svg">
    <defs>
      <mask id="${maskId}">
        <rect x="0" y="0" width="64" height="52" fill="#fff"/>
        <path d="${pentD}" fill="#000" stroke="#000" stroke-width="4.6" stroke-linejoin="round"/>
      </mask>
    </defs>
    <g mask="url(#${maskId})">
      <rect x="12.5" y="9" width="49.5" height="37" rx="7" fill="var(--logo-back)"/>
      <rect x="8.5" y="13.5" width="49.5" height="37" rx="7" fill="var(--logo-front)"/>
    </g>
    <path d="${pentD}" fill="var(--logo-badge)"/>
  </svg>`;
  }

  const ACCENT_PRESETS = [
    { id: 'indigo',   label: 'Индиго',  hue: 272, hex: '#7C8CF8', neutral: false },
    { id: 'blue',     label: 'Синий',   hue: 242, hex: '#5CA4FA', neutral: false },
    { id: 'teal',     label: 'Бирюза',  hue: 190, hex: '#2CC5B8', neutral: false },
    { id: 'green',    label: 'Изумруд', hue: 148, hex: '#4DC47E', neutral: false },
    { id: 'amber',    label: 'Янтарь',  hue: 72,  hex: '#E6A832', neutral: false },
    { id: 'coral',    label: 'Коралл',  hue: 38,  hex: '#EC7B52', neutral: false },
    { id: 'rose',     label: 'Малина',  hue: 350, hex: '#EC6492', neutral: false },
    { id: 'purple',   label: 'Сирень',  hue: 304, hex: '#B874F4', neutral: false },
    { id: 'graphite', label: 'Графит',  hue: 260, hex: '#8C8E96', neutral: true  }
  ];

  const ICONS = {
    folder: `<svg class="ico-fill" viewBox="0 0 24 24"><path d="M4 20q-.825 0-1.412-.587T2 18V6q0-.825.588-1.412T4 4h5.175q.4 0 .763.15t.637.425L12 6h8q.825 0 1.413.588T22 8v10q0 .825-.587 1.413T20 20z"/></svg>`,
    folderOpen: `<svg class="ico" viewBox="0 0 24 24"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v1H3z"/><path d="M3 10h18l-1.5 8.5a2 2 0 0 1-2 1.5H6.5a2 2 0 0 1-2-1.5z"/></svg>`,
    fileCode: `<svg class="ico" viewBox="0 0 24 24"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="m10 13-2 2 2 2m4-4 2 2-2 2"/></svg>`,
    fileText: `<svg class="ico" viewBox="0 0 24 24"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="M9 13h6M9 17h4"/></svg>`,
    fileJson: `<svg class="ico" viewBox="0 0 24 24"><path d="M8 5c-1.5 0-2 1-2 2.5V10c0 1.2-.8 2-2 2 1.2 0 2 .8 2 2v2.5C6 18 6.5 19 8 19m8-14c1.5 0 2 1 2 2.5V10c0 1.2.8 2 2 2-1.2 0-2 .8-2 2v2.5c0 1.5-.5 2.5-2 2.5"/></svg>`,
    fileArchive: `<svg class="ico" viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="3"/><path d="M12 4v16M10 8h2m0 3h2m-4 3h2"/></svg>`,
    fileImage: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="3"/><circle cx="9" cy="10" r="1.5"/><path d="m21 16-5-5-6 6-2-2-5 5"/></svg>`,
    fileMusic: `<svg class="ico" viewBox="0 0 24 24"><path d="M9 18V5l11-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="17" cy="16" r="3"/></svg>`,
    fileVideo: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="5" width="14" height="14" rx="2.5"/><path d="m17 10 4-2.5v9L17 14z"/></svg>`,
    desktop: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="12" rx="2.5"/><path d="M8 20h8M12 16v4"/></svg>`,
    download: `<svg class="ico" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 8v8m0 0-3-3m3 3 3-3"/></svg>`,
    docs: `<svg class="ico" viewBox="0 0 24 24"><path d="M6 3h9l5 5v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M14 3v5h5M8 13h8M8 17h5"/></svg>`,
    home: `<svg class="ico" viewBox="0 0 24 24"><path d="m3 11 9-7.5 9 7.5"/><path d="M5 9.5V19a1.5 1.5 0 0 0 1.5 1.5h11A1.5 1.5 0 0 0 19 19V9.5"/></svg>`,
    user: `<svg class="ico" viewBox="0 0 24 24"><circle cx="12" cy="8" r="4"/><path d="M4 20c0-4 3.6-6.5 8-6.5s8 2.5 8 6.5"/></svg>`,
    drive: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="6" width="18" height="12" rx="3"/><path d="M7 15h.01M11 15h6"/></svg>`,
    pc: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="13" rx="2.5"/><path d="M8 20h8M12 17v3"/></svg>`,
    globe: `<svg class="ico" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/></svg>`,
    cloud: `<svg class="ico" viewBox="0 0 24 24"><path d="M7.5 18.5h10a4 4 0 0 0 .8-7.9A5.5 5.5 0 0 0 7.6 8.8 4.2 4.2 0 0 0 7.5 18.5z"/></svg>`,
    gdrive: `<svg style="width:16px;height:16px;display:block;flex-shrink:0" viewBox="0 0 24 24"><path fill="#4285F4" d="M7.7 19.5h11.6l3.2-5.5H10.9z"/><path fill="#FBBC05" d="M15.6 3.5H8.9l6.7 11.5h6.7z"/><path fill="#34A853" d="M8.9 3.5 2.2 15l3.3 5.5L12.2 9z"/></svg>`,
    onedrive: `<svg style="width:16px;height:16px;display:block;flex-shrink:0" viewBox="0 0 24 24"><path fill="#38BDF8" d="M9.8 18h8.7a3.6 3.6 0 0 0 .5-7.1A5.2 5.2 0 0 0 9.1 9.1a3.9 3.9 0 0 0 .7 8.9z"/></svg>`,
    sidebar: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M9 4v16"/></svg>`,
    refresh: `<svg class="ico" viewBox="0 0 24 24"><path d="M20.5 12a8.5 8.5 0 1 1-2.49-6.01"/><path d="M20.5 4v5.5H15"/></svg>`,
    upload: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 16V4m0 0-4.5 4.5M12 4l4.5 4.5M4 20h16"/></svg>`,
    settings: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 7h10M18 7h2M4 17h4M12 17h8"/><circle cx="16" cy="7" r="2"/><circle cx="10" cy="17" r="2"/></svg>`,
    contrast: `<svg class="ico" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 3v18a9 9 0 0 0 0-18z" fill="currentColor"/></svg>`,
    droplet: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 3.5 6.5 11a6.5 6.5 0 1 0 11 0z"/></svg>`,
    font: `<svg class="ico" viewBox="0 0 24 24"><path d="M5 18 10 6l5 12M6.8 14h6.4M16 12h4m-2-2v8"/></svg>`,
    power: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 3v8M7 6.3A8 8 0 1 0 17 6.3"/></svg>`,
    bolt: `<svg class="ico" viewBox="0 0 24 24"><path d="M13 2 4 14h7l-1 8 9-12h-7z"/></svg>`,
    menuBox: `<svg class="ico" viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="3"/><path d="M8 9h8M8 13h8M8 17h5"/></svg>`,
    columns: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M9 4v16M15 4v16"/></svg>`,
    clock: `<svg class="ico" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/></svg>`,
    pin: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 16v5M9 3h6l1 6 2 2v2H6v-2l2-2z"/></svg>`,
    pinFill: `<svg class="ico-fill" viewBox="0 0 24 24"><path d="M16 4v5.5l2 2V13h-5v7l-1 1-1-1v-7H6v-1.5l2-2V4H7V2h10v2z"/></svg>`,
    back: `<svg class="ico" viewBox="0 0 24 24"><path d="M15 6l-6 6 6 6"/></svg>`,
    forward: `<svg class="ico" viewBox="0 0 24 24"><path d="M9 6l6 6-6 6"/></svg>`,
    up: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 19V5m0 0-6 6m6-6 6 6"/></svg>`,
    search: `<svg class="ico" viewBox="0 0 24 24"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.8-3.8"/></svg>`,
    plus: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg>`,
    newFolder: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 19a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h5l2 2h9a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2z"/><path d="M12 11v5m-2.5-2.5h5"/></svg>`,
    moveFolder: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 19a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h5l2 2h9a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2z"/><path d="M9 13h6m0 0-2.5-2.5M15 13l-2.5 2.5"/></svg>`,
    viewList: `<svg class="ico" viewBox="0 0 24 24"><path d="M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01"/></svg>`,
    viewGrid: `<svg class="ico" viewBox="0 0 24 24"><rect x="4" y="4" width="6.5" height="6.5" rx="2"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="2"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="2"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="2"/></svg>`,
    viewCompact: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 6h7M4 10h7M4 14h7M4 18h7M14 6h6M14 10h6M14 14h6M14 18h6"/></svg>`,
    eye: `<svg class="ico" viewBox="0 0 24 24"><path d="M2 12s3.8-6 10-6 10 6 10 6-3.8 6-10 6-10-6-10-6z"/><circle cx="12" cy="12" r="2.8"/></svg>`,
    split: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="M12 4v16"/></svg>`,
    cut: `<svg class="ico" viewBox="0 0 24 24"><circle cx="6.5" cy="6.5" r="2.5"/><circle cx="6.5" cy="17.5" r="2.5"/><path d="M20 5 8.5 15.5M14.5 14.5 20 19M8.5 8.5 12 12"/></svg>`,
    copy: `<svg class="ico" viewBox="0 0 24 24"><rect x="9.5" y="9.5" width="11" height="11" rx="2.5"/><path d="M6.5 15.5H5.5a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v1"/></svg>`,
    paste: `<svg class="ico" viewBox="0 0 24 24"><path d="M9 4h6a1 1 0 0 1 1 1v2H8V5a1 1 0 0 1 1-1z"/><path d="M8 6H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-2"/></svg>`,
    trash: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 6.5h16M10 10.5v6M14 10.5v6M6 6.5l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 6.5V4.5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"/></svg>`,
    rename: `<svg class="ico" viewBox="0 0 24 24"><path d="M16.5 4a2.1 2.1 0 0 1 3 3L8.5 18l-4 1 1-4z"/></svg>`,
    newWindow: `<svg class="ico" viewBox="0 0 24 24"><path d="M14 4h6v6M20 4 10 14"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/></svg>`,
    apps: `<svg class="ico" viewBox="0 0 24 24"><rect x="4" y="4" width="6" height="6" rx="1.5"/><rect x="14" y="4" width="6" height="6" rx="1.5"/><rect x="4" y="14" width="6" height="6" rx="1.5"/><rect x="14" y="14" width="6" height="6" rx="1.5"/></svg>`,
    shelf: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 12.5v5a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-5"/><path d="M3 12.5h5l2 2.5h4l2-2.5h5"/><path d="M12 4.5v7m0 0-3-3m3 3 3-3"/></svg>`,
    link: `<svg class="ico" viewBox="0 0 24 24"><path d="M10 13a4.5 4.5 0 0 0 6.4 0l2.2-2.2a4.5 4.5 0 0 0-6.4-6.4L11 5.6"/><path d="M14 11a4.5 4.5 0 0 0-6.4 0l-2.2 2.2a4.5 4.5 0 0 0 6.4 6.4l1.2-1.2"/></svg>`,
    explorer: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="M3 10h18M9 10v9"/></svg>`,
    terminal: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="m7 9 3 3-3 3m5 0h5"/></svg>`,
    archive: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 7h16v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"/><path d="M3 4h18v3H3z"/><path d="M10 12h4"/></svg>`,
    info: `<svg class="ico" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 11v5m0-8h.01"/></svg>`,
    chart: `<svg class="ico" viewBox="0 0 24 24"><path d="M21 12A9 9 0 1 1 12 3v9z"/><path d="M15.5 3.7A9 9 0 0 1 20.3 8.5L15.5 11z"/></svg>`,
    sort: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 7h16M7 12h10M10 17h4"/></svg>`,
    palette: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 3a9 9 0 0 0 0 18h1.5a2.5 2.5 0 0 0 0-5H13a1.5 1.5 0 0 1 0-3h3.5A4.5 4.5 0 0 0 21 8.5C21 5.46 16.97 3 12 3z"/><circle cx="7.5" cy="10.5" r="1"/><circle cx="10.5" cy="7.5" r="1"/><circle cx="15.5" cy="8.5" r="1"/></svg>`,
    update: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 3v11m0 0-4-4m4 4 4-4"/><path d="M4 17v1a3 3 0 0 0 3 3h10a3 3 0 0 0 3-3v-1"/></svg>`,
    check: `<svg class="ico" viewBox="0 0 24 24"><path d="m5 12.5 4.5 4.5L19 7.5"/></svg>`,
    external: `<svg class="ico" viewBox="0 0 24 24"><path d="M14 5h5v5M19 5l-9 9"/><path d="M17 13v5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2h5"/></svg>`,
    penguin: `<svg class="ico" viewBox="0 0 24 24"><path d="M7 14c0-5 2-10 5-10s5 5 5 10c0 3.5-2 6-5 6s-5-2.5-5-6z"/><path d="M9.5 14.5c0-2.5 1-4.5 2.5-4.5s2.5 2 2.5 4.5c0 2-1 3.5-2.5 3.5s-2.5-1.5-2.5-3.5z"/><path d="M11 8.5h2l-1 1.5z"/><path d="M7 12l-2.5 2.5M17 12l2.5 2.5M9 20l-1.5 1M15 20l1.5 1"/></svg>`,
    kaboom: `<svg class="ico" viewBox="0 0 24 24"><path d="m12 2 2.2 5.4L20 6l-3.2 4.8L22 13l-5.6 1.6L18 20l-5.2-2.8L9 22l-.6-5.8L3 15l4.4-3.8L5 6l5.4 2.2z"/></svg>`,
    close: `<svg class="ico" viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18"/></svg>`,
    min: `<svg class="ico" viewBox="0 0 24 24"><path d="M6 12h12"/></svg>`,
    max: `<svg class="ico" viewBox="0 0 24 24"><rect x="6" y="6" width="12" height="12" rx="2"/></svg>`
  };

  if (window.RIKA_UI_ACTION_ICONS && typeof window.RIKA_UI_ACTION_ICONS === 'object') {
    Object.assign(ICONS, window.RIKA_UI_ACTION_ICONS);
  }
  if (!ICONS.shieldAdmin) ICONS.shieldAdmin = `<svg class="ico" viewBox="0 0 24 24"><path d="M12 3 5 6v6c0 4.5 3 7.8 7 9 4-1.2 7-4.5 7-9V6z"/><path d="M12 8v5m0 3h.01"/></svg>`;
  if (!ICONS.eject) ICONS.eject = `<svg class="ico" viewBox="0 0 24 24"><path d="M12 5 5 14h14zM5 18h14"/></svg>`;
  if (!ICONS.formatDrive) ICONS.formatDrive = `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="6" width="18" height="12" rx="3"/><path d="M8 12h8"/></svg>`;
  if (!ICONS.newWindow) ICONS.newWindow = `<svg class="ico" viewBox="0 0 24 24"><path d="M14 4h6v6M20 4 10 14"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/></svg>`;
  if (!ICONS.openWith) ICONS.openWith = ICONS.apps;
  if (!ICONS.trashForever) ICONS.trashForever = ICONS.trash;
  if (!ICONS.tag) ICONS.tag = `<svg class="ico" viewBox="0 0 24 24"><path d="M12.586 2.586A2 2 0 0 0 11.172 2H4a2 2 0 0 0-2 2v7.172a2 2 0 0 0 .586 1.414l8.704 8.704a2.426 2.426 0 0 0 3.42 0l6.58-6.58a2.426 2.426 0 0 0 0-3.42z"/><circle cx="7.5" cy="7.5" r="1.5" fill="currentColor" stroke="none"/></svg>`;
  if (!ICONS.undo) ICONS.undo = `<svg class="ico" viewBox="0 0 24 24"><path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/></svg>`;
  if (!ICONS.tray) ICONS.tray = `<svg class="ico" viewBox="0 0 24 24"><path d="M12 3v11m0 0-4-4m4 4 4-4"/><path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/></svg>`;
  if (!ICONS.zoomIn) ICONS.zoomIn = `<svg class="ico" viewBox="0 0 24 24"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5M11 8v6M8 11h6"/></svg>`;
  if (!ICONS.zoomOut) ICONS.zoomOut = `<svg class="ico" viewBox="0 0 24 24"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5M8 11h6"/></svg>`;
  if (!ICONS.rotateCw) ICONS.rotateCw = `<svg class="ico" viewBox="0 0 24 24"><path d="M21 12a9 9 0 1 1-3-6.7L21 8"/><path d="M21 3v5h-5"/></svg>`;
  if (!ICONS.chevLeft) ICONS.chevLeft = `<svg class="ico" viewBox="0 0 24 24"><path d="m15 18-6-6 6-6"/></svg>`;
  if (!ICONS.chevRight) ICONS.chevRight = `<svg class="ico" viewBox="0 0 24 24"><path d="m9 18 6-6-6-6"/></svg>`;

  /* =====================================================================
     APPLICATION STATE (CLEAN SCHEMA SYNCED WITH src/config.rs)
     ===================================================================== */
  const state = {
    config: {
      theme: 'dark',
      surface_tone: 'tonal',
      accent_mode: 'preset',
      accent_preset: 'indigo',
      hue: 272,
      custom_hex: '#7C8CF8',
      sidebar_tone: 'match',
      sidebar_style: 'modern',
      sidebar_width: 256,
      sidebar_collapsed: false,
      sidebar_pinned_open: true,
      sidebar_system_open: true,
      sidebar_cloud_open: true,
      sidebar_tags_open: false,
      sidebar_drives_open: true,
      sidebar_network_open: true,
      bg_photo_path: null,
      bg_scope: 'window',
      bg_blur: 16,
      bg_dim: 32,
      surface_opacity: 82,
      font_family: 'rika',
      ui_scale: 100,
      list_density: 'normal',
      auto_check_updates: true,
      auto_download_updates: false,
      one_tab_per_folder: false,
      ctrl_t_mode: 'pc',
      last_tab_action: 'close',
      show_recycle_bin: true,
      startup_mode: 'last',
      view_mode: 'list',
      sort_by: 'name',
      sort_asc: true,
      folders_placement: 'before',
      smart_folder_split: false,
      group_by_date: false,
      remember_folder_views: true,
      visible_columns: ['modified', 'type', 'size'],
      date_format: 'full',
      size_units: 'binary',
      right_mode: 'preview',
      show_hidden: false,
      show_extensions: true,
      show_thumbnails: true,
      show_folder_sizes: true,
      builtin_image_viewer: true,
      single_click_open: false,
      confirm_delete: false,
      tray_on_close_while_busy: true,
      search_live: true,
      search_subfolders: false,
      search_case_sensitive: false,
      ctx_show_terminal: true,
      ctx_show_7z: true,
      ctx_show_rar: true,
      ctx_show_sha: true,
      ctx_show_explorer: true,
      pinned_paths: [],
      network_shortcuts: [],
      cloud_drives: [],
      hidden_clouds: [],
      folder_views: {},
      last_path: null
    },

    // Active per-directory view/sort (isolated from global state.config defaults!)
    activeViewMode: 'list',
    activeSortBy: 'name',
    activeSortAsc: true,

    // Sanitized Google Drive public status (tokens live DPAPI-encrypted in Rust!)
    gdriveStatus: { connected: false, email: '', used_bytes: 0, limit_bytes: 0, has_client_id: false },
    defaultFmStatus: { is_default: false, registered_command: null, current_exe: '', needs_path_update: false },

    // GitHub Releases Auto-Updater live state
    appVersion: '1.5.0',
    updater: {
      status: 'idle',
      current_version: '1.5.0',
      latest_version: null,
      release_notes: '',
      release_url: 'https://github.com/GXUser7/Rika/releases',
      asset_name: null,
      downloaded_bytes: 0,
      total_bytes: 0,
      percent: 0,
      error: null,
      can_self_update: false,
      checked_at: null
    },

    configPath: '',
    drives: [],
    systemFolders: [],
    userHome: null,
    installedApps: [],
    hasWinrar: false,
    has7zipCli: false,
    networkDrives: [],
    availableLetters: [],
    cloudEnv: { detected_clouds: [], has_gdrive_desktop: false, gdrive_exe: null, has_rclone: false, rclone_remotes: [] },
    winLightTheme: false,
    winAccentHue: 242,

    tabs: [],
    activeTabId: null,
    listing: null,
    loadingDir: false,
    dirError: null,

    dualPath: '__PC__',
    dualListing: null,

    selected: new Set(),
    lastSelectedPath: null,
    selectionAnchorPath: null,
    cutPaths: new Set(),
    clipboardCount: 0,
    clipboardIsCut: false,
    shelf: [],

    tagsState: { tags: [], by_path: {} },
    undoLabel: null,

    previewPath: null,
    previewData: null,
    previewLoading: false,
    folderMiniStats: null,

    search: '',
    searchOpen: false,
    subSearchResults: null,
    subSearchLoading: false,
    settingsSearch: '',
    settingsSection: 'appearance',

    sidebarNetworkOpen: true,
    editingPath: false,
    renamingPath: null,
    sortMenuOpen: false,
    collapsedGroups: new Set(),
    bgCacheBust: 1,
    typeAheadBuf: '',
    typeAheadTimer: null
  };

  let refreshActiveDragVisuals = null;
  const springDnd = window.RikaSpringDnd ? window.RikaSpringDnd.create({
    dwellMs: 2800,
    edgeZonePx: 60,
    getCurrentPath: () => currentPath(),
    getActiveTabId: () => state.activeTabId,
    getTabs: () => state.tabs,
    getVisibleEntries: () => getVisibleEntries(),
    getDualPath: () => (state.config.right_mode === 'dual' ? state.dualPath : null),
    getDualEntries: () => (state.dualPath === '__PC__'
      ? state.drives.map(d => ({ path: d.path, name: `${d.letter} ${d.label}`, is_dir: true }))
      : (state.dualListing?.entries || [])),
    getRectScaleFactor: () => getRectScaleFactor(),
    baseNameOf: (p, t) => baseNameOf(p, t),
    onSwitchTab: (tabId) => {
      if (state.activeTabId === tabId) return;
      saveTabScroll(activeTab());
      resetTypeAhead();
      state.activeTabId = tabId;
      state.selected.clear();
      const switchedTab = activeTab();
      return refreshCurrentDir(false).then(() => {
        if (switchedTab) restoreTabScroll(switchedTab, switchedTab.path);
      });
    },
    onNavigateTo: (p, label) => navigateTo(p, true, label || null),
    onGoBack: () => { if (isInSettings()) exitSettingsToFiles(); else goBack(); },
    onGoForward: () => goForward(),
    onGoUp: () => goUp(),
    onDualNavigate: (p) => loadDualDir(p),
    onDualGoUp: () => loadDualDir(state.dualListing?.parent || '__PC__'),
    onAutoScroll: () => refreshActiveDragVisuals?.(),
    onStateChange: () => refreshActiveDragVisuals?.()
  }) : null;

  /* =====================================================================
     UTILITIES & REAL sRGB <-> OKLab <-> OKLCH CONVERSION
     ===================================================================== */
  const escapeHtml = (s) => String(s ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');

  function sanitizeHex(hex, fallback = '#7C8CF8') {
    const clean = String(hex || '').trim().replace(/^#/, '');
    if (/^[0-9a-fA-F]{6}$/.test(clean)) return '#' + clean.toUpperCase();
    return fallback;
  }

  function srgbToLinear(c) {
    return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  }
  function linearToSrgb(c) {
    const v = Math.max(0, Math.min(1, c));
    return v <= 0.0031308 ? 12.92 * v : 1.055 * Math.pow(v, 1 / 2.4) - 0.055;
  }

  function hexToOklch(hex) {
    const clean = String(hex || '').trim().replace(/^#/, '');
    if (!/^[0-9a-fA-F]{6}$/.test(clean)) return null;
    const r = srgbToLinear(parseInt(clean.slice(0, 2), 16) / 255);
    const g = srgbToLinear(parseInt(clean.slice(2, 4), 16) / 255);
    const b = srgbToLinear(parseInt(clean.slice(4, 6), 16) / 255);

    const l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
    const m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
    const s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;

    const l_ = Math.cbrt(l);
    const m_ = Math.cbrt(m);
    const s_ = Math.cbrt(s);

    const L = 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_;
    const a = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_;
    const bv = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_;

    const C = Math.hypot(a, bv);
    let H = Math.atan2(bv, a) * (180 / Math.PI);
    if (H < 0) H += 360;
    return { L, C, H: Math.round(H) % 360, neutral: C < 0.015 };
  }

  function oklchToLinearRgb(L, C, H) {
    const hr = (H * Math.PI) / 180;
    const a = C * Math.cos(hr);
    const bv = C * Math.sin(hr);
    const l_ = L + 0.3963377774 * a + 0.2158037573 * bv;
    const m_ = L - 0.1055613458 * a - 0.0638541728 * bv;
    const s_ = L - 0.0894841775 * a - 1.2914855480 * bv;
    const l = l_ * l_ * l_;
    const m = m_ * m_ * m_;
    const s = s_ * s_ * s_;
    return [
      +4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
      -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
      -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
    ];
  }

  function oklchToHex(H, L = 0.70, C = 0.15) {
    const h = ((Number(H) % 360) + 360) % 360;
    const inGamut = (rgb) => rgb[0] >= -1e-4 && rgb[0] <= 1.0001 && rgb[1] >= -1e-4 && rgb[1] <= 1.0001 && rgb[2] >= -1e-4 && rgb[2] <= 1.0001;
    let rgb = oklchToLinearRgb(L, C, h);
    if (!inGamut(rgb)) {
      let lo = 0, hi = C;
      for (let i = 0; i < 12; i++) {
        const mid = (lo + hi) * 0.5;
        if (inGamut(oklchToLinearRgb(L, mid, h))) lo = mid;
        else hi = mid;
      }
      rgb = oklchToLinearRgb(L, lo, h);
    }
    const toHex = (v) => Math.round(linearToSrgb(v) * 255).toString(16).padStart(2, '0').toUpperCase();
    return `#${toHex(rgb[0])}${toHex(rgb[1])}${toHex(rgb[2])}`;
  }

  function getUiZoom() {
    return Math.max(0.85, Math.min(1.25, (Number(state.config.ui_scale) || 100) / 100));
  }

  function getRectScaleFactor() {
    const app = document.getElementById('rikaApp');
    if (!app) return 1;
    const r = app.getBoundingClientRect();
    if (!r.width || !window.innerWidth) return 1;
    const ratio = window.innerWidth / r.width;
    return Math.abs(ratio - 1) > 0.03 ? ratio : 1;
  }

  const normPath = (p) => String(p || '').replace(/\//g, '\\').replace(/\\+$/, (m, off) => (off <= 2 ? '\\' : ''));
  const pathEq = (a, b) => normPath(a).toLowerCase() === normPath(b).toLowerCase();

  function isGDrivePath(p) {
    return typeof p === 'string' && p.startsWith('__GDRIVE__');
  }
  function gdriveFolderIdOf(p) {
    if (!isGDrivePath(p)) return 'root';
    return p.slice('__GDRIVE__/'.length) || 'root';
  }
  function isInGDrive() {
    return isGDrivePath(currentPath());
  }

  function makeTab(id, path) {
    return {
      id,
      path,
      history: [path],
      historyIdx: 0,
      gdriveCrumbs: [{ id: 'root', name: 'Google Диск' }],
      scrollMap: new Map(),
      lastChildPath: null
    };
  }
  function scrollKeyOf(p) {
    if (!p) return '';
    if (p === '__PC__' || p === '__TRASH__' || p === '__SETTINGS__' || isGDrivePath(p)) return p;
    return normPath(p).toLowerCase();
  }
  function saveTabScroll(tab, pathOverride = null) {
    if (!tab || state.loadingDir) return;
    const p = pathOverride || tab.path;
    if (!p || p === '__SETTINGS__') return;
    const vp = document.getElementById('fileViewport');
    if (!vp) return;
    if (!(tab.scrollMap instanceof Map)) tab.scrollMap = new Map();
    const k = scrollKeyOf(p);
    tab.scrollMap.delete(k);
    tab.scrollMap.set(k, vp.scrollTop);
    if (tab.scrollMap.size > 300) {
      const oldest = tab.scrollMap.keys().next().value;
      if (oldest !== undefined) tab.scrollMap.delete(oldest);
    }
  }
  function restoreTabScroll(tab, targetPath, fromChildPath = null) {
    if (!tab) return;
    if (activeTab()?.id !== tab.id || !pathEq(currentPath(), targetPath)) return;
    const vp = document.getElementById('fileViewport');
    if (!vp) return;
    const k = scrollKeyOf(targetPath);
    if (tab.scrollMap instanceof Map && tab.scrollMap.has(k)) {
      const saved = tab.scrollMap.get(k);
      const maxScroll = Math.max(0, vp.scrollHeight - vp.clientHeight);
      vp.scrollTop = Math.max(0, Math.min(saved, maxScroll));
      return;
    }
    if (fromChildPath) {
      let targetNode = null;
      for (const node of vp.querySelectorAll('[data-entry-path]')) {
        if (pathEq(node.dataset.entryPath, fromChildPath)) {
          targetNode = node;
          break;
        }
      }
      if (!targetNode && targetPath === '__PC__') {
        for (const node of vp.querySelectorAll('[data-drive-open]')) {
          if (pathEq(node.dataset.driveOpen, fromChildPath)) {
            targetNode = node;
            break;
          }
        }
      }
      if (targetNode) {
        targetNode.scrollIntoView({ block: 'center' });
        return;
      }
    }
    vp.scrollTop = 0;
  }
  function resetTypeAhead() {
    if (state.typeAheadTimer) {
      clearTimeout(state.typeAheadTimer);
      state.typeAheadTimer = null;
    }
    state.typeAheadBuf = '';
  }
  function activeTab() {
    return state.tabs.find(t => t.id === state.activeTabId) || state.tabs[0];
  }
  function activeGDriveCrumbs(tab = activeTab()) {
    if (!tab) return [{ id: 'root', name: 'Google Диск' }];
    if (!Array.isArray(tab.gdriveCrumbs) || !tab.gdriveCrumbs.length) {
      tab.gdriveCrumbs = [{ id: 'root', name: 'Google Диск' }];
    }
    return tab.gdriveCrumbs;
  }
  function currentPath() {
    return activeTab()?.path || '__PC__';
  }
  function isInSettings() {
    return currentPath() === '__SETTINGS__';
  }
  function isTrashPath(p) {
    return Boolean(p && (p === '__TRASH__' || p.startsWith('__TRASH__::')));
  }
  function isInTrash() {
    return currentPath() === '__TRASH__';
  }
  function trashIdOf(p) {
    return String(p || '').replace(/^__TRASH__::/, '');
  }
  function isTagPath(p) {
    return Boolean(p && String(p).startsWith('__TAG__::'));
  }
  function isInTagView() {
    return isTagPath(currentPath());
  }
  function tagIdOf(p) {
    return String(p || '').replace(/^__TAG__::/, '');
  }
  function normalizeTagPathKey(p) {
    if (!p) return '';
    let s = String(p).trim().replace(/\//g, '\\');
    if (s.startsWith('\\\\?\\UNC\\')) s = '\\\\' + s.slice(8);
    else if (s.startsWith('\\\\?\\')) s = s.slice(4);
    s = s.toLowerCase();
    return s.length > 3 ? s.replace(/\\+$/, '') : s;
  }
  const TAG_COLOR_PRESETS = [
    { id: 'coral',  label: 'Коралл',   hex: '#EC7B52' },
    { id: 'blue',   label: 'Синий',    hex: '#5CA4FA' },
    { id: 'green',  label: 'Зелёный',  hex: '#4DC47E' },
    { id: 'purple', label: 'Фиолетовый', hex: '#B874F4' },
    { id: 'amber',  label: 'Янтарь',   hex: '#E6A832' },
    { id: 'teal',   label: 'Бирюза',   hex: '#2CC5B8' },
    { id: 'rose',   label: 'Розовый',  hex: '#EC6492' },
    { id: 'indigo', label: 'Индиго',   hex: '#7C8CF8' },
    { id: 'slate',  label: 'Графит',   hex: '#94A3B8' }
  ];
  function tagColorCss(color) {
    const c = String(color || '').trim();
    if (/^#[0-9a-fA-F]{6}$/.test(c)) return c;
    return `var(--tag-${c.toLowerCase()}, var(--tag-blue))`;
  }
  function getTagById(id) {
    return (state.tagsState?.tags || []).find(t => t.id === id) || null;
  }
  function tagsForPath(path) {
    if (!path || isGDrivePath(path) || isTrashPath(path) || isTagPath(path)) return [];
    const ids = state.tagsState?.by_path?.[normalizeTagPathKey(path)];
    if (!Array.isArray(ids) || !ids.length) return [];
    const out = [];
    for (const id of ids) {
      const def = getTagById(id);
      if (def) out.push(def);
    }
    return out;
  }
  function renderInlineTagsHtml(tags, maxShown = 2) {
    if (!tags || !tags.length) return '';
    const shown = tags.slice(0, maxShown);
    const extra = tags.length - shown.length;
    const allNames = tags.map(t => t.name).join(', ');
    return `<span class="f-tags-inline" title="Теги: ${escapeHtml(allNames)}">${shown.map(t => `<span class="f-tag-label" style="--tag-c:${escapeHtml(tagColorCss(t.color))}">${escapeHtml(t.name)}</span>`).join('')}${extra > 0 ? `<span class="f-tag-label" style="--tag-c:${escapeHtml(tagColorCss(tags[maxShown].color))}">+${extra}</span>` : ''}</span>`;
  }

  function baseNameOf(p, tabForCloud = activeTab()) {
    if (!p || p === '__PC__') return 'Этот компьютер';
    if (p === '__TRASH__') return 'Корзина';
    if (p === '__SETTINGS__') return 'Настройки';
    if (p === '__RICO_BG__') return 'Пингвин Рико';
    if (isTagPath(p)) {
      const tag = getTagById(tagIdOf(p));
      return tag ? `Тег: ${tag.name}` : 'Тег';
    }
    if (isGDrivePath(p)) {
      const fid = gdriveFolderIdOf(p);
      const crumbs = activeGDriveCrumbs(tabForCloud);
      const hit = crumbs.find(c => c.id === fid);
      if (hit) return hit.name;
      for (const t of state.tabs) {
        const th = (t.gdriveCrumbs || []).find(c => c.id === fid);
        if (th) return th.name;
      }
      return 'Google Диск';
    }
    const trimmed = String(p).replace(/\\+$/, '');
    const idx = trimmed.lastIndexOf('\\');
    return idx >= 0 ? trimmed.slice(idx + 1) : trimmed;
  }

  function parentOf(p) {
    if (!p || p === '__PC__' || p === '__TRASH__' || p === '__SETTINGS__' || p === '__RICO_BG__' || isGDrivePath(p) || isTrashPath(p)) {
      return '';
    }
    const trimmed = String(p).replace(/\//g, '\\').replace(/\\+$/, '');
    if (/^[A-Za-z]:$/.test(trimmed)) return '';
    if (trimmed.startsWith('\\\\')) {
      const parts = trimmed.slice(2).split('\\').filter(Boolean);
      if (parts.length <= 2) return '';
      if (parts[0] === '?' && parts.length === 3 && /^[A-Za-z]:$/.test(parts[1])) {
        return `\\\\?\\${parts[1]}\\`;
      }
      return '\\\\' + parts.slice(0, -1).join('\\');
    }
    const idx = trimmed.lastIndexOf('\\');
    if (idx < 0) return '';
    if (idx === 2 && trimmed[1] === ':') return trimmed.slice(0, 3);
    return trimmed.slice(0, idx);
  }

  function formatSize(bytes) {
    if (bytes == null) return '—';
    const k = state.config.size_units === 'si' ? 1000 : 1024;
    if (bytes < k) return bytes + ' Б';
    if (bytes < k * k) return (bytes / k).toFixed(1) + ' КБ';
    if (bytes < k * k * k) return (bytes / (k * k)).toFixed(2) + ' МБ';
    if (bytes < k * k * k * k) return (bytes / (k * k * k)).toFixed(2) + ' ГБ';
    return (bytes / (k * k * k * k)).toFixed(2) + ' ТБ';
  }

  function formatSizeCompactGb(bytes) {
    if (bytes == null) return '';
    const k = state.config.size_units === 'si' ? 1000 : 1024;
    const mb = bytes / (k * k);
    const gb = mb / k;
    if (gb >= k) return (gb / k).toFixed(1) + ' ТБ';
    if (gb >= 10) return Math.round(gb) + ' ГБ';
    if (gb >= 0.1) return gb.toFixed(1) + ' ГБ';
    if (mb >= 1) return Math.round(mb) + ' МБ';
    if (bytes >= k) return Math.round(bytes / k) + ' КБ';
    return bytes + ' Б';
  }

  function formatDateMs(ms, fallbackStr) {
    if (!ms) return fallbackStr || '—';
    const fmt = state.config.date_format || 'full';
    if (fmt === 'full' && fallbackStr) return fallbackStr;
    const d = new Date(ms);
    const pad = (n) => String(n).padStart(2, '0');
    if (fmt === 'iso') {
      return `${d.getFullYear()}/${pad(d.getMonth() + 1)}/${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
    }
    if (fmt === 'short') {
      return `${pad(d.getDate())}.${pad(d.getMonth() + 1)}.${String(d.getFullYear()).slice(-2)}`;
    }
    return `${pad(d.getDate())}.${pad(d.getMonth() + 1)}.${d.getFullYear()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }

  function localFileUrl(path, version = state.bgCacheBust) {
    if (path === '__RICO_BG__') return '/assets/rico.jpg';
    return `/local-file?path=${encodeURIComponent(path)}&v=${version}`;
  }

  const EMBEDDED_ICON_EXTS = new Set(['exe', 'ico', 'lnk', 'url', 'scr']);
  const missingVisuals = new Set();
  const loadedVisuals = new Set();

  const VIDEO_THUMB_EXTS = new Set([
    'mp4', 'mkv', 'webm', 'mov', 'avi', 'wmv', 'm4v', 'flv',
    'm2ts', '3gp', 'ogv', 'mpg', 'mpeg', 'asf', 'vob'
  ]);

  const LIGHTBOX_IMAGE_EXTS = new Set(['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp', 'ico', 'avif', 'svg']);

  const ARCHIVE_EXTS = new Set(['zip', '7z', 'rar', 'tar', 'gz', 'tgz', 'xz', 'bz2', 'iso', 'cab']);

  // Windows Explorer natural sorting: numbers (2 < 10) -> Latin (A-Z) -> Cyrillic (А-Я, with е/ё/ж in proper order)
  const FILE_NAME_COLLATOR = new Intl.Collator('en', { numeric: true, sensitivity: 'accent' });
  function compareFileNames(a, b) {
    const sa = String(a ?? '');
    const sb = String(b ?? '');
    const cmp = FILE_NAME_COLLATOR.compare(sa, sb);
    if (cmp !== 0) return cmp;
    return sa < sb ? -1 : (sa > sb ? 1 : 0);
  }

  function entryExtOf(item) {
    if (!item) return '';
    let ext = String(item.ext || '').trim().replace(/^\.+/, '').toLowerCase();
    if (!ext && typeof item.name === 'string') {
      const dot = item.name.lastIndexOf('.');
      if (dot > 0 && dot < item.name.length - 1) ext = item.name.slice(dot + 1).toLowerCase();
    }
    return ext;
  }

  function isArchiveEntry(entry) {
    if (!entry || entry.is_dir) return false;
    return ARCHIVE_EXTS.has(entryExtOf(entry));
  }

  function isVideoThumbEntry(item) {
    if (!item || item.is_dir || !item.path) return false;
    if (isGDrivePath(item.path) || isTrashPath(item.path)) return false;
    if (item.kind === 'video') return true;
    return VIDEO_THUMB_EXTS.has(entryExtOf(item));
  }

  function videoThumbUrl(path, size = 256, version = 0) {
    const v = version ? `&v=${version}` : '';
    return `/video-thumb?path=${encodeURIComponent(path)}&size=${size}${v}`;
  }

  function embeddedIconUrl(item, size = 32) {
    if (!item || item.is_dir || !item.path) return null;
    if (isGDrivePath(item.path) || isTrashPath(item.path)) return null;
    const rawExt = item.ext || (String(item.name || item.path).includes('.')
      ? String(item.name || item.path).split('.').pop()
      : '');
    const ext = String(rawExt || '').toLowerCase();
    if (!EMBEDDED_ICON_EXTS.has(ext)) return null;
    return `/file-icon?path=${encodeURIComponent(item.path)}&size=${size}&v=${item.modified_ms || 0}`;
  }

  function renderFileVisual(ic, url, cls = 'file-real-ico') {
    if (!url || missingVisuals.has(url)) return { html: ic.svg, hit: false };
    const hit = loadedVisuals.has(url);
    return {
      html: `${ic.svg}<img class="${cls}" src="${escapeHtml(url)}" loading="lazy" decoding="async" draggable="false" alt="">`,
      hit
    };
  }

  function renderFileIconBoxHtml(item, ic, size = 32, extraStyle = '') {
    const st = extraStyle ? ` style="${extraStyle}"` : '';
    const vis = renderFileVisual(ic, embeddedIconUrl(item, size));
    return `<div class="f-icon-box ${ic.cls}${vis.hit ? ' has-real-ico' : ''}"${st}>${vis.html}</div>`;
  }

  function rememberLoadedVisual(img) {
    const url = img.getAttribute('src');
    if (url && !url.startsWith('data:')) {
      if (loadedVisuals.size >= 2000) loadedVisuals.clear();
      loadedVisuals.add(url);
    }
  }

  function syncAlreadyLoadedImages(root) {
    if (!root) return;
    root.querySelectorAll('img.file-real-ico, img.file-thumb-img, img.preview-media, img.ctx-app-ico').forEach(img => {
      if (!img.complete) return;
      if (img.naturalWidth > 0) {
        rememberLoadedVisual(img);
        if (img.classList.contains('file-real-ico')) img.parentElement?.classList.add('has-real-ico');
        else if (img.classList.contains('file-thumb-img')) img.parentElement?.classList.add('has-thumb');
        else if (img.matches('.preview-media, .ctx-app-ico')) img.classList.add('ready');
      }
    });
  }

  // Capture events once for all views, including elements inserted by innerHTML.
  document.addEventListener('load', ({ target: img }) => {
    if (!(img instanceof HTMLImageElement) || !img.naturalWidth) return;
    rememberLoadedVisual(img);
    if (img.classList.contains('file-real-ico')) img.parentElement?.classList.add('has-real-ico');
    else if (img.classList.contains('file-thumb-img')) img.parentElement?.classList.add('has-thumb');
    else if (img.matches('.preview-media, .ctx-app-ico')) img.classList.add('ready');
  }, true);

  document.addEventListener('error', ({ target: img }) => {
    if (!(img instanceof HTMLImageElement)) return;
    if (img.matches('.file-real-ico, .file-thumb-img')) {
      // Only memoize versioned Shell failures, not transient image read errors.
      const url = img.getAttribute('src');
      if (url && !url.startsWith('/local-file?')) {
        if (missingVisuals.size >= 1000) missingVisuals.clear();
        missingVisuals.add(url);
      }
      img.remove();
    } else if (img.classList.contains('preview-media')) {
      const label = img.parentElement?.querySelector('.preview-placeholder span');
      if (label) label.textContent = 'Предпросмотр недоступен';
      img.remove();
    } else if (img.classList.contains('ctx-app-ico')) {
      img.remove();
    }
  }, true);

  function isCloudHidden(cloud) {
    const hidden = (state.config.hidden_clouds || []).map(x => String(x || '').toLowerCase());
    const cid = String(cloud.id || '').toLowerCase();
    return hidden.includes(cid) || (cloud.provider === 'onedrive' && hidden.includes('onedrive'));
  }

  function allCloudDrives(includeHidden = false) {
    const list = [];
    const seen = new Set();

    for (const c of (state.cloudEnv?.detected_clouds || [])) {
      const k = normPath(c.path).toLowerCase();
      if (seen.has(k)) continue;
      seen.add(k);
      const isHidden = isCloudHidden(c);
      if (includeHidden || !isHidden) list.push({ ...c, auto_detected: true, hidden: isHidden });
    }
    for (const c of (state.config.cloud_drives || [])) {
      const k = normPath(c.path).toLowerCase();
      if (seen.has(k)) continue;
      seen.add(k);
      const isHidden = isCloudHidden(c);
      if (includeHidden || !isHidden) list.push({ ...c, auto_detected: false, hidden: isHidden });
    }
    return list;
  }

  function toggleHiddenCloudId(cid, prov) {
    const normId = String(cid || '').toLowerCase();
    const set = new Set((state.config.hidden_clouds || []).map(x => String(x || '').toLowerCase()).filter(Boolean));
    const currentlyHidden = set.has(normId) || (prov === 'onedrive' && set.has('onedrive'));
    if (currentlyHidden) {
      set.delete(normId);
      if (prov === 'onedrive') set.delete('onedrive');
    } else if (normId) {
      set.add(normId);
    }
    state.config.hidden_clouds = [...set];
    persistConfig();
  }

  function isDriveRootPath(p) {
    return typeof p === 'string' && /^[A-Za-z]:\\?$/.test(p.trim());
  }

  function normalizeDriveRoot(p) {
    const s = String(p || '').trim();
    return s.length >= 2 ? s.slice(0, 2).toUpperCase() + '\\' : s;
  }

  function findDriveMeta(drivePath) {
    if (!isDriveRootPath(drivePath)) return null;
    const root = normalizeDriveRoot(drivePath);
    const letter = root.slice(0, 2).toUpperCase();
    return (state.drives || []).find(d =>
      (d.letter && d.letter.toUpperCase() === letter) ||
      (d.path && isDriveRootPath(d.path) && normalizeDriveRoot(d.path) === root)
    ) || null;
  }

  function isSameOrDescendantPath(candidatePath, ancestorPath) {
    if (!candidatePath || !ancestorPath) return false;
    if (pathEq(candidatePath, ancestorPath)) return true;
    if (isGDrivePath(candidatePath) || isGDrivePath(ancestorPath) || isTrashPath(candidatePath) || isTrashPath(ancestorPath)) {
      return false;
    }
    const c = normPath(candidatePath).toLowerCase();
    const a = normPath(ancestorPath).toLowerCase();
    const prefix = a.endsWith('\\') ? a : (a + '\\');
    return c.startsWith(prefix);
  }

  const ADMIN_RUNNABLE_EXTS = new Set(['exe', 'msi', 'bat', 'cmd', 'ps1', 'msc', 'com', 'vbs', 'reg', 'lnk']);
  function canRunAsAdmin(entry) {
    if (!entry || entry.is_dir) return false;
    let ext = String(entry.ext || '').trim().replace(/^\.+/, '').toLowerCase();
    if (!ext && typeof entry.name === 'string') {
      const dot = entry.name.lastIndexOf('.');
      if (dot > 0 && dot < entry.name.length - 1) ext = entry.name.slice(dot + 1).toLowerCase();
    }
    return ADMIN_RUNNABLE_EXTS.has(ext);
  }

  function iconForEntry(e) {
    if (typeof window.RIKA_RESOLVE_FILE_ICON === 'function') {
      return window.RIKA_RESOLVE_FILE_ICON(e);
    }
    if (e.is_dir) return { svg: ICONS.folder, cls: 'folder', label: 'Папка' };
    const ext = (e.ext || '').toUpperCase();
    switch (e.kind) {
      case 'code':    return { svg: ICONS.fileCode, cls: 'code', label: ext || 'CODE' };
      case 'config':  return { svg: ICONS.fileJson, cls: 'config', label: ext || 'CFG' };
      case 'script':  return { svg: ICONS.fileCode, cls: 'script', label: ext || 'SH' };
      case 'archive': return { svg: ICONS.fileArchive, cls: 'archive', label: ext || 'ARC' };
      case 'image':   return { svg: ICONS.fileImage, cls: 'image', label: ext || 'IMG' };
      case 'media':   return { svg: (e.ext === 'mp3' || e.ext === 'flac' || e.ext === 'wav' || e.ext === 'ogg') ? ICONS.fileMusic : ICONS.fileVideo, cls: 'media', label: ext || 'MEDIA' };
      case 'bin':     return { svg: ICONS.apps, cls: 'bin', label: ext || 'BIN' };
      default:        return { svg: ICONS.fileText, cls: 'doc', label: ext || 'FILE' };
    }
  }

  function iconForSysKey(key) {
    switch (key) {
      case 'desktop':   return { svg: ICONS.desktop, cls: 'c-desktop' };
      case 'downloads': return { svg: ICONS.download, cls: 'c-downloads' };
      case 'documents': return { svg: ICONS.docs, cls: 'c-documents' };
      case 'pictures':  return { svg: ICONS.fileImage, cls: 'c-pictures' };
      case 'music':     return { svg: ICONS.fileMusic, cls: 'c-music' };
      case 'videos':    return { svg: ICONS.fileVideo, cls: 'c-videos' };
      default:          return { svg: ICONS.folder, cls: 'c-folder' };
    }
  }

  function favTileMeta(path) {
    const sf = state.systemFolders.find(s => pathEq(s.path, path));
    if (sf) return { ...iconForSysKey(sf.key), label: sf.label };
    if (/^[a-zA-Z]:\\?$/.test(path.trim())) {
      return { svg: ICONS.drive, cls: 'c-drive', label: path.trim().slice(0, 2).toUpperCase() + '\\' };
    }
    return { svg: ICONS.folder, cls: 'c-folder', label: baseNameOf(path) };
  }

  function cloudIcon(provider) {
    if (provider === 'gdrive') return ICONS.gdrive;
    if (provider === 'onedrive') return ICONS.onedrive;
    return ICONS.cloud;
  }

  function displayNameOf(entry) {
    if (entry.is_dir || state.config.show_extensions || !entry.ext) return entry.name;
    const suffix = '.' + entry.ext;
    if (entry.name.toLowerCase().endsWith(suffix) && entry.name.length > suffix.length) {
      return entry.name.slice(0, -suffix.length);
    }
    return entry.name;
  }

  function highlightCode(text, ext) {
    const lines = String(text || '').split('\n').slice(0, 800);
    const KW = new Set([
      'pub','fn','let','mut','struct','impl','use','mod','if','else','return','const','unsafe',
      'for','in','match','while','async','await','function','class','import','export','from',
      'def','true','false','null','None','Some','Ok','Err','Self','var','new','try','catch'
    ]);
    return lines.map((raw, idx) => {
      let html = '';
      if (/^\s*(\/\/|#)/.test(raw) && !['md','html','css'].includes(ext)) {
        html = `<span class="syn-cm">${escapeHtml(raw)}</span>`;
      } else if (ext === 'md') {
        if (/^#+\s/.test(raw)) html = `<span class="syn-kw">${escapeHtml(raw)}</span>`;
        else if (/^\s*[-*]\s/.test(raw)) html = `<span class="syn-key">${escapeHtml(raw.slice(0, 2))}</span>${escapeHtml(raw.slice(2))}`;
        else html = escapeHtml(raw);
      } else if (ext === 'toml' && /^\s*\[[^\]]+\]\s*$/.test(raw)) {
        html = `<span class="syn-key">${escapeHtml(raw)}</span>`;
      } else {
        const tokRe = /(\/\/.*$|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|\b\d+(?:\.\d+)?\b|\b[A-Za-z_][A-Za-z0-9_]*\b)/g;
        let last = 0, m;
        while ((m = tokRe.exec(raw)) !== null) {
          if (m.index > last) html += escapeHtml(raw.slice(last, m.index));
          const t = m[0];
          if (t.startsWith('//')) html += `<span class="syn-cm">${escapeHtml(t)}</span>`;
          else if (t.startsWith('"') || t.startsWith("'")) html += `<span class="syn-str">${escapeHtml(t)}</span>`;
          else if (/^\d/.test(t)) html += `<span class="syn-num">${escapeHtml(t)}</span>`;
          else if ((ext === 'toml' || ext === 'json' || ext === 'yaml' || ext === 'yml') && /^\s*[:=]/.test(raw.slice(m.index + t.length))) {
            html += `<span class="syn-key">${escapeHtml(t)}</span>`;
          } else if (KW.has(t)) html += `<span class="syn-kw">${escapeHtml(t)}</span>`;
          else html += escapeHtml(t);
          last = m.index + t.length;
        }
        if (last < raw.length) html += escapeHtml(raw.slice(last));
      }
      return `<div class="code-line"><span class="code-ln num">${idx + 1}</span><span class="code-txt">${html || ' '}</span></div>`;
    }).join('');
  }

  function getDateBucket(ms) {
    const now = new Date();
    const todayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const dayMs = 86400000;
    if (ms >= todayStart) return { key: 'today', label: 'Сегодня', order: 0 };
    if (ms >= todayStart - dayMs) return { key: 'yesterday', label: 'Вчера', order: 1 };
    if (ms >= todayStart - 7 * dayMs) return { key: 'week', label: 'На этой неделе', order: 2 };
    if (ms >= todayStart - 35 * dayMs) return { key: 'month', label: 'В прошлом месяце', order: 3 };
    return { key: 'older', label: 'Ранее', order: 4 };
  }

  const CAT_COLORS = {
    media:   'var(--cat-media)',
    archive: 'var(--cat-archive)',
    bin:     'var(--cat-bin)',
    doc:     'var(--cat-doc)',
    code:    'var(--cat-code)'
  };

  function renderDonutSvg(categories, totalBytes, sizePx = 152, stroke = 20) {
    const r = (sizePx - stroke) / 2;
    const circ = 2 * Math.PI * r;
    const cx = sizePx / 2, cy = sizePx / 2;
    const gap = categories.length > 1 ? 4 : 0;
    let offset = 0;

    const arcs = categories.map(c => {
      const frac = totalBytes > 0 ? c.bytes / totalBytes : 0;
      const len = Math.max(4, frac * circ - gap);
      const dash = `${len.toFixed(1)} ${(circ - len).toFixed(1)}`;
      const rot = -90 + (offset / circ) * 360;
      offset += frac * circ;
      const col = CAT_COLORS[c.key] || 'var(--primary)';
      return `<circle cx="${cx}" cy="${cy}" r="${r}" fill="none" stroke="${col}" stroke-width="${stroke}" stroke-dasharray="${dash}" stroke-linecap="round" transform="rotate(${rot.toFixed(1)} ${cx} ${cy})"/>`;
    }).join('');

    return `<svg width="${sizePx}" height="${sizePx}" viewBox="0 0 ${sizePx} ${sizePx}">
      <circle cx="${cx}" cy="${cy}" r="${r}" fill="none" stroke="var(--surface-high-solid)" stroke-width="${stroke}"/>
      ${arcs}
    </svg>`;
  }

  /* =====================================================================
     UNIFIED OKLCH THEME, WALLPAPER & CONFIG PERSISTENCE
     ===================================================================== */
  let saveCfgTimer = null;
  function persistConfig() {
    clearTimeout(saveCfgTimer);
    saveCfgTimer = setTimeout(() => {
      rika('save_config', state.config).catch(() => {});
    }, 180);
  }

  function normalizeConfigClient(rawCfg) {
    const cfg = { ...state.config, ...(rawCfg || {}) };
    if (cfg.theme === 'dark_gray') { cfg.theme = 'dark'; cfg.surface_tone = 'neutral'; }
    if (!['system', 'dark', 'light'].includes(cfg.theme)) cfg.theme = 'dark';
    if (!['tonal', 'neutral'].includes(cfg.surface_tone)) cfg.surface_tone = 'tonal';
    if (!['preset', 'custom', 'windows'].includes(cfg.accent_mode)) cfg.accent_mode = 'preset';
    if (!ACCENT_PRESETS.some(p => p.id === cfg.accent_preset)) cfg.accent_preset = 'indigo';
    cfg.hue = Math.max(0, Math.min(360, Number.isFinite(Number(cfg.hue)) ? Number(cfg.hue) : 272));
    cfg.custom_hex = sanitizeHex(cfg.custom_hex, '#7C8CF8');
    if (!['match', 'tinted', 'contrast'].includes(cfg.sidebar_tone)) cfg.sidebar_tone = 'match';
    if (!['modern', 'classic'].includes(cfg.sidebar_style)) cfg.sidebar_style = 'modern';
    cfg.sidebar_width = Math.max(200, Math.min(420, Number(cfg.sidebar_width) || 256));
    if (!['window', 'canvas', 'sidebar'].includes(cfg.bg_scope)) cfg.bg_scope = 'window';
    cfg.bg_blur = Math.max(0, Math.min(48, Number.isFinite(Number(cfg.bg_blur)) ? Number(cfg.bg_blur) : 16));
    cfg.bg_dim = Math.max(0, Math.min(85, Number.isFinite(Number(cfg.bg_dim)) ? Number(cfg.bg_dim) : 32));
    cfg.surface_opacity = Math.max(35, Math.min(100, Number.isFinite(Number(cfg.surface_opacity)) ? Number(cfg.surface_opacity) : 82));
    if (cfg.font_family === 'default' || cfg.font_family === 'unbounded') cfg.font_family = 'rika';
    if (cfg.font_family === 'segoe') cfg.font_family = 'system';
    if (!['rika', 'system', 'mono'].includes(cfg.font_family)) cfg.font_family = 'rika';
    cfg.ui_scale = Math.max(85, Math.min(125, Number(cfg.ui_scale) || 100));
    if (cfg.list_density === 'standard') cfg.list_density = 'normal';
    if (!['compact', 'normal', 'comfortable'].includes(cfg.list_density)) cfg.list_density = 'normal';
    cfg.auto_check_updates = cfg.auto_check_updates !== false;
    cfg.auto_download_updates = Boolean(cfg.auto_download_updates);
    cfg.show_folder_sizes = cfg.show_folder_sizes !== false;
    cfg.builtin_image_viewer = cfg.builtin_image_viewer !== false;
    cfg.tray_on_close_while_busy = cfg.tray_on_close_while_busy !== false;
    cfg.sidebar_pinned_open = cfg.sidebar_pinned_open !== false;
    cfg.sidebar_system_open = cfg.sidebar_system_open !== false;
    cfg.sidebar_cloud_open = cfg.sidebar_cloud_open !== false;
    cfg.sidebar_tags_open = Boolean(cfg.sidebar_tags_open);
    cfg.sidebar_drives_open = cfg.sidebar_drives_open !== false;
    cfg.sidebar_network_open = cfg.sidebar_network_open !== false;
    if (!Array.isArray(cfg.hidden_clouds)) cfg.hidden_clouds = [];
    cfg.hidden_clouds = [...new Set(cfg.hidden_clouds.map(x => String(x || '').toLowerCase()).filter(Boolean))];
    if (!Array.isArray(cfg.pinned_paths)) cfg.pinned_paths = [];
    cfg.pinned_paths = cfg.pinned_paths.filter(p =>
      typeof p === 'string' &&
      p.trim() &&
      p !== '__PC__' &&
      p !== '__TRASH__' &&
      p !== '__SETTINGS__' &&
      !isGDrivePath(p) &&
      !isTrashPath(p)
    );
    if (!Array.isArray(cfg.network_shortcuts)) cfg.network_shortcuts = [];
    if (!Array.isArray(cfg.cloud_drives)) cfg.cloud_drives = [];
    if (!Array.isArray(cfg.visible_columns)) cfg.visible_columns = ['modified', 'type', 'size'];
    if (!cfg.folder_views || typeof cfg.folder_views !== 'object') cfg.folder_views = {};
    // Strip any legacy fields if an older payload reached JS
    delete cfg.show_onedrive;
    delete cfg.gdrive_auth;
    delete cfg.sidebar_theme;
    delete cfg.sidebar_hue;
    delete cfg.sidebar_bg_photo_path;
    delete cfg.sidebar_bg_blur;
    delete cfg.sidebar_bg_dim;
    delete cfg.sidebar_opacity;
    delete cfg.language;
    delete cfg.expand_this_pc_current;
    return cfg;
  }

  function resolveEffectiveTheme(t) {
    if (t === 'system') return state.winLightTheme ? 'light' : 'dark';
    return t === 'light' ? 'light' : 'dark';
  }

  function resolveEffectiveAccent() {
    const cfg = state.config;
    if (cfg.accent_mode === 'windows') {
      const h = Math.round(((Number(state.winAccentHue ?? 242) % 360) + 360) % 360);
      return { hue: h, neutral: false, label: 'Windows', hex: oklchToHex(h) };
    }
    if (cfg.accent_mode === 'custom') {
      const safeHex = sanitizeHex(cfg.custom_hex, oklchToHex(cfg.hue));
      const parsed = hexToOklch(safeHex);
      if (parsed && parsed.neutral) {
        return { hue: Math.round(cfg.hue || 260), neutral: true, label: 'Свой цвет', hex: safeHex };
      }
      const h = Math.round(((Number(cfg.hue) % 360) + 360) % 360);
      return { hue: h, neutral: false, label: 'Свой цвет', hex: safeHex };
    }
    const preset = ACCENT_PRESETS.find(p => p.id === cfg.accent_preset) || ACCENT_PRESETS[0];
    return { hue: preset.hue, neutral: preset.neutral, label: preset.label, hex: preset.hex };
  }

  function applyThemeAndBackdrop() {
    const cfg = state.config;
    const root = document.documentElement;
    const effTheme = resolveEffectiveTheme(cfg.theme);
    const acc = resolveEffectiveAccent();

    root.dataset.theme = effTheme;
    root.dataset.surfaceTone = cfg.surface_tone === 'neutral' ? 'neutral' : 'tonal';
    root.dataset.sidebarTone = ['match', 'tinted', 'contrast'].includes(cfg.sidebar_tone) ? cfg.sidebar_tone : 'match';
    root.dataset.accentNeutral = acc.neutral ? '1' : '0';
    root.dataset.warm = (!acc.neutral && acc.hue >= 35 && acc.hue <= 85) ? '1' : '0';
    root.dataset.density = ['compact', 'normal', 'comfortable'].includes(cfg.list_density) ? cfg.list_density : 'normal';
    root.dataset.font = ['rika', 'system', 'mono'].includes(cfg.font_family) ? cfg.font_family : 'rika';

    root.style.setProperty('--h', String(acc.hue));
    root.style.setProperty('--win-h', String(Math.round(state.winAccentHue ?? 242)));
    root.style.setProperty('--bg-blur', `${cfg.bg_blur}px`);
    root.style.setProperty('--bg-dim', (cfg.bg_dim / 100).toFixed(2));
    root.style.setProperty('--surf-alpha', `${cfg.surface_opacity}%`);
    root.style.setProperty('--sidebar-w', `${Math.max(200, Math.min(420, cfg.sidebar_width || 256))}px`);
    root.style.setProperty('--ui-zoom', String(getUiZoom()));

    const hasPhoto = Boolean(cfg.bg_photo_path);
    const scope = ['window', 'canvas', 'sidebar'].includes(cfg.bg_scope) ? cfg.bg_scope : 'window';
    root.dataset.hasBg = hasPhoto ? '1' : '0';
    root.dataset.bgScope = scope;

    const img = document.getElementById('bgPhotoImg');
    if (img) {
      if (hasPhoto && scope === 'window') {
        const targetSrc = localFileUrl(cfg.bg_photo_path);
        if (img.dataset.rawPath !== targetSrc) {
          img.dataset.rawPath = targetSrc;
          img.src = targetSrc;
        }
      } else {
        img.removeAttribute('src');
        delete img.dataset.rawPath;
      }
    }
  }

  function renderScopedBgHostHtml(targetScope) {
    const cfg = state.config;
    if (!cfg.bg_photo_path || cfg.bg_scope !== targetScope) return '';
    return `<div class="scoped-bg-host" aria-hidden="true"><img class="scoped-bg-img" src="${localFileUrl(cfg.bg_photo_path)}" alt=""><div class="scoped-bg-veil"></div></div>`;
  }

  /* =====================================================================
     SNACKBAR & MODAL HELPERS
     ===================================================================== */
  let toastTimer = null;
  function showToast(msg, durationMs = 2800) {
    const el = document.getElementById('rikaSnackbar');
    const txt = document.getElementById('snackbarMsg');
    if (!el || !txt) return;
    txt.textContent = msg;
    el.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove('show'), Math.max(1800, Number(durationMs) || 2800));
  }

  let propsModalReqSeq = 0;
  function openModal(html) {
    resetTypeAhead();
    const bd = document.getElementById('modalBackdrop');
    bd.innerHTML = html;
    bd.classList.add('open');
  }
  function closeModal() {
    propsModalReqSeq++;
    rika('cancel_properties_scan', { scope: 'modal' }).catch(() => {});
    document.getElementById('modalBackdrop').classList.remove('open');
  }

  /* =====================================================================
     NAVIGATION, TABS, PER-FOLDER VIEWS & DIRECTORY LOADING
     ===================================================================== */
  function openSettingsTab(section = null) {
    saveTabScroll(activeTab());
    resetTypeAhead();
    if (section) state.settingsSection = section;
    const existing = state.tabs.find(t => t.path === '__SETTINGS__');
    if (existing) {
      state.activeTabId = existing.id;
      render();
      return;
    }
    const nt = makeTab('t-set-' + Date.now(), '__SETTINGS__');
    state.tabs.push(nt);
    state.activeTabId = nt.id;
    state.selected.clear();
    state.editingPath = false;
    render();
  }

  function exitSettingsToFiles() {
    resetTypeAhead();
    const other = state.tabs.find(t => t.path !== '__SETTINGS__');
    if (other) {
      state.activeTabId = other.id;
      refreshCurrentDir(false).then(() => restoreTabScroll(other, other.path));
      return;
    }
    const curTab = activeTab();
    if (curTab && curTab.path === '__SETTINGS__') {
      curTab.path = '__PC__';
      curTab.history = ['__PC__'];
      curTab.historyIdx = 0;
      refreshCurrentDir(false);
    } else {
      navigateTo('__PC__');
    }
  }

  function applyFolderViewPref(path) {
    // Always restore global defaults first so folder overrides NEVER leak!
    state.activeViewMode = state.config.view_mode || 'list';
    state.activeSortBy = state.config.sort_by || 'name';
    state.activeSortAsc = state.config.sort_asc !== false;

    if (!state.config.remember_folder_views || !path || path === '__PC__' || path === '__SETTINGS__') return;
    const pref = state.config.folder_views?.[normPath(path).toLowerCase()];
    if (!pref) return;
    if (pref.view_mode) state.activeViewMode = pref.view_mode;
    if (pref.sort_by) state.activeSortBy = pref.sort_by;
    if (typeof pref.sort_asc === 'boolean') state.activeSortAsc = pref.sort_asc;
  }

  function saveFolderViewPref() {
    const cur = currentPath();
    if (!state.config.remember_folder_views || !cur || cur === '__PC__' || cur === '__SETTINGS__') {
      state.config.view_mode = state.activeViewMode;
      state.config.sort_by = state.activeSortBy;
      state.config.sort_asc = state.activeSortAsc;
      return;
    }
    if (!state.config.folder_views) state.config.folder_views = {};
    state.config.folder_views[normPath(cur).toLowerCase()] = {
      view_mode: state.activeViewMode,
      sort_by: state.activeSortBy,
      sort_asc: state.activeSortAsc
    };
  }

  async function navigateTo(targetPath, recordHistory = true, gdriveFolderName = null, navOpts = null) {
    if (targetPath === '__SETTINGS__') {
      openSettingsTab();
      return;
    }

    const restoreScroll = Boolean(navOpts?.restoreScroll);
    const fromChildPath = navOpts?.fromChildPath || null;
    resetTypeAhead();

    const next = (targetPath === '__PC__' || targetPath === '__TRASH__' || isGDrivePath(targetPath)) ? targetPath : normPath(targetPath);

    const outgoingTab = activeTab();
    if (outgoingTab && outgoingTab.path !== '__SETTINGS__') {
      saveTabScroll(outgoingTab, outgoingTab.path);
    }

    if (state.config.one_tab_per_folder) {
      const dup = state.tabs.find(t => t.id !== state.activeTabId && pathEq(t.path, next));
      if (dup) {
        state.activeTabId = dup.id;
        applyFolderViewPref(dup.path);
        await refreshCurrentDir(false);
        restoreTabScroll(dup, dup.path, null);
        return;
      }
    }

    let tab = activeTab();
    if (!tab) return;
    let exitedFromSettingsOnlyTab = false;
    if (tab.path === '__SETTINGS__') {
      const nonSet = state.tabs.find(t => t.path !== '__SETTINGS__');
      if (nonSet) {
        state.activeTabId = nonSet.id;
        tab = nonSet;
      } else {
        exitedFromSettingsOnlyTab = true;
      }
    }

    const prevPath = tab.path;
    if (prevPath && prevPath !== '__SETTINGS__' && tab !== outgoingTab) {
      saveTabScroll(tab, prevPath);
    }
    tab.lastChildPath = fromChildPath || (prevPath && prevPath !== '__SETTINGS__' ? prevPath : null);

    if (isGDrivePath(next)) {
      const fid = gdriveFolderIdOf(next);
      const crumbs = activeGDriveCrumbs(tab);
      if (fid === 'root') {
        tab.gdriveCrumbs = [{ id: 'root', name: 'Google Диск' }];
      } else {
        const idx = crumbs.findIndex(c => c.id === fid);
        if (idx >= 0) {
          tab.gdriveCrumbs = crumbs.slice(0, idx + 1);
        } else {
          crumbs.push({ id: fid, name: gdriveFolderName || 'Папка' });
        }
      }
    }

    tab.path = next;
    state.search = '';
    state.searchOpen = false;
    state.subSearchResults = null;
    state.subSearchLoading = false;
    state.editingPath = false;
    state.renamingPath = null;
    state.selected.clear();
    state.lastSelectedPath = null;
    clearPreview();
    rika('cancel_properties_scan', { scope: 'preview' }).catch(() => {});
    state.listing = null;
    state.dirError = null;
    hideContextMenu();

    applyFolderViewPref(next);

    if (exitedFromSettingsOnlyTab) {
      tab.history = [next];
      tab.historyIdx = 0;
    } else if (recordHistory) {
      tab.history = tab.history.slice(0, tab.historyIdx + 1);
      if (tab.history[tab.history.length - 1] !== next) {
        tab.history.push(next);
        tab.historyIdx = tab.history.length - 1;
      }
    }

    if (!isGDrivePath(next) && !isTagPath(next)) {
      state.config.last_path = next;
      persistConfig();
    }

    if (!restoreScroll) {
      const vp = document.getElementById('fileViewport');
      if (vp) vp.scrollTop = 0;
    }

    await refreshCurrentDir(false);

    if (activeTab()?.id === tab.id && pathEq(currentPath(), next)) {
      if (restoreScroll) {
        restoreTabScroll(tab, next, fromChildPath);
      } else {
        const vpAfter = document.getElementById('fileViewport');
        if (vpAfter) vpAfter.scrollTop = 0;
      }
    }
  }

  async function refreshNetworkAndCloud() {
    try {
      const data = await rika('list_network_and_cloud');
      if (Array.isArray(data.drives)) state.drives = data.drives;
      if (Array.isArray(data.network_drives)) state.networkDrives = data.network_drives;
      if (Array.isArray(data.available_letters)) state.availableLetters = data.available_letters;
      if (data.cloud_env) state.cloudEnv = data.cloud_env;
      if (data.gdrive_status) state.gdriveStatus = data.gdrive_status;
    } catch (_) {}
  }

  async function refreshCurrentDir(silent = false, { forceRefresh = false } = {}) {
    const p = currentPath();
    applyFolderViewPref(p);
    if (forceRefresh) stopFolderSizes();
    if (!silent && state.listing && !pathEq(state.listing.path, p)) {
      state.listing = null;
    }

    if (p === '__SETTINGS__') {
      await refreshNetworkAndCloud();
      render();
      if (!silent) showToast('Обновлено');
      return;
    }
    if (p === '__PC__') {
      await refreshNetworkAndCloud();
      state.listing = null;
      state.loadingDir = false;
      render();
      return;
    }
    if (p === '__TRASH__') {
      if (!silent) {
        state.loadingDir = true;
        render();
      }
      try {
        const entries = await rika('trash_list');
        if (currentPath() !== '__TRASH__') return;
        state.listing = {
          path: '__TRASH__',
          name: 'Корзина',
          parent: '__PC__',
          entries: Array.isArray(entries) ? entries : [],
          drive_free_bytes: 0,
          drive_letter: 'Корзина'
        };
        state.dirError = null;
        state.loadingDir = false;
        render();
        loadPreviewForSelection();
      } catch (err) {
        state.dirError = err.message;
        state.loadingDir = false;
        render();
      }
      return;
    }
    if (isGDrivePath(p)) {
      if (!silent) {
        state.loadingDir = true;
        render();
      }
      try {
        const fid = gdriveFolderIdOf(p);
        const q = state.search.trim();
        const data = await rika('gdrive_list', q ? { folder_id: fid, query: q } : { folder_id: fid });
        if (currentPath() !== p) return;
        if (data.used_bytes != null) state.gdriveStatus.used_bytes = data.used_bytes;
        if (data.limit_bytes != null) state.gdriveStatus.limit_bytes = data.limit_bytes;
        if (data.email) state.gdriveStatus.email = data.email;
        state.gdriveStatus.connected = true;
        const crumbs = activeGDriveCrumbs();
        state.listing = {
          path: p,
          name: baseNameOf(p),
          parent: crumbs.length > 1 ? `__GDRIVE__/${crumbs[crumbs.length - 2].id}` : '__PC__',
          entries: data.entries || [],
          drive_free_bytes: (data.limit_bytes || 0) > (data.used_bytes || 0) ? (data.limit_bytes - data.used_bytes) : 0,
          drive_letter: 'Google Диск'
        };
        state.dirError = null;
        state.loadingDir = false;
        render();
      } catch (err) {
        state.dirError = err.message;
        state.loadingDir = false;
        render();
      }
      return;
    }

    if (!silent) {
      state.loadingDir = true;
      render();
    }

    try {
      const data = await rika('read_dir', {
        path: p,
        show_hidden: state.config.show_hidden,
        watch: true,
        force_refresh: forceRefresh
      });
      if (currentPath() !== p) return;
      state.listing = data;
      state.dirError = null;
      state.loadingDir = false;

      const validSet = new Set(data.entries.map(e => e.path));
      for (const sp of [...state.selected]) {
        if (!validSet.has(sp)) state.selected.delete(sp);
      }
      render();
    } catch (err) {
      state.dirError = err.message;
      state.loadingDir = false;
      render();
    }
  }

  let subSearchTimer = null;
  function triggerRecursiveOrCloudSearch() {
    clearTimeout(subSearchTimer);
    const cur = currentPath();
    const q = state.search.trim();

    if (isGDrivePath(cur)) {
      if (!q) {
        state.subSearchResults = null;
        state.subSearchLoading = false;
        updateFileListOnly();
        return;
      }
      state.subSearchLoading = true;
      updateFileListOnly();
      subSearchTimer = setTimeout(async () => {
        try {
          const data = await rika('gdrive_list', { folder_id: gdriveFolderIdOf(cur), query: q });
          if (currentPath() === cur && state.search.trim() === q) {
            state.subSearchResults = data.entries || [];
            state.subSearchLoading = false;
            updateFileListOnly();
          }
        } catch (_) {
          state.subSearchLoading = false;
          updateFileListOnly();
        }
      }, 280);
      return;
    }

    if ((!state.config.search_subfolders && cur !== '__PC__') || !q || cur === '__SETTINGS__' || cur === '__TRASH__') {
      state.subSearchResults = null;
      state.subSearchLoading = false;
      updateFileListOnly();
      return;
    }
    state.subSearchLoading = true;
    updateFileListOnly();
    subSearchTimer = setTimeout(async () => {
      try {
        const res = await rika('search_dir', {
          path: cur,
          query: q,
          show_hidden: state.config.show_hidden,
          case_sensitive: state.config.search_case_sensitive
        });
        if (currentPath() === cur && state.search.trim() === q) {
          state.subSearchResults = Array.isArray(res) ? res : [];
          state.subSearchLoading = false;
          updateFileListOnly();
        }
      } catch (_) {
        if (currentPath() === cur && state.search.trim() === q) {
          state.subSearchResults = [];
          state.subSearchLoading = false;
          updateFileListOnly();
        }
      }
    }, 220);
  }

  async function loadDualDir(path) {
    // Guard virtual paths that local read_dir cannot read
    const safeTarget = (!path || path === '__PC__' || path === '__SETTINGS__' || path === '__TRASH__' || isGDrivePath(path))
      ? '__PC__'
      : normPath(path);
    state.dualPath = safeTarget;
    if (state.dualPath === '__PC__') {
      state.dualListing = null;
      render();
      return;
    }
    try {
      state.dualListing = await rika('read_dir', {
        path: state.dualPath,
        show_hidden: state.config.show_hidden,
        watch: false
      });
    } catch (err) {
      showToast(err.message);
    }
    render();
  }

  function goBack() {
    const tab = activeTab();
    if (!tab || tab.path === '__SETTINGS__') return;
    const prevPath = tab.path;
    if (tab.historyIdx > 0) {
      tab.historyIdx--;
      const target = tab.history[tab.historyIdx];
      const fromChild = isSameOrDescendantPath(prevPath, target) && !pathEq(prevPath, target) ? prevPath : null;
      navigateTo(target, false, null, { restoreScroll: true, fromChildPath: fromChild });
    } else {
      goUp();
    }
  }

  function goForward() {
    const tab = activeTab();
    if (!tab || tab.path === '__SETTINGS__') return;
    if (tab.historyIdx < tab.history.length - 1) {
      tab.historyIdx++;
      navigateTo(tab.history[tab.historyIdx], false, null, { restoreScroll: true });
    }
  }

  function goUp() {
    const p = currentPath();
    if (p === '__PC__' || p === '__SETTINGS__') return;
    const target = (state.listing && state.listing.parent) ? state.listing.parent : '__PC__';
    navigateTo(target, true, null, { restoreScroll: true, fromChildPath: p });
  }

  function openInNewTab(pathOverride, gdriveFolderName = null) {
    saveTabScroll(activeTab());
    resetTypeAhead();
    let target = pathOverride;
    if (!target) {
      const m = state.config.ctrl_t_mode;
      if (m === 'home' && state.userHome?.path) target = state.userHome.path;
      else if (m === 'current' && currentPath() !== '__SETTINGS__') target = currentPath();
      else target = '__PC__';
    }
    if (state.config.one_tab_per_folder) {
      const dup = state.tabs.find(t => pathEq(t.path, target));
      if (dup) {
        state.activeTabId = dup.id;
        applyFolderViewPref(dup.path);
        refreshCurrentDir(false).then(() => restoreTabScroll(dup, dup.path));
        return;
      }
    }
    if (state.tabs.length >= 10) { showToast('Открыто максимум вкладок (10)'); return; }
    const nt = makeTab('t' + Date.now() + Math.random().toString(36).slice(2, 6), target);
    if (isGDrivePath(target)) {
      nt.gdriveCrumbs = activeGDriveCrumbs().map(c => ({ ...c }));
    }
    state.tabs.push(nt);
    state.activeTabId = nt.id;
    navigateTo(target, false, gdriveFolderName);
  }

  function closeTab(tabId) {
    resetTypeAhead();
    if (state.tabs.length <= 1) {
      if (state.config.last_tab_action === 'close') {
        rika('win_close');
      } else {
        const only = state.tabs[0];
        if (only) {
          only.path = '__PC__';
          only.history = ['__PC__'];
          only.historyIdx = 0;
        }
        refreshCurrentDir(false);
      }
      return;
    }
    state.tabs = state.tabs.filter(t => t.id !== tabId);
    if (state.activeTabId === tabId) {
      const nextTab = state.tabs[state.tabs.length - 1];
      state.activeTabId = nextTab.id;
      refreshCurrentDir(false).then(() => {
        if (nextTab) restoreTabScroll(nextTab, nextTab.path);
      });
    } else {
      renderTitlebar();
      bindEvents();
    }
  }

  function isLightboxImageEntry(entry) {
    if (!entry || entry.is_dir || !entry.path) return false;
    if (isGDrivePath(entry.path) || isTrashPath(entry.path)) return false;
    if (entry.size && entry.size > 32 * 1024 * 1024) return false;
    return LIGHTBOX_IMAGE_EXTS.has(entryExtOf(entry));
  }

  function getDisplayedEntriesInPaneOrder() {
    const vp = document.getElementById('fileViewport');
    const visible = getVisibleEntries();
    if (!vp) return visible;
    const byPath = new Map(visible.map(e => [e.path, e]));
    const domEntries = [];
    for (const node of vp.querySelectorAll('[data-entry-path]')) {
      const item = byPath.get(node.dataset.entryPath);
      if (item) domEntries.push(item);
    }
    return domEntries.length ? domEntries : visible;
  }

  function getDisplayedPhotoEntries() {
    return getDisplayedEntriesInPaneOrder().filter(isLightboxImageEntry);
  }

  /* =====================================================================
     BUILT-IN SORTED M3E PHOTO VIEWER (LIGHTBOX — ISSUE #22)
     ===================================================================== */
  let lightboxState = null; // { items: FsEntry[], index: number, zoom: number, panX: number, panY: number, rot: number }

  function isLightboxOpen() {
    return Boolean(lightboxState);
  }

  function closePhotoLightbox() {
    const el = document.getElementById('rikaLightbox');
    const lastItem = lightboxState?.items?.[lightboxState.index] || null;
    lightboxState = null;
    if (el) {
      el.classList.remove('open');
      el.setAttribute('aria-hidden', 'true');
      el.innerHTML = '';
    }
    if (lastItem && state.listing?.entries?.some(e => e.path === lastItem.path)) {
      state.selected = new Set([lastItem.path]);
      state.lastSelectedPath = lastItem.path;
      state.selectionAnchorPath = lastItem.path;
      syncSelectionDomOnly();
      if (state.config.right_mode === 'preview') loadPreviewForSelection();
      const vp = document.getElementById('fileViewport');
      if (vp) {
        for (const node of vp.querySelectorAll('[data-entry-path]')) {
          if (node.dataset.entryPath === lastItem.path) {
            node.scrollIntoView({ block: 'nearest' });
            break;
          }
        }
      }
    }
  }

  function applyLightboxTransform() {
    const img = document.querySelector('#rikaLightbox img.lb-img');
    const pct = document.getElementById('lbZoomLabel');
    if (!lightboxState) return;
    if (img) {
      img.style.transform = `translate(${lightboxState.panX}px, ${lightboxState.panY}px) scale(${lightboxState.zoom}) rotate(${lightboxState.rot}deg)`;
    }
    if (pct) pct.textContent = `${Math.round(lightboxState.zoom * 100)}%`;
  }

  function stepPhotoLightbox(delta) {
    if (!lightboxState || lightboxState.items.length <= 1) return;
    const len = lightboxState.items.length;
    lightboxState.index = (lightboxState.index + delta + len) % len;
    lightboxState.zoom = 1;
    lightboxState.panX = 0;
    lightboxState.panY = 0;
    lightboxState.rot = 0;
    renderPhotoLightbox();
  }

  function renderPhotoLightbox() {
    const el = document.getElementById('rikaLightbox');
    if (!el || !lightboxState || !lightboxState.items.length) {
      closePhotoLightbox();
      return;
    }
    const items = lightboxState.items;
    const idx = Math.max(0, Math.min(items.length - 1, lightboxState.index));
    lightboxState.index = idx;
    const item = items[idx];
    const url = localFileUrl(item.path, item.modified_ms || 0);
    const metaParts = [
      `${idx + 1} / ${items.length}`,
      formatSize(item.size),
      item.modified_str || ''
    ].filter(Boolean);

    // Preload immediate neighbors in browser cache for instant switching.
    if (items.length > 1) {
      const nextIt = items[(idx + 1) % items.length];
      const prevIt = items[(idx - 1 + items.length) % items.length];
      new Image().src = localFileUrl(nextIt.path, nextIt.modified_ms || 0);
      new Image().src = localFileUrl(prevIt.path, prevIt.modified_ms || 0);
    }

    const showStrip = items.length > 1 && items.length <= 240;
    const stripWindowStart = items.length > 80 ? Math.max(0, idx - 30) : 0;
    const stripWindowEnd = items.length > 80 ? Math.min(items.length, stripWindowStart + 60) : items.length;

    el.innerHTML = `
      <div class="lb-topbar">
        <div class="lb-title-group">
          <div class="lb-title" title="${escapeHtml(item.path)}">${escapeHtml(item.name)}</div>
          <div class="lb-meta" id="lbMetaLine">${escapeHtml(metaParts.join(' · '))}</div>
        </div>
        <div class="lb-tools">
          <button class="lb-btn" id="lbZoomOut" title="Уменьшить (-)">${ICONS.zoomOut}</button>
          <button class="lb-btn" id="lbZoomReset" title="Сбросить масштаб (0)"><span id="lbZoomLabel">${Math.round(lightboxState.zoom * 100)}%</span></button>
          <button class="lb-btn" id="lbZoomIn" title="Увеличить (+)">${ICONS.zoomIn}</button>
          <button class="lb-btn" id="lbRotate" title="Повернуть (R)">${ICONS.rotateCw}</button>
          <button class="lb-btn" id="lbOpenSys" title="Открыть в системном просмотрщике (O)">${ICONS.newWindow} <span>В системе</span></button>
          <button class="lb-btn danger" id="lbDelete" title="Удалить в Корзину (Del)">${ICONS.trash}</button>
          <button class="lb-btn" id="lbClose" title="Закрыть (Esc)">${ICONS.close}</button>
        </div>
      </div>
      <div class="lb-stage" id="lbStage">
        ${items.length > 1 ? `<button class="lb-nav-btn prev" id="lbPrev" title="Предыдущее (←)">${ICONS.chevLeft}</button>` : ''}
        <img class="lb-img" id="lbImg" src="${escapeHtml(url)}" draggable="false" alt="${escapeHtml(item.name)}">
        ${items.length > 1 ? `<button class="lb-nav-btn next" id="lbNext" title="Следующее (→)">${ICONS.chevRight}</button>` : ''}
      </div>
      ${showStrip ? `
        <div class="lb-strip" id="lbStrip">
          ${items.slice(stripWindowStart, stripWindowEnd).map((it, offset) => {
            const realIdx = stripWindowStart + offset;
            return `<button class="lb-thumb ${realIdx === idx ? 'active' : ''}" data-lb-idx="${realIdx}" title="${escapeHtml(it.name)}"><img src="${escapeHtml(localFileUrl(it.path, it.modified_ms || 0))}" loading="lazy" decoding="async" draggable="false" alt=""></button>`;
          }).join('')}
        </div>` : ''}
    `;

    el.classList.add('open');
    el.setAttribute('aria-hidden', 'false');

    const imgEl = document.getElementById('lbImg');
    if (imgEl) {
      const updateDims = () => {
        if (!lightboxState || lightboxState.items[lightboxState.index]?.path !== item.path) return;
        const metaEl = document.getElementById('lbMetaLine');
        if (metaEl && imgEl.naturalWidth > 0) {
          const full = [
            `${idx + 1} / ${items.length}`,
            `${imgEl.naturalWidth}×${imgEl.naturalHeight}`,
            formatSize(item.size),
            item.modified_str || ''
          ].filter(Boolean);
          metaEl.textContent = full.join(' · ');
        }
      };
      imgEl.onload = updateDims;
      if (imgEl.complete && imgEl.naturalWidth > 0) updateDims();
    }

    document.getElementById('lbClose').onclick = closePhotoLightbox;
    const prevBtn = document.getElementById('lbPrev');
    const nextBtn = document.getElementById('lbNext');
    if (prevBtn) prevBtn.onclick = e => { e.stopPropagation(); stepPhotoLightbox(-1); };
    if (nextBtn) nextBtn.onclick = e => { e.stopPropagation(); stepPhotoLightbox(1); };

    document.getElementById('lbZoomIn').onclick = () => {
      lightboxState.zoom = Math.min(6, Number((lightboxState.zoom * 1.25).toFixed(2)));
      applyLightboxTransform();
    };
    document.getElementById('lbZoomOut').onclick = () => {
      lightboxState.zoom = Math.max(0.25, Number((lightboxState.zoom / 1.25).toFixed(2)));
      if (lightboxState.zoom <= 1) { lightboxState.panX = 0; lightboxState.panY = 0; }
      applyLightboxTransform();
    };
    document.getElementById('lbZoomReset').onclick = () => {
      lightboxState.zoom = 1; lightboxState.panX = 0; lightboxState.panY = 0; lightboxState.rot = 0;
      applyLightboxTransform();
    };
    document.getElementById('lbRotate').onclick = () => {
      lightboxState.rot = (lightboxState.rot + 90) % 360;
      applyLightboxTransform();
    };
    document.getElementById('lbOpenSys').onclick = () => {
      const siblings = items.map(x => x.path);
      rika('open_item', { path: item.path, sibling_paths: siblings }).catch(err => showToast(err.message));
    };
    document.getElementById('lbDelete').onclick = async () => {
      const targetPath = item.path;
      try {
        const res = await rika('delete_items', { paths: [targetPath] });
        if (res?.deleted > 0) {
          showToast(`Удалено в Корзину: ${item.name}`);
          lightboxState.items = lightboxState.items.filter(x => x.path !== targetPath);
          await refreshCurrentDir(true);
          if (!lightboxState || !lightboxState.items.length) closePhotoLightbox();
          else {
            lightboxState.index = Math.min(lightboxState.index, lightboxState.items.length - 1);
            lightboxState.zoom = 1; lightboxState.panX = 0; lightboxState.panY = 0; lightboxState.rot = 0;
            renderPhotoLightbox();
          }
        }
      } catch (err) { showToast(err.message); }
    };

    const stage = document.getElementById('lbStage');
    if (stage) {
      let dragStart = null;
      stage.onmousedown = e => {
        if (e.button !== 0 || e.target.closest('button')) return;
        if (lightboxState.zoom <= 1) return;
        dragStart = { x: e.clientX, y: e.clientY, px: lightboxState.panX, py: lightboxState.panY };
        stage.classList.add('dragging');
      };
      stage.onmousemove = e => {
        if (!dragStart || !lightboxState) return;
        lightboxState.panX = dragStart.px + (e.clientX - dragStart.x);
        lightboxState.panY = dragStart.py + (e.clientY - dragStart.y);
        applyLightboxTransform();
      };
      const endDrag = () => {
        dragStart = null;
        stage.classList.remove('dragging');
      };
      stage.onmouseup = endDrag;
      stage.onmouseleave = endDrag;
      stage.ondblclick = e => {
        if (e.target.closest('button')) return;
        if (lightboxState.zoom > 1.05) {
          lightboxState.zoom = 1; lightboxState.panX = 0; lightboxState.panY = 0;
        } else {
          lightboxState.zoom = 2.25;
        }
        applyLightboxTransform();
      };
      stage.onwheel = e => {
        e.preventDefault();
        if (e.ctrlKey || lightboxState.zoom > 1.02) {
          const factor = e.deltaY < 0 ? 1.18 : (1 / 1.18);
          lightboxState.zoom = Math.max(0.5, Math.min(6, Number((lightboxState.zoom * factor).toFixed(2))));
          if (lightboxState.zoom <= 1) { lightboxState.panX = 0; lightboxState.panY = 0; }
          applyLightboxTransform();
        } else if (items.length > 1) {
          stepPhotoLightbox(e.deltaY > 0 ? 1 : -1);
        }
      };
      stage.onclick = e => {
        if (e.target === stage && lightboxState.zoom <= 1) closePhotoLightbox();
      };
    }

    el.querySelectorAll('[data-lb-idx]').forEach(btn => {
      btn.onclick = () => {
        lightboxState.index = Number(btn.dataset.lbIdx);
        lightboxState.zoom = 1; lightboxState.panX = 0; lightboxState.panY = 0; lightboxState.rot = 0;
        renderPhotoLightbox();
      };
    });
    el.querySelector('.lb-thumb.active')?.scrollIntoView({ inline: 'center', block: 'nearest' });
    applyLightboxTransform();
  }

  function openPhotoLightbox(entry) {
    const photos = getDisplayedPhotoEntries();
    let idx = photos.findIndex(x => x.path === entry.path);
    const items = idx >= 0 ? photos : [entry];
    if (idx < 0) idx = 0;
    lightboxState = { items, index: idx, zoom: 1, panX: 0, panY: 0, rot: 0 };
    renderPhotoLightbox();
  }

  async function openEntry(entry) {
    if (!entry) return;
    if (isTrashPath(entry.path)) {
      showToast('Сначала восстановите элемент из Корзины, чтобы открыть его');
      return;
    }
    if (isGDrivePath(entry.path)) {
      if (entry.is_dir) {
        navigateTo(entry.path, true, entry.name);
      } else {
        await downloadGDriveEntry(entry, null);
      }
      return;
    }
    if (entry.is_dir) {
      navigateTo(entry.path);
    } else if (state.config.builtin_image_viewer !== false && isLightboxImageEntry(entry)) {
      openPhotoLightbox(entry);
    } else {
      try {
        const siblings = isLightboxImageEntry(entry)
          ? getDisplayedPhotoEntries().map(x => x.path)
          : undefined;
        await rika('open_item', siblings ? { path: entry.path, sibling_paths: siblings } : { path: entry.path });
      } catch (err) {
        showToast(err.message);
      }
    }
  }

  async function downloadGDriveEntry(entry, destDir = null) {
    showToast(`Скачиваем «${entry.name}» с Google Диска…`);
    try {
      const res = await rika('gdrive_download', {
        file_id: entry.id || gdriveFolderIdOf(entry.path),
        name: entry.name,
        mime_type: entry.mime_type || '',
        dest_dir: destDir || ''
      });
      if (res.path) showToast(`Скачано: ${baseNameOf(res.path)}`);
    } catch (err) {
      showToast(err.message);
    }
  }

  async function doTrashRestore(pathsOverride) {
    const paths = pathsOverride || [...state.selected];
    const ids = paths.filter(isTrashPath).map(trashIdOf).filter(Boolean);
    if (!ids.length) return;
    try {
      const res = await rika('trash_restore', { ids });
      state.selected.clear();
      showToast(`Восстановлено из Корзины: ${res.restored || ids.length}`);
      await refreshCurrentDir(true);
    } catch (err) { showToast(err.message); }
  }

  async function doTrashPurge(pathsOverride) {
    const paths = pathsOverride || [...state.selected];
    const ids = paths.filter(isTrashPath).map(trashIdOf).filter(Boolean);
    if (!ids.length) return;
    openModal(`
      <div class="simple-modal">
        <div class="modal-head">
          <h3>Удалить навсегда?</h3>
          <button class="pill-btn icon sm sl" id="mClose">${ICONS.close}</button>
        </div>
        <div style="font-size:13px;color:var(--on-surface-variant)">
          Выбранные элементы (${ids.length}) будут безвозвратно удалены с диска. Это действие нельзя отменить.
        </div>
        <div class="modal-footer">
          <button class="pill-btn sm sl" id="tpCancel">Отмена</button>
          <button class="pill-btn sm danger sl" id="tpOk">${ICONS.trash} Удалить навсегда</button>
        </div>
      </div>`);
    document.getElementById('mClose').onclick = closeModal;
    document.getElementById('tpCancel').onclick = closeModal;
    document.getElementById('tpOk').onclick = async () => {
      closeModal();
      try {
        const res = await rika('trash_purge', { ids });
        state.selected.clear();
        showToast(`Удалено навсегда: ${res.purged || ids.length}`);
        await refreshCurrentDir(true);
      } catch (err) { showToast(err.message); }
    };
  }

  async function doTrashEmpty(fromSidebar = false) {
    let total = isInTrash() ? (state.listing?.entries?.length || 0) : 0;
    if (!isInTrash() || fromSidebar) {
      try {
        const items = await rika('trash_list');
        total = Array.isArray(items) ? items.length : 0;
      } catch (err) {
        showToast(err.message);
        return;
      }
    }
    if (!total) { showToast('Корзина уже пуста'); return; }
    openModal(`
      <div class="simple-modal">
        <div class="modal-head">
          <h3>Очистить Корзину?</h3>
          <button class="pill-btn icon sm sl" id="mClose">${ICONS.close}</button>
        </div>
        <div style="font-size:13px;color:var(--on-surface-variant)">
          Все элементы в Корзине (${total}) будут удалены безвозвратно.
        </div>
        <div class="modal-footer">
          <button class="pill-btn sm sl" id="teCancel">Отмена</button>
          <button class="pill-btn sm danger sl" id="teOk">${ICONS.trash} Очистить всё</button>
        </div>
      </div>`);
    document.getElementById('mClose').onclick = closeModal;
    document.getElementById('teCancel').onclick = closeModal;
    document.getElementById('teOk').onclick = async () => {
      closeModal();
      try {
        const res = await rika('trash_empty');
        if (isInTrash()) state.selected.clear();
        showToast(`Корзина очищена (удалено: ${res.purged || total})`);
        if (isInTrash()) await refreshCurrentDir(true);
      } catch (err) { showToast(err.message); }
    };
  }

  /* =====================================================================
     LIVE PREVIEW LOADER (GUARDS VIRTUAL __GDRIVE__ PATHS!)
     ===================================================================== */
  let previewReqSeq = 0;
  function clearPreview() {
    ++previewReqSeq;
    state.previewPath = null;
    state.previewData = null;
    state.previewLoading = false;
    state.folderMiniStats = null;
  }

  function clearStalePreview() {
    if (!state.previewPath || (state.selected.size === 1 && state.selected.has(state.previewPath))) return false;
    clearPreview();
    return true;
  }

  async function loadPreviewForSelection() {
    if (state.config.right_mode !== 'preview' || isInSettings()) return;
    const sel = [...state.selected];
    const entries = getVisibleEntries();

    if (sel.length === 1) {
      const item = entries.find(e => e.path === sel[0]);
      if (!item) return;

      const mySeq = ++previewReqSeq;
      state.previewLoading = false;

      // Recycle Bin items: show clean deleted-item metadata panel
      if (isTrashPath(item.path)) {
        state.previewPath = item.path;
        state.previewLoading = false;
        state.folderMiniStats = null;
        state.previewData = {
          path: item.path,
          trash_id: item.trash_id || trashIdOf(item.path),
          original_parent: item.original_parent || '',
          name: item.name,
          ext: item.ext || '',
          is_dir: item.is_dir,
          mode: 'trash',
          size: item.size || 0,
          modified_str: formatDateMs(item.modified_ms, item.modified_str),
          encoding: 'Корзина Windows'
        };
        renderRightPaneOnly();
        return;
      }

      // Cloud items: show clean cloud metadata panel without calling local Windows Rust ops
      if (isGDrivePath(item.path)) {
        state.previewPath = item.path;
        state.previewLoading = false;
        state.folderMiniStats = null;
        state.previewData = {
          path: item.path,
          id: item.id || gdriveFolderIdOf(item.path),
          name: item.name,
          ext: item.ext || '',
          is_dir: item.is_dir,
          mode: 'cloud',
          size: item.size || 0,
          modified_str: formatDateMs(item.modified_ms, item.modified_str),
          mime_type: item.mime_type || '',
          web_view_link: item.web_view_link || '',
          encoding: 'Google Диск'
        };
        renderRightPaneOnly();
        return;
      }

      if (item.is_dir) {
        state.previewPath = item.path;
        state.previewData = null;
        state.folderMiniStats = null;
        renderRightPaneOnly();
        try {
          const stats = await rika('analyze_properties', { path: item.path, sha256: false, scope: 'preview' });
          if (mySeq !== previewReqSeq) return;
          state.folderMiniStats = stats;
          renderRightPaneOnly();
        } catch (_) {}
        return;
      }

      rika('cancel_properties_scan', { scope: 'preview' }).catch(() => {});
      if (state.previewPath === item.path && state.previewData?.modified_ms === (item.modified_ms || 0)) return;
      state.previewPath = item.path;
      state.previewLoading = true;
      state.previewData = null;
      renderRightPaneOnly();
      try {
        const prev = await rika('read_preview', { path: item.path });
        if (mySeq !== previewReqSeq) return;
        state.previewData = { ...prev, modified_ms: item.modified_ms || 0 };
        state.previewLoading = false;
        renderRightPaneOnly();
      } catch (_) {
        if (mySeq !== previewReqSeq) return;
        state.previewLoading = false;
        state.previewData = { path: item.path, name: item.name, ext: item.ext, mode: 'binary', size: item.size, encoding: 'ERR', lines: 0, content: '' };
        renderRightPaneOnly();
      }
    }
  }

  /* =====================================================================
     FILE OPERATIONS + ARCHIVES (ZIP / 7Z / RAR) + GDRIVE GUARDS
     ===================================================================== */
  function isPinned(path) {
    return state.config.pinned_paths.some(p => pathEq(p, path));
  }

  function togglePin(path) {
    if (!path || path === '__PC__' || path === '__TRASH__' || path === '__SETTINGS__' || isGDrivePath(path) || isTrashPath(path)) return;
    const idx = state.config.pinned_paths.findIndex(p => pathEq(p, path));
    if (idx >= 0) {
      state.config.pinned_paths.splice(idx, 1);
      showToast(`Убрано из избранного: ${baseNameOf(path)}`);
    } else {
      state.config.pinned_paths.push(normPath(path));
      showToast(`Закреплено: ${baseNameOf(path)}`);
    }
    persistConfig();
    render();
  }

  async function doClipboardCopy(isCut, pathsOverride) {
    const paths = pathsOverride || [...state.selected];
    if (!paths.length) return;
    if (isInTrash() || paths.some(isTrashPath)) {
      showToast('Восстановите элемент из Корзины, чтобы копировать или переносить его');
      return;
    }
    if (isInGDrive() || paths.some(isGDrivePath)) {
      showToast('Буфер Windows недоступен для облака — перетащите элемент или нажмите «Скачать»');
      return;
    }
    try {
      await rika('clipboard_set_files', { paths, is_cut: isCut });
      state.cutPaths = isCut ? new Set(paths) : new Set();
      state.clipboardCount = paths.length;
      state.clipboardIsCut = isCut;
      showToast(isCut ? `Вырезано: ${paths.length}` : `Скопировано: ${paths.length}`);
      render();
    } catch (err) {
      showToast(err.message);
    }
  }

  /* =====================================================================
     TRANSFER CONFLICT DIALOG (#24) & SAFE CTRL+Z UNDO (#26)
     ===================================================================== */
  function formatTransferToast(isMove, createdCount, skippedCount, targetLabel) {
    const dest = targetLabel ? ` в «${targetLabel}»` : '';
    if (createdCount === 0 && skippedCount > 0) {
      return `Пропущено: ${skippedCount}`;
    }
    const base = `${isMove ? 'Перемещено' : 'Скопировано'}${dest}: ${createdCount}`;
    return skippedCount > 0 ? `${base} (пропущено: ${skippedCount})` : base;
  }

  function askSingleConflictDecision(conflict, index, total, isMove) {
    return new Promise(resolve => {
      const remaining = total - index;
      const heading = total > 1
        ? `Конфликт имён (${index + 1} из ${total})`
        : (conflict.is_dir ? 'Папка уже существует' : 'Файл уже существует');
      const srcVal = conflict.is_dir ? 'Папка' : formatSize(conflict.source_size);
      const dstVal = conflict.is_dir ? 'Папка' : formatSize(conflict.target_size);
      const replaceLabel = conflict.is_dir ? 'Объединить и заменить' : 'Заменить';
      const copyLabel = isMove ? 'Копировать оба' : 'Копировать рядом';

      openModal(`
        <div class="conflict-modal">
          <div class="modal-head">
            <h3>${escapeHtml(heading)}</h3>
            <button class="pill-btn icon sm sl" id="cfClose">${ICONS.close}</button>
          </div>
          <div class="conflict-file-banner">
            ${conflict.is_dir ? ICONS.folder : ICONS.fileText}
            <div class="conflict-file-name" title="${escapeHtml(conflict.name)}">${escapeHtml(conflict.name)}</div>
          </div>
          <div class="conflict-compare">
            <div class="conflict-side">
              <span class="conflict-side-label">Переносимый</span>
              <span class="conflict-side-val">${escapeHtml(srcVal)}</span>
              <span class="conflict-side-sub">${escapeHtml(conflict.source_modified_str || '—')}</span>
            </div>
            <div class="conflict-side">
              <span class="conflict-side-label">Уже в папке</span>
              <span class="conflict-side-val">${escapeHtml(dstVal)}</span>
              <span class="conflict-side-sub">${escapeHtml(conflict.target_modified_str || '—')}</span>
            </div>
          </div>
          ${remaining > 1 ? `
            <label class="conflict-apply-all">
              <input type="checkbox" id="cfApplyAll" />
              <span>Применить ко всем оставшимся (${remaining})</span>
            </label>` : ''}
          <div class="conflict-actions">
            <button class="pill-btn sm sl" id="cfCancel">Отмена</button>
            <button class="pill-btn sm sl" id="cfSkip">Пропустить</button>
            <button class="pill-btn sm tonal sl" id="cfKeepBoth">${escapeHtml(copyLabel)}</button>
            <button class="pill-btn sm primary sl" id="cfReplace">${escapeHtml(replaceLabel)}</button>
          </div>
        </div>`);

      const finish = (policy) => {
        const applyAll = Boolean(document.getElementById('cfApplyAll')?.checked);
        closeModal();
        resolve(policy ? { policy, applyAll } : null);
      };
      document.getElementById('cfClose').onclick = () => finish(null);
      document.getElementById('cfCancel').onclick = () => finish(null);
      document.getElementById('cfSkip').onclick = () => finish('skip');
      document.getElementById('cfKeepBoth').onclick = () => finish('keep_both');
      document.getElementById('cfReplace').onclick = () => finish('replace');
      const bd = document.getElementById('modalBackdrop');
      const prevBackdropClick = bd.onclick;
      bd.onclick = (e) => {
        if (e.target === bd) finish(null);
        else if (prevBackdropClick) prevBackdropClick(e);
      };
    });
  }

  async function performCopyOrMoveWithConflicts({ sources, targetDir, isMove }) {
    const conflicts = await rika('check_transfer_conflicts', {
      sources,
      target_dir: targetDir,
      is_move: Boolean(isMove)
    });
    const resolutions = {};
    if (Array.isArray(conflicts) && conflicts.length > 0) {
      for (let i = 0; i < conflicts.length; i++) {
        const decision = await askSingleConflictDecision(conflicts[i], i, conflicts.length, Boolean(isMove));
        if (!decision) return null; // User cancelled transfer
        if (decision.applyAll) {
          for (let j = i; j < conflicts.length; j++) {
            resolutions[conflicts[j].source_path] = decision.policy;
          }
          break;
        }
        resolutions[conflicts[i].source_path] = decision.policy;
      }
    }
    return rika('copy_or_move', {
      sources,
      target_dir: targetDir,
      is_move: Boolean(isMove),
      conflict_resolutions: resolutions
    });
  }

  async function doUndoLastAction() {
    try {
      const res = await rika('undo_last_action');
      state.undoLabel = res?.next_undo_label || null;
      const restored = Array.isArray(res?.restored_paths) ? res.restored_paths : [];
      const cur = currentPath();
      const inCurrent = restored.filter(p => pathEq(parentOf(p), cur));
      if (inCurrent.length) {
        state.selected = new Set(inCurrent);
        state.lastSelectedPath = inCurrent[0];
        state.selectionAnchorPath = inCurrent[0];
      }
      showToast(`Отменено: ${res?.label || 'последнее действие'}`);
      if (!isInSettings() && cur !== '__PC__') {
        await refreshCurrentDir(true);
      }
      if (state.config.right_mode === 'dual' && state.dualPath && state.dualPath !== '__PC__') {
        await loadDualDir(state.dualPath);
      }
    } catch (err) {
      showToast(err.message);
    }
  }

  async function doClipboardPaste() {
    const target = currentPath();
    if (isTrashPath(target)) { showToast('Вставка в Корзину недоступна — перетащите файл или нажмите Delete'); return; }
    if (isTagPath(target)) { showToast('Вставка в раздел тегов недоступна — откройте папку'); return; }
    if (target === '__PC__' || target === '__SETTINGS__') { showToast('Откройте папку или диск для вставки'); return; }
    try {
      const clip = await rika('clipboard_get_files');
      if (!clip.paths || !clip.paths.length) {
        showToast('В буфере обмена нет файлов');
        return;
      }
      if (isGDrivePath(target)) {
        const fid = gdriveFolderIdOf(target);
        showToast(`Загружаем на Google Диск (${clip.paths.length})…`);
        const res = await rika('gdrive_upload', { paths: clip.paths, folder_id: fid });
        showToast(`Загружено на Google Диск: ${res.count}`);
        await refreshCurrentDir(true);
        return;
      }
      const res = await performCopyOrMoveWithConflicts({
        sources: clip.paths,
        targetDir: target,
        isMove: Boolean(clip.is_cut)
      });
      if (!res) return;
      const created = Array.isArray(res?.created) ? res.created : [];
      if (clip.is_cut && (created.length > 0 || (res.skipped || 0) === 0)) {
        state.cutPaths.clear();
        state.clipboardCount = 0;
        state.clipboardIsCut = false;
        rika('clipboard_clear').catch(() => {});
      }
      state.selected = new Set(created);
      if (created.length) {
        state.lastSelectedPath = created[created.length - 1];
        state.selectionAnchorPath = state.lastSelectedPath;
      }
      showToast(formatTransferToast(Boolean(clip.is_cut), created.length, res.skipped || 0, null));
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
    }
  }

  let deleteInFlight = false;

  async function pruneDeletedPathsFromState(deletedPaths) {
    if (!Array.isArray(deletedPaths) || !deletedPaths.length) return;
    for (const sp of [...state.selected]) {
      if (deletedPaths.some(dp => isSameOrDescendantPath(sp, dp))) {
        state.selected.delete(sp);
      }
    }
    if (state.lastSelectedPath && deletedPaths.some(dp => isSameOrDescendantPath(state.lastSelectedPath, dp))) {
      state.lastSelectedPath = null;
    }
    if (Array.isArray(state.subSearchResults)) {
      state.subSearchResults = state.subSearchResults.filter(
        e => !deletedPaths.some(dp => isSameOrDescendantPath(e.path, dp))
      );
    }
    if (state.previewPath && deletedPaths.some(dp => isSameOrDescendantPath(state.previewPath, dp))) {
      clearPreview();
    }
    if (state.config.right_mode === 'dual' && state.dualPath && state.dualPath !== '__PC__') {
      if (deletedPaths.some(dp => isSameOrDescendantPath(state.dualPath, dp))) {
        await loadDualDir('__PC__');
      } else if (deletedPaths.some(dp => pathEq(parentOf(dp), state.dualPath))) {
        await loadDualDir(state.dualPath);
      }
    }
  }

  function renderDeletePreviewListHtml(paths) {
    const shown = paths.slice(0, 6);
    const extra = paths.length - shown.length;
    return `
      <div class="del-items-preview">
        ${shown.map(p => `<div class="del-item-pill" title="${escapeHtml(p)}">${escapeHtml(baseNameOf(p))}</div>`).join('')}
        ${extra > 0 ? `<div class="del-item-pill" style="color:var(--on-surface-variant)">и ещё ${extra}…</div>` : ''}
      </div>`;
  }

  function openDeleteFailedModal(failed, isPermanent, partialDeleted = 0) {
    const items = Array.isArray(failed) ? failed : [];
    if (!items.length) return;
    const retryPaths = items.map(f => f.path).filter(Boolean);
    const title = items.length === 1 ? 'Не удалось удалить элемент' : `Не удалось удалить (${items.length})`;
    openModal(`
      <div class="simple-modal" style="width:468px">
        <div class="modal-head">
          <h3>${escapeHtml(title)}</h3>
          <button class="pill-btn icon sm sl" id="delFailClose">${ICONS.close}</button>
        </div>
        ${partialDeleted > 0 ? `<div style="font-size:12.5px;color:var(--on-surface-variant)">Успешно удалено: <strong>${partialDeleted}</strong>. Остальные элементы не удалось удалить:</div>` : ''}
        <div class="del-fail-list">
          ${items.map(f => `
            <div class="del-fail-item">
              <div class="del-fail-name" title="${escapeHtml(f.path)}">${escapeHtml(baseNameOf(f.path))}</div>
              <div class="del-fail-msg">${escapeHtml(f.message || 'Ошибка удаления')}</div>
              ${f.path ? `<div class="del-fail-path" title="${escapeHtml(f.path)}">${escapeHtml(f.path)}</div>` : ''}
            </div>`).join('')}
        </div>
        <div class="modal-footer">
          <button class="pill-btn sm sl" id="delFailOk">Закрыть</button>
          ${retryPaths.length ? `<button class="pill-btn sm primary sl" id="delFailRetry">${ICONS.refresh} Повторить</button>` : ''}
        </div>
      </div>`);
    document.getElementById('delFailClose').onclick = closeModal;
    document.getElementById('delFailOk').onclick = closeModal;
    const retryBtn = document.getElementById('delFailRetry');
    if (retryBtn) {
      retryBtn.onclick = () => {
        closeModal();
        executeLocalDelete(retryPaths, isPermanent);
      };
    }
  }

  function handleDeleteFailures(failed, isPermanent, partialDeleted = 0) {
    if (!Array.isArray(failed) || !failed.length) return;
    const f0 = failed[0];
    const needsModal = failed.length > 1 || ['in_use', 'access_denied', 'dir_not_empty'].includes(f0?.code);
    if (!needsModal && f0?.message) {
      showToast(f0.message, 5200);
      return;
    }
    openDeleteFailedModal(failed, isPermanent, partialDeleted);
  }

  function openPermanentConfirmModal(paths, opts = {}) {
    const isFallback = opts.reason === 'recycle_fallback';
    const remainingFailed = Array.isArray(opts.remainingFailed) ? opts.remainingFailed : [];
    const partialDeleted = Number(opts.partialDeleted) || 0;
    const heading = isFallback ? 'Невозможно переместить в Корзину' : 'Удалить навсегда?';
    const desc = isFallback
      ? 'Невозможно переместить в Корзину (папка слишком велика, диск без Корзины или слишком длинный путь). Удалить навсегда?'
      : (paths.length === 1
        ? `Элемент «${baseNameOf(paths[0])}» будет удалён безвозвратно.`
        : `Выбрано элементов: ${paths.length}. Они будут удалены безвозвратно.`);
    openModal(`
      <div class="simple-modal" style="width:456px">
        <div class="modal-head">
          <h3>${escapeHtml(heading)}</h3>
          <button class="pill-btn icon sm sl" id="delPermClose">${ICONS.close}</button>
        </div>
        <div class="del-modal-warn">
          <div>${escapeHtml(desc)}</div>
          <div style="font-size:11.5px;color:var(--on-surface-variant)">Без перемещения в Корзину. Действие нельзя отменить.</div>
        </div>
        ${paths.length > 1 || isFallback ? renderDeletePreviewListHtml(paths) : ''}
        <div class="modal-footer">
          <button class="pill-btn sm sl" id="delPermCancel">Отмена</button>
          <button class="pill-btn sm danger sl" id="delPermOk">${ICONS.trashForever} Удалить навсегда</button>
        </div>
      </div>`);
    const cancel = () => {
      closeModal();
      if (remainingFailed.length > 0) {
        handleDeleteFailures(remainingFailed, false, partialDeleted);
      }
    };
    document.getElementById('delPermClose').onclick = cancel;
    document.getElementById('delPermCancel').onclick = cancel;
    document.getElementById('delPermOk').onclick = () => {
      closeModal();
      executeLocalDelete(paths, true, remainingFailed, partialDeleted);
    };
  }

  async function executeLocalDelete(targetPaths, isPermanent, priorFailed = [], priorDeleted = 0) {
    if (deleteInFlight || !Array.isArray(targetPaths) || !targetPaths.length) return;
    deleteInFlight = true;
    let totalDeleted = priorDeleted;
    let combinedFailed = [...priorFailed];
    let needsPerm = [];
    let rpcError = null;

    try {
      await rika('cancel_properties_scan', { scope: 'all' }).catch(() => {});
      const method = isPermanent ? 'delete_items_permanent' : 'delete_items';
      const rawRes = await rika(method, { paths: targetPaths });
      const deleted = typeof rawRes?.deleted === 'number'
        ? rawRes.deleted
        : (typeof rawRes?.count === 'number' ? rawRes.count : 0);
      const failed = Array.isArray(rawRes?.failed) ? rawRes.failed : [];
      needsPerm = Array.isArray(rawRes?.needs_permanent_confirm) ? rawRes.needs_permanent_confirm : [];
      totalDeleted += deleted;
      combinedFailed = [...priorFailed, ...failed];

      if (deleted > 0) {
        const unsucceeded = new Set([
          ...failed.map(f => normPath(f.path).toLowerCase()),
          ...needsPerm.map(p => normPath(p).toLowerCase())
        ]);
        const succeeded = targetPaths.filter(p => !unsucceeded.has(normPath(p).toLowerCase()));
        await pruneDeletedPathsFromState(succeeded.length ? succeeded : targetPaths);
        await refreshCurrentDir(true);
      }
    } catch (err) {
      rpcError = err;
    } finally {
      deleteInFlight = false;
      if (folderSizes) pumpFolderSizeQueue(folderSizes);
    }

    if (rpcError) {
      showToast(rpcError.message, 4800);
      return;
    }

    if (needsPerm.length > 0) {
      openPermanentConfirmModal(needsPerm, {
        reason: 'recycle_fallback',
        partialDeleted: totalDeleted,
        remainingFailed: combinedFailed
      });
      return;
    }

    if (combinedFailed.length > 0) {
      handleDeleteFailures(combinedFailed, isPermanent, totalDeleted);
      return;
    }

    if (totalDeleted > 0) {
      showToast(isPermanent ? `Удалено навсегда: ${totalDeleted}` : `Отправлено в Корзину: ${totalDeleted}`);
    }
  }

  async function doDelete(pathsOverride, opts = { permanent: false }) {
    if (deleteInFlight) return;
    const permanent = Boolean(opts?.permanent);
    const rawPaths = Array.isArray(pathsOverride) ? pathsOverride : [...state.selected];
    if (!rawPaths.length) return;

    if (isInTrash() || rawPaths.every(isTrashPath)) {
      await doTrashPurge(rawPaths);
      return;
    }

    const validPaths = rawPaths.filter(p =>
      typeof p === 'string' &&
      p.trim() !== '' &&
      p !== '__PC__' &&
      p !== '__SETTINGS__' &&
      p !== '__TRASH__' &&
      p !== '__RICO_BG__'
    );
    if (!validPaths.length) return;

    const isCloud = isInGDrive() || validPaths.every(isGDrivePath);
    if (isCloud) {
      const execCloud = async () => {
        if (deleteInFlight) return;
        deleteInFlight = true;
        try {
          await rika('cancel_properties_scan', { scope: 'all' }).catch(() => {});
          const ids = validPaths.map(p => gdriveFolderIdOf(p));
          const res = await rika('gdrive_delete', { ids });
          await pruneDeletedPathsFromState(validPaths);
          showToast(`Удалено в корзину Google Диска: ${res.count}`);
          await refreshCurrentDir(true);
        } catch (err) {
          showToast(err.message, 4800);
        } finally {
          deleteInFlight = false;
          if (folderSizes) pumpFolderSizeQueue(folderSizes);
        }
      };
      if (state.config.confirm_delete || permanent) {
        openModal(`
          <div class="simple-modal">
            <div class="modal-head">
              <h3>Удалить в корзину Google Диска?</h3>
              <button class="pill-btn icon sm sl" id="delClose">${ICONS.close}</button>
            </div>
            <div style="font-size:13px;color:var(--on-surface-variant)">Выбрано элементов: <strong>${validPaths.length}</strong></div>
            <div class="modal-footer">
              <button class="pill-btn sm sl" id="delCancel">Отмена</button>
              <button class="pill-btn sm danger sl" id="delOk">Удалить</button>
            </div>
          </div>`);
        document.getElementById('delClose').onclick = closeModal;
        document.getElementById('delCancel').onclick = closeModal;
        document.getElementById('delOk').onclick = () => { closeModal(); execCloud(); };
      } else {
        await execCloud();
      }
      return;
    }

    const paths = validPaths.filter(p => !isDriveRootPath(p));
    if (!paths.length) {
      showToast('Нельзя удалить корневой диск');
      return;
    }

    if (permanent) {
      openPermanentConfirmModal(paths, { reason: 'explicit' });
      return;
    }

    if (state.config.confirm_delete) {
      openModal(`
        <div class="simple-modal">
          <div class="modal-head">
            <h3>Удалить в Корзину?</h3>
            <button class="pill-btn icon sm sl" id="delClose">${ICONS.close}</button>
          </div>
          <div style="font-size:13px;color:var(--on-surface-variant)">
            ${paths.length === 1
              ? `Переместить «<strong>${escapeHtml(baseNameOf(paths[0]))}</strong>» в Корзину?`
              : `Выбрано элементов: <strong>${paths.length}</strong>`}
          </div>
          <div class="modal-footer">
            <button class="pill-btn sm sl" id="delCancel">Отмена</button>
            <button class="pill-btn sm danger sl" id="delOk">Удалить</button>
          </div>
        </div>`);
      document.getElementById('delClose').onclick = closeModal;
      document.getElementById('delCancel').onclick = closeModal;
      document.getElementById('delOk').onclick = () => { closeModal(); executeLocalDelete(paths, false); };
    } else {
      await executeLocalDelete(paths, false);
    }
  }

  async function doCompress(fmt, pathsOverride) {
    const target = currentPath();
    if (target === '__PC__' || target === '__SETTINGS__') return;
    const sources = pathsOverride || [...state.selected];
    if (!sources.length) return;
    if (isGDrivePath(target) || sources.some(isGDrivePath)) {
      showToast('Архивация доступна только для локальных файлов');
      return;
    }
    const method = fmt === 'rar' ? 'compress_rar' : fmt === '7z' ? 'compress_7z' : 'compress_zip';
    try {
      const res = await rika(method, { sources, target_dir: target });
      state.selected = new Set([res.path]);
      showToast(`Создан архив: ${baseNameOf(res.path)}`);
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
    }
  }

  async function doExtract(archivePath, intoSubfolder) {
    if (isGDrivePath(archivePath)) { showToast('Сначала скачайте архив на компьютер'); return; }
    try {
      const res = await rika('extract_archive', { path: archivePath, into_subfolder: intoSubfolder });
      showToast(`Распаковано: ${baseNameOf(res.path)}`);
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
    }
  }

  async function doExtractMany(archivePaths, intoSubfolder) {
    const list = (archivePaths || []).filter(Boolean);
    if (!list.length) return;
    if (list.length === 1) {
      await doExtract(list[0], intoSubfolder);
      return;
    }
    const localList = list.filter(p => !isGDrivePath(p));
    if (!localList.length) {
      showToast('Сначала скачайте архивы на компьютер');
      return;
    }
    let okCount = 0;
    const failed = [];
    showToast(`Распаковка архивов: ${localList.length}…`);
    for (let i = 0; i < localList.length; i++) {
      const ap = localList[i];
      try {
        await rika('extract_archive', { path: ap, into_subfolder: intoSubfolder });
        okCount++;
      } catch (err) {
        failed.push({ name: baseNameOf(ap), error: err?.message || 'Ошибка распаковки' });
      }
    }
    if (okCount > 0) {
      await refreshCurrentDir(true);
    }
    if (failed.length === 0) {
      showToast(`Распаковано архивов: ${okCount}`);
    } else if (okCount > 0) {
      showToast(`Распаковано: ${okCount}, ошибок: ${failed.length} (${failed[0].name}: ${failed[0].error})`, 4800);
    } else {
      showToast(`Ошибка распаковки (${failed[0].name}): ${failed[0].error}`, 4800);
    }
  }

  async function doMoveToNewFolder(pathsOverride) {
    const parent = currentPath();
    if (parent === '__PC__' || parent === '__SETTINGS__' || isGDrivePath(parent)) return;
    const paths = pathsOverride || [...state.selected];
    if (!paths.length || paths.some(isGDrivePath)) return;
    try {
      const res = await rika('move_to_new_folder', { paths, parent });
      state.selected = new Set([res.folder]);
      showToast(`Перемещено в «${baseNameOf(res.folder)}»`);
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
    }
  }

  function addToShelf(entries) {
    if (isInTrash()) { showToast('Сначала восстановите файлы из Корзины'); return; }
    if (isInGDrive()) { showToast('Полка работает для локальных файлов'); return; }
    let added = 0;
    for (const e of entries) {
      if (isGDrivePath(e.path) || isTrashPath(e.path)) continue;
      if (!state.shelf.some(s => pathEq(s.path, e.path))) {
        state.shelf.push({ path: e.path, name: e.name, is_dir: e.is_dir });
        added++;
      }
    }
    showToast(added ? `Добавлено на полку: ${added}` : 'Уже на полке');
    render();
  }

  function openNewFolderModal(parentDir = currentPath()) {
    if (!parentDir || parentDir === '__PC__' || parentDir === '__TRASH__' || parentDir === '__SETTINGS__') { showToast('Откройте диск или папку'); return; }
    openModal(`
      <div class="simple-modal">
        <h3>Новая папка</h3>
        <div style="font-size:12px;color:var(--on-surface-variant)">В папке <strong>${escapeHtml(baseNameOf(parentDir))}</strong></div>
        <input class="modal-input" id="nfInput" value="Новая папка" />
        <div class="modal-footer">
          <button class="pill-btn sm sl" id="mCancel">Отмена</button>
          <button class="pill-btn sm primary sl" id="mOk">Создать</button>
        </div>
      </div>
    `);
    const inp = document.getElementById('nfInput');
    inp.focus(); inp.select();
    let submitted = false;
    const go = async () => {
      if (submitted) return;
      const name = inp.value.trim();
      if (!name) return;
      submitted = true;
      closeModal();
      try {
        if (isGDrivePath(parentDir)) {
          await rika('gdrive_create_folder', { parent_id: gdriveFolderIdOf(parentDir), name });
          await refreshCurrentDir(true);
          showToast(`Создана папка в Google Диске: «${name}»`);
          return;
        }
        const res = await rika('create_folder', { parent: parentDir, name });
        if (pathEq(parentDir, currentPath())) {
          state.selected = new Set([res.path]);
          await refreshCurrentDir(true);
        }
        showToast(`Создана папка «${baseNameOf(res.path)}»`);
      } catch (err) {
        showToast(err.message);
      }
    };
    document.getElementById('mOk').onclick = go;
    document.getElementById('mCancel').onclick = closeModal;
    inp.onkeydown = e => { if (e.key === 'Enter') go(); if (e.key === 'Escape') closeModal(); };
  }

  function openBatchRenameModal() {
    const dir = currentPath();
    if (isInGDrive() || isInTrash() || isInTagView() || dir === '__PC__' || (state.search.trim() && state.config.search_subfolders)) {
      showToast('Для массового переименования откройте папку с файлами');
      return;
    }

    // Snapshot the pane, not Set insertion order or the context-menu target.
    // Date groups can reorder entries; a collapsed group must not be renamed unseen.
    const paths = Array.from(document.querySelectorAll('#fileViewport [data-entry-path]'), el => el.dataset.entryPath)
      .filter(path => state.selected.has(path));
    const byPath = new Map((state.listing?.entries || []).map(item => [item.path, item]));
    if (paths.length !== state.selected.size || paths.some(path => !byPath.has(path))) {
      showToast('Раскройте группы и проверьте выделение перед переименованием');
      return;
    }
    const items = paths.map(path => byPath.get(path));
    const extension = item => {
      const dot = item.name.lastIndexOf('.');
      return !item.is_dir && dot > 0 ? item.name.slice(dot) : '';
    };

    openModal(`
      <form class="simple-modal" id="batchRename">
        <h3>Переименовать элементы (${paths.length})</h3>
        <label for="batchBase">Общее имя без расширения</label>
        <input class="modal-input" id="batchBase" required autocomplete="off" />
        <div style="font-size:12px;color:var(--on-surface-variant)">Нумерация по порядку в списке. Расширения сохранятся.</div>
        <div class="del-items-preview" id="batchPreview" aria-live="polite"></div>
        <div class="modal-footer">
          <button type="button" class="pill-btn sm sl" id="batchCancel">Отмена</button>
          <button type="submit" class="pill-btn sm primary sl">Переименовать</button>
        </div>
      </form>
    `);
    const form = document.getElementById('batchRename');
    const input = document.getElementById('batchBase');
    const preview = document.getElementById('batchPreview');
    const first = items[0];
    input.value = first.name.slice(0, first.name.length - extension(first).length);
    input.oninput = () => {
      const base = input.value.trim();
      form.querySelector('[type=submit]').disabled = !base;
      preview.innerHTML = !base ? '' : items.slice(0, 3).map((item, i) => {
        const label = escapeHtml(`${item.name} → ${base} (${i + 1})${extension(item)}`);
        return `<div class="del-item-pill" title="${label}">${label}</div>`;
      }).join('') + (items.length > 3 ? `<div class="del-item-pill">Ещё: ${items.length - 3}</div>` : '');
    };
    input.oninput();
    input.focus();
    input.select();
    document.getElementById('batchCancel').onclick = closeModal;
    let submitted = false;
    const tabId = state.activeTabId;
    form.onsubmit = async e => {
      e.preventDefault();
      const base = input.value.trim();
      if (submitted || !base) return;
      submitted = true;
      closeModal();
      try {
        const result = await rika('rename_batch', { paths, base });
        if (state.activeTabId === tabId && pathEq(currentPath(), dir)) {
          state.selected = new Set(result.paths);
          state.lastSelectedPath = result.paths[0];
        }
        showToast(`Переименовано: ${result.paths.length}`);
      } catch (err) {
        showToast(err.message, 6000);
      } finally {
        if (pathEq(currentPath(), dir)) await refreshCurrentDir(true);
      }
    };
  }

  function startRename() {
    if (state.selected.size > 1) return openBatchRenameModal();
    if (state.selected.size !== 1) return;
    resetTypeAhead();
    state.renamingPath = [...state.selected][0];
    render();
    const inp = document.querySelector('.rename-input');
    if (inp) {
      inp.focus();
      const dot = inp.value.lastIndexOf('.');
      if (dot > 0) inp.setSelectionRange(0, dot);
      else inp.select();
    }
  }

  async function commitRename(oldPath, newName) {
    state.renamingPath = null;
    const trimmed = String(newName || '').trim();
    const existingEntry = getVisibleEntries().find(e => e.path === oldPath);
    const oldName = existingEntry ? existingEntry.name : baseNameOf(oldPath);
    if (!trimmed || trimmed === oldName) {
      render();
      return;
    }
    try {
      if (isGDrivePath(oldPath)) {
        await rika('gdrive_rename', { file_id: gdriveFolderIdOf(oldPath), new_name: trimmed });
        showToast(`Переименовано в Google Диске: ${trimmed}`);
        await refreshCurrentDir(true);
        return;
      }
      const res = await rika('rename_item', { path: oldPath, new_name: trimmed });
      state.selected = new Set([res.path]);
      showToast(`Переименовано: ${baseNameOf(res.path)}`);
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
      render();
    }
  }

  /* =====================================================================
     NETWORK DRIVE & GOOGLE DRIVE CONNECTION MODAL (DPAPI-SAFE STATUS)
     ===================================================================== */
  async function openConnectModal(initialTab = 'network') {
    await refreshNetworkAndCloud();
    let activeTabMode = initialTab;

    const renderModal = () => {
      const letters = state.availableLetters.length ? state.availableLetters : ['Z:', 'Y:', 'X:', 'W:', 'V:', 'G:'];
      const clouds = allCloudDrives(false);
      const env = state.cloudEnv;
      const gd = state.gdriveStatus;

      openModal(`
        <div class="net-dialog">
          <div class="props-header">
            <div class="props-hero-ico">${activeTabMode === 'gdrive' ? ICONS.gdrive : ICONS.globe}</div>
            <div class="props-title-box">
              <h2>Подключение дисков и облака</h2>
              <div class="props-path">Сетевые папки SMB / WebDAV и Google Диск</div>
            </div>
            <button class="pill-btn icon sl" id="ncClose">${ICONS.close}</button>
          </div>

          <div class="net-tabs">
            <button class="net-tab-btn sl ${activeTabMode === 'network' ? 'active' : ''}" data-nc-tab="network">${ICONS.globe} Сетевой диск</button>
            <button class="net-tab-btn sl ${activeTabMode === 'gdrive' ? 'active' : ''}" data-nc-tab="gdrive">${ICONS.gdrive} Google Диск и облако</button>
          </div>

          ${activeTabMode === 'network' ? `
            <div style="display:flex;flex-direction:column;gap:10px">
              <div class="form-grid">
                <div class="field-box">
                  <label class="field-label">Буква диска</label>
                  <select class="st-select" id="ncLetter" style="min-width:0;width:100%">
                    <option value="AUTO">Авто</option>
                    ${letters.map(l => `<option value="${escapeHtml(l)}">${escapeHtml(l)}</option>`).join('')}
                  </select>
                </div>
                <div class="field-box">
                  <label class="field-label">Сетевой путь (SMB / UNC / WebDAV)</label>
                  <input class="field-input" id="ncRemote" placeholder="\\\\192.168.1.10\\Shared или https://..." />
                </div>
              </div>

              <div class="form-grid-2">
                <div class="field-box">
                  <label class="field-label">Логин (необязательно)</label>
                  <input class="field-input" id="ncUser" placeholder="DOMAIN\\user или user" />
                </div>
                <div class="field-box">
                  <label class="field-label">Пароль (необязательно)</label>
                  <input class="field-input" id="ncPass" type="password" placeholder="••••••••" />
                </div>
              </div>

              <label style="display:flex;align-items:center;gap:8px;font-size:12.5px;color:var(--on-surface-variant);cursor:pointer">
                <input type="checkbox" id="ncPersist" checked style="accent-color:var(--primary);width:15px;height:15px" />
                Восстанавливать подключение при входе в Windows
              </label>

              <div style="display:flex;gap:8px;justify-content:flex-end">
                <button class="pill-btn sm outline sl" id="ncAddShortcut" title="Добавить ярлык без назначения буквы диска">Как ярлык UNC</button>
                <button class="pill-btn sm primary sl" id="ncConnectBtn">${ICONS.plus} Подключить диск</button>
              </div>

              ${(state.networkDrives.length || state.config.network_shortcuts.length) ? `
                <div class="sp-sep"></div>
                <div class="field-label">Подключённые сетевые диски и ярлыки</div>
                <div style="display:flex;flex-direction:column;gap:6px;max-height:160px;overflow-y:auto">
                  ${state.networkDrives.map(nd => `
                    <div class="cloud-card">
                      <div class="cloud-card-left">
                        ${ICONS.globe}
                        <div style="min-width:0">
                          <div class="cloud-card-title">${escapeHtml(nd.letter)} · ${escapeHtml(nd.status)}</div>
                          <div class="cloud-card-sub" title="${escapeHtml(nd.remote)}">${escapeHtml(nd.remote)}</div>
                        </div>
                      </div>
                      <div style="display:flex;gap:6px">
                        <button class="pill-btn sm tonal sl" data-nc-open="${escapeHtml(nd.path)}">Открыть</button>
                        <button class="pill-btn sm danger sl" data-nc-disconn="${escapeHtml(nd.letter)}">Откл.</button>
                      </div>
                    </div>`).join('')}
                  ${state.config.network_shortcuts.map((ns, idx) => `
                    <div class="cloud-card">
                      <div class="cloud-card-left">
                        ${ICONS.link}
                        <div style="min-width:0">
                          <div class="cloud-card-title">${escapeHtml(ns.name)}</div>
                          <div class="cloud-card-sub">${escapeHtml(ns.path)}</div>
                        </div>
                      </div>
                      <div style="display:flex;gap:6px">
                        <button class="pill-btn sm tonal sl" data-nc-open="${escapeHtml(ns.path)}">Открыть</button>
                        <button class="pill-btn sm danger sl" data-nc-del-sc="${idx}">Удалить</button>
                      </div>
                    </div>`).join('')}
                </div>` : ''}
            </div>
          ` : `
            <div style="display:flex;flex-direction:column;gap:10px;max-height:66vh;overflow-y:auto;padding-right:2px">
              <div class="cloud-card featured" style="flex-direction:column;align-items:stretch;gap:10px">
                <div style="display:flex;align-items:center;justify-content:space-between;gap:10px">
                  <div class="cloud-card-left">
                    ${ICONS.gdrive}
                    <div style="min-width:0">
                      <div class="cloud-card-title">Облачный Google Диск (без сохранения на ПК)</div>
                      <div class="cloud-card-sub">Загружайте файлы напрямую в облако — токены защищены шифрованием Windows DPAPI</div>
                    </div>
                  </div>
                  ${gd?.connected ? `<span class="meta-pill tonal">Подключён</span>` : ''}
                </div>

                ${gd?.connected ? `
                  <div style="display:flex;align-items:center;justify-content:space-between;gap:10px;padding:10px 12px;border-radius:12px;background:var(--surface-container)">
                    <div style="min-width:0">
                      <div style="font-size:12.5px;font-weight:600">${escapeHtml(gd.email || 'Google Диск')}</div>
                      <div style="font-size:11px;color:var(--on-surface-variant)" class="num">Занято ${formatSize(gd.used_bytes)} из ${formatSize(gd.limit_bytes || 15 * 1024 * 1024 * 1024)}</div>
                    </div>
                    <div style="display:flex;gap:6px">
                      <button class="pill-btn sm primary sl" id="ncOpenCloudGdrive">Открыть Диск</button>
                      <button class="pill-btn sm danger sl" id="ncDisconnCloudGdrive">Выйти</button>
                    </div>
                  </div>
                ` : `
                  <div class="form-grid-2">
                    <div class="field-box">
                      <label class="field-label">Google OAuth Client ID</label>
                      <input class="field-input" id="gdClientId" placeholder="12345...apps.googleusercontent.com" />
                    </div>
                    <div class="field-box">
                      <label class="field-label">Client Secret (необязательно с PKCE)</label>
                      <input class="field-input" id="gdClientSecret" type="password" placeholder="GOCSPX-..." />
                    </div>
                  </div>
                  <div style="display:flex;align-items:center;justify-content:space-between;gap:8px">
                    <button class="link-btn" id="gdCloudConsoleBtn">Где взять Client ID? (Google Cloud)</button>
                    <button class="pill-btn sm primary sl" id="gdOAuthLoginBtn">${ICONS.gdrive} Войти через Google</button>
                  </div>

                  <div class="sp-sep"></div>
                  <div style="display:flex;flex-direction:column;gap:6px">
                    <div style="display:flex;align-items:center;justify-content:space-between">
                      <label class="field-label">Или быстрый вход по Access Token (OAuth Playground)</label>
                      <button class="link-btn" id="gdPlaygroundBtn">Получить токен</button>
                    </div>
                    <div style="display:flex;gap:6px">
                      <input class="field-input" id="gdAccessToken" placeholder="ya29.a0..." style="flex:1" />
                      <button class="pill-btn sm tonal sl" id="gdTokenConnectBtn">Подключить</button>
                    </div>
                  </div>
                `}
              </div>

              <div class="cloud-card">
                <div class="cloud-card-left">
                  ${ICONS.folderOpen}
                  <div style="min-width:0">
                    <div class="cloud-card-title">Локальная папка / Google Drive для ПК</div>
                    <div class="cloud-card-sub">${env.has_gdrive_desktop ? 'Google Drive для ПК установлен' : 'Выбрать смонтированный диск (G:\\) или открыть в браузере'}</div>
                  </div>
                </div>
                <div style="display:flex;gap:6px">
                  <button class="pill-btn sm outline sl" id="ncPickGdrive">${ICONS.plus} Папка…</button>
                  ${env.has_gdrive_desktop
                    ? `<button class="pill-btn sm tonal sl" id="ncLaunchGdrive">Запустить</button>`
                    : `<button class="pill-btn sm outline sl" id="ncWebGdrive">Веб</button>`}
                </div>
              </div>

              ${env.has_rclone ? `
                <div class="cloud-card" style="flex-direction:column;align-items:stretch;gap:8px">
                  <div style="display:flex;align-items:center;justify-content:space-between">
                    <div class="cloud-card-title">Монтирование через rclone</div>
                    <span class="meta-pill">rclone найден</span>
                  </div>
                  ${env.rclone_remotes.length ? `
                    <div class="form-grid">
                      <select class="st-select" id="ncRcloneLetter" style="min-width:0;width:100%">
                        ${letters.map(l => `<option value="${escapeHtml(l)}">${escapeHtml(l)}</option>`).join('')}
                      </select>
                      <div style="display:flex;gap:6px">
                        <select class="st-select" id="ncRcloneRemote" style="flex:1;min-width:0">
                          ${env.rclone_remotes.map(r => `<option value="${escapeHtml(r)}">${escapeHtml(r)}:</option>`).join('')}
                        </select>
                        <button class="pill-btn sm primary sl" id="ncRcloneMount">Смонтировать</button>
                      </div>
                    </div>
                  ` : `<div style="font-size:12px;color:var(--on-surface-variant)">В rclone пока нет remotes (выполните <code>rclone config</code>).</div>`}
                </div>` : ''}

              ${clouds.length ? `
                <div class="field-label" style="margin-top:2px">Подключённые и найденные локальные облака</div>
                <div style="display:flex;flex-direction:column;gap:6px">
                  ${clouds.map(c => `
                    <div class="cloud-card">
                      <div class="cloud-card-left">
                        ${cloudIcon(c.provider)}
                        <div style="min-width:0">
                          <div class="cloud-card-title">${escapeHtml(c.name)} ${c.auto_detected ? '<span class="meta-pill" style="margin-left:4px">Авто</span>' : ''}</div>
                          <div class="cloud-card-sub" title="${escapeHtml(c.path)}">${escapeHtml(c.path)}</div>
                        </div>
                      </div>
                      <div style="display:flex;gap:6px">
                        <button class="pill-btn sm tonal sl" data-nc-open="${escapeHtml(c.path)}">Открыть</button>
                        ${!c.auto_detected ? `<button class="pill-btn sm danger sl" data-nc-rm-cloud="${escapeHtml(c.id)}">Убрать</button>` : ''}
                      </div>
                    </div>`).join('')}
                </div>` : ''}
            </div>
          `}
        </div>
      `);

      document.getElementById('ncClose').onclick = closeModal;
      document.querySelectorAll('[data-nc-tab]').forEach(b => {
        b.onclick = () => { activeTabMode = b.dataset.ncTab; renderModal(); };
      });
      document.querySelectorAll('[data-nc-open]').forEach(b => {
        b.onclick = () => { closeModal(); navigateTo(b.dataset.ncOpen); };
      });
      document.querySelectorAll('[data-nc-disconn]').forEach(b => {
        b.onclick = async () => {
          try {
            await rika('disconnect_network_drive', { letter: b.dataset.ncDisconn });
            showToast(`Диск ${b.dataset.ncDisconn} отключён`);
            await refreshNetworkAndCloud();
            render();
            renderModal();
          } catch (e) { showToast(e.message); }
        };
      });
      document.querySelectorAll('[data-nc-del-sc]').forEach(b => {
        b.onclick = () => {
          state.config.network_shortcuts.splice(Number(b.dataset.ncDelSc), 1);
          persistConfig();
          render();
          renderModal();
        };
      });
      document.querySelectorAll('[data-nc-rm-cloud]').forEach(b => {
        b.onclick = () => {
          state.config.cloud_drives = state.config.cloud_drives.filter(c => c.id !== b.dataset.ncRmCloud);
          persistConfig();
          render();
          renderModal();
        };
      });

      const connBtn = document.getElementById('ncConnectBtn');
      if (connBtn) connBtn.onclick = async () => {
        const letter = document.getElementById('ncLetter').value;
        const remote = document.getElementById('ncRemote').value.trim();
        const username = document.getElementById('ncUser').value.trim();
        const password = document.getElementById('ncPass').value;
        const persistent = document.getElementById('ncPersist').checked;
        if (!remote) { showToast('Введите сетевой путь'); return; }
        connBtn.disabled = true;
        connBtn.textContent = 'Подключаем…';
        try {
          const res = await rika('map_network_drive', { letter, remote, username, password, persistent });
          await refreshNetworkAndCloud();
          closeModal();
          showToast(`Сетевой диск подключён: ${res.path}`);
          navigateTo(res.path);
        } catch (err) {
          showToast(err.message);
          renderModal();
        }
      };

      const addScBtn = document.getElementById('ncAddShortcut');
      if (addScBtn) addScBtn.onclick = () => {
        const remote = document.getElementById('ncRemote').value.trim();
        if (!remote) { showToast('Введите сетевой путь \\\\server\\share'); return; }
        const name = remote.replace(/^\\+/, '').split('\\').filter(Boolean).slice(-1)[0] || remote;
        state.config.network_shortcuts.push({ name, path: remote });
        persistConfig();
        render();
        renderModal();
        showToast(`Добавлен сетевой ярлык: ${name}`);
      };

      const pickG = document.getElementById('ncPickGdrive');
      if (pickG) pickG.onclick = async () => {
        try {
          const res = await rika('pick_folder', { title: 'Выберите папку или диск Google Диска' });
          if (res.path) {
            const label = 'Google Диск · ' + baseNameOf(res.path);
            state.config.cloud_drives.push({
              id: 'gd-' + Date.now(),
              provider: 'gdrive',
              name: label,
              path: res.path
            });
            persistConfig();
            showToast(`Подключён: ${label}`);
            render();
            renderModal();
          }
        } catch (e) { showToast(e.message); }
      };

      const launchG = document.getElementById('ncLaunchGdrive');
      if (launchG) launchG.onclick = async () => {
        try {
          await rika('launch_gdrive_desktop');
          showToast('Запускаем Google Диск для компьютера…');
          setTimeout(async () => { await refreshNetworkAndCloud(); render(); }, 3000);
        } catch (e) { showToast(e.message); }
      };
      const webG = document.getElementById('ncWebGdrive');
      if (webG) webG.onclick = () => rika('open_url', { url: 'https://drive.google.com/' });

      const openCloudGd = document.getElementById('ncOpenCloudGdrive');
      if (openCloudGd) openCloudGd.onclick = () => { closeModal(); navigateTo('__GDRIVE__/root'); };

      const disconnCloudGd = document.getElementById('ncDisconnCloudGdrive');
      if (disconnCloudGd) disconnCloudGd.onclick = async () => {
        await rika('gdrive_disconnect');
        state.gdriveStatus = { connected: false, email: '', used_bytes: 0, limit_bytes: 0, has_client_id: false };
        showToast('Облачный Google Диск отключён');
        render();
        renderModal();
      };

      const gdConsole = document.getElementById('gdCloudConsoleBtn');
      if (gdConsole) gdConsole.onclick = () => rika('open_url', { url: 'https://console.cloud.google.com/apis/credentials' });

      const gdPlay = document.getElementById('gdPlaygroundBtn');
      if (gdPlay) gdPlay.onclick = () => rika('open_url', { url: 'https://developers.google.com/oauthplayground/?scope=https://www.googleapis.com/auth/drive' });

      const gdOAuthBtn = document.getElementById('gdOAuthLoginBtn');
      if (gdOAuthBtn) gdOAuthBtn.onclick = async () => {
        const cid = document.getElementById('gdClientId').value.trim();
        const csec = document.getElementById('gdClientSecret').value.trim();
        if (!cid) { showToast('Введите Google OAuth Client ID'); return; }
        gdOAuthBtn.disabled = true;
        gdOAuthBtn.textContent = 'Ждём вход в браузере…';
        try {
          const st = await rika('gdrive_connect_oauth', { client_id: cid, client_secret: csec });
          state.gdriveStatus = { ...state.gdriveStatus, ...st, connected: true };
          closeModal();
          showToast(`Google Диск подключён (${state.gdriveStatus.email || 'OK'})`);
          navigateTo('__GDRIVE__/root');
        } catch (err) {
          showToast(err.message);
          renderModal();
        }
      };

      const gdTokBtn = document.getElementById('gdTokenConnectBtn');
      if (gdTokBtn) gdTokBtn.onclick = async () => {
        const tok = document.getElementById('gdAccessToken').value.trim();
        if (!tok) { showToast('Вставьте Access Token'); return; }
        gdTokBtn.disabled = true;
        gdTokBtn.textContent = 'Проверка…';
        try {
          const st = await rika('gdrive_connect_token', { token: tok });
          state.gdriveStatus = { ...state.gdriveStatus, ...st, connected: true };
          closeModal();
          showToast(`Google Диск подключён (${state.gdriveStatus.email || 'OK'})`);
          navigateTo('__GDRIVE__/root');
        } catch (err) {
          showToast(err.message);
          renderModal();
        }
      };

      const rMount = document.getElementById('ncRcloneMount');
      if (rMount) rMount.onclick = async () => {
        const remote = document.getElementById('ncRcloneRemote').value;
        const letter = document.getElementById('ncRcloneLetter').value;
        try {
          const res = await rika('rclone_mount_drive', { remote, letter });
          showToast(`rclone монтирует ${remote}: на ${res.path}`);
          setTimeout(async () => { await refreshNetworkAndCloud(); render(); renderModal(); }, 1800);
        } catch (e) { showToast(e.message); }
      };
    };

    renderModal();
  }

  /* =====================================================================
     RICO PENGUIN EASTER EGG (ZERO EMOJIS, UNIFIED WALLPAPER SYSTEM!)
     ===================================================================== */
  const RICO_QUOTES = [
    '«Кабум?» — «Да, Рико, кабум!»',
    '«Рико, доставай динамит! ...или хотя бы 7-Zip.»',
    '«Улыбаемся и машем, парни! Файлы сами себя не разберут.»',
    '«Ковальски, анализ!» — «Сэр, здесь 100% чистый Rust и ноль лагов!»',
    '«Не трогайте ледяной блок — там кэш Windows!»'
  ];
  let ricoClickCount = 0;
  let ricoClickTimer = null;
  let ricoQuoteIdx = 0;

  function registerRicoLogoTap() {
    ricoClickCount++;
    clearTimeout(ricoClickTimer);
    ricoClickTimer = setTimeout(() => { ricoClickCount = 0; }, 1400);
    if (ricoClickCount >= 5) {
      ricoClickCount = 0;
      openRicoEasterEgg();
    }
  }

  function openRicoEasterEgg() {
    const app = document.getElementById('rikaApp');
    if (app) {
      app.classList.remove('rico-kaboom-shake');
      void app.offsetWidth;
      app.classList.add('rico-kaboom-shake');
      setTimeout(() => app.classList.remove('rico-kaboom-shake'), 480);
    }

    const quote = RICO_QUOTES[ricoQuoteIdx % RICO_QUOTES.length];
    ricoQuoteIdx++;

    openModal(`
      <div class="rico-modal" id="ricoModalBox">
        <div class="rico-img-wrap">
          <img src="/assets/rico.jpg" alt="Пингвин Рико">
          <span class="rico-badge">КАБУМ!</span>
        </div>
        <div class="rico-quote" id="ricoQuoteText">${escapeHtml(quote)}</div>
        <div class="rico-sub">${ICONS.penguin}<span>Секретная пасхалка Rika · вы нашли легендарного Рико</span></div>
        <div style="display:flex;gap:8px;justify-content:center;flex-wrap:wrap;margin-top:2px">
          <button class="pill-btn sm tonal sl" id="ricoKaboomBtn">${ICONS.kaboom} Ещё раз КАБУМ!</button>
          <button class="pill-btn sm outline sl" id="ricoSetBgBtn">${ICONS.fileImage} Поставить Рико на фон</button>
          <button class="pill-btn sm primary sl" id="ricoCloseBtn">Улыбаемся и машем</button>
        </div>
      </div>
    `);

    document.getElementById('ricoCloseBtn').onclick = closeModal;
    document.getElementById('ricoKaboomBtn').onclick = () => {
      const box = document.getElementById('ricoModalBox');
      const qt = document.getElementById('ricoQuoteText');
      if (qt) qt.textContent = RICO_QUOTES[ricoQuoteIdx++ % RICO_QUOTES.length];
      if (box) {
        box.classList.remove('rico-kaboom-shake');
        void box.offsetWidth;
        box.classList.add('rico-kaboom-shake');
      }
      if (app) {
        app.classList.remove('rico-kaboom-shake');
        void app.offsetWidth;
        app.classList.add('rico-kaboom-shake');
        setTimeout(() => app.classList.remove('rico-kaboom-shake'), 480);
      }
    };
    document.getElementById('ricoSetBgBtn').onclick = () => {
      state.config.bg_photo_path = '__RICO_BG__';
      state.config.bg_scope = 'sidebar';
      state.config.bg_blur = 4;
      state.config.bg_dim = 40;
      state.config.surface_opacity = 62;
      applyThemeAndBackdrop();
      persistConfig();
      closeModal();
      render();
      showToast('Рико теперь охраняет вашу боковую панель!');
    };
  }

  /* =====================================================================
     CUSTOM PROPERTIES DIALOG (LOCAL RUST ANALYTICS + CLOUD GUARD!)
     ===================================================================== */
  async function openPropertiesDialog(targetPath) {
    if (!targetPath || targetPath === '__PC__' || targetPath === '__SETTINGS__') return;

    if (isGDrivePath(targetPath)) {
      const item = getVisibleEntries().find(e => e.path === targetPath);
      const name = item ? item.name : baseNameOf(targetPath);
      const sizeStr = item ? (item.is_dir ? 'Папка' : formatSize(item.size)) : '—';
      const modStr = item ? formatDateMs(item.modified_ms, item.modified_str) : '—';
      openModal(`
        <div class="props-dialog" style="width:480px">
          <div class="props-header">
            <div class="props-hero-ico">${ICONS.gdrive}</div>
            <div class="props-title-box">
              <h2 title="${escapeHtml(name)}">${escapeHtml(name)}</h2>
              <div class="props-path">Google Диск · облачный объект</div>
            </div>
            <button class="pill-btn icon sl" id="pClose">${ICONS.close}</button>
          </div>
          <div class="kpi-strip num">
            <div class="kpi-tile"><strong>${escapeHtml(sizeStr)}</strong><span>Размер</span></div>
            <div class="kpi-tile"><strong>${escapeHtml(item?.ext ? '.' + item.ext.toUpperCase() : (item?.is_dir ? 'DIR' : 'CLOUD'))}</strong><span>Тип</span></div>
            <div class="kpi-tile"><strong>${escapeHtml(modStr)}</strong><span>Изменён</span></div>
          </div>
          <div class="modal-footer">
            ${item && !item.is_dir ? `<button class="pill-btn sm tonal sl" id="pGdDl">${ICONS.download} Скачать</button>` : ''}
            ${item?.web_view_link ? `<button class="pill-btn sm outline sl" id="pGdWeb">${ICONS.globe} В браузере</button>` : ''}
            <button class="pill-btn sm primary sl" id="pDone">Готово</button>
          </div>
        </div>`);
      document.getElementById('pClose').onclick = closeModal;
      document.getElementById('pDone').onclick = closeModal;
      const dl = document.getElementById('pGdDl');
      if (dl && item) dl.onclick = () => { closeModal(); downloadGDriveEntry(item, null); };
      const wb = document.getElementById('pGdWeb');
      if (wb && item?.web_view_link) wb.onclick = () => rika('open_url', { url: item.web_view_link });
      return;
    }

    openModal(`
      <div class="props-dialog" style="width:460px;align-items:center;padding:34px 24px">
        <div class="props-hero-ico">${ICONS.chart}</div>
        <div style="font-family:var(--font-display);font-size:15px;font-weight:700">Сканируем ${escapeHtml(baseNameOf(targetPath))}…</div>
        <div style="font-size:12.5px;color:var(--on-surface-variant)">Параллельный анализ состава файлов на Rust</div>
      </div>
    `);

    const myModalSeq = ++propsModalReqSeq;
    try {
      const p = await rika('analyze_properties', { path: targetPath, sha256: true, scope: 'modal' });
      if (myModalSeq !== propsModalReqSeq || !document.getElementById('modalBackdrop').classList.contains('open')) return;

      if (p.is_dir) {
        const maxHeavy = p.top_heavy[0]?.size || 1;
        openModal(`
          <div class="props-dialog">
            <div class="props-header">
              <div class="props-hero-ico">${ICONS.folder}</div>
              <div class="props-title-box">
                <h2 title="${escapeHtml(p.name)}">${escapeHtml(p.name)}</h2>
                <div class="props-path" title="${escapeHtml(p.path)}">${escapeHtml(p.path)}</div>
              </div>
              <button class="pill-btn sm tonal sl" id="pCopyPath">${ICONS.link} Путь</button>
              <button class="pill-btn icon sl" id="pClose">${ICONS.close}</button>
            </div>

            <div class="kpi-strip num">
              <div class="kpi-tile"><strong>${formatSize(p.total_bytes)}</strong><span>Общий размер внутри</span></div>
              <div class="kpi-tile"><strong>${p.file_count.toLocaleString('ru-RU')}</strong><span>Файлов</span></div>
              <div class="kpi-tile"><strong>${p.dir_count.toLocaleString('ru-RU')}</strong><span>Подпапок</span></div>
            </div>

            <div class="analytics-card">
              <div class="analytics-top">
                <h3>Состав файлов по категориям</h3>
                <span class="meta-pill num">${p.scan_ms} мс · Rust rayon</span>
              </div>
              ${p.categories.length ? `
                <div class="segmented-bar">
                  ${p.categories.map(c => {
                    const pct = p.total_bytes > 0 ? Math.max(2, (c.bytes / p.total_bytes) * 100) : 0;
                    return `<div class="seg-part" style="width:${pct.toFixed(1)}%;background:${CAT_COLORS[c.key] || 'var(--primary)'}" title="${escapeHtml(c.label)}: ${formatSize(c.bytes)}"></div>`;
                  }).join('')}
                </div>
                <div class="analytics-grid">
                  <div class="donut-wrap">
                    ${renderDonutSvg(p.categories, p.total_bytes, 152, 20)}
                    <div class="donut-center num">
                      <strong>${formatSize(p.total_bytes)}</strong>
                      <span>${p.categories.length} категорий</span>
                    </div>
                  </div>
                  <div class="cat-list num">
                    ${p.categories.map(c => {
                      const pct = p.total_bytes > 0 ? Math.round((c.bytes / p.total_bytes) * 100) : 0;
                      const col = CAT_COLORS[c.key] || 'var(--primary)';
                      return `
                        <div class="cat-row">
                          <div class="cat-row-head">
                            <span class="cat-dot" style="background:${col}"></span>
                            <span class="cat-name">${escapeHtml(c.label)}</span>
                            <span class="cat-count">${c.count.toLocaleString('ru-RU')} шт. · ${pct}%</span>
                            <span class="cat-size">${formatSize(c.bytes)}</span>
                          </div>
                          <div class="cat-track"><div class="cat-fill" style="width:${Math.max(3, pct)}%;background:${col}"></div></div>
                        </div>`;
                    }).join('')}
                  </div>
                </div>
              ` : `<div style="font-size:12.5px;color:var(--on-surface-variant)">Папка пуста — внутри нет файлов.</div>`}
            </div>

            ${p.top_heavy.length ? `
              <div>
                <div class="nav-sec-head" style="padding:0 4px 6px">
                  <span class="nav-sec-title">Самые тяжёлые файлы внутри</span>
                </div>
                <div class="heavy-list num">
                  ${p.top_heavy.map(h => {
                    const ic = iconForEntry({ is_dir: false, kind: h.kind, ext: '', name: h.rel_path });
                    const w = Math.max(6, Math.round((h.size / maxHeavy) * 100));
                    return `
                      <div class="heavy-row" data-jump-file="${escapeHtml(h.full_path)}">
                        <div class="heavy-name" title="${escapeHtml(h.rel_path)}">
                          <span class="f-icon-box ${ic.cls}" style="width:22px;height:22px;border-radius:6px">${ic.svg}</span>
                          <span style="overflow:hidden;text-overflow:ellipsis">${escapeHtml(h.rel_path)}</span>
                        </div>
                        <div class="heavy-bar"><div class="heavy-fill" style="width:${w}%"></div></div>
                        <div class="heavy-size">${formatSize(h.size)}</div>
                      </div>`;
                  }).join('')}
                </div>
              </div>` : ''}

            <div style="display:flex;justify-content:space-between;align-items:center;font-size:11.5px;color:var(--on-surface-variant);padding:4px 4px 0" class="num">
              <span>Создана: ${escapeHtml(p.created_str)} · Изменена: ${escapeHtml(p.modified_str)}</span>
              <span>${p.readonly ? 'Только чтение' : 'Чтение и запись'}</span>
            </div>

            <div class="modal-footer">
              <button class="pill-btn sm sl" id="pZip">${ICONS.archive} ZIP</button>
              <button class="pill-btn sm sl" id="p7z">${ICONS.fileArchive} 7Z</button>
              ${state.hasWinrar ? `<button class="pill-btn sm sl" id="pRar">${ICONS.fileArchive} RAR</button>` : ''}
              <button class="pill-btn sm sl" id="pWinProps">${ICONS.explorer} Windows</button>
              <button class="pill-btn sm primary sl" id="pDone">Готово</button>
            </div>
          </div>
        `);

        document.getElementById('pZip').onclick = () => { closeModal(); doCompress('zip', [p.path]); };
        document.getElementById('p7z').onclick = () => { closeModal(); doCompress('7z', [p.path]); };
        const pr = document.getElementById('pRar');
        if (pr) pr.onclick = () => { closeModal(); doCompress('rar', [p.path]); };
        document.querySelectorAll('[data-jump-file]').forEach(row => {
          row.onclick = () => {
            const fp = row.dataset.jumpFile;
            const idx = fp.lastIndexOf('\\');
            if (idx > 0) {
              closeModal();
              navigateTo(fp.slice(0, idx)).then(() => {
                state.selected = new Set([fp]);
                render();
                loadPreviewForSelection();
              });
            }
          };
        });
      } else {
        openModal(`
          <div class="props-dialog" style="width:520px">
            <div class="props-header">
              <div class="props-hero-ico">${iconForEntry({ is_dir: false, name: p.name, ext: p.ext }).svg}</div>
              <div class="props-title-box">
                <h2 title="${escapeHtml(p.name)}">${escapeHtml(p.name)}</h2>
                <div class="props-path" title="${escapeHtml(p.path)}">${escapeHtml(p.path)}</div>
              </div>
              <button class="pill-btn icon sl" id="pClose">${ICONS.close}</button>
            </div>
            <div class="kpi-strip num">
              <div class="kpi-tile"><strong>${formatSize(p.total_bytes)}</strong><span>Размер файла</span></div>
              <div class="kpi-tile"><strong>.${escapeHtml((p.ext || 'bin').toUpperCase())}</strong><span>Расширение</span></div>
              <div class="kpi-tile"><strong>${p.readonly ? 'R/O' : 'R/W'}</strong><span>Доступ</span></div>
            </div>
            ${p.sha256 ? `
              <div class="analytics-card" style="gap:7px">
                <div style="display:flex;justify-content:space-between;align-items:center">
                  <span style="font-size:11.5px;color:var(--on-surface-variant)">SHA-256</span>
                  <button class="pill-btn sm sl" id="pCopySha">${ICONS.copy} Копировать</button>
                </div>
                <div style="font-family:var(--font-mono);font-size:11px;word-break:break-all;background:var(--surface-cont-solid);padding:8px 10px;border-radius:10px;user-select:text">${escapeHtml(p.sha256)}</div>
              </div>` : ''}
            <div style="font-size:12px;color:var(--on-surface-variant)" class="num">
              Создан: <strong style="color:var(--on-surface)">${escapeHtml(p.created_str)}</strong> · Изменён: <strong style="color:var(--on-surface)">${escapeHtml(p.modified_str)}</strong>
            </div>
            <div class="modal-footer">
              <button class="pill-btn sm sl" id="pWinProps">${ICONS.explorer} Windows</button>
              <button class="pill-btn sm tonal sl" id="pCopyPath">${ICONS.link} Путь</button>
              <button class="pill-btn sm primary sl" id="pDone">Готово</button>
            </div>
          </div>
        `);
        const cs = document.getElementById('pCopySha');
        if (cs) cs.onclick = () => { rika('clipboard_set_text', { text: p.sha256 }); showToast('SHA-256 скопирован'); };
      }

      document.getElementById('pClose').onclick = closeModal;
      document.getElementById('pDone').onclick = closeModal;
      document.getElementById('pWinProps').onclick = () => rika('show_win_properties', { path: p.path });
      const cp = document.getElementById('pCopyPath');
      if (cp) cp.onclick = () => { rika('clipboard_set_text', { text: p.path }); showToast('Путь скопирован'); };
    } catch (err) {
      if (myModalSeq !== propsModalReqSeq || err?.message === 'cancelled') return;
      closeModal();
      showToast(err.message);
    }
  }

  /* =====================================================================
     SPLIT-ISLAND CONTEXT MENU + ROCK-SOLID JS SUBMENU HOVER CONTROLLER
     ===================================================================== */
  const ctxSubCloseTimers = new Map();
  let ctxMenuOpenSeq = 0;

  function clearAllCtxSubTimers() {
    for (const t of ctxSubCloseTimers.values()) clearTimeout(t);
    ctxSubCloseTimers.clear();
  }

  function bindContextSubmenus(menu) {
    clearAllCtxSubTimers();
    const wraps = [...menu.querySelectorAll('.ctx-sub-wrap')];
    const z = getUiZoom();

    const cancelClose = (wrap) => {
      const tid = ctxSubCloseTimers.get(wrap);
      if (tid) { clearTimeout(tid); ctxSubCloseTimers.delete(wrap); }
    };

    const closeWrap = (wrap) => {
      cancelClose(wrap);
      wrap.classList.remove('sub-open');
    };

    const openWrap = (wrap) => {
      cancelClose(wrap);
      for (const other of wraps) {
        if (other !== wrap) closeWrap(other);
      }
      const sub = wrap.querySelector(':scope > .ctx-submenu');
      if (!sub) return;
      sub.classList.remove('flip-left');
      sub.style.top = '-6px';
      wrap.classList.add('sub-open');

      const menuRect = menu.getBoundingClientRect();
      const subRect = sub.getBoundingClientRect();
      if (menuRect.right + subRect.width + 8 > window.innerWidth && menuRect.left - subRect.width - 8 >= 0) {
        sub.classList.add('flip-left');
      }

      const sr2 = sub.getBoundingClientRect();
      if (sr2.bottom > window.innerHeight - 10) {
        const over = (sr2.bottom - (window.innerHeight - 10)) / z;
        const maxUp = (sr2.top - 8) / z;
        sub.style.top = `${-6 - Math.ceil(Math.min(over, Math.max(0, maxUp)))}px`;
      }
    };

    const scheduleClose = (wrap) => {
      cancelClose(wrap);
      const tid = setTimeout(() => {
        ctxSubCloseTimers.delete(wrap);
        wrap.classList.remove('sub-open');
      }, 260);
      ctxSubCloseTimers.set(wrap, tid);
    };

    for (const wrap of wraps) {
      const sub = wrap.querySelector(':scope > .ctx-submenu');
      const trigger = wrap.querySelector(':scope > .ctx-item.has-sub');

      wrap.addEventListener('mouseenter', () => openWrap(wrap));
      wrap.addEventListener('mouseleave', () => scheduleClose(wrap));

      if (sub) {
        sub.addEventListener('mouseenter', () => cancelClose(wrap));
      }
      if (trigger) {
        trigger.addEventListener('click', (e) => {
          e.stopPropagation();
          if (wrap.classList.contains('sub-open')) closeWrap(wrap);
          else openWrap(wrap);
        });
      }
    }
  }

  function positionContextMenu(menu, clientX, clientY) {
    const z = getUiZoom();
    const vw = window.innerWidth / z;
    const vh = window.innerHeight / z;
    const zx = clientX / z;
    const zy = clientY / z;
    const mw = menu.offsetWidth || 292;
    const mh = menu.offsetHeight || 340;
    menu.style.left = Math.max(8, Math.min(zx, vw - mw - 10)) + 'px';
    menu.style.top  = Math.max(8, Math.min(zy, vh - mh - 10)) + 'px';
  }

  function openRenameDriveModal(driveRoot, driveMeta) {
    const root = normalizeDriveRoot(driveRoot);
    const letter = root.slice(0, 2);
    const currentLabel = driveMeta?.label || '';
    const fsHint = driveMeta?.fs_name
      ? (/fat/i.test(driveMeta.fs_name) ? `${driveMeta.fs_name}: до 11 символов` : `${driveMeta.fs_name}: до 32 символов`)
      : 'NTFS до 32 символов, FAT/exFAT до 11 символов';
    openModal(`
      <div class="simple-modal">
        <div class="modal-head">
          <h3>Переименовать диск ${escapeHtml(letter)}</h3>
          <button class="pill-btn icon sm sl" id="rdClose">${ICONS.close}</button>
        </div>
        <div style="font-size:12px;color:var(--on-surface-variant)">Новая метка тома (${escapeHtml(fsHint)}). Оставьте пустым, чтобы сбросить метку.</div>
        <input class="modal-input" id="rdInput" value="${escapeHtml(currentLabel)}" maxlength="32" placeholder="Локальный диск" />
        <div class="modal-footer">
          <button class="pill-btn sm sl" id="rdCancel">Отмена</button>
          <button class="pill-btn sm primary sl" id="rdOk">Сохранить</button>
        </div>
      </div>
    `);
    const inp = document.getElementById('rdInput');
    inp.focus();
    inp.select();
    let submitted = false;
    const go = async () => {
      if (submitted) return;
      submitted = true;
      const label = inp.value.trim();
      closeModal();
      try {
        await rika('rename_volume_label', { path: root, label });
        await refreshNetworkAndCloud();
        render();
        showToast(label ? `Диск ${letter} переименован в «${label}»` : `Метка диска ${letter} очищена`);
      } catch (err) {
        showToast(err.message, 4800);
      }
    };
    document.getElementById('rdClose').onclick = closeModal;
    document.getElementById('rdCancel').onclick = closeModal;
    document.getElementById('rdOk').onclick = go;
    inp.onkeydown = e => {
      e.stopPropagation();
      if (e.key === 'Enter') { e.preventDefault(); go(); }
      if (e.key === 'Escape') { e.preventDefault(); closeModal(); }
    };
  }

  function showDriveContextMenu(drivePath, x, y) {
    if (!isDriveRootPath(drivePath)) return;
    const menu = document.getElementById('ctxMenu');
    if (!menu) return;
    ctxMenuOpenSeq++;
    clearAllCtxSubTimers();

    const root = normalizeDriveRoot(drivePath);
    const letter = root.slice(0, 2).toUpperCase();
    const drive = findDriveMeta(root);
    const isSystemC = letter === 'C:';
    const fav = isPinned(root);
    const vscodeApp = (state.installedApps || []).find(a => /visual studio code|code\.exe/i.test(`${a.name || ''} ${a.exe || ''}`));
    const driveTitle = drive ? `${drive.label} (${drive.letter})` : `Локальный диск (${letter})`;
    const driveSub = (drive && drive.free_bytes != null && drive.total_bytes != null)
      ? `${formatSize(drive.free_bytes)} свободно из ${formatSize(drive.total_bytes)}`
      : root;

    const createSub = `
      <div class="ctx-sub-wrap">
        <button class="ctx-item has-sub sl">${ICONS.plus} <span>Создать</span></button>
        <div class="ctx-submenu">
          <button class="ctx-item sl" data-dctx="new-folder">${ICONS.newFolder} <span>Папку</span></button>
          <button class="ctx-item sl" data-dctx="new-txt">${ICONS.fileText} <span>Текстовый файл</span></button>
        </div>
      </div>`;

    const hasManageItems = !drive?.is_network || Boolean(drive?.is_removable) || !isSystemC;

    menu.innerHTML = `
      <div class="ctx-island">
        <div class="ctx-target-head drive-head">
          <span class="ctx-drive-ico">${drive?.is_network ? ICONS.globe : ICONS.drive}</span>
          <div class="ctx-drive-meta">
            <span class="ctx-drive-title">${escapeHtml(driveTitle)}</span>
            <span class="ctx-drive-sub num">${escapeHtml(driveSub)}</span>
          </div>
        </div>
        <button class="ctx-item accent sl" data-dctx="open">${ICONS.folderOpen} <span>Открыть</span></button>
        <button class="ctx-item sl" data-dctx="open-tab">${ICONS.plus} <span>Открыть в новой вкладке</span></button>
        <button class="ctx-item sl" data-dctx="new-win">${ICONS.newWindow} <span>Открыть в новом окне</span></button>
        <button class="ctx-item sl" data-dctx="pin">${fav ? ICONS.pinFill : ICONS.pin} <span>${fav ? 'Открепить из избранного' : 'Закрепить в избранном'}</span></button>
      </div>

      <div class="ctx-island">
        <button class="ctx-item sl" data-dctx="terminal">${ICONS.terminal} <span>Открыть в терминале</span></button>
        <button class="ctx-item sl" data-dctx="terminal-admin">${ICONS.shieldAdmin} <span>Терминал от администратора</span></button>
        ${vscodeApp ? `<button class="ctx-item sl" data-dctx="vscode">${ICONS.fileCode} <span>Открыть в VS Code</span></button>` : ''}
        ${createSub}
      </div>

      ${hasManageItems ? `
        <div class="ctx-island">
          ${!drive?.is_network ? `<button class="ctx-item sl" data-dctx="rename-vol">${ICONS.rename} <span>Переименовать диск…</span></button>` : ''}
          ${drive?.is_removable ? `<button class="ctx-item sl" data-dctx="eject">${ICONS.eject} <span>Извлечь</span></button>` : ''}
          ${!isSystemC && !drive?.is_network ? `<button class="ctx-item danger sl" data-dctx="format">${ICONS.formatDrive} <span>Форматировать…</span></button>` : ''}
        </div>` : ''}

      <div class="ctx-island">
        <button class="ctx-item sl" data-dctx="copy-path">${ICONS.link} <span>Копировать путь</span></button>
        <button class="ctx-item sl" data-dctx="show-explorer">${ICONS.explorer} <span>Открыть в Проводнике Windows</span></button>
        <button class="ctx-item props-highlight sl" data-dctx="props-rika">${ICONS.chart} <span>Анализ места (Свойства Rika)</span></button>
        <button class="ctx-item sl" data-dctx="props-win">${ICONS.explorer} <span>Свойства Windows</span></button>
      </div>
    `;

    menu.classList.add('open');
    positionContextMenu(menu, x, y);
    bindContextSubmenus(menu);

    menu.querySelectorAll('[data-dctx]').forEach(btn => {
      btn.onclick = async () => {
        const a = btn.dataset.dctx;
        hideContextMenu();
        if (a === 'open') navigateTo(root);
        else if (a === 'open-tab') openInNewTab(root);
        else if (a === 'new-win') rika('open_new_window', { path: root }).catch(e => showToast(e.message));
        else if (a === 'pin') togglePin(root);
        else if (a === 'terminal') rika('open_in_terminal', { path: root }).catch(e => showToast(e.message));
        else if (a === 'terminal-admin') rika('open_terminal_as_admin', { path: root }).catch(e => showToast(e.message));
        else if (a === 'vscode' && vscodeApp) {
          rika('launch_open_with', { path: root, exe_path: vscodeApp.exe, command: '' })
            .catch(() => rika('open_with_app', { exe: vscodeApp.exe, path: root }))
            .catch(e => showToast(e.message));
        }
        else if (a === 'new-folder') openNewFolderModal(root);
        else if (a === 'new-txt') {
          try {
            const res = await rika('create_file', { parent: root, name: 'Новый документ.txt', content: '' });
            showToast(`Создан файл: ${baseNameOf(res.path)}`);
            if (pathEq(root, currentPath())) await refreshCurrentDir(true);
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'rename-vol') openRenameDriveModal(root, drive);
        else if (a === 'eject') {
          try {
            await rika('eject_drive', { path: root });
            if (isSameOrDescendantPath(currentPath(), root)) {
              await navigateTo('__PC__');
            }
            await refreshNetworkAndCloud();
            render();
            showToast(`Диск ${letter} безопасно извлечён`);
          } catch (e) { showToast(e.message, 4800); }
        }
        else if (a === 'format') rika('format_drive_dialog', { path: root }).catch(e => showToast(e.message, 4800));
        else if (a === 'copy-path') {
          rika('clipboard_set_text', { text: root }).then(() => showToast('Путь скопирован')).catch(e => showToast(e.message));
        }
        else if (a === 'show-explorer') rika('show_in_explorer', { path: root }).catch(e => showToast(e.message));
        else if (a === 'props-rika') openPropertiesDialog(root);
        else if (a === 'props-win') rika('show_drive_properties', { path: root }).catch(e => showToast(e.message));
      };
    });
  }

  function openTagEditorModal(existingTag = null, assignToPaths = null) {
    const isEdit = Boolean(existingTag);
    let selectedColor = existingTag?.color || 'coral';
    const isPreset = TAG_COLOR_PRESETS.some(p => p.id === selectedColor);
    const customHexInit = /^#[0-9a-fA-F]{6}$/.test(selectedColor) ? selectedColor : '#EC7B52';

    openModal(`
      <form class="simple-modal" id="tagEditorForm">
        <div class="modal-head">
          <h3>${isEdit ? 'Редактировать тег' : 'Новый тег'}</h3>
          <button type="button" class="pill-btn icon sm sl" id="mClose">${ICONS.close}</button>
        </div>
        <label for="tagNameInput">Название тега</label>
        <input class="modal-input" id="tagNameInput" maxlength="40" required autocomplete="off" placeholder="Например: Важное, Работа, Фото…" value="${escapeHtml(existingTag?.name || '')}" />
        <label>Цвет выделения</label>
        <div class="tag-color-grid" id="tagColorGrid">
          ${TAG_COLOR_PRESETS.map(p => `
            <button type="button" class="tag-color-btn ${selectedColor === p.id ? 'active' : ''}" data-tag-color="${p.id}" style="--tag-c:${p.hex}" title="${p.label}">
              ${selectedColor === p.id ? ICONS.check : ''}
            </button>`).join('')}
          <input type="color" id="tagCustomColor" value="${escapeHtml(customHexInit)}" title="Свой цвет" style="width:30px;height:28px;border:none;border-radius:8px;background:transparent;cursor:pointer;padding:0" />
        </div>
        <div class="modal-footer">
          ${isEdit ? `<button type="button" class="pill-btn sm danger-outline sl" id="tagDeleteBtn" style="margin-right:auto">${ICONS.trash} Удалить</button>` : ''}
          <button type="button" class="pill-btn sm sl" id="tagCancelBtn">Отмена</button>
          <button type="submit" class="pill-btn sm primary sl">${isEdit ? 'Сохранить' : 'Создать'}</button>
        </div>
      </form>
    `);

    const form = document.getElementById('tagEditorForm');
    const nameInp = document.getElementById('tagNameInput');
    const customInp = document.getElementById('tagCustomColor');
    const syncColorBtns = () => {
      document.querySelectorAll('#tagColorGrid [data-tag-color]').forEach(btn => {
        const on = btn.dataset.tagColor === selectedColor;
        btn.classList.toggle('active', on);
        btn.innerHTML = on ? ICONS.check : '';
      });
    };
    document.querySelectorAll('#tagColorGrid [data-tag-color]').forEach(btn => {
      btn.onclick = () => {
        selectedColor = btn.dataset.tagColor;
        syncColorBtns();
      };
    });
    customInp.oninput = () => {
      selectedColor = customInp.value.toUpperCase();
      syncColorBtns();
    };
    if (!isPreset && /^#[0-9a-fA-F]{6}$/.test(selectedColor)) {
      customInp.value = selectedColor;
    }

    document.getElementById('mClose').onclick = closeModal;
    document.getElementById('tagCancelBtn').onclick = closeModal;
    const delBtn = document.getElementById('tagDeleteBtn');
    if (delBtn && existingTag) {
      delBtn.onclick = async () => {
        closeModal();
        try {
          const res = await rika('tags_delete', { id: existingTag.id });
          if (res?.state) state.tagsState = res.state;
          showToast(`Тег «${existingTag.name}» удалён`);
          if (pathEq(currentPath(), `__TAG__::${existingTag.id}`)) await navigateTo('__PC__');
          else render();
        } catch (err) { showToast(err.message); }
      };
    }

    nameInp.focus();
    nameInp.select();

    form.onsubmit = async e => {
      e.preventDefault();
      const name = nameInp.value.trim();
      if (!name) return;
      closeModal();
      try {
        if (isEdit) {
          const res = await rika('tags_update', { id: existingTag.id, name, color: selectedColor });
          if (res?.state) state.tagsState = res.state;
          showToast(`Тег «${name}» обновлён`);
        } else {
          const res = await rika('tags_create', { name, color: selectedColor });
          if (res?.state) state.tagsState = res.state;
          if (res?.tag && Array.isArray(assignToPaths) && assignToPaths.length) {
            const setRes = await rika('tags_set_items', {
              paths: assignToPaths,
              tag_id: res.tag.id,
              assign: true
            });
            if (setRes?.state) state.tagsState = setRes.state;
          }
          showToast(`Создан тег «${name}»`);
        }
        render();
      } catch (err) { showToast(err.message); }
    };
  }

  function showTrashSidebarContextMenu(x, y) {
    const menu = document.getElementById('ctxMenu');
    ++ctxMenuOpenSeq;
    clearAllCtxSubTimers();
    menu.innerHTML = `
      <div class="ctx-island">
        <div class="ctx-target-head">${ICONS.trash} <span>Корзина</span></div>
        <button class="ctx-item accent sl" data-tctx="open">${ICONS.folderOpen} <span>Открыть Корзину</span></button>
        <button class="ctx-item sl" data-tctx="open-tab">${ICONS.plus} <span>Открыть в новой вкладке</span></button>
      </div>
      <div class="ctx-island">
        <button class="ctx-item danger sl" data-tctx="empty">${ICONS.trashForever} <span>Очистить Корзину</span></button>
      </div>`;
    menu.classList.add('open');
    positionContextMenu(menu, x, y);
    menu.querySelectorAll('[data-tctx]').forEach(btn => {
      btn.onclick = () => {
        const a = btn.dataset.tctx;
        hideContextMenu();
        if (a === 'open') navigateTo('__TRASH__');
        else if (a === 'open-tab') openInNewTab('__TRASH__');
        else if (a === 'empty') doTrashEmpty(true);
      };
    });
  }

  function showTagContextMenu(tag, x, y) {
    if (!tag) return;
    const menu = document.getElementById('ctxMenu');
    ++ctxMenuOpenSeq;
    clearAllCtxSubTimers();
    const tagPath = `__TAG__::${tag.id}`;
    menu.innerHTML = `
      <div class="ctx-island">
        <div class="ctx-target-head"><span class="tag-swatch-mark" style="--tag-c:${escapeHtml(tagColorCss(tag.color))}"></span> <span>${escapeHtml(tag.name)}</span></div>
        <button class="ctx-item accent sl" data-tagctx="open">${ICONS.folderOpen} <span>Показать элементы</span></button>
        <button class="ctx-item sl" data-tagctx="open-tab">${ICONS.plus} <span>Открыть в новой вкладке</span></button>
        <button class="ctx-item sl" data-tagctx="edit">${ICONS.rename} <span>Изменить тег…</span></button>
      </div>
      <div class="ctx-island">
        <button class="ctx-item danger sl" data-tagctx="delete">${ICONS.trash} <span>Удалить тег</span></button>
      </div>`;
    menu.classList.add('open');
    positionContextMenu(menu, x, y);
    menu.querySelectorAll('[data-tagctx]').forEach(btn => {
      btn.onclick = async () => {
        const a = btn.dataset.tagctx;
        hideContextMenu();
        if (a === 'open') navigateTo(tagPath);
        else if (a === 'open-tab') openInNewTab(tagPath);
        else if (a === 'edit') openTagEditorModal(tag);
        else if (a === 'delete') {
          try {
            const res = await rika('tags_delete', { id: tag.id });
            if (res?.state) state.tagsState = res.state;
            showToast(`Тег «${tag.name}» удалён`);
            if (pathEq(currentPath(), tagPath)) await navigateTo('__PC__');
            else render();
          } catch (err) { showToast(err.message); }
        }
      };
    });
  }

  function showContextMenu(x, y, entry) {
    const menu = document.getElementById('ctxMenu');
    const myCtxSeq = ++ctxMenuOpenSeq;
    clearAllCtxSubTimers();
    const curDir = currentPath();
    const cfg = state.config;

    // Recycle Bin Context Menu
    if (isInTrash()) {
      const selTrash = state.selected.size > 0 && entry && state.selected.has(entry.path)
        ? [...state.selected]
        : (entry ? [entry.path] : []);
      if (entry) {
        menu.innerHTML = `
          <div class="ctx-island">
            <div class="ctx-target-head">${iconForEntry(entry).svg} <span>${escapeHtml(entry.name)}</span></div>
            <button class="ctx-item accent sl" data-ctx="trash-restore">${ICONS.refresh} <span>Восстановить${selTrash.length > 1 ? ` (${selTrash.length})` : ''}</span></button>
            ${entry.original_parent ? `<button class="ctx-item sl" data-ctx="trash-orig">${ICONS.folderOpen} <span>Открыть исходную папку</span></button>` : ''}
            <button class="ctx-item danger sl" data-ctx="trash-purge">${ICONS.trashForever} <span>Удалить навсегда</span></button>
          </div>
          <div class="ctx-island">
            <button class="ctx-item danger sl" data-ctx="trash-empty">${ICONS.trash} <span>Очистить всю Корзину</span></button>
          </div>`;
      } else {
        menu.innerHTML = `
          <div class="ctx-island">
            <button class="ctx-item accent sl" data-ctx="trash-restore-all">${ICONS.refresh} <span>Восстановить всё</span></button>
            <button class="ctx-item sl" data-ctx="refresh">${ICONS.refresh} <span>Обновить (F5)</span></button>
            <button class="ctx-item danger sl" data-ctx="trash-empty">${ICONS.trash} <span>Очистить Корзину</span></button>
          </div>`;
      }
      menu.classList.add('open');
      positionContextMenu(menu, x, y);
      menu.querySelectorAll('[data-ctx-tag]').forEach(btn => {
      btn.onclick = async () => {
        const tagId = btn.dataset.ctxTag;
        const assign = btn.dataset.ctxTagOn !== '1';
        const selPaths = [...state.selected];
        const activePaths = selPaths.length ? selPaths : (entry ? [entry.path] : []);
        hideContextMenu();
        if (!activePaths.length) return;
        try {
          const res = await rika('tags_set_items', { paths: activePaths, tag_id: tagId, assign });
          if (res?.state) state.tagsState = res.state;
          const tag = getTagById(tagId);
          showToast(assign ? `Тег «${tag?.name || ''}» добавлен` : `Тег «${tag?.name || ''}» снят`);
          if (isInTagView()) await refreshCurrentDir(true);
          else render();
        } catch (err) { showToast(err.message); }
      };
    });

    menu.querySelectorAll('[data-ctx]').forEach(btn => {
        btn.onclick = async () => {
          const a = btn.dataset.ctx;
          hideContextMenu();
          if (a === 'trash-restore') await doTrashRestore(selTrash);
          else if (a === 'trash-restore-all') await doTrashRestore((state.listing?.entries || []).map(e => e.path));
          else if (a === 'trash-orig' && entry?.original_parent) navigateTo(entry.original_parent);
          else if (a === 'trash-purge') await doTrashPurge(selTrash);
          else if (a === 'trash-empty') await doTrashEmpty();
          else if (a === 'refresh') refreshCurrentDir(false);
        };
      });
      return;
    }

    // Cloud Google Drive Context Menu
    if (isGDrivePath(curDir)) {
      if (entry) {
        menu.innerHTML = `
          <div class="ctx-island">
            <div class="ctx-target-head">${iconForEntry(entry).svg} <span>${escapeHtml(entry.name)}</span></div>
            ${entry.is_dir
              ? `<button class="ctx-item accent sl" data-ctx="open">${ICONS.folderOpen} <span>Открыть папку</span></button>`
              : `<button class="ctx-item accent sl" data-ctx="gd-download">${ICONS.download} <span>Скачать на ПК…</span></button>`}
            ${entry.web_view_link ? `<button class="ctx-item sl" data-ctx="gd-web">${ICONS.globe} <span>Открыть в браузере</span></button>` : ''}
            <button class="ctx-item sl" data-ctx="rename">${ICONS.rename} <span>Переименовать (F2)</span></button>
            <button class="ctx-item sl" data-ctx="props">${ICONS.info} <span>Сведения</span></button>
            <button class="ctx-item danger sl" data-ctx="delete">${ICONS.trash} <span>Удалить в корзину Диска</span></button>
          </div>`;
      } else {
        menu.innerHTML = `
          <div class="ctx-island">
            <button class="ctx-item accent sl" data-ctx="gd-upload">${ICONS.upload} <span>Загрузить файлы на Диск…</span></button>
            <button class="ctx-item sl" data-ctx="new-folder">${ICONS.newFolder} <span>Создать папку</span></button>
            <button class="ctx-item sl" data-ctx="paste">${ICONS.paste} <span>Вставить (загрузить с ПК)</span></button>
            <button class="ctx-item sl" data-ctx="refresh">${ICONS.refresh} <span>Обновить (F5)</span></button>
          </div>`;
      }
      menu.classList.add('open');
      positionContextMenu(menu, x, y);
      menu.querySelectorAll('[data-ctx-tag]').forEach(btn => {
      btn.onclick = async () => {
        const tagId = btn.dataset.ctxTag;
        const assign = btn.dataset.ctxTagOn !== '1';
        const selPaths = [...state.selected];
        const activePaths = selPaths.length ? selPaths : (entry ? [entry.path] : []);
        hideContextMenu();
        if (!activePaths.length) return;
        try {
          const res = await rika('tags_set_items', { paths: activePaths, tag_id: tagId, assign });
          if (res?.state) state.tagsState = res.state;
          const tag = getTagById(tagId);
          showToast(assign ? `Тег «${tag?.name || ''}» добавлен` : `Тег «${tag?.name || ''}» снят`);
          if (isInTagView()) await refreshCurrentDir(true);
          else render();
        } catch (err) { showToast(err.message); }
      };
    });

    menu.querySelectorAll('[data-ctx]').forEach(btn => {
        btn.onclick = async () => {
          const a = btn.dataset.ctx;
          hideContextMenu();
          if (a === 'open') openEntry(entry);
          else if (a === 'gd-download') downloadGDriveEntry(entry, null);
          else if (a === 'gd-web' && entry.web_view_link) rika('open_url', { url: entry.web_view_link });
          else if (a === 'gd-upload') doGDrivePickAndUpload();
          else if (a === 'new-folder') openNewFolderModal(curDir);
          else if (a === 'paste') doClipboardPaste();
          else if (a === 'rename') startRename();
          else if (a === 'props') openPropertiesDialog(entry.path);
          else if (a === 'delete') doDelete(entry ? [entry.path] : undefined);
          else if (a === 'refresh') refreshCurrentDir(false);
        };
      });
      return;
    }

    const isSingleLocalFile = Boolean(entry && !entry.is_dir);

    if (entry) {
      const isFolder = entry.is_dir;
      const isArchive = isArchiveEntry(entry);
      const visibleNow = getVisibleEntries();
      const selPathsNow = [...state.selected];
      const activePathsNow = selPathsNow.length ? selPathsNow : [entry.path];
      const activeEntriesNow = visibleNow.filter(e => activePathsNow.includes(e.path));
      const effectiveEntries = activeEntriesNow.length ? activeEntriesNow : [entry];
      const selectedArchives = effectiveEntries.filter(isArchiveEntry);
      const allSelectedAreArchives = effectiveEntries.length > 0 && selectedArchives.length === effectiveEntries.length;
      const showExtractRow = allSelectedAreArchives || (isArchive && selectedArchives.length >= 1);
      const extractCount = selectedArchives.length || (isArchive ? 1 : 0);
      const fav = isFolder && isPinned(entry.path);
      const runnableAdmin = !isFolder && canRunAsAdmin(entry);

      const openWithSub = `
        <div class="ctx-sub-wrap">
          <button class="ctx-item has-sub sl">${ICONS.openWith} <span>Открыть с помощью</span></button>
          <div class="ctx-submenu" id="openWithSubmenu">
            <div class="ctx-sub-scroll" id="openWithDynamicList">
              <div class="ctx-sub-loading">Загрузка приложений…</div>
            </div>
            <div class="ctx-sep"></div>
            <button class="ctx-item sl" data-ctx="open-with-dialog">${ICONS.newWindow} <span>Выбрать другое приложение…</span></button>
          </div>
        </div>`;

      const createSub = isFolder ? `
        <div class="ctx-sub-wrap">
          <button class="ctx-item has-sub sl">${ICONS.plus} <span>Создать внутри</span></button>
          <div class="ctx-submenu">
            <button class="ctx-item sl" data-ctx="new-folder-in">${ICONS.newFolder} <span>Папку</span></button>
            <button class="ctx-item sl" data-ctx="new-txt-in">${ICONS.fileText} <span>Текстовый файл (.txt)</span></button>
            <button class="ctx-item sl" data-ctx="new-md-in">${ICONS.fileCode} <span>Markdown (.md)</span></button>
          </div>
        </div>` : '';

      const allTags = state.tagsState?.tags || [];
      const tagSub = `
        <div class="ctx-sub-wrap">
          <button class="ctx-item has-sub sl">${ICONS.tag} <span>Теги</span></button>
          <div class="ctx-submenu">
            ${allTags.map(t => {
              const allHave = activePathsNow.length > 0 && activePathsNow.every(ap =>
                (state.tagsState?.by_path?.[normalizeTagPathKey(ap)] || []).includes(t.id)
              );
              return `
                <button class="ctx-item sl" data-ctx-tag="${escapeHtml(t.id)}" data-ctx-tag-on="${allHave ? '1' : '0'}">
                  <span class="tag-swatch-mark" style="--tag-c:${escapeHtml(tagColorCss(t.color))}"></span>
                  <span>${escapeHtml(t.name)}</span>
                  <span class="ctx-tag-check ${allHave ? 'on' : ''}" style="--tag-c:${escapeHtml(tagColorCss(t.color))}">${allHave ? ICONS.check : ''}</span>
                </button>`;
            }).join('')}
            ${allTags.length ? '<div class="ctx-sep"></div>' : ''}
            <button class="ctx-item sl" data-ctx="tag-new">${ICONS.plus} <span>Создать тег…</span></button>
          </div>
        </div>`;

      const archiveRow = showExtractRow ? `
        <div class="ctx-inline-row">
          ${ICONS.archive}
          <span class="ctx-inline-label">${extractCount > 1 ? `Распаковать (${extractCount})` : 'Распаковать'}</span>
          <div class="ctx-mini-pills">
            <button class="ctx-mpill sl" data-ctx="extract-here">Сюда</button>
            <button class="ctx-mpill sl" data-ctx="extract-sub">В папку</button>
          </div>
        </div>` : `
        <div class="ctx-inline-row">
          ${ICONS.archive}
          <span class="ctx-inline-label">Сжать в архив</span>
          <div class="ctx-mini-pills">
            <button class="ctx-mpill sl" data-ctx="arc-zip">ZIP</button>
            ${cfg.ctx_show_7z ? `<button class="ctx-mpill sl" data-ctx="arc-7z">7Z</button>` : ''}
            ${state.hasWinrar && cfg.ctx_show_rar ? `<button class="ctx-mpill sl" data-ctx="arc-rar">RAR</button>` : ''}
          </div>
        </div>`;

      menu.innerHTML = `
        <div class="ctx-island">
          <div class="ctx-target-head">${iconForEntry(entry).svg} <span>${escapeHtml(entry.name)}</span></div>
          <div class="ctx-quick-strip">
            <button class="ctx-qbtn sl" data-ctx="cut" title="Вырезать (Ctrl+X)">${ICONS.cut}</button>
            <button class="ctx-qbtn sl" data-ctx="copy" title="Копировать (Ctrl+C)">${ICONS.copy}</button>
            <button class="ctx-qbtn sl" data-ctx="move-new" title="В новую папку">${ICONS.moveFolder}</button>
            <button class="ctx-qbtn sl" data-ctx="rename" title="Переименовать (F2)">${ICONS.rename}</button>
            <button class="ctx-qbtn danger sl" data-ctx="delete" title="Удалить в корзину (Del · Shift+клик — навсегда)">${ICONS.trash}</button>
          </div>
        </div>

        <div class="ctx-island">
          ${isFolder ? `
            <div class="ctx-inline-row">
              ${ICONS.folderOpen}
              <span class="ctx-inline-label" style="font-weight:600;color:var(--primary);cursor:pointer" data-ctx="open">Открыть</span>
              <div class="ctx-mini-pills">
                <button class="ctx-mpill sl" data-ctx="open-tab">Вкладка</button>
                <button class="ctx-mpill sl" data-ctx="new-win">Окно</button>
              </div>
            </div>
            <button class="ctx-item sl" data-ctx="pin">${fav ? ICONS.pinFill : ICONS.pin} <span>${fav ? 'Убрать из избранного' : 'В избранное'}</span></button>
            ${cfg.ctx_show_terminal ? `
              <button class="ctx-item sl" data-ctx="terminal">${ICONS.terminal} <span>Открыть в Терминале</span></button>
              <button class="ctx-item sl" data-ctx="terminal-admin">${ICONS.shieldAdmin} <span>Терминал от администратора</span></button>
            ` : ''}
            ${createSub}
          ` : `
            <button class="ctx-item accent sl" data-ctx="open">${ICONS.folderOpen} <span>Открыть</span></button>
            ${runnableAdmin ? `<button class="ctx-item sl" data-ctx="run-admin">${ICONS.shieldAdmin} <span>Запуск от имени администратора</span></button>` : ''}
            ${openWithSub}
          `}
          ${archiveRow}
          ${tagSub}
          <button class="ctx-item sl" data-ctx="shelf">${ICONS.shelf} <span>Добавить на полку</span></button>
          <div class="ctx-inline-row">
            ${ICONS.link}
            <span class="ctx-inline-label">Копировать путь</span>
            <div class="ctx-mini-pills">
              <button class="ctx-mpill sl" data-ctx="copy-path">Полный</button>
              <button class="ctx-mpill sl" data-ctx="copy-rel">Относ.</button>
            </div>
          </div>
        </div>

        <div class="ctx-island">
          <button class="ctx-item props-highlight sl" data-ctx="props">${ICONS.chart} <span>${isFolder ? 'Свойства и график' : 'Свойства файла'}</span></button>
          <div class="ctx-sub-wrap">
            <button class="ctx-item has-sub sl">${ICONS.info} <span>Больше опций</span></button>
            <div class="ctx-submenu">
              ${cfg.ctx_show_explorer ? `<button class="ctx-item sl" data-ctx="show-win">${ICONS.explorer} <span>Показать в Проводнике</span></button>` : ''}
              ${isFolder ? `<button class="ctx-item sl" data-ctx="search-in">${ICONS.search} <span>Поиск в этой папке</span></button>` : ''}
              <button class="ctx-item sl" data-ctx="dup">${ICONS.copy} <span>Дублировать здесь</span></button>
              ${!isFolder && cfg.ctx_show_sha ? `<button class="ctx-item sl" data-ctx="sha">${ICONS.fileCode} <span>Копировать SHA-256</span></button>` : ''}
              <button class="ctx-item sl" data-ctx="win-props">${ICONS.explorer} <span>Свойства Windows</span></button>
            </div>
          </div>
          <div class="ctx-sep"></div>
          <button class="ctx-item danger sl" data-ctx="delete-permanent">${ICONS.trashForever} <span>Удалить навсегда (Shift+Del)</span></button>
        </div>
      `;
    } else {
      const canEdit = curDir !== '__PC__' && curDir !== '__SETTINGS__' && !isTagPath(curDir);
      menu.innerHTML = `
        <div class="ctx-island">
          ${canEdit ? `
            <button class="ctx-item accent sl" data-ctx="new-folder">${ICONS.newFolder} <span>Создать папку</span></button>
            <button class="ctx-item sl" data-ctx="new-txt">${ICONS.fileText} <span>Создать текстовый файл</span></button>
            <button class="ctx-item sl" data-ctx="paste">${ICONS.paste} <span>Вставить (Ctrl+V)</span></button>
            ${state.undoLabel ? `<button class="ctx-item sl" data-ctx="undo">${ICONS.undo} <span>Отменить: ${escapeHtml(state.undoLabel)} (Ctrl+Z)</span></button>` : ''}
            <button class="ctx-item sl" data-ctx="pin-cur">${isPinned(curDir) ? ICONS.pinFill : ICONS.pin} <span>${isPinned(curDir) ? 'Убрать из избранного' : 'Закрепить в избранном'}</span></button>
            ${cfg.ctx_show_terminal ? `
              <button class="ctx-item sl" data-ctx="terminal">${ICONS.terminal} <span>Открыть в Терминале</span></button>
              <button class="ctx-item sl" data-ctx="terminal-admin">${ICONS.shieldAdmin} <span>Терминал от администратора</span></button>
            ` : ''}
          ` : ''}
          <button class="ctx-item sl" data-ctx="refresh">${ICONS.refresh} <span>Обновить (F5)</span></button>
        </div>
        ${canEdit ? `
          <div class="ctx-island">
            <button class="ctx-item props-highlight sl" data-ctx="props-dir">${ICONS.chart} <span>Свойства папки и график</span></button>
            ${cfg.ctx_show_explorer ? `<button class="ctx-item sl" data-ctx="show-dir">${ICONS.explorer} <span>Показать в Проводнике</span></button>` : ''}
          </div>` : ''}
      `;
    }

    menu.classList.add('open');
    positionContextMenu(menu, x, y);
    bindContextSubmenus(menu);

    // Asynchronously load real Windows Open-With registered apps for single local files
    if (isSingleLocalFile) {
      const populateFallbackApps = (listEl) => {
        const fallbackApps = state.installedApps || [];
        if (!fallbackApps.length) {
          listEl.innerHTML = `<div class="ctx-sub-loading">Нет зарегистрированных приложений</div>`;
          return;
        }
        listEl.innerHTML = fallbackApps.map((app, idx) => `
          <button class="ctx-item sl" data-ow-fb="${idx}">
            ${app.icon === 'code' ? ICONS.fileCode : app.icon === 'archive' ? ICONS.fileArchive : app.icon === 'image' ? ICONS.fileImage : ICONS.fileText}
            <span>${escapeHtml(app.name)}</span>
          </button>`).join('');
        listEl.querySelectorAll('[data-ow-fb]').forEach(btn => {
          btn.onclick = () => {
            const app = fallbackApps[Number(btn.dataset.owFb)];
            hideContextMenu();
            if (!app) return;
            rika('launch_open_with', { path: entry.path, exe_path: app.exe, command: '' })
              .catch(() => rika('open_with_app', { exe: app.exe, path: entry.path }))
              .catch(err => showToast(err.message));
          };
        });
      };

      const reclampOpenWithSub = (listEl) => {
        const sub = listEl.closest('#openWithSubmenu');
        const wrap = sub?.closest('.ctx-sub-wrap');
        if (!sub || !wrap || !wrap.classList.contains('sub-open')) return;
        const z = getUiZoom();
        sub.style.top = '-6px';
        const sr = sub.getBoundingClientRect();
        if (sr.bottom > window.innerHeight - 10) {
          const over = (sr.bottom - (window.innerHeight - 10)) / z;
          const maxUp = (sr.top - 8) / z;
          sub.style.top = `${-6 - Math.ceil(Math.min(over, Math.max(0, maxUp)))}px`;
        }
      };

      rika('list_open_with', { path: entry.path }).then(apps => {
        if (myCtxSeq !== ctxMenuOpenSeq) return;
        const listEl = document.getElementById('openWithDynamicList');
        const liveMenu = document.getElementById('ctxMenu');
        if (!listEl || !liveMenu || !liveMenu.classList.contains('open')) return;
        const items = Array.isArray(apps) ? apps : [];
        if (!items.length) {
          populateFallbackApps(listEl);
          reclampOpenWithSub(listEl);
          return;
        }
        listEl.innerHTML = items.map((app, idx) => `
          <button class="ctx-item sl" data-ow-idx="${idx}" title="${escapeHtml(app.exe_path || app.name)}">
            ${app.icon_key ? `<img class="ctx-app-ico" src="/app-icon?src=${encodeURIComponent(app.icon_key)}" decoding="async" width="16" height="16" alt="">` : ''}
            ${ICONS.apps}
            <span>${escapeHtml(app.name)}</span>
          </button>`).join('');
        listEl.querySelectorAll('[data-ow-idx]').forEach(btn => {
          btn.onclick = () => {
            const app = items[Number(btn.dataset.owIdx)];
            hideContextMenu();
            if (!app) return;
            rika('launch_open_with', {
              path: entry.path,
              exe_path: app.exe_path || '',
              command: app.command || ''
            }).catch(err => showToast(err.message, 4200));
          };
        });
        reclampOpenWithSub(listEl);
      }).catch(() => {
        if (myCtxSeq !== ctxMenuOpenSeq) return;
        const listEl = document.getElementById('openWithDynamicList');
        if (!listEl) return;
        populateFallbackApps(listEl);
        reclampOpenWithSub(listEl);
      });
    }

    menu.querySelectorAll('[data-ctx-tag]').forEach(btn => {
      btn.onclick = async () => {
        const tagId = btn.dataset.ctxTag;
        const assign = btn.dataset.ctxTagOn !== '1';
        const selPaths = [...state.selected];
        const activePaths = selPaths.length ? selPaths : (entry ? [entry.path] : []);
        hideContextMenu();
        if (!activePaths.length) return;
        try {
          const res = await rika('tags_set_items', { paths: activePaths, tag_id: tagId, assign });
          if (res?.state) state.tagsState = res.state;
          const tag = getTagById(tagId);
          showToast(assign ? `Тег «${tag?.name || ''}» добавлен` : `Тег «${tag?.name || ''}» снят`);
          if (isInTagView()) await refreshCurrentDir(true);
          else render();
        } catch (err) { showToast(err.message); }
      };
    });

    menu.querySelectorAll('[data-ctx]').forEach(btn => {
      btn.onclick = async (ev) => {
        const a = btn.dataset.ctx;
        hideContextMenu();
        const selPaths = [...state.selected];
        const activePaths = selPaths.length ? selPaths : (entry ? [entry.path] : []);
        const entries = getVisibleEntries();

        if (a === 'open') openEntry(entry);
        else if (a === 'run-admin') rika('run_as_admin', { path: entry.path }).catch(e => showToast(e.message, 4200));
        else if (a === 'open-tab') openInNewTab(entry.path);
        else if (a === 'new-win') rika('open_new_window', { path: entry.path }).catch(e => showToast(e.message));
        else if (a === 'open-with-dialog' || a === 'open-with-win') rika('open_with_dialog', { path: entry.path }).catch(e => showToast(e.message));
        else if (a === 'pin') togglePin(entry.path);
        else if (a === 'pin-cur') togglePin(curDir);
        else if (a === 'terminal') rika('open_in_terminal', { path: entry ? entry.path : curDir }).catch(e => showToast(e.message));
        else if (a === 'terminal-admin') rika('open_terminal_as_admin', { path: entry ? entry.path : curDir }).catch(e => showToast(e.message, 4200));
        else if (a === 'new-folder') openNewFolderModal(curDir);
        else if (a === 'new-folder-in') openNewFolderModal(entry.path);
        else if (a === 'new-txt' || a === 'new-txt-in' || a === 'new-md-in') {
          const dst = a === 'new-txt' ? curDir : entry.path;
          const fname = a === 'new-md-in' ? 'Заметка.md' : 'Новый документ.txt';
          try {
            const res = await rika('create_file', { parent: dst, name: fname, content: '' });
            showToast(`Создан файл: ${baseNameOf(res.path)}`);
            if (pathEq(dst, curDir)) await refreshCurrentDir(true);
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'arc-zip') doCompress('zip', activePaths);
        else if (a === 'arc-7z') doCompress('7z', activePaths);
        else if (a === 'arc-rar') doCompress('rar', activePaths);
        else if (a === 'extract-here' || a === 'extract-sub') {
          const intoSubfolder = a === 'extract-sub';
          const archiveTargets = entries.filter(e => activePaths.includes(e.path) && isArchiveEntry(e)).map(e => e.path);
          const targets = archiveTargets.length ? archiveTargets : (isArchiveEntry(entry) ? [entry.path] : []);
          if (targets.length > 1) doExtractMany(targets, intoSubfolder);
          else if (targets.length === 1) doExtract(targets[0], intoSubfolder);
        }
        else if (a === 'move-new') doMoveToNewFolder(activePaths);
        else if (a === 'shelf') addToShelf(entries.filter(e => activePaths.includes(e.path)));
        else if (a === 'copy-path') { rika('clipboard_set_text', { text: entry.path }); showToast('Путь скопирован'); }
        else if (a === 'copy-rel') { rika('clipboard_set_text', { text: `.\\${entry.name}` }); showToast('Относительный путь скопирован'); }
        else if (a === 'props') openPropertiesDialog(entry.path);
        else if (a === 'props-dir') openPropertiesDialog(curDir);
        else if (a === 'show-win') rika('show_in_explorer', { path: entry.path });
        else if (a === 'show-dir') rika('open_item', { path: curDir });
        else if (a === 'search-in') { await navigateTo(entry.path); setTimeout(() => openTopSearch(true), 40); }
        else if (a === 'dup') {
          try {
            const res = await rika('duplicate_items', { paths: activePaths });
            state.selected = new Set(res.created || []);
            showToast(`Создано копий: ${res.created.length}`);
            await refreshCurrentDir(true);
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'sha') {
          showToast('Вычисляем SHA-256…');
          try {
            const res = await rika('compute_sha256', { path: entry.path });
            await rika('clipboard_set_text', { text: res.sha256 });
            showToast(`SHA-256 скопирован: ${res.sha256.slice(0, 14)}…`);
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'win-props') rika('show_win_properties', { path: entry.path });
        else if (a === 'cut') doClipboardCopy(true, activePaths);
        else if (a === 'copy') doClipboardCopy(false, activePaths);
        else if (a === 'paste') doClipboardPaste();
        else if (a === 'rename') startRename();
        else if (a === 'delete') doDelete(activePaths, { permanent: Boolean(ev?.shiftKey) });
        else if (a === 'delete-permanent') doDelete(activePaths, { permanent: true });
        else if (a === 'tag-new') openTagEditorModal(null, activePaths);
        else if (a === 'undo') doUndoLastAction();
        else if (a === 'refresh') refreshCurrentDir(false, { forceRefresh: true });
      };
    });
  }

  function hideContextMenu() {
    ctxMenuOpenSeq++;
    clearAllCtxSubTimers();
    const menu = document.getElementById('ctxMenu');
    if (!menu) return;
    menu.classList.remove('open');
    menu.querySelectorAll('.sub-open').forEach(el => el.classList.remove('sub-open'));
  }

  /* =====================================================================
     SORTING & VISIBLE ENTRIES (USES PER-DIR state.activeSortBy/Asc!)
     ===================================================================== */
  function getVisibleEntries() {
    const qRaw = state.search.trim();
    if (qRaw && Array.isArray(state.subSearchResults) && (state.config.search_subfolders || isInGDrive() || currentPath() === '__PC__')) {
      return sortEntries([...state.subSearchResults]);
    }
    if (!state.listing) return [];
    let list = [...state.listing.entries];
    if (qRaw) {
      const cs = state.config.search_case_sensitive;
      const tokens = (cs ? qRaw : qRaw.toLowerCase()).split(/\s+/).filter(Boolean);
      list = list.filter(e => {
        const name = cs ? e.name : e.name.toLowerCase();
        const itemTags = tagsForPath(e.path);
        return tokens.every(t => {
          if (t.startsWith('#') && t.length > 1) {
            const needle = t.slice(1).toLowerCase();
            return itemTags.some(tag => tag.name.toLowerCase().includes(needle));
          }
          return name.includes(t) || itemTags.some(tag => tag.name.toLowerCase().includes(t.toLowerCase()));
        });
      });
    }
    return sortEntries(list);
  }

  function effectiveItemSize(item) {
    if (!item.is_dir) return item.size || 0;
    if (folderSizes?.listing === state.listing) {
      const rec = folderSizes.results.get(item.path);
      if (rec && typeof rec.bytes === 'number') return rec.bytes;
    }
    return typeof item._measuredSize === 'number' ? item._measuredSize : -1;
  }

  function sortEntries(list) {
    const cfg = state.config;
    const fp = cfg.smart_folder_split ? 'before' : (cfg.folders_placement || 'before');
    const by = state.activeSortBy || cfg.sort_by || 'name';
    const asc = state.activeSortAsc !== false;
    list.sort((a, b) => {
      if (fp === 'before' && a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
      if (fp === 'after' && a.is_dir !== b.is_dir) return a.is_dir ? 1 : -1;
      let cmp = 0;
      if (by === 'name') cmp = compareFileNames(a.name, b.name);
      else if (by === 'size') cmp = (effectiveItemSize(a) - effectiveItemSize(b)) || compareFileNames(a.name, b.name);
      else if (by === 'type') cmp = compareFileNames(a.is_dir ? '0' : (a.ext || 'z'), b.is_dir ? '0' : (b.ext || 'z')) || compareFileNames(a.name, b.name);
      else cmp = (a.modified_ms - b.modified_ms) || compareFileNames(a.name, b.name);
      return asc ? cmp : -cmp;
    });
    return list;
  }

  /* =====================================================================
     SETTINGS SECTIONS, SEARCH REGISTRY & M3E APPEARANCE / UPDATER CARDS
     ===================================================================== */
  const SETTINGS_SECTIONS = [
    { id: 'appearance', label: 'Оформление',        icon: ICONS.contrast },
    { id: 'files',      label: 'Файлы и папки',     icon: ICONS.docs },
    { id: 'sorting',    label: 'Сортировка и вид',  icon: ICONS.sort },
    { id: 'startup',    label: 'Запуск и вкладки',  icon: ICONS.power },
    { id: 'search',     label: 'Поиск',             icon: ICONS.search },
    { id: 'context',    label: 'Контекстное меню',  icon: ICONS.menuBox },
    { id: 'shortcuts',  label: 'Горячие клавиши',   icon: ICONS.bolt },
    { id: 'network',    label: 'Сеть и облако',     icon: ICONS.globe },
    { id: 'about',      label: 'О программе',       icon: ICONS.info }
  ];

  function buildSettingsSearchIndex() {
    const cfg = state.config;
    const acc = resolveEffectiveAccent();

    const toggleRow = (key, title, sub, icon = ICONS.settings) => `
      <div class="st-row-item">
        <div class="st-row-left">
          <span class="st-row-ico">${icon}</span>
          <div class="st-row-text"><span class="st-row-title">${title}</span>${sub ? `<span class="st-row-sub">${sub}</span>` : ''}</div>
        </div>
        <div class="st-row-right">
          <button data-st-toggle="${key}"><span class="m3-switch ${cfg[key] ? 'on' : ''}"></span></button>
        </div>
      </div>`;

    const selectRow = (key, title, sub, options, icon = ICONS.settings) => `
      <div class="st-row-item">
        <div class="st-row-left">
          <span class="st-row-ico">${icon}</span>
          <div class="st-row-text"><span class="st-row-title">${title}</span>${sub ? `<span class="st-row-sub">${sub}</span>` : ''}</div>
        </div>
        <div class="st-row-right">
          <select class="st-select" data-st-select="${key}">
            ${options.map(([v, l]) => `<option value="${v}" ${String(cfg[key]) === String(v) ? 'selected' : ''}>${l}</option>`).join('')}
          </select>
        </div>
      </div>`;

    const curAccSelectVal = cfg.accent_mode === 'windows' ? 'windows' : (cfg.accent_mode === 'custom' ? 'custom' : cfg.accent_preset);

    return [
      { sec: 'appearance', title: 'Тема (Системная, Тёмная, Светлая)', kw: 'theme тема светлая темная системная dark light system', html: selectRow('theme', 'Тема оформления', 'Системная, тёмная или светлая', [['system','Системная'],['dark','Тёмная'],['light','Светлая']], ICONS.contrast) },
      { sec: 'appearance', title: 'Тон поверхности (Тональный M3E / Нейтральный)', kw: 'surface tone тон поверхности тональный нейтральный серый graphite neutral tonal', html: selectRow('surface_tone', 'Тон поверхности', 'OKLCH тональное окрашивание или чистый нейтральный графит', [['tonal','Тональный M3E'],['neutral','Нейтральный']], ICONS.palette) },
      { sec: 'appearance', title: 'Тон боковой панели', kw: 'sidebar tone боковая панель в тон темы акцентная контрастная', html: selectRow('sidebar_tone', 'Боковая панель', 'Согласованный M3E тон навигации', [['match','В тон темы'],['tinted','Тональный акцент'],['contrast','Контрастная']], ICONS.sidebar) },
      { sec: 'appearance', title: 'Цветовой акцент', kw: 'accent color цвет акцент индиго синий бирюза изумруд янтарь коралл малина сирень графит windows hex custom', html: `
        <div class="st-row-item">
          <div class="st-row-left">
            <span class="st-row-ico">${ICONS.droplet}</span>
            <div class="st-row-text"><span class="st-row-title">Цветовой акцент</span><span class="st-row-sub">Активный: ${escapeHtml(acc.label)} (${escapeHtml(acc.hex)})</span></div>
          </div>
          <div class="st-row-right">
            <select class="st-select" data-st-accent-select="1">
              ${ACCENT_PRESETS.map(p => `<option value="${p.id}" ${curAccSelectVal === p.id ? 'selected' : ''}>${p.label}</option>`).join('')}
              <option value="windows" ${curAccSelectVal === 'windows' ? 'selected' : ''}>Windows</option>
              <option value="custom" ${curAccSelectVal === 'custom' ? 'selected' : ''}>Свой цвет (${escapeHtml(sanitizeHex(cfg.custom_hex))})</option>
            </select>
          </div>
        </div>` },
      { sec: 'appearance', title: 'Фоновое фото, область и стекло', kw: 'background image photo blur dim opacity scope стекло фон фото картинка размытие затемнение непрозрачность', html: `
        <div class="st-row-item">
          <div class="st-row-left">
            <span class="st-row-ico">${ICONS.fileImage}</span>
            <div class="st-row-text"><span class="st-row-title">Фоновое фото и стекло</span><span class="st-row-sub">${cfg.bg_photo_path ? escapeHtml(baseNameOf(cfg.bg_photo_path)) : 'Сплошные OKLCH-поверхности'}</span></div>
          </div>
          <div class="st-row-right">
            <button class="pill-btn sm tonal sl" data-st-act="pick-bg">Выбрать фото…</button>
            ${cfg.bg_photo_path ? `<button class="pill-btn sm danger sl" data-st-act="clear-bg">Убрать</button>` : ''}
          </div>
        </div>` },
      { sec: 'appearance', title: 'Область фонового фото', kw: 'bg scope область фона всё окно область файлов боковая панель', html: selectRow('bg_scope', 'Область фонового фото', 'Где отображается фото с матовым стеклом', [['window','Всё окно'],['canvas','Область файлов'],['sidebar','Боковая панель']], ICONS.fileImage) },
      { sec: 'appearance', title: 'Стиль боковой панели', kw: 'sidebar style сетка список боковая панель', html: selectRow('sidebar_style', 'Стиль боковой панели', 'Плитки избранного (Сетка) или классический список', [['modern','Сетка'],['classic','Список']], ICONS.sidebar) },
      { sec: 'appearance', title: 'Плотность списка', kw: 'density list плотность компактно стандарт свободно', html: selectRow('list_density', 'Плотность списка', 'Высота строк в списке файлов', [['compact','Компактно'],['normal','Стандарт'],['comfortable','Свободно']], ICONS.viewList) },
      { sec: 'appearance', title: 'Шрифт интерфейса', kw: 'font шрифт rika unbounded onest system mono', html: selectRow('font_family', 'Шрифт', 'Начертание интерфейса и списка файлов', [['rika','Rika (Unbounded + Onest)'],['system','Системный'],['mono','Моноширинный']], ICONS.font) },
      { sec: 'appearance', title: 'Масштаб интерфейса', kw: 'scale zoom масштаб размер интерфейса 85 90 100 110 120 125', html: selectRow('ui_scale', 'Масштаб интерфейса', 'Пропорциональное масштабирование окна (85% – 125%)', [['85','85%'],['90','90%'],['95','95%'],['100','100%'],['105','105%'],['110','110%'],['115','115%'],['120','120%'],['125','125%']], ICONS.apps) },
      { sec: 'appearance', title: 'Корзина в боковой панели', kw: 'recycle bin корзина боковая панель', html: toggleRow('show_recycle_bin', 'Показывать Корзину в боковой панели', 'Быстрый доступ к Корзине Windows', ICONS.trash) },

      { sec: 'files', title: 'Скрытые и системные файлы', kw: 'hidden system скрытые системные файлы', html: toggleRow('show_hidden', 'Показывать скрытые и системные файлы', 'Файлы с атрибутами Hidden и System', ICONS.eye) },
      { sec: 'files', title: 'Показывать расширения файлов', kw: 'extensions расширения файлов .txt .rs', html: toggleRow('show_extensions', 'Показывать расширения файлов', 'Отображать .txt, .png, .7z в именах', ICONS.fileCode) },
      { sec: 'files', title: 'Размеры папок', kw: 'размер папок папки вес folder size', html: toggleRow('show_folder_sizes', 'Показывать размеры папок', 'Автоматический фоновый подсчёт веса видимых папок на локальных дисках', ICONS.folderOpen) },
      { sec: 'files', title: 'Встроенный просмотрщик изображений', kw: 'фото просмотрщик картинки lightbox photo viewer сортировка', html: toggleRow('builtin_image_viewer', 'Встроенный просмотрщик изображений', 'Листает фото строго в порядке текущей сортировки и группировки Rika', ICONS.fileImage) },
      { sec: 'files', title: 'Миниатюры изображений', kw: 'thumbnails preview миниатюры превью картинки', html: toggleRow('show_thumbnails', 'Миниатюры изображений в плитках', 'Загружать превью фото в режиме плиток', ICONS.fileImage) },
      { sec: 'files', title: 'Открытие одиночным кликом', kw: 'single click double click клик открытие', html: toggleRow('single_click_open', 'Открывать папки и файлы одним кликом', 'Вместо двойного клика', ICONS.folderOpen) },
      { sec: 'files', title: 'Подтверждение удаления', kw: 'confirm delete подтверждение удаление корзина', html: toggleRow('confirm_delete', 'Подтверждать удаление в Корзину', 'Спрашивать перед отправкой файлов в Корзину', ICONS.trash) },
      { sec: 'startup', title: 'Сворачивать в трей при активных операциях', kw: 'трей фон tray background закрытие распаковка копирование', html: toggleRow('tray_on_close_while_busy', 'Сворачивать в трей при активных операциях', 'Закрытие окна не прерывает распаковку, копирование и перемещение', ICONS.tray) },

      { sec: 'sorting', title: 'Режим просмотра', kw: 'view mode вид таблица список плитки компактный details grid', html: selectRow('view_mode', 'Вид по умолчанию', 'Список, плитки или компактный', [['list','Таблица (Список)'],['grid','Плитки'],['compact','Компактный']], ICONS.viewList) },
      { sec: 'sorting', title: 'Сортировка по столбцу', kw: 'sort сортировка имя дата размер тип name date size type', html: selectRow('sort_by', 'Сортировать по', 'Для папок без собственной сортировки', [['name','Имя'],['modified','Дата изменения'],['size','Размер'],['type','Тип']], ICONS.sort) },
      { sec: 'sorting', title: 'Порядок сортировки', kw: 'order ascending descending порядок возрастанию убыванию', html: selectRow('sort_asc', 'Порядок сортировки', 'Направление сортировки', [['true','По возрастанию'],['false','По убыванию']], ICONS.up) },
      { sec: 'sorting', title: 'Расположение папок', kw: 'folders before files папки перед файлами после', html: selectRow('folders_placement', 'Папки', 'Расположение папок относительно файлов', [['before','Перед файлами'],['mixed','Вместе с файлами'],['after','После файлов']], ICONS.folder) },
      { sec: 'sorting', title: 'Запоминать вид для каждой папки', kw: 'remember folder views запоминать вид папки', html: toggleRow('remember_folder_views', 'Запоминать вид для каждой папки', 'Индивидуальные вид и сортировка для посещённых папок', ICONS.folderOpen) },
      { sec: 'sorting', title: 'Видимые столбцы таблицы', kw: 'visible columns столбцы колонки дата создания тип размер расширение атрибуты', html: `<div class="st-row-item"><div class="st-row-left"><span class="st-row-ico">${ICONS.columns}</span><div class="st-row-text"><span class="st-row-title">Видимые столбцы</span><span class="st-row-sub">Имя отображается всегда</span></div></div><div class="col-chips-wrap">${[['modified','Дата изм.'],['created','Дата созд.'],['type','Тип'],['size','Размер'],['ext','Расширение'],['attrs','Атрибуты']].map(([k, l]) => `<button class="col-chip ${(cfg.visible_columns || []).includes(k) ? 'on' : ''}" data-st-col="${k}">${l}</button>`).join('')}</div></div>` },
      { sec: 'sorting', title: 'Формат даты', kw: 'date format формат даты iso', html: selectRow('date_format', 'Формат даты', 'Как отображать дату в списке', [['full','Полный (01.12.2026 23:45)'],['iso','ISO (2026/12/01 23:45)'],['short','Короткий (01.12.26)']], ICONS.clock) },
      { sec: 'sorting', title: 'Единицы размера файлов', kw: 'file size units 1024 1000 binary si размер кб мб', html: selectRow('size_units', 'Единицы размера', 'Способ подсчёта КБ/МБ/ГБ', [['binary','1 КБ = 1024 байт (Windows)'],['si','1 КБ = 1000 байт (SI)']], ICONS.drive) },
      { sec: 'sorting', title: 'Группировать по дате', kw: 'group items date группировка дата сегодня вчера', html: toggleRow('group_by_date', 'Группировать элементы по дате', 'Сегодня, Вчера, На этой неделе…', ICONS.viewList) },
      { sec: 'sorting', title: 'Папки и файлы отдельными блоками', kw: 'smart folder split разделять папки файлы', html: toggleRow('smart_folder_split', 'Разделять папки и файлы на блоки', 'Отдельные сворачиваемые секции Папки и Файлы', ICONS.folder) },

      { sec: 'startup', title: 'Проводник по умолчанию в Windows', kw: 'default explorer file manager проводник по умолчанию заменить windows системный реестр', html: `
        <div class="st-row-item">
          <div class="st-row-left">
            <span class="st-row-ico">${ICONS.explorer}</span>
            <div class="st-row-text"><span class="st-row-title">Заменить системный Проводник Windows</span><span class="st-row-sub">${state.defaultFmStatus?.is_default ? 'Активно: папки открываются в Rika' : 'Сейчас используется стандартный Проводник Windows'}</span></div>
          </div>
          <div class="st-row-right">
            <button class="pill-btn sm ${state.defaultFmStatus?.is_default ? 'outline' : 'primary'} sl" data-st-act="toggle-default-fm">${state.defaultFmStatus?.is_default ? 'Вернуть Проводник' : 'Сделать по умолчанию'}</button>
          </div>
        </div>` },
      { sec: 'startup', title: 'Стартовая папка при запуске', kw: 'startup запуск стартовая папка последний путь этот компьютер', html: selectRow('startup_mode', 'При запуске открывать', 'Какой раздел показывать в первой вкладке', [['last','Последнюю открытую папку'],['pc','Этот компьютер'],['home','Домашнюю папку']], ICONS.power) },
      { sec: 'startup', title: 'Правая панель по умолчанию', kw: 'preview dual pane превью вторая панель правая', html: selectRow('right_mode', 'Правая панель', 'Режим панели справа', [['preview','Предпросмотр'],['dual','Две панели'],['hidden','Скрыта']], ICONS.eye) },
      { sec: 'startup', title: 'Одна вкладка на папку', kw: 'tabs вкладки одна вкладка one tab per folder', html: toggleRow('one_tab_per_folder', 'Одна вкладка на папку', 'Переключаться на уже открытую вкладку вместо дублирования', ICONS.split) },
      { sec: 'startup', title: 'Действие Ctrl+T', kw: 'ctrl+t новая вкладка new tab', html: selectRow('ctrl_t_mode', 'Новая вкладка (Ctrl+T)', 'Что открывать в новой вкладке', [['pc','Этот компьютер'],['current','Текущую папку'],['home','Домашнюю папку']], ICONS.plus) },
      { sec: 'startup', title: 'Закрытие последней вкладки', kw: 'close tab последняя вкладка закрыть окно', html: selectRow('last_tab_action', 'При закрытии последней вкладки', 'Поведение окна', [['close','Закрыть окно'],['pc','Открыть «Этот компьютер»']], ICONS.close) },

      { sec: 'search', title: 'Живой поиск при вводе', kw: 'live search живой поиск фильтрация', html: toggleRow('search_live', 'Живой поиск при вводе', 'Фильтровать файлы мгновенно без нажатия Enter', ICONS.search) },
      { sec: 'search', title: 'Поиск во вложенных папках', kw: 'subfolders recursive вложенные папки рекурсивный поиск', html: toggleRow('search_subfolders', 'Искать во вложенных папках', 'Рекурсивный поиск по подпапкам через Rust', ICONS.folderOpen) },
      { sec: 'search', title: 'Учитывать регистр при поиске', kw: 'case sensitive регистр поиск', html: toggleRow('search_case_sensitive', 'Учитывать регистр букв', 'Различать заглавные и строчные символы', ICONS.font) },

      { sec: 'context', title: 'Открыть в Терминале в меню', kw: 'context menu terminal терминал контекстное меню', html: toggleRow('ctx_show_terminal', 'Показывать «Открыть в Терминале»', 'В контекстном меню папок', ICONS.terminal) },
      { sec: 'context', title: 'Сжатие 7-Zip (.7z) в меню', kw: '7zip 7z архив сжатие контекстное меню', html: toggleRow('ctx_show_7z', 'Показывать сжатие в 7-Zip (.7z)', 'Встроенный движок + 7z.exe', ICONS.fileArchive) },
      { sec: 'context', title: 'Сжатие WinRAR (.rar) в меню', kw: 'winrar rar архив контекстное меню', html: toggleRow('ctx_show_rar', 'Показывать сжатие в WinRAR (.rar)', 'Если установлен WinRAR', ICONS.archive) },
      { sec: 'context', title: 'Копировать SHA-256 в меню', kw: 'sha256 hash хэш контекстное меню', html: toggleRow('ctx_show_sha', 'Показывать «Копировать SHA-256»', 'В подменю дополнительных опций файла', ICONS.fileCode) },
      { sec: 'context', title: 'Показать в Проводнике Windows', kw: 'explorer проводник windows контекстное меню', html: toggleRow('ctx_show_explorer', 'Показывать «Показать в Проводнике»', 'Открытие файла в стандартном Explorer', ICONS.explorer) },

      { sec: 'network', title: 'Подключить сетевой диск (SMB / WebDAV)', kw: 'network drive smb unc webdav сетевой диск подключить', html: `<div class="st-row-item"><div class="st-row-left"><span class="st-row-ico">${ICONS.globe}</span><div class="st-row-text"><span class="st-row-title">Подключить сетевой диск</span><span class="st-row-sub">SMB (\\\\server\\share), WebDAV или сетевой ярлык</span></div></div><div class="st-row-right"><button class="pill-btn sm primary sl" data-st-act="connect-net">Подключить…</button></div></div>` },
      { sec: 'network', title: 'Подключить Google Диск и облака (OneDrive)', kw: 'google drive gdrive гугл драйв гугл диск облако cloud onedrive уандрайв', html: `<div class="st-row-item"><div class="st-row-left"><span class="st-row-ico">${ICONS.gdrive}</span><div class="st-row-text"><span class="st-row-title">Подключить Google Диск</span><span class="st-row-sub">Прямой облачный доступ, Google Drive для ПК или rclone</span></div></div><div class="st-row-right"><button class="pill-btn sm tonal sl" data-st-act="connect-gdrive">Настроить…</button></div></div>` },

      { sec: 'about', title: 'Автоматическая проверка обновлений', kw: 'update updater обновления проверить скачать github версия автообновление', html: toggleRow('auto_check_updates', 'Проверять обновления автоматически', 'Фоновая проверка новых релизов Rika на GitHub', ICONS.update) },
      { sec: 'about', title: 'Фоновая загрузка обновлений', kw: 'update auto download фоновая загрузка скачивать обновления', html: toggleRow('auto_download_updates', 'Скачивать обновления в фоне', 'Загружать обновление автоматически для быстрого перезапуска', ICONS.download) },
      { sec: 'about', title: 'Файл настроек (config.json)', kw: 'settings file config json файл настроек', html: `<div class="st-row-item"><div class="st-row-left"><span class="st-row-ico">${ICONS.docs}</span><div class="st-row-text"><span class="st-row-title">Файл настроек</span><span class="st-row-sub">${escapeHtml(state.configPath)}</span></div></div><div class="st-row-right"><button class="pill-btn sm outline sl" data-st-act="show-config">Показать файл</button></div></div>` },
      { sec: 'about', title: 'Экспорт и импорт настроек', kw: 'backup export import экспорт импорт резервная копия', html: `<div class="st-row-item"><div class="st-row-left"><span class="st-row-ico">${ICONS.archive}</span><div class="st-row-text"><span class="st-row-title">Резервная копия настроек</span><span class="st-row-sub">Перенос конфигурации на другой компьютер</span></div></div><div class="st-row-right"><button class="pill-btn sm outline sl" data-st-act="export-cfg">Экспорт</button><button class="pill-btn sm outline sl" data-st-act="import-cfg">Импорт</button></div></div>` },
      { sec: 'about', title: 'Сбросить все настройки', kw: 'reset сброс настроек по умолчанию', html: `<div class="st-row-item"><div class="st-row-left"><span class="st-row-ico">${ICONS.trash}</span><div class="st-row-text"><span class="st-row-title">Сбросить настройки Rika</span><span class="st-row-sub">Вернуть все параметры к значениям по умолчанию</span></div></div><div class="st-row-right"><button class="pill-btn sm danger-outline sl" data-st-act="reset-cfg">Сбросить…</button></div></div>` },
      { sec: 'about', title: 'Пингвин Рико — Кабум?', kw: 'рико riko rico кабум kaboom пингвин penguin пасхалка easter', html: `<div class="st-row-item"><div class="st-row-left"><span class="st-row-ico">${ICONS.penguin}</span><div class="st-row-text"><span class="st-row-title">Кабум? — Секретный протокол Рико</span><span class="st-row-sub">Пасхалка проводника Rika</span></div></div><div class="st-row-right"><button class="pill-btn sm primary sl" data-st-act="rico-easter">${ICONS.kaboom} Кабум!</button></div></div>` }
    ];
  }

  function renderThemeVisualCard(id, label, active) {
    return `
      <button class="theme-visual-card sl ${active ? 'active' : ''}" data-st-theme="${id}">
        <div class="tvc-preview p-${id}">
          <div class="tvc-sb"><i></i><i></i><i></i></div>
          <div class="tvc-main">
            <div class="tvc-bar"></div>
            <div class="tvc-lines"><i></i><i style="width:72%"></i></div>
            <div class="tvc-pill"></div>
          </div>
        </div>
        <div class="tvc-foot">
          <span>${label}</span>
          <span class="tvc-check">${ICONS.check}</span>
        </div>
      </button>`;
  }

  function renderMaterialYouSwatch(id, label, hueExpr, isNeutral, active) {
    const discBg = isNeutral
      ? 'conic-gradient(from 180deg, oklch(0.68 0 0) 0deg 180deg, oklch(0.84 0 0) 180deg 270deg, oklch(0.36 0 0) 270deg 360deg)'
      : `conic-gradient(from 180deg, oklch(0.70 0.155 ${hueExpr}) 0deg 180deg, oklch(0.85 0.085 ${hueExpr}) 180deg 270deg, oklch(0.36 0.085 ${hueExpr}) 270deg 360deg)`;
    return `
      <button class="accent-swatch-pill sl ${active ? 'active' : ''}" data-st-accent="${id}">
        <span class="my-disc" style="background:${discBg}">
          <span class="my-disc-check">${ICONS.check}</span>
        </span>
        <span>${label}</span>
      </button>`;
  }

  function renderUpdaterCardHtml() {
    const cfg = state.config;
    const u = state.updater || {};
    const status = u.status || 'idle';
    const curVer = u.current_version || state.appVersion || '1.5.0';
    const latVer = u.latest_version || '';
    const pct = Math.max(0, Math.min(100, Math.round(Number(u.percent) || 0)));

    let statusTitle = 'Обновления не проверялись';
    let statusSub = `Текущая версия Rika v${curVer}`;
    let boxCls = '';
    if (status === 'checking') {
      statusTitle = 'Проверяем обновления…';
      statusSub = 'Подключаемся к GitHub Releases (GXUser7/Rika)';
    } else if (status === 'current') {
      statusTitle = 'Установлена последняя версия';
      statusSub = `Rika v${curVer} актуальна${u.checked_at ? ' · проверено недавно' : ''}`;
    } else if (status === 'available') {
      statusTitle = `Доступна версия v${latVer}`;
      statusSub = u.can_self_update === false
        ? 'Сборка для разработки — скачайте релиз вручную на GitHub'
        : `Готово к загрузке (${u.asset_name || 'Windows x64'})`;
      boxCls = 'is-ready';
    } else if (status === 'downloading') {
      statusTitle = `Скачивается v${latVer} · ${pct}%`;
      statusSub = u.total_bytes > 0
        ? `${formatSize(u.downloaded_bytes)} из ${formatSize(u.total_bytes)}`
        : `Загружено ${formatSize(u.downloaded_bytes || 0)}`;
      boxCls = 'is-ready';
    } else if (status === 'ready') {
      statusTitle = `Обновление v${latVer} готово к установке`;
      statusSub = 'Перезапустите Rika, чтобы применить новую версию';
      boxCls = 'is-ready';
    } else if (status === 'failed') {
      statusTitle = 'Не удалось проверить или скачать обновление';
      statusSub = u.error || 'Проверьте подключение к интернету';
      boxCls = 'is-error';
    }

    return `
      <div class="st-m3-card" id="updaterCardSlot">
        <div class="st-m3-card-head">
          <div class="st-m3-card-title">
            <span class="st-m3-card-ico">${ICONS.update}</span>
            <div>
              <div>Обновления</div>
              <div class="st-m3-card-sub num">Rika v${escapeHtml(curVer)}${latVer && (status === 'available' || status === 'downloading' || status === 'ready') ? ` → v${escapeHtml(latVer)}` : ''}</div>
            </div>
          </div>
          ${u.release_url ? `<button class="link-btn" data-st-act="open-release-notes">Что нового ${ICONS.external}</button>` : ''}
        </div>

        <div class="updater-status-box ${boxCls}">
          <div style="display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap">
            <div class="st-row-text">
              <span class="st-row-title">${escapeHtml(statusTitle)}</span>
              <span class="st-row-sub">${escapeHtml(statusSub)}</span>
            </div>
            <div class="updater-actions">
              ${status === 'checking' ? `
                <button class="pill-btn sm tonal sl" disabled>Проверка…</button>
              ` : status === 'available' ? `
                ${u.can_self_update !== false
                  ? `<button class="pill-btn sm primary sl" data-st-act="upd-download">${ICONS.download} Скачать обновление</button>`
                  : `<button class="pill-btn sm primary sl" data-st-act="open-release-notes">${ICONS.external} Открыть релиз</button>`}
                <button class="pill-btn sm outline sl" data-st-act="upd-check">Проверить снова</button>
              ` : status === 'downloading' ? `
                <button class="pill-btn sm danger-outline sl" data-st-act="upd-cancel">Отмена</button>
              ` : status === 'ready' ? `
                <button class="pill-btn sm primary sl" data-st-act="upd-install">${ICONS.refresh} Перезапустить и обновить</button>
              ` : `
                <button class="pill-btn sm primary sl" data-st-act="upd-check">${ICONS.refresh} Проверить обновления</button>
              `}
            </div>
          </div>

          ${status === 'downloading' ? `
            <div class="m3-progress-track">
              <div class="m3-progress-fill" style="width:${pct}%"></div>
            </div>` : ''}

          ${u.release_notes && (status === 'available' || status === 'downloading' || status === 'ready') ? `
            <div class="updater-notes">${escapeHtml(u.release_notes)}</div>` : ''}
        </div>

        <div class="st-inline-row">
          <div class="st-row-text">
            <span class="st-row-title">Проверять обновления автоматически</span>
            <span class="st-row-sub">Фоновая проверка новых релизов Rika при запуске</span>
          </div>
          <button data-st-toggle="auto_check_updates"><span class="m3-switch ${cfg.auto_check_updates ? 'on' : ''}"></span></button>
        </div>

        <div class="st-inline-row">
          <div class="st-row-text">
            <span class="st-row-title">Скачивать обновления в фоне</span>
            <span class="st-row-sub">Автоматическая загрузка для быстрого обновления в один клик</span>
          </div>
          <button data-st-toggle="auto_download_updates"><span class="m3-switch ${cfg.auto_download_updates ? 'on' : ''}"></span></button>
        </div>
      </div>`;
  }

  function updateUpdaterUiLive() {
    const slot = document.getElementById('updaterCardSlot');
    if (slot) {
      slot.outerHTML = renderUpdaterCardHtml();
      bindSettingsEvents();
    }
    const navFooter = document.querySelector('.nav-island .nav-footer');
    if (navFooter) {
      navFooter.outerHTML = renderSidebarFooterHtml();
      bindSidebarFooterEvents();
    }
    const aboutNav = document.querySelector('.st-nav-item[data-st-sec="about"]');
    if (aboutNav) {
      const hasDot = aboutNav.querySelector('.st-nav-dot');
      const needDot = state.updater.status === 'available' || state.updater.status === 'ready';
      if (needDot && !hasDot) aboutNav.insertAdjacentHTML('beforeend', '<span class="st-nav-dot"></span>');
      else if (!needDot && hasDot) hasDot.remove();
    }
  }

  function renderSettingsMainHtml() {
    const cfg = state.config;
    const q = state.settingsSearch.trim().toLowerCase();

    if (q) {
      const index = buildSettingsSearchIndex();
      const matches = index.filter(item =>
        item.title.toLowerCase().includes(q) || item.kw.toLowerCase().includes(q)
      );
      const secName = (id) => SETTINGS_SECTIONS.find(s => s.id === id)?.label || id;

      return `
        <div class="st-inner">
          <div class="st-search-banner">
            <span>Поиск по настройкам: «${escapeHtml(state.settingsSearch.trim())}» · найдено ${matches.length}</span>
            <button class="pill-btn sm sl" style="background:color-mix(in oklab, var(--on-primary-container) 14%, transparent);color:inherit" data-st-act="clear-st-search">Сбросить</button>
          </div>
          ${matches.length ? `
            <div class="st-group-stack">
              ${matches.map(m => `
                <div class="st-row-item" style="flex-direction:column;align-items:stretch;gap:8px;padding:10px 14px">
                  <div style="display:flex;align-items:center;justify-content:space-between">
                    <button class="st-sec-tag" data-st-jump="${m.sec}">${secName(m.sec)} ›</button>
                  </div>
                  <div style="margin:-6px -14px -10px">${m.html}</div>
                </div>`).join('')}
            </div>
          ` : `
            <div style="padding:48px 16px;text-align:center;color:var(--on-surface-variant)">
              <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--on-surface);margin-bottom:6px">Ничего не найдено</div>
              <div style="font-size:12.5px">Попробуйте запросы: «тема», «акцент», «стекло», «обновления», «7z», «гугл», «шрифт», «вкладки».</div>
            </div>
          `}
        </div>`;
    }

    const sec = state.settingsSection;

    if (sec === 'appearance') {
      const acc = resolveEffectiveAccent();
      const hasPhoto = Boolean(cfg.bg_photo_path);
      const safeHex = sanitizeHex(cfg.custom_hex, acc.hex);

      return `
        <div class="st-inner">
          <h1 class="st-page-title">Оформление</h1>

          <!-- CARD 1: ТЕМА И ПОВЕРХНОСТЬ -->
          <div class="st-m3-card">
            <div class="st-m3-card-head">
              <div class="st-m3-card-title">
                <span class="st-m3-card-ico">${ICONS.contrast}</span>
                <div>
                  <div>Тема и поверхность</div>
                  <div class="st-m3-card-sub">Полярность, тон поверхностей OKLCH и стиль боковой панели</div>
                </div>
              </div>
            </div>

            <div class="theme-cards-grid">
              ${renderThemeVisualCard('system', 'Системная', cfg.theme === 'system')}
              ${renderThemeVisualCard('dark', 'Тёмная', cfg.theme === 'dark')}
              ${renderThemeVisualCard('light', 'Светлая', cfg.theme === 'light')}
            </div>

            <div class="st-inline-row">
              <div class="st-row-text">
                <span class="st-row-title">Тон поверхности</span>
                <span class="st-row-sub">Лёгкий тональный оттенок Material 3 или чистый нейтральный</span>
              </div>
              <div class="cbg sm">
                <button class="cbg-btn sl ${cfg.surface_tone === 'tonal' ? 'active' : ''}" data-st-set="surface_tone:tonal">Тональный M3E</button>
                <button class="cbg-btn sl ${cfg.surface_tone === 'neutral' ? 'active' : ''}" data-st-set="surface_tone:neutral">Нейтральный</button>
              </div>
            </div>

            <div class="st-inline-row">
              <div class="st-row-text">
                <span class="st-row-title">Боковая панель</span>
                <span class="st-row-sub">Адаптируется к тёмной, светлой теме и фоновому фото</span>
              </div>
              <div class="cbg sm">
                <button class="cbg-btn sl ${cfg.sidebar_tone === 'match' ? 'active' : ''}" data-st-set="sidebar_tone:match">В тон темы</button>
                <button class="cbg-btn sl ${cfg.sidebar_tone === 'tinted' ? 'active' : ''}" data-st-set="sidebar_tone:tinted">Тональный акцент</button>
                <button class="cbg-btn sl ${cfg.sidebar_tone === 'contrast' ? 'active' : ''}" data-st-set="sidebar_tone:contrast">Контрастная</button>
              </div>
            </div>
          </div>

          <!-- CARD 2: ЦВЕТОВОЙ АКЦЕНТ (5x2 MATERIAL YOU DUAL-TONE + TRUE OKLCH BAR) -->
          <div class="st-m3-card">
            <div class="st-m3-card-head">
              <div class="st-m3-card-title">
                <span class="st-m3-card-ico">${ICONS.droplet}</span>
                <div>
                  <div>Цветовой акцент</div>
                  <div class="st-m3-card-sub">Единый OKLCH-источник цвета для выделения, кнопок и контейнеров</div>
                </div>
              </div>
              <span class="meta-pill tonal" id="stAccentBadge" style="display:inline-flex;align-items:center;gap:6px">
                <i class="st-swatch-dot" id="stHueDot" style="background:var(--primary)"></i>
                <span id="stAccentBadgeText">${escapeHtml(acc.label)}</span>
              </span>
            </div>

            <div class="accent-swatch-grid">
              ${ACCENT_PRESETS.map(p => renderMaterialYouSwatch(
                p.id,
                p.label,
                String(p.hue),
                p.neutral,
                cfg.accent_mode === 'preset' && cfg.accent_preset === p.id
              )).join('')}
              ${renderMaterialYouSwatch(
                'windows',
                'Windows',
                'var(--win-h)',
                false,
                cfg.accent_mode === 'windows'
              )}
            </div>

            <div class="custom-accent-panel">
              <div class="custom-accent-head">
                <span>Свой оттенок (OKLCH)</span>
                <strong class="num" id="stHueDeg" style="color:var(--primary)">${Math.round(acc.hue)}°</strong>
              </div>
              <div class="custom-accent-row">
                <input type="range" min="0" max="360" value="${Math.round(acc.hue)}" class="m3-range hue-bar" id="stHueSlider" style="flex:1">
                <label class="hex-box" title="Введите цвет в формате #RRGGBB">
                  <i class="st-swatch-dot" id="stHexSwatch" style="background:${escapeHtml(safeHex)}"></i>
                  <input type="text" class="hex-input" id="stHexInput" value="${escapeHtml(safeHex)}" maxlength="7" spellcheck="false" />
                </label>
              </div>
            </div>
          </div>

          <!-- CARD 3: ФОНОВОЕ ФОТО И СТЕКЛО (ONE UNIFIED CARD!) -->
          <div class="st-m3-card">
            <div class="st-m3-card-head">
              <div class="st-m3-card-title">
                <span class="st-m3-card-ico">${ICONS.fileImage}</span>
                <div>
                  <div>Фоновое фото и стекло</div>
                  <div class="st-m3-card-sub">Без фото — чистые сплошные поверхности без нагрузки на GPU</div>
                </div>
              </div>
            </div>

            <div class="bg-preview-box">
              ${hasPhoto ? `<img src="${localFileUrl(cfg.bg_photo_path)}" alt=""><div class="bpb-veil"></div>` : ''}
              <div class="bpb-meta">
                <span class="bpb-label">${hasPhoto ? escapeHtml(baseNameOf(cfg.bg_photo_path)) : 'Сплошной тон (без фото)'}</span>
              </div>
              <div class="bpb-actions">
                <button class="pill-btn sm primary sl" data-st-act="pick-bg">${ICONS.fileImage} Выбрать фото…</button>
                ${hasPhoto ? `<button class="pill-btn sm danger sl" data-st-act="clear-bg">Убрать</button>` : ''}
              </div>
            </div>

            <div class="st-inline-row">
              <div class="st-row-text">
                <span class="st-row-title">Область фона</span>
                <span class="st-row-sub">Калиброванное матовое стекло включается только поверх фото</span>
              </div>
              <div class="cbg sm">
                <button class="cbg-btn sl ${cfg.bg_scope === 'window' ? 'active' : ''}" data-st-set="bg_scope:window">Всё окно</button>
                <button class="cbg-btn sl ${cfg.bg_scope === 'canvas' ? 'active' : ''}" data-st-set="bg_scope:canvas">Область файлов</button>
                <button class="cbg-btn sl ${cfg.bg_scope === 'sidebar' ? 'active' : ''}" data-st-set="bg_scope:sidebar">Боковая панель</button>
              </div>
            </div>

            <div class="sliders-stack ${hasPhoto ? '' : 'disabled'}">
              <div class="slider-row">
                <div class="slider-head"><span>Размытие (Blur)</span><strong class="num" id="stBlurVal">${cfg.bg_blur} px</strong></div>
                <input type="range" min="0" max="48" value="${cfg.bg_blur}" class="m3-range" id="stBlurSlider" ${hasPhoto ? '' : 'disabled'}>
              </div>
              <div class="slider-row">
                <div class="slider-head"><span>Затемнение</span><strong class="num" id="stDimVal">${cfg.bg_dim}%</strong></div>
                <input type="range" min="0" max="85" value="${cfg.bg_dim}" class="m3-range" id="stDimSlider" ${hasPhoto ? '' : 'disabled'}>
              </div>
              <div class="slider-row">
                <div class="slider-head"><span>Непрозрачность панелей</span><strong class="num" id="stAlphaVal">${cfg.surface_opacity}%</strong></div>
                <input type="range" min="35" max="100" value="${cfg.surface_opacity}" class="m3-range" id="stAlphaSlider" ${hasPhoto ? '' : 'disabled'}>
              </div>
            </div>
          </div>

          <!-- CARD 4: МАКЕТ И ШРИФТ -->
          <div class="st-m3-card">
            <div class="st-m3-card-head">
              <div class="st-m3-card-title">
                <span class="st-m3-card-ico">${ICONS.font}</span>
                <div>
                  <div>Макет и шрифт</div>
                  <div class="st-m3-card-sub">Компоновка боковой панели, плотность строк, шрифт и масштаб</div>
                </div>
              </div>
            </div>

            <div class="st-inline-row">
              <div class="st-row-text"><span class="st-row-title">Стиль боковой панели</span></div>
              <div class="cbg sm">
                <button class="cbg-btn sl ${cfg.sidebar_style === 'modern' ? 'active' : ''}" data-st-set="sidebar_style:modern">Сетка</button>
                <button class="cbg-btn sl ${cfg.sidebar_style === 'classic' ? 'active' : ''}" data-st-set="sidebar_style:classic">Список</button>
              </div>
            </div>

            <div class="st-inline-row">
              <div class="st-row-text"><span class="st-row-title">Плотность списка</span></div>
              <div class="cbg sm">
                <button class="cbg-btn sl ${cfg.list_density === 'compact' ? 'active' : ''}" data-st-set="list_density:compact">Компактно</button>
                <button class="cbg-btn sl ${cfg.list_density === 'normal' ? 'active' : ''}" data-st-set="list_density:normal">Стандарт</button>
                <button class="cbg-btn sl ${cfg.list_density === 'comfortable' ? 'active' : ''}" data-st-set="list_density:comfortable">Свободно</button>
              </div>
            </div>

            <div class="st-inline-row">
              <div class="st-row-text">
                <span class="st-row-title">Шрифт</span>
                <span class="st-row-sub">Rika File Explorer · Aa 123</span>
              </div>
              <select class="st-select" data-st-select="font_family">
                <option value="rika" ${cfg.font_family === 'rika' ? 'selected' : ''}>Rika (Unbounded + Onest)</option>
                <option value="system" ${cfg.font_family === 'system' ? 'selected' : ''}>Системный</option>
                <option value="mono" ${cfg.font_family === 'mono' ? 'selected' : ''}>Моноширинный</option>
              </select>
            </div>

            <div class="slider-row">
              <div class="slider-head">
                <span>Масштаб интерфейса (85% – 125%)</span>
                <span style="display:inline-flex;align-items:center;gap:8px">
                  <strong class="num" id="stScaleVal">${cfg.ui_scale}%</strong>
                  ${cfg.ui_scale !== 100 ? `<button class="col-chip on" style="height:22px;font-size:10.5px" data-st-set-num="ui_scale:100">100%</button>` : ''}
                </span>
              </div>
              <input type="range" min="85" max="125" step="5" value="${cfg.ui_scale}" class="m3-range" id="stScaleSlider">
            </div>

            <div class="st-inline-row">
              <div class="st-row-text">
                <span class="st-row-title">Показывать Корзину в боковой панели</span>
                <span class="st-row-sub">Быстрый переход к Корзине Windows</span>
              </div>
              <button data-st-toggle="show_recycle_bin"><span class="m3-switch ${cfg.show_recycle_bin ? 'on' : ''}"></span></button>
            </div>
          </div>
        </div>`;
    }

    if (sec === 'sorting') {
      const cols = cfg.visible_columns || ['modified', 'type', 'size'];
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Сортировка и вид</h1>
          <div class="st-group-label">По умолчанию для папок</div>
          <div class="st-group-stack">
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.viewList}</span><div class="st-row-text"><span class="st-row-title">Вид</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="view_mode">
                  <option value="list" ${cfg.view_mode === 'list' ? 'selected' : ''}>Таблица (Список)</option>
                  <option value="grid" ${cfg.view_mode === 'grid' ? 'selected' : ''}>Плитки</option>
                  <option value="compact" ${cfg.view_mode === 'compact' ? 'selected' : ''}>Компактный</option>
                </select>
              </div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.sort}</span><div class="st-row-text"><span class="st-row-title">Сортировать по</span><span class="st-row-sub">Для папок без индивидуальной сортировки</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="sort_by">
                  <option value="name" ${cfg.sort_by === 'name' ? 'selected' : ''}>Имя</option>
                  <option value="modified" ${cfg.sort_by === 'modified' ? 'selected' : ''}>Дата изменения</option>
                  <option value="size" ${cfg.sort_by === 'size' ? 'selected' : ''}>Размер</option>
                  <option value="type" ${cfg.sort_by === 'type' ? 'selected' : ''}>Тип</option>
                </select>
              </div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.up}</span><div class="st-row-text"><span class="st-row-title">Порядок</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="sort_asc">
                  <option value="true" ${cfg.sort_asc ? 'selected' : ''}>По возрастанию</option>
                  <option value="false" ${!cfg.sort_asc ? 'selected' : ''}>По убыванию</option>
                </select>
              </div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.folder}</span><div class="st-row-text"><span class="st-row-title">Расположение папок</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="folders_placement">
                  <option value="before" ${cfg.folders_placement === 'before' ? 'selected' : ''}>Перед файлами</option>
                  <option value="mixed" ${cfg.folders_placement === 'mixed' ? 'selected' : ''}>Вместе с файлами</option>
                  <option value="after" ${cfg.folders_placement === 'after' ? 'selected' : ''}>После файлов</option>
                </select>
              </div>
            </div>
          </div>

          <div class="st-group-label">Вид для папок</div>
          <div class="st-group-stack">
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.folderOpen}</span><div class="st-row-text"><span class="st-row-title">Запоминать вид для каждой папки</span><span class="st-row-sub">Не перезаписывает глобальные настройки по умолчанию</span></div></div>
              <div class="st-row-right">
                <button class="pill-btn sm outline sl" data-st-act="reset-folder-views">Сбросить виды</button>
                <button data-st-toggle="remember_folder_views"><span class="m3-switch ${cfg.remember_folder_views ? 'on' : ''}"></span></button>
              </div>
            </div>
          </div>

          <div class="st-group-label">Режим таблицы и группировка</div>
          <div class="st-group-stack">
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.columns}</span><div class="st-row-text"><span class="st-row-title">Видимые столбцы</span><span class="st-row-sub">Имя всегда отображается</span></div></div>
              <div class="col-chips-wrap">
                ${[['modified','Дата изм.'],['created','Дата созд.'],['type','Тип'],['size','Размер'],['ext','Расширение'],['attrs','Атрибуты']].map(([k, l]) =>
                  `<button class="col-chip ${cols.includes(k) ? 'on' : ''}" data-st-col="${k}">${l}</button>`
                ).join('')}
              </div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.clock}</span><div class="st-row-text"><span class="st-row-title">Формат даты</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="date_format">
                  <option value="full" ${cfg.date_format === 'full' ? 'selected' : ''}>Полный (01.12.2026 23:45)</option>
                  <option value="iso" ${cfg.date_format === 'iso' ? 'selected' : ''}>ISO (2026/12/01 23:45)</option>
                  <option value="short" ${cfg.date_format === 'short' ? 'selected' : ''}>Короткий (01.12.26)</option>
                </select>
              </div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.drive}</span><div class="st-row-text"><span class="st-row-title">Единицы размера файлов</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="size_units">
                  <option value="binary" ${cfg.size_units === 'binary' ? 'selected' : ''}>1 КБ = 1024 байт (Windows)</option>
                  <option value="si" ${cfg.size_units === 'si' ? 'selected' : ''}>1 КБ = 1000 байт (SI)</option>
                </select>
              </div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.viewList}</span><div class="st-row-text"><span class="st-row-title">Группировать элементы по дате</span><span class="st-row-sub">Сегодня, Вчера, На этой неделе…</span></div></div>
              <div class="st-row-right"><button data-st-toggle="group_by_date"><span class="m3-switch ${cfg.group_by_date ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.folder}</span><div class="st-row-text"><span class="st-row-title">Отдельные блоки для папок и файлов</span><span class="st-row-sub">Сворачиваемые секции «Папки» и «Файлы»</span></div></div>
              <div class="st-row-right"><button data-st-toggle="smart_folder_split"><span class="m3-switch ${cfg.smart_folder_split ? 'on' : ''}"></span></button></div>
            </div>
          </div>
        </div>`;
    }

    if (sec === 'files') {
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Файлы и папки</h1>
          <div class="st-group-label">Отображение и поведение</div>
          <div class="st-group-stack">
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.eye}</span><div class="st-row-text"><span class="st-row-title">Показывать скрытые и системные файлы</span><span class="st-row-sub">Файлы с атрибутами Hidden и System в Windows</span></div></div>
              <div class="st-row-right"><button data-st-toggle="show_hidden"><span class="m3-switch ${cfg.show_hidden ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileCode}</span><div class="st-row-text"><span class="st-row-title">Показывать расширения файлов</span><span class="st-row-sub">Отображать .txt, .png, .7z в именах файлов</span></div></div>
              <div class="st-row-right"><button data-st-toggle="show_extensions"><span class="m3-switch ${cfg.show_extensions ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.folderOpen}</span><div class="st-row-text"><span class="st-row-title">Показывать размеры папок</span><span class="st-row-sub">Фоновый подсчёт веса видимых папок с кэшированием (обновляется по F5)</span></div></div>
              <div class="st-row-right"><button data-st-toggle="show_folder_sizes"><span class="m3-switch ${cfg.show_folder_sizes ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileImage}</span><div class="st-row-text"><span class="st-row-title">Встроенный просмотрщик изображений</span><span class="st-row-sub">Открывать фото внутри Rika в точном порядке текущей сортировки</span></div></div>
              <div class="st-row-right"><button data-st-toggle="builtin_image_viewer"><span class="m3-switch ${cfg.builtin_image_viewer ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileImage}</span><div class="st-row-text"><span class="st-row-title">Миниатюры изображений</span><span class="st-row-sub">Показывать превью картинок в режиме плиток</span></div></div>
              <div class="st-row-right"><button data-st-toggle="show_thumbnails"><span class="m3-switch ${cfg.show_thumbnails ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.folderOpen}</span><div class="st-row-text"><span class="st-row-title">Открывать одиночным кликом</span><span class="st-row-sub">Открывать папки и файлы одним нажатием вместо двойного</span></div></div>
              <div class="st-row-right"><button data-st-toggle="single_click_open"><span class="m3-switch ${cfg.single_click_open ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.trash}</span><div class="st-row-text"><span class="st-row-title">Подтверждать удаление в Корзину</span><span class="st-row-sub">Показывать диалог подтверждения перед удалением</span></div></div>
              <div class="st-row-right"><button data-st-toggle="confirm_delete"><span class="m3-switch ${cfg.confirm_delete ? 'on' : ''}"></span></button></div>
            </div>
          </div>

          <div class="st-group-label">Поддержка архивов</div>
          <div class="st-group-stack">
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileArchive}</span><div class="st-row-text"><span class="st-row-title">7-Zip (.7z, .tar, .gz, .xz, .iso)</span><span class="st-row-sub">${state.has7zipCli ? 'Найден системный 7z.exe + встроенный Rust-движок' : 'Работает встроенный Rust-движок (sevenz-rust) — 7z.exe не требуется'}</span></div></div>
              <div class="st-row-right"><span class="meta-pill tonal">Активно</span></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.archive}</span><div class="st-row-text"><span class="st-row-title">ZIP (.zip)</span><span class="st-row-sub">Встроенное быстрое сжатие и распаковка</span></div></div>
              <div class="st-row-right"><span class="meta-pill tonal">Активно</span></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.archive}</span><div class="st-row-text"><span class="st-row-title">WinRAR (.rar)</span><span class="st-row-sub">${state.hasWinrar ? 'WinRAR найден в системе' : 'Не установлен (распаковка .rar доступна через 7-Zip)'}</span></div></div>
              <div class="st-row-right"><span class="meta-pill">${state.hasWinrar ? 'Найден' : 'Не найден'}</span></div>
            </div>
          </div>
        </div>`;
    }

    if (sec === 'startup') {
      const dfm = state.defaultFmStatus || {};
      const isDef = Boolean(dfm.is_default);
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Запуск и вкладки</h1>

          <div class="st-m3-card">
            <div class="st-m3-card-head">
              <div class="st-m3-card-title">
                <span class="st-m3-card-ico">${ICONS.explorer}</span>
                <div>
                  <div>Проводник по умолчанию в Windows</div>
                  <div class="st-m3-card-sub">Открывайте папки и «Показать в папке» сразу в Rika вместо системного Проводника</div>
                </div>
              </div>
              <span class="meta-pill ${isDef ? 'tonal' : ''}">${isDef ? 'Rika активна' : 'Проводник Windows'}</span>
            </div>

            <div class="updater-status-box ${isDef ? 'is-ready' : ''}">
              <div style="display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap">
                <div style="display:flex;flex-direction:column;gap:3px;min-width:0;flex:1">
                  <strong style="font-size:13px">${isDef ? 'Rika установлена как проводник по умолчанию' : 'Используется стандартный Проводник Windows'}</strong>
                  <span style="font-size:12px;color:var(--on-surface-variant)">Работает безопасно через HKCU без прав администратора, не затрагивает рабочий стол и панель задач, отключается в один клик.</span>
                </div>
                <div class="updater-actions">
                  ${isDef && dfm.needs_path_update ? `<button class="pill-btn sm tonal sl" data-st-act="update-default-fm">Обновить путь</button>` : ''}
                  <button class="pill-btn sm ${isDef ? 'outline' : 'primary'} sl" data-st-act="toggle-default-fm">
                    ${isDef ? 'Вернуть Проводник Windows' : `${ICONS.check} Сделать проводником по умолчанию`}
                  </button>
                </div>
              </div>
              ${dfm.current_exe ? `<div style="font-size:11px;color:var(--on-surface-variant);font-family:var(--font-mono);overflow:hidden;text-overflow:ellipsis;white-space:nowrap" title="${escapeHtml(dfm.current_exe)}">${escapeHtml(dfm.current_exe)}</div>` : ''}
            </div>
          </div>

          <div class="st-group-label">Запуск</div>
          <div class="st-group-stack">
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.power}</span><div class="st-row-text"><span class="st-row-title">При запуске открывать</span><span class="st-row-sub">Стартовое расположение при открытии Rika</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="startup_mode">
                  <option value="last" ${cfg.startup_mode === 'last' ? 'selected' : ''}>Последнюю открытую папку</option>
                  <option value="pc" ${cfg.startup_mode === 'pc' ? 'selected' : ''}>Этот компьютер</option>
                  <option value="home" ${cfg.startup_mode === 'home' ? 'selected' : ''}>Домашнюю папку</option>
                </select>
              </div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.eye}</span><div class="st-row-text"><span class="st-row-title">Правая панель</span><span class="st-row-sub">Предпросмотр, двухпанельный режим или скрыта</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="right_mode">
                  <option value="preview" ${cfg.right_mode === 'preview' ? 'selected' : ''}>Предпросмотр</option>
                  <option value="dual" ${cfg.right_mode === 'dual' ? 'selected' : ''}>Две панели</option>
                  <option value="hidden" ${cfg.right_mode === 'hidden' ? 'selected' : ''}>Скрыта</option>
                </select>
              </div>
            </div>
          </div>

          <div class="st-group-label">Вкладки</div>
          <div class="st-group-stack">
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.split}</span><div class="st-row-text"><span class="st-row-title">Одна вкладка на папку</span><span class="st-row-sub">Переключаться на уже открытую вкладку вместо создания дубликата</span></div></div>
              <div class="st-row-right"><button data-st-toggle="one_tab_per_folder"><span class="m3-switch ${cfg.one_tab_per_folder ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.plus}</span><div class="st-row-text"><span class="st-row-title">Новая вкладка (Ctrl+T)</span><span class="st-row-sub">Какой раздел открывать в новой вкладке</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="ctrl_t_mode">
                  <option value="pc" ${cfg.ctrl_t_mode === 'pc' ? 'selected' : ''}>Этот компьютер</option>
                  <option value="current" ${cfg.ctrl_t_mode === 'current' ? 'selected' : ''}>Текущая папка</option>
                  <option value="home" ${cfg.ctrl_t_mode === 'home' ? 'selected' : ''}>Домашняя папка</option>
                </select>
              </div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.close}</span><div class="st-row-text"><span class="st-row-title">При закрытии последней вкладки</span><span class="st-row-sub">Действие при нажатии Ctrl+W на единственной вкладке</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="last_tab_action">
                  <option value="close" ${cfg.last_tab_action === 'close' ? 'selected' : ''}>Закрыть окно</option>
                  <option value="pc" ${cfg.last_tab_action === 'pc' ? 'selected' : ''}>Открыть «Этот компьютер»</option>
                </select>
              </div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.tray}</span><div class="st-row-text"><span class="st-row-title">Сворачивать в трей при активных операциях</span><span class="st-row-sub">Закрытие окна не прерывает распаковку, копирование и перемещение</span></div></div>
              <div class="st-row-right"><button data-st-toggle="tray_on_close_while_busy"><span class="m3-switch ${cfg.tray_on_close_while_busy ? 'on' : ''}"></span></button></div>
            </div>
          </div>
        </div>`;
    }

    if (sec === 'search') {
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Поиск</h1>
          <div class="st-group-stack">
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.search}</span><div class="st-row-text"><span class="st-row-title">Живой поиск при вводе</span><span class="st-row-sub">Мгновенная фильтрация списка без нажатия Enter</span></div></div>
              <div class="st-row-right"><button data-st-toggle="search_live"><span class="m3-switch ${cfg.search_live ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.folderOpen}</span><div class="st-row-text"><span class="st-row-title">Искать во вложенных папках</span><span class="st-row-sub">Рекурсивный поиск до 6 уровней в глубину на Rust</span></div></div>
              <div class="st-row-right"><button data-st-toggle="search_subfolders"><span class="m3-switch ${cfg.search_subfolders ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.font}</span><div class="st-row-text"><span class="st-row-title">Учитывать регистр</span><span class="st-row-sub">Различать прописные и строчные буквы</span></div></div>
              <div class="st-row-right"><button data-st-toggle="search_case_sensitive"><span class="m3-switch ${cfg.search_case_sensitive ? 'on' : ''}"></span></button></div>
            </div>
          </div>
        </div>`;
    }

    if (sec === 'context') {
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Контекстное меню</h1>
          <div class="st-group-stack">
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.terminal}</span><div class="st-row-text"><span class="st-row-title">Открыть в Терминале</span></div></div>
              <div class="st-row-right"><button data-st-toggle="ctx_show_terminal"><span class="m3-switch ${cfg.ctx_show_terminal ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileArchive}</span><div class="st-row-text"><span class="st-row-title">Сжать в 7-Zip (.7z)</span></div></div>
              <div class="st-row-right"><button data-st-toggle="ctx_show_7z"><span class="m3-switch ${cfg.ctx_show_7z ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.archive}</span><div class="st-row-text"><span class="st-row-title">Сжать в WinRAR (.rar)</span></div></div>
              <div class="st-row-right"><button data-st-toggle="ctx_show_rar"><span class="m3-switch ${cfg.ctx_show_rar ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileCode}</span><div class="st-row-text"><span class="st-row-title">Копировать SHA-256</span></div></div>
              <div class="st-row-right"><button data-st-toggle="ctx_show_sha"><span class="m3-switch ${cfg.ctx_show_sha ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.explorer}</span><div class="st-row-text"><span class="st-row-title">Показать в Проводнике Windows</span></div></div>
              <div class="st-row-right"><button data-st-toggle="ctx_show_explorer"><span class="m3-switch ${cfg.ctx_show_explorer ? 'on' : ''}"></span></button></div>
            </div>
          </div>
        </div>`;
    }

    if (sec === 'shortcuts') {
      const pairs = [
        ['Новая вкладка', 'Ctrl + T'],
        ['Закрыть вкладку', 'Ctrl + W'],
        ['Поиск (файлы / настройки)', 'Ctrl + F'],
        ['Ввод пути вручную', 'Ctrl + L'],
        ['Открыть настройки', 'Ctrl + ,'],
        ['Новая папка', 'Ctrl + Shift + N'],
        ['Копировать / Вырезать / Вставить', 'Ctrl + C / X / V'],
        ['Отменить последнее действие', 'Ctrl + Z'],
        ['Перемещение по строкам', '↑ / ↓'],
        ['Соседний элемент в плитках и компактном виде', '← / →'],
        ['Выделить всё', 'Ctrl + A'],
        ['Переименовать', 'F2'],
        ['Обновить папку', 'F5'],
        ['Назад / Вперёд', 'Alt + ← / →'],
        ['Назад / Вперёд (мышь)', 'Mouse 4 / 5'],
        ['На уровень вверх', 'Alt + ↑'],
        ['Свойства и график', 'Alt + Enter'],
        ['Предпросмотр файла', 'Пробел'],
        ['Удалить в Корзину', 'Delete'],
        ['Удалить навсегда', 'Shift + Delete']
      ];
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Горячие клавиши</h1>
          <div class="kbd-grid">
            ${pairs.map(([l, k]) => `<div class="kbd-row"><span>${l}</span><kbd>${k}</kbd></div>`).join('')}
          </div>
        </div>`;
    }

    if (sec === 'network') {
      const clouds = allCloudDrives(true);
      const gd = state.gdriveStatus;
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Сеть и облако</h1>
          <div class="st-group-label">Быстрое подключение</div>
          <div class="st-group-stack">
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.globe}</span><div class="st-row-text"><span class="st-row-title">Сетевой диск (SMB / WebDAV / UNC)</span><span class="st-row-sub">Подключение сетевых папок через Win32 WNet API или ярлык</span></div></div>
              <div class="st-row-right"><button class="pill-btn sm primary sl" data-st-act="connect-net">${ICONS.plus} Подключить</button></div>
            </div>
            <div class="st-row-item">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.gdrive}</span><div class="st-row-text"><span class="st-row-title">Облачный Google Диск (без сохранения на ПК)</span><span class="st-row-sub">${gd?.connected ? `Подключён: ${escapeHtml(gd.email || 'Google Диск')}` : 'Прямая загрузка и скачивание с защитой DPAPI'}</span></div></div>
              <div class="st-row-right"><button class="pill-btn sm tonal sl" data-st-act="connect-gdrive">${gd?.connected ? 'Управление' : ICONS.plus + ' Настроить'}</button></div>
            </div>
          </div>

          <div class="st-group-label">Активные и найденные подключения</div>
          <div class="st-group-stack">
            ${gd?.connected ? `
              <div class="st-row-item">
                <div class="st-row-left"><span class="st-row-ico">${ICONS.gdrive}</span><div class="st-row-text"><span class="st-row-title">Google Диск (Облако)</span><span class="st-row-sub">${escapeHtml(gd.email || 'Подключён')}</span></div></div>
                <div class="st-row-right">
                  <button class="pill-btn sm outline sl" data-goto="__GDRIVE__/root">Открыть</button>
                  <button class="pill-btn sm danger-outline sl" data-st-act="disconn-gdrive-api">Выйти</button>
                </div>
              </div>` : ''}
            ${state.networkDrives.map(nd => `
              <div class="st-row-item">
                <div class="st-row-left"><span class="st-row-ico">${ICONS.globe}</span><div class="st-row-text"><span class="st-row-title">${escapeHtml(nd.letter)} (${escapeHtml(nd.status)})</span><span class="st-row-sub">${escapeHtml(nd.remote)}</span></div></div>
                <div class="st-row-right">
                  <button class="pill-btn sm outline sl" data-goto="${escapeHtml(nd.path)}">Открыть</button>
                  <button class="pill-btn sm danger-outline sl" data-st-disconn="${escapeHtml(nd.letter)}">Отключить</button>
                </div>
              </div>`).join('')}
            ${clouds.map(c => `
              <div class="st-row-item">
                <div class="st-row-left"><span class="st-row-ico">${cloudIcon(c.provider)}</span><div class="st-row-text"><span class="st-row-title">${escapeHtml(c.name)} ${c.hidden ? '<span class="meta-pill">Скрыт</span>' : ''}</span><span class="st-row-sub">${escapeHtml(c.path)}</span></div></div>
                <div class="st-row-right">
                  ${!c.hidden ? `<button class="pill-btn sm outline sl" data-goto="${escapeHtml(c.path)}">Открыть</button>` : ''}
                  ${c.auto_detected
                    ? `<button class="pill-btn sm ${c.hidden ? 'tonal' : 'outline'} sl" data-st-toggle-cloud="${escapeHtml(c.id)}" data-cloud-prov="${escapeHtml(c.provider)}">${c.hidden ? 'Показать' : 'Скрыть'}</button>`
                    : `<button class="pill-btn sm danger-outline sl" data-st-rm-cloud="${escapeHtml(c.id)}">Убрать</button>`}
                </div>
              </div>`).join('')}
            ${(!gd?.connected && !state.networkDrives.length && !clouds.length) ? `
              <div class="st-row-item"><div class="st-row-text"><span class="st-row-sub">Пока нет подключённых сетевых или облачных дисков.</span></div></div>` : ''}
          </div>
        </div>`;
    }

    // ABOUT + AUTO-UPDATER CARD
    return `
      <div class="st-inner">
        <h1 class="st-page-title">О программе</h1>
        <div class="about-hero">
          <div class="about-logo" id="aboutRikaLogo" title="Rika">${makeRikaLogoSvg('rika-cut-about')}</div>
          <div class="about-info">
            <h2>Rika</h2>
            <p>Быстрый и выразительный проводник для Windows на Rust · Material 3 Expressive</p>
            <div class="about-meta num">Версия ${escapeHtml(state.appVersion)} · 7-Zip + Сеть + Облако</div>
            <div class="about-links">
              <button class="pill-btn sm outline sl" data-st-act="open-github">${ICONS.external} GitHub</button>
              <button class="link-btn" data-st-act="open-release-notes">История релизов</button>
            </div>
          </div>
        </div>

        ${renderUpdaterCardHtml()}

        <div class="st-group-label">Конфигурация</div>
        <div class="st-group-stack">
          <div class="st-row-item">
            <div class="st-row-left">
              <span class="st-row-ico">${ICONS.docs}</span>
              <div class="st-row-text">
                <span class="st-row-title">Файл настроек</span>
                <span class="st-row-sub">${escapeHtml(state.configPath || '%APPDATA%\\Rika\\config.json')}</span>
              </div>
            </div>
            <div class="st-row-right">
              <button class="pill-btn sm outline sl" data-st-act="show-config">Показать файл</button>
            </div>
          </div>

          <div class="st-row-item">
            <div class="st-row-left">
              <span class="st-row-ico">${ICONS.archive}</span>
              <div class="st-row-text">
                <span class="st-row-title">Резервная копия настроек</span>
                <span class="st-row-sub">Экспорт и импорт JSON без облачных токенов</span>
              </div>
            </div>
            <div class="st-row-right">
              <button class="pill-btn sm outline sl" data-st-act="export-cfg">Экспорт…</button>
              <button class="pill-btn sm tonal sl" data-st-act="import-cfg">Импорт…</button>
            </div>
          </div>

          <div class="st-row-item">
            <div class="st-row-left">
              <span class="st-row-ico">${ICONS.trash}</span>
              <div class="st-row-text">
                <span class="st-row-title">Сбросить настройки Rika</span>
                <span class="st-row-sub">Вернуть оформление, колонки и параметры по умолчанию</span>
              </div>
            </div>
            <div class="st-row-right">
              <button class="pill-btn sm danger-outline sl" data-st-act="reset-cfg">Сбросить…</button>
            </div>
          </div>
        </div>
      </div>`;
  }

  /* =====================================================================
     ROW 1: TITLEBAR (WITH UP BUTTON RESTORED + ACCURATE ROOT BREADCRUMB!)
     ===================================================================== */
  function buildCrumbs(p) {
    if (p === '__SETTINGS__') {
      const secObj = SETTINGS_SECTIONS.find(s => s.id === state.settingsSection);
      return [
        { label: 'Настройки', path: '__SETTINGS__', isRoot: true },
        ...(secObj ? [{ label: secObj.label, path: '__SETTINGS__', isRoot: false }] : [])
      ];
    }
    if (isGDrivePath(p)) {
      return [
        { label: 'Этот ПК', path: '__PC__', isRoot: true },
        ...activeGDriveCrumbs().map(c => ({ label: c.name, path: `__GDRIVE__/${c.id}`, isRoot: false }))
      ];
    }
    if (p === '__TRASH__') {
      return [
        { label: 'Этот ПК', path: '__PC__', isRoot: true },
        { label: 'Корзина', path: '__TRASH__', isRoot: false }
      ];
    }
    if (isTagPath(p)) {
      const tag = getTagById(tagIdOf(p));
      return [
        { label: 'Этот ПК', path: '__PC__', isRoot: true },
        { label: tag ? `Тег: ${tag.name}` : 'Тег', path: p, isRoot: false }
      ];
    }
    const out = [{ label: 'Этот ПК', path: '__PC__', isRoot: true }];
    if (!p || p === '__PC__') return out;
    const parts = p.split('\\').filter(Boolean);
    let acc = '';
    for (let i = 0; i < parts.length; i++) {
      acc = i === 0 ? parts[0] + '\\' : `${acc.replace(/\\$/, '')}\\${parts[i]}`;
      out.push({ label: parts[i], path: acc, isRoot: false });
    }
    return out;
  }

  function hasActiveSearchQuery() {
    return isInSettings() ? Boolean(state.settingsSearch.trim()) : Boolean(state.search.trim());
  }

  function isSearchExpanded() {
    return Boolean(state.searchOpen || hasActiveSearchQuery());
  }

  function openTopSearch(selectAll = false) {
    resetTypeAhead();
    state.searchOpen = true;
    const box = document.getElementById('topSearchMorph');
    const si = document.getElementById('rikaSearchInput');
    if (box && si) {
      box.classList.add('open');
      box.title = '';
      setTimeout(() => {
        si.focus();
        if (selectAll) si.select();
      }, 20);
      return;
    }
    renderTitlebar();
    bindEvents();
    const si2 = document.getElementById('rikaSearchInput');
    if (si2) {
      si2.focus();
      if (selectAll) si2.select();
    }
  }

  function collapseTopSearch(clearQuery = false) {
    const si = document.getElementById('rikaSearchInput');
    const sclear = document.getElementById('searchClearBtn');
    if (clearQuery) {
      if (isInSettings()) {
        state.settingsSearch = '';
        if (si) si.value = '';
        const stBody = document.getElementById('settingsMainBody');
        if (stBody) { stBody.innerHTML = renderSettingsMainHtml(); bindSettingsEvents(); }
        document.querySelectorAll('.st-nav-item').forEach(btn => {
          btn.classList.toggle('active', btn.dataset.stSec === state.settingsSection);
        });
      } else {
        clearTimeout(subSearchTimer);
        state.search = '';
        state.subSearchResults = null;
        state.subSearchLoading = false;
        if (si) si.value = '';
        updateFileListOnly();
      }
    }
    if (hasActiveSearchQuery()) return;
    state.searchOpen = false;
    const box = document.getElementById('topSearchMorph');
    if (box) {
      box.classList.remove('open');
      box.title = 'Поиск (Ctrl+F)';
    }
    if (sclear) sclear.title = 'Свернуть поиск (Esc)';
    if (si && document.activeElement === si) si.blur();
  }

  /* =====================================================================
     ROW 1: TITLEBAR — LOGO + SIDEBAR TOGGLE + TABS + DRAG ZONE + MORPH SEARCH + CAPTIONS
     ===================================================================== */
  function renderTitlebar() {
    const tb = document.getElementById('winTitlebar');
    const cur = currentPath();
    const inSet = isInSettings();
    const sbOpen = !state.config.sidebar_collapsed || inSet;
    const searchVal = inSet ? state.settingsSearch : state.search;
    const searchExpanded = isSearchExpanded();
    const searchPh = inSet
      ? 'Поиск по настройкам…'
      : (cur === '__PC__' ? 'Поиск на этом ПК…' : (cur === '__TRASH__' ? 'Поиск в Корзине…' : `Поиск в ${baseNameOf(cur)}…`));
    const scopeLabel = inSet
      ? 'Настройки'
      : (cur === '__PC__' ? 'Этот ПК' : (cur === '__TRASH__' ? 'Корзина' : baseNameOf(cur)));
    const scopeIcon = inSet ? ICONS.settings : (isGDrivePath(cur) ? ICONS.gdrive : (cur === '__PC__' ? ICONS.pc : (cur === '__TRASH__' ? ICONS.trash : ICONS.folder)));

    tb.innerHTML = `
      <button class="win-app-id sl" id="logoHomeBtn" title="Этот компьютер">
        <div class="win-logo">${makeRikaLogoSvg('rika-cut-tb')}</div>
        <span class="win-app-name">Rika</span>
      </button>

      <button class="tb-icon-btn sb-toggle sl ${sbOpen ? 'active' : ''}" data-act="toggle-sidebar" title="${inSet ? 'Навигация настроек' : (sbOpen ? 'Скрыть боковую панель' : 'Показать боковую панель')}">
        ${ICONS.sidebar}
      </button>

      <div class="win-tabs" id="winTabsBar">
        ${state.tabs.map(t => {
          const isSet = t.path === '__SETTINGS__';
          const isPc = t.path === '__PC__';
          const isTr = t.path === '__TRASH__';
          const isGd = isGDrivePath(t.path);
          const ico = isSet ? ICONS.settings : (isGd ? ICONS.gdrive : (isTr ? ICONS.trash : (isPc ? ICONS.home : ICONS.folder)));
          return `
            <button class="win-tab sl ${t.id === state.activeTabId ? 'active' : ''} ${isSet ? 'settings-tab' : ''}" data-tab-id="${t.id}" title="${escapeHtml(t.path)}">
              ${ico}
              <span class="tab-label">${escapeHtml(baseNameOf(t.path, t))}</span>
              ${state.tabs.length > 1 ? `<span class="tab-close" data-close-tab="${t.id}">${ICONS.close}</span>` : ''}
            </button>`;
        }).join('')}
      </div>
      <button class="win-tab-add sl" id="addTabBtn" title="Новая вкладка (Ctrl+T)">${ICONS.plus}</button>

      <div class="tb-drag-spacer" data-drag-zone="1"></div>

      <div class="top-search-morph ${searchExpanded ? 'open' : ''} ${inSet ? 'settings-mode' : ''}" id="topSearchMorph" title="${searchExpanded ? '' : 'Поиск (Ctrl+F)'}">
        <span class="ts-ico">${ICONS.search}</span>
        <input type="text" class="ts-input" id="rikaSearchInput" placeholder="${escapeHtml(searchPh)}" value="${escapeHtml(searchVal)}" />
        <button type="button" class="search-clear-btn" id="searchClearBtn" title="${searchVal ? 'Очистить поиск (Esc)' : 'Свернуть поиск (Esc)'}">${ICONS.close}</button>
        ${!inSet && !isGDrivePath(cur) && state.config.search_case_sensitive ? `<button type="button" class="search-case-pill" id="searchCasePill" title="Включён учёт регистра букв — нажмите, чтобы выключить">Aa</button>` : ''}
        <button type="button" class="search-scope-pill" id="searchScopeBtn" title="${inSet ? 'Режим поиска по настройкам' : (isGDrivePath(cur) ? 'Поиск на Google Диске' : (cur === '__TRASH__' ? 'Поиск в Корзине' : (cur === '__PC__' ? 'Поиск по всему ПК' : (state.config.search_subfolders ? 'Поиск с подпапками (нажмите чтобы переключить)' : 'Поиск в текущей папке (нажмите для поиска в подпапках)'))))}">
          ${scopeIcon}
          <span>${escapeHtml(scopeLabel)}${!inSet && !isGDrivePath(cur) && cur !== '__TRASH__' && (state.config.search_subfolders || cur === '__PC__') ? ' +' : ''}</span>
        </button>
      </div>

      <div class="win-caption-btns">
        <button class="win-cap-btn" id="winMinBtn" title="Свернуть">${ICONS.min}</button>
        <button class="win-cap-btn" id="winMaxBtn" title="Развернуть">${ICONS.max}</button>
        <button class="win-cap-btn close" id="winCloseBtn" title="Закрыть">${ICONS.close}</button>
      </div>
    `;

    document.getElementById('logoHomeBtn').onclick = () => {
      registerRicoLogoTap();
      if (currentPath() !== '__PC__') navigateTo('__PC__');
    };
    document.getElementById('winMinBtn').onclick = () => rika('win_minimize');
    document.getElementById('winMaxBtn').onclick = () => rika('win_maximize');
    document.getElementById('winCloseBtn').onclick = () => rika('win_close');

    tb.onmousedown = e => {
      if (e.button !== 0 || e.detail !== 1) return;
      if (e.target.closest('button, input, label, select, .top-search-morph, .win-tab')) return;
      rika('win_drag');
    };
    tb.ondblclick = e => {
      if (e.target.closest('button, input, label, select, .top-search-morph, .win-tab')) return;
      rika('win_maximize');
    };
  }

  /* =====================================================================
     ROW 2: FULL-WIDTH ADDRESS CAPSULE + COMPACT M3E VIEW/SORT TOOLBAR
     ===================================================================== */
  function renderTopRibbon() {
    const cfg = state.config;
    const cur = currentPath();
    const tab = activeTab();
    const inSet = isInSettings();
    const allCrumbs = buildCrumbs(cur);
    const pinned = !inSet && cur !== '__PC__' && cur !== '__TRASH__' && !isGDrivePath(cur) && !isTagPath(cur) && isPinned(cur);
    const canBack = inSet || Boolean(tab && tab.historyIdx > 0) || (cur !== '__PC__' && cur !== '__SETTINGS__');
    const canForward = !inSet && Boolean(tab && tab.historyIdx < tab.history.length - 1);
    const canUp = !inSet && cur !== '__PC__';
    const groupOn = cfg.smart_folder_split || cfg.group_by_date;
    const curView = state.activeViewMode || cfg.view_mode || 'list';
    const curSortBy = state.activeSortBy || cfg.sort_by || 'name';
    const curSortAsc = state.activeSortAsc !== false;

    document.getElementById('topRibbon').innerHTML = `
      <div class="addr-capsule">
        <button class="tb-icon-btn sl ${canBack ? '' : 'disabled'}" data-act="back" title="Назад (Alt+← / Mouse 4)">${ICONS.back}</button>
        <button class="tb-icon-btn sl ${canForward ? '' : 'disabled'}" data-act="forward" title="Вперёд (Alt+→ / Mouse 5)">${ICONS.forward}</button>
        <button class="tb-icon-btn sl ${canUp ? '' : 'disabled'}" data-act="up" title="Вверх (Alt+↑)">${ICONS.up}</button>
        <span class="cap-sep"></span>

        <div class="breadcrumbs-wrap" id="breadcrumbsWrap" title="${inSet ? 'Раздел настроек' : 'Кликните для ввода пути (Ctrl+L)'}">
          ${state.editingPath && !inSet ? `
            <input class="path-edit-input" id="pathEditInput" value="${escapeHtml(cur === '__PC__' || cur === '__TRASH__' ? '' : cur)}" placeholder="Введите путь (C:\\Users, \\\\server\\share) или команду (cmd, wt, &gt; ...)" />
          ` : `
            <div class="breadcrumbs" id="breadcrumbsTrack">
              ${allCrumbs.map((c, idx, arr) => `
                ${idx > 0 ? '<span class="crumb-sep">›</span>' : ''}
                <button class="crumb-btn sl ${idx === arr.length - 1 ? 'current' : ''}" data-crumb-path="${escapeHtml(c.path)}">
                  ${c.isRoot ? (inSet ? ICONS.settings : ICONS.home) : (c.path === '__GDRIVE__/root' ? ICONS.gdrive : (c.path === '__TRASH__' ? ICONS.trash : ''))}
                  <span>${escapeHtml(c.label)}</span>
                </button>
              `).join('')}
            </div>
          `}
        </div>

        <span class="cap-sep"></span>
        <button class="tb-icon-btn sl" data-act="refresh" title="Обновить (F5)">${ICONS.refresh}</button>
        ${!inSet && cur !== '__PC__' && cur !== '__TRASH__' && !isGDrivePath(cur) && !isTagPath(cur) ? `
          <button class="pin-cur-btn sl ${pinned ? 'pinned' : ''}" data-act="pin-cur" title="${pinned ? 'Открепить из избранного' : 'Закрепить в избранном'}">
            ${pinned ? ICONS.pinFill : ICONS.pin}
          </button>` : ''}
      </div>

      <div class="ribbon-tools">
        ${!inSet ? `
          <div class="sort-popover-wrap">
            <button class="panel-toggle-btn sl ${groupOn ? 'on' : ''}" id="sortMenuBtn" title="Сортировка и группировка">
              ${ICONS.sort} <span>Сортировка</span> ${groupOn ? '<i class="pt-dot"></i>' : ''}
            </button>
            <div class="sort-popover ${state.sortMenuOpen ? 'open' : ''}" id="sortPopover">
              <div>
                <div class="sp-title">Сортировать по</div>
                <div class="sp-sort-grid">
                  <button class="sp-chip sl ${curSortBy === 'name' ? 'active' : ''}" data-sort-pick="name"><span>Имя</span><span>${curSortBy === 'name' ? (curSortAsc ? '↑' : '↓') : ''}</span></button>
                  <button class="sp-chip sl ${curSortBy === 'modified' ? 'active' : ''}" data-sort-pick="modified"><span>Дата</span><span>${curSortBy === 'modified' ? (curSortAsc ? '↑' : '↓') : ''}</span></button>
                  <button class="sp-chip sl ${curSortBy === 'size' ? 'active' : ''}" data-sort-pick="size"><span>Размер</span><span>${curSortBy === 'size' ? (curSortAsc ? '↑' : '↓') : ''}</span></button>
                  <button class="sp-chip sl ${curSortBy === 'type' ? 'active' : ''}" data-sort-pick="type"><span>Тип</span><span>${curSortBy === 'type' ? (curSortAsc ? '↑' : '↓') : ''}</span></button>
                </div>
              </div>
              <div class="sp-sep"></div>
              <div>
                <div class="sp-title">Группировка</div>
                <button class="sp-switch-row" data-toggle-cfg="smart_folder_split">
                  <div class="sp-sw-text"><strong>Папки и файлы отдельно</strong><span>Два сворачиваемых блока</span></div>
                  <span class="m3-switch ${cfg.smart_folder_split ? 'on' : ''}"></span>
                </button>
                <button class="sp-switch-row" data-toggle-cfg="group_by_date">
                  <div class="sp-sw-text"><strong>Разделение по датам</strong><span>Сегодня, Вчера, На этой неделе…</span></div>
                  <span class="m3-switch ${cfg.group_by_date ? 'on' : ''}"></span>
                </button>
              </div>
            </div>
          </div>

          <div class="cbg" aria-label="Вид">
            <button class="cbg-btn sl icon-only ${curView === 'list' ? 'active' : ''}" data-view="list" title="Таблица">${ICONS.viewList}</button>
            <button class="cbg-btn sl icon-only ${curView === 'grid' ? 'active' : ''}" data-view="grid" title="Плитки">${ICONS.viewGrid}</button>
            <button class="cbg-btn sl icon-only ${curView === 'compact' ? 'active' : ''}" data-view="compact" title="Компактный">${ICONS.viewCompact}</button>
          </div>
          <span class="ribbon-divider"></span>
          <button class="panel-toggle-btn sl ${cfg.right_mode === 'preview' ? 'on' : ''}" data-rmode="preview" title="Предпросмотр (Пробел)">
            ${ICONS.eye} <span>Превью</span>
          </button>
          <button class="panel-toggle-btn sl ${cfg.right_mode === 'dual' ? 'on' : ''}" data-rmode="dual" title="Две панели">
            ${ICONS.split} <span>2 панели</span>
          </button>
        ` : `
          <button class="panel-toggle-btn sl" id="exitSettingsBtn">${ICONS.back} <span>К файлам</span></button>
        `}
      </div>
    `;

    const track = document.getElementById('breadcrumbsTrack');
    if (track) {
      track.scrollLeft = track.scrollWidth;
      track.onwheel = e => {
        if (track.scrollWidth <= track.clientWidth) return;
        e.preventDefault();
        track.scrollLeft += (e.deltaY || e.deltaX);
      };
    }
  }

  /* =====================================================================
     SIDEBAR RENDERER (NO #quickSbThemeBtn, WITH UPDATE BADGE!)
     ===================================================================== */
  function renderSidebarFooterHtml() {
    const u = state.updater || {};
    let updateBadgeHtml = '';
    if (u.status === 'ready') {
      updateBadgeHtml = `
        <button class="nav-update-pill ready sl" data-open-settings="about" title="Перезапустить Rika для установки обновления">
          ${ICONS.refresh}
          <span>Перезапустить для обновления</span>
        </button>`;
    } else if (u.status === 'available') {
      updateBadgeHtml = `
        <button class="nav-update-pill sl" data-open-settings="about" title="Доступна новая версия Rika">
          ${ICONS.update}
          <span>Обновление v${escapeHtml(u.latest_version || '')}</span>
        </button>`;
    } else if (u.status === 'downloading') {
      updateBadgeHtml = `
        <button class="nav-update-pill sl" data-open-settings="about" title="Загрузка обновления">
          ${ICONS.download}
          <span class="num">Загрузка ${Math.round(Number(u.percent) || 0)}%…</span>
        </button>`;
    }

    return `
      <div class="nav-footer">
        ${updateBadgeHtml}
        <button class="nav-settings-btn sl" data-open-settings="appearance">
          ${ICONS.settings}
          <span>Настройки</span>
        </button>
      </div>`;
  }

  function bindSidebarFooterEvents() {
    document.querySelectorAll('.nav-footer [data-open-settings]').forEach(el => {
      el.onclick = () => openSettingsTab(el.dataset.openSettings || 'appearance');
    });
  }

  function renderSidebarHtml() {
    if (state.config.sidebar_collapsed) return '';
    const cur = currentPath();
    const cfg = state.config;
    const drives = state.drives;
    const clouds = allCloudDrives(false);
    const gd = state.gdriveStatus;
    const netCount = state.networkDrives.length + (cfg.network_shortcuts?.length || 0);
    const sbBgHtml = renderScopedBgHostHtml('sidebar');
    const resizerHtml = `<div class="sidebar-resizer" id="sidebarResizer" title="Потяните для изменения ширины (двойной клик — сброс)"></div>`;

    const cloudGdriveRowHtml = gd?.connected ? (() => {
      const lim = gd.limit_bytes || (15 * 1024 * 1024 * 1024);
      const used = gd.used_bytes || 0;
      const free = lim > used ? lim - used : 0;
      const pct = Math.min(100, Math.round((used / lim) * 100));
      return `
        <button class="sb-drive-row sl ${isGDrivePath(cur) ? 'active' : ''}" data-goto="__GDRIVE__/root" title="Google Диск (Облако · ${escapeHtml(gd.email || '')})">
          <div class="sb-drive-top">
            ${ICONS.gdrive}
            <span class="sb-drive-name">Google Диск</span>
            <span class="sb-drive-free num">${formatSizeCompactGb(free)}</span>
          </div>
          <div class="sb-drive-bar"><div class="sb-drive-fill ${pct >= 88 ? 'warn' : ''}" style="width:${pct}%"></div></div>
        </button>`;
    })() : '';

    const footerHtml = renderSidebarFooterHtml();

    const shelfHtml = state.shelf.length ? `
      <div class="shelf-island" id="shelfDrop">
        <div class="shelf-head">
          <span style="display:flex;align-items:center;gap:6px">${ICONS.shelf} Полка · ${state.shelf.length}</span>
          <button class="pill-btn icon sm" data-act="clear-shelf" title="Очистить полку">${ICONS.close}</button>
        </div>
        <div class="shelf-items-mini">
          ${state.shelf.map(s => `<div class="shelf-chip"><span>${escapeHtml(s.name)}</span></div>`).join('')}
        </div>
        <div class="shelf-actions">
          <button class="pill-btn sm primary sl" style="flex:1;justify-content:center" data-act="shelf-copy">Копировать</button>
          <button class="pill-btn sm sl" data-act="shelf-move">Перенести</button>
        </div>
      </div>` : '';

    const tagsList = state.tagsState?.tags || [];
    const pinnedOpen = cfg.sidebar_pinned_open !== false;
    const systemOpen = cfg.sidebar_system_open !== false;
    const cloudOpen = cfg.sidebar_cloud_open !== false;
    const tagsOpen = Boolean(cfg.sidebar_tags_open);
    const drivesOpen = cfg.sidebar_drives_open !== false;
    const networkOpen = cfg.sidebar_network_open !== false;
    const isClassicSb = cfg.sidebar_style === 'classic';
    const canPinCurrent = cur !== '__PC__' && cur !== '__TRASH__' && cur !== '__SETTINGS__' && !isGDrivePath(cur) && !isTagPath(cur) && !isPinned(cur);
    const tagsSectionHtml = `
      <div>
        <div class="nav-sec-head">
          ${isClassicSb ? `
            <button class="nav-sec-title nav-sec-toggle" id="toggleTagsBtn" data-sb-toggle-sec="sidebar_tags_open" aria-expanded="${tagsOpen ? 'true' : 'false'}" title="${tagsOpen ? 'Свернуть теги' : 'Развернуть теги'}">
              <span>Теги${tagsList.length ? ` · ${tagsList.length}` : ''}</span>
              <span class="nav-sec-chev ${tagsOpen ? 'open' : ''}">▾</span>
            </button>
          ` : `
            <button class="nav-sec-head-btn sl" id="toggleTagsBtn" data-sb-toggle-sec="sidebar_tags_open" aria-expanded="${tagsOpen ? 'true' : 'false'}" title="${tagsOpen ? 'Свернуть теги' : 'Развернуть теги'}">
              ${ICONS.tag}
              <span>Теги</span>
              <span class="nav-sec-chev ${tagsOpen ? 'open' : ''}">▾</span>
            </button>
          `}
          <button class="nav-plus-btn sl" id="openNewTagBtn" title="Создать новый тег">${ICONS.plus}</button>
        </div>
        ${tagsOpen ? `
          <div class="nav-list">
            ${tagsList.map(t => {
              const tp = `__TAG__::${t.id}`;
              return `
                <button class="nav-row sl ${cur === tp ? 'active' : ''}" data-goto="${escapeHtml(tp)}" data-tag-id="${escapeHtml(t.id)}" title="${escapeHtml(t.name)} (перетащите сюда папки/файлы или нажмите ПКМ)">
                  <span class="tag-swatch-mark" style="--tag-c:${escapeHtml(tagColorCss(t.color))}"></span>
                  <span class="nr-label">${escapeHtml(t.name)}</span>
                  ${t.count > 0 ? `<span class="nav-tag-count">${t.count}</span>` : ''}
                </button>`;
            }).join('')}
            ${!tagsList.length ? `<button class="nav-row sl" id="openNewTagEmptyBtn" style="opacity:.82;font-size:12px">${ICONS.plus} <span class="nr-label">Создать тег…</span></button>` : ''}
          </div>` : ''}
      </div>`;

    const networkSectionHtml = `
      <div>
        <div class="nav-sec-head">
          <button class="nav-sec-head-btn sl" id="toggleNetworkBtn" data-sb-toggle-sec="sidebar_network_open" aria-expanded="${networkOpen ? 'true' : 'false'}">
            ${ICONS.globe}
            <span>Сеть</span>
            <span class="nav-sec-chev ${networkOpen ? 'open' : ''}">▾</span>
          </button>
          <button class="nav-plus-btn sl" id="openConnectModalBtn" title="Подключить сетевой диск или Google Диск">${ICONS.plus}</button>
        </div>
        ${networkOpen ? `
          <div class="nav-list">
            ${state.networkDrives.map(nd => `
              <div class="nav-row sl ${pathEq(nd.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(nd.path)}" role="button" tabindex="0" title="${escapeHtml(nd.remote)}">
                ${ICONS.globe}
                <span class="nr-label">${escapeHtml(nd.letter)} ${escapeHtml(baseNameOf(nd.remote))}</span>
                <button class="unpin-btn" data-disconn-net="${escapeHtml(nd.letter)}" title="Отключить">${ICONS.close}</button>
              </div>`).join('')}
            ${(cfg.network_shortcuts || []).map((ns, idx) => `
              <div class="nav-row sl ${pathEq(ns.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(ns.path)}" role="button" tabindex="0" title="${escapeHtml(ns.path)}">
                ${ICONS.link}
                <span class="nr-label">${escapeHtml(ns.name)}</span>
                <button class="unpin-btn" data-rm-net-sc="${idx}" title="Удалить ярлык">${ICONS.close}</button>
              </div>`).join('')}
            ${netCount === 0 ? `
              <button class="nav-row sl" id="openConnectEmptyBtn" style="opacity:.82;font-size:12px">
                ${ICONS.plus} <span class="nr-label">Подключить диск / облако…</span>
              </button>` : ''}
          </div>` : ''}
      </div>`;

    if (cfg.sidebar_style === 'classic') {
      const compactDrives = drives.length >= 4;
      const sysCount = state.systemFolders.length + (cfg.show_recycle_bin ? 1 : 0);
      return `
        <aside class="nav-island" aria-label="Навигация">
          ${sbBgHtml}
          <div class="nav-scroll">
            <div id="favGridDrop" data-fav-mode="classic">
              <div class="nav-sec-head">
                <button class="nav-sec-title nav-sec-toggle" id="togglePinnedBtn" data-sb-toggle-sec="sidebar_pinned_open" aria-expanded="${pinnedOpen ? 'true' : 'false'}" title="${pinnedOpen ? 'Свернуть закреплённые' : 'Развернуть закреплённые'}">
                  <span>Закреплённые${cfg.pinned_paths.length ? ` · ${cfg.pinned_paths.length}` : ''}</span>
                  <span class="nav-sec-chev ${pinnedOpen ? 'open' : ''}">▾</span>
                </button>
                ${canPinCurrent ? `<button class="nav-plus-btn sl" data-act="pin-cur" title="Закрепить текущую папку">${ICONS.plus}</button>` : ''}
              </div>
              ${pinnedOpen ? `
                <div class="nav-list">
                  ${cfg.pinned_paths.map((pp, idx) => `
                    <div class="nav-row fav-draggable sl ${pathEq(pp, cur) ? 'active' : ''}" data-goto="${escapeHtml(pp)}" data-fav-idx="${idx}" data-fav-label="${escapeHtml(baseNameOf(pp))}" role="button" tabindex="0" title="${escapeHtml(pp)}${cfg.pinned_paths.length > 1 ? ' (перетащите для изменения порядка)' : ''}">
                      ${ICONS.pinFill}
                      <span class="nr-label">${escapeHtml(baseNameOf(pp))}</span>
                      <button class="unpin-btn" data-unpin-idx="${idx}" title="Открепить">${ICONS.close}</button>
                    </div>`).join('')}
                </div>` : ''}
            </div>

            <div>
              <div class="nav-sec-head">
                <button class="nav-sec-title nav-sec-toggle" id="toggleSystemBtn" data-sb-toggle-sec="sidebar_system_open" aria-expanded="${systemOpen ? 'true' : 'false'}" title="${systemOpen ? 'Свернуть системные папки' : 'Развернуть системные папки'}">
                  <span>Системные папки${sysCount ? ` · ${sysCount}` : ''}</span>
                  <span class="nav-sec-chev ${systemOpen ? 'open' : ''}">▾</span>
                </button>
              </div>
              ${systemOpen ? `
                <div class="nav-list">
                  ${state.systemFolders.map(sf => `
                    <button class="nav-row sl ${pathEq(sf.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(sf.path)}">
                      ${iconForSysKey(sf.key).svg}
                      <span class="nr-label">${escapeHtml(sf.label)}</span>
                    </button>`).join('')}
                  ${cfg.show_recycle_bin ? `<button class="nav-row sl ${cur === '__TRASH__' ? 'active' : ''}" data-goto="__TRASH__">${ICONS.trash}<span class="nr-label">Корзина</span></button>` : ''}
                </div>` : ''}
            </div>

            <div>
              <div class="nav-sec-head">
                <button class="nav-sec-title nav-sec-toggle" id="toggleCloudBtn" data-sb-toggle-sec="sidebar_cloud_open" aria-expanded="${cloudOpen ? 'true' : 'false'}" title="${cloudOpen ? 'Свернуть облачные диски' : 'Развернуть облачные диски'}">
                  <span>Облако${(clouds.length + (gd?.connected ? 1 : 0)) > 0 ? ` · ${clouds.length + (gd?.connected ? 1 : 0)}` : ''}</span>
                  <span class="nav-sec-chev ${cloudOpen ? 'open' : ''}">▾</span>
                </button>
                <button class="nav-plus-btn sl" data-open-connect="network" title="Подключить сетевой диск или облако">${ICONS.plus}</button>
              </div>
              ${cloudOpen ? `
                <div class="nav-list">
                  ${cloudGdriveRowHtml}
                  ${clouds.map(c => `
                    <div class="nav-row sl ${pathEq(c.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(c.path)}" role="button" tabindex="0" title="${escapeHtml(c.path)}">
                      ${cloudIcon(c.provider)}
                      <span class="nr-label">${escapeHtml(c.name)}</span>
                      <button class="unpin-btn" data-hide-cloud="${escapeHtml(c.id)}" data-cloud-prov="${escapeHtml(c.provider)}" title="Убрать с боковой панели">${ICONS.close}</button>
                    </div>`).join('')}
                  ${(cfg.network_shortcuts || []).map((ns, idx) => `
                    <div class="nav-row sl ${pathEq(ns.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(ns.path)}" role="button" tabindex="0" title="${escapeHtml(ns.path)}">
                      ${ICONS.link}
                      <span class="nr-label">${escapeHtml(ns.name)}</span>
                      <button class="unpin-btn" data-rm-net-sc="${idx}" title="Удалить ярлык">${ICONS.close}</button>
                    </div>`).join('')}
                  <button class="nav-row sl" data-open-connect="network" style="opacity:.82;font-size:12px">
                    ${ICONS.plus} <span class="nr-label">Подключить диск / облако…</span>
                  </button>
                </div>` : ''}
            </div>

            ${tagsSectionHtml}
            ${shelfHtml}

            <div style="margin-top:auto">
              <div class="nav-sec-head">
                <button class="nav-sec-title nav-sec-toggle" id="toggleDrivesBtn" data-sb-toggle-sec="sidebar_drives_open" aria-expanded="${drivesOpen ? 'true' : 'false'}" title="${drivesOpen ? 'Свернуть диски' : 'Развернуть диски'}">
                  <span>Диски · ${drives.length}</span>
                  <span class="nav-sec-chev ${drivesOpen ? 'open' : ''}">▾</span>
                </button>
                <button class="nav-sec-badge sl" data-goto="__PC__">Все</button>
              </div>
              ${drivesOpen ? (compactDrives ? `
                <div class="drive-mini-grid">
                  ${drives.map(d => {
                    const act = cur !== '__PC__' && !isGDrivePath(cur) && cur.toUpperCase().startsWith(d.letter);
                    const warn = d.used_pct >= 88;
                    return `
                      <button class="drive-mini sl ${act ? 'active' : ''}" data-goto="${escapeHtml(d.path)}">
                        <div class="drive-mini-top"><span class="drive-mini-letter">${escapeHtml(d.letter)}</span><span class="drive-mini-pct num">${d.used_pct}%</span></div>
                        <div class="drive-mini-sub">${escapeHtml(d.label)} · ${formatSizeCompactGb(d.free_bytes)}</div>
                        <div class="drive-bar"><div class="drive-fill ${warn ? 'warn' : ''}" style="width:${d.used_pct}%"></div></div>
                      </button>`;
                  }).join('')}
                </div>
              ` : `
                <div class="drive-stack">
                  ${drives.map(d => {
                    const act = cur !== '__PC__' && !isGDrivePath(cur) && cur.toUpperCase().startsWith(d.letter);
                    const warn = d.used_pct >= 88;
                    return `
                      <button class="drive-card sl ${act ? 'active' : ''}" data-goto="${escapeHtml(d.path)}">
                        <div class="drive-top"><span>${escapeHtml(d.letter)} ${escapeHtml(d.label)}</span><span class="num">${d.used_pct}%</span></div>
                        <div class="drive-bar"><div class="drive-fill ${warn ? 'warn' : ''}" style="width:${d.used_pct}%"></div></div>
                        <div class="drive-meta num">${formatSize(d.free_bytes)} свободно</div>
                      </button>`;
                  }).join('')}
                </div>`) : ''}
            </div>
          </div>
          ${footerHtml}
          ${resizerHtml}
        </aside>`;
    }

    // MODERN ADAPTIVE GRID SIDEBAR
    const favPaths = cfg.pinned_paths.length ? cfg.pinned_paths : state.systemFolders.slice(0, 4).map(s => s.path);

    return `
      <aside class="nav-island" aria-label="Навигация">
        ${sbBgHtml}
        <div class="nav-scroll">
          <div id="favGridDrop" data-fav-mode="modern">
            <div class="nav-sec-head">
              <button class="nav-sec-head-btn sl" id="togglePinnedBtn" data-sb-toggle-sec="sidebar_pinned_open" aria-expanded="${pinnedOpen ? 'true' : 'false'}" title="${pinnedOpen ? 'Свернуть избранное' : 'Развернуть избранное'}">
                ${ICONS.pin}
                <span>Избранное</span>
                <span class="nav-sec-chev ${pinnedOpen ? 'open' : ''}">▾</span>
              </button>
              ${canPinCurrent ? `<button class="nav-plus-btn sl" data-act="pin-cur" title="Закрепить текущую папку">${ICONS.plus}</button>` : ''}
            </div>
            ${pinnedOpen ? `
              <div class="fav-grid">
                ${favPaths.map((pp, idx) => {
                  const m = favTileMeta(pp);
                  return `
                    <div class="fav-tile fav-draggable sl ${pathEq(pp, cur) ? 'active' : ''}" data-goto="${escapeHtml(pp)}" data-fav-idx="${idx}" data-fav-label="${escapeHtml(m.label)}" role="button" tabindex="0" title="${escapeHtml(pp)}${favPaths.length > 1 ? ' (перетащите для изменения порядка)' : ''}">
                      <div class="fav-tile-ico ${m.cls}">${m.svg}</div>
                      <span class="fav-tile-label">${escapeHtml(m.label)}</span>
                      ${cfg.pinned_paths.length ? `<button class="fav-tile-unpin" data-unpin-idx="${idx}" title="Открепить">${ICONS.close}</button>` : ''}
                    </div>`;
                }).join('')}
              </div>` : ''}
          </div>

          ${cfg.show_recycle_bin ? `
            <button class="nav-row sl ${cur === '__TRASH__' ? 'active' : ''}" data-goto="__TRASH__">
              ${ICONS.trash}
              <span class="nr-label">Корзина</span>
            </button>` : ''}

          <div class="nav-sep"></div>

          <div>
            <div class="nav-sec-head">
              <button class="nav-sec-head-btn sl ${cur === '__PC__' ? 'active' : ''}" data-goto="__PC__">
                ${ICONS.pc}
                <span>Этот компьютер</span>
              </button>
              <button class="nav-plus-btn sl" id="toggleDrivesBtn" data-sb-toggle-sec="sidebar_drives_open" aria-expanded="${drivesOpen ? 'true' : 'false'}" title="${drivesOpen ? 'Свернуть диски' : 'Развернуть диски'}">
                <span class="nav-sec-chev ${drivesOpen ? 'open' : ''}">▾</span>
              </button>
            </div>

            ${drivesOpen ? `
              <div class="nav-list">
                ${state.userHome ? `
                  <button class="nav-row sl ${pathEq(state.userHome.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(state.userHome.path)}" title="${escapeHtml(state.userHome.path)}">
                    <span class="user-home-ico">${ICONS.user}</span>
                    <span class="nr-label">${escapeHtml(state.userHome.name)}</span>
                  </button>` : ''}

                ${drives.map(d => {
                  const act = cur !== '__PC__' && !isGDrivePath(cur) && cur.toUpperCase().startsWith(d.letter);
                  const warn = d.used_pct >= 88;
                  return `
                    <button class="sb-drive-row sl ${act ? 'active' : ''}" data-goto="${escapeHtml(d.path)}" title="${escapeHtml(d.label)} (${escapeHtml(d.letter)}) · ${formatSize(d.free_bytes)} свободно из ${formatSize(d.total_bytes)}">
                      <div class="sb-drive-top">
                        ${d.is_network ? ICONS.globe : ICONS.drive}
                        <span class="sb-drive-name">${escapeHtml(d.label)} (${escapeHtml(d.letter)})</span>
                        <span class="sb-drive-free num">${formatSizeCompactGb(d.free_bytes)}</span>
                      </div>
                      <div class="sb-drive-bar"><div class="sb-drive-fill ${warn ? 'warn' : ''}" style="width:${d.used_pct}%"></div></div>
                    </button>`;
                }).join('')}
              </div>` : ''}
          </div>

          ${(clouds.length || gd?.connected) ? `
            <div class="nav-sep"></div>

            <div>
              <div class="nav-sec-head">
                <button class="nav-sec-head-btn sl" id="toggleCloudBtn" data-sb-toggle-sec="sidebar_cloud_open" aria-expanded="${cloudOpen ? 'true' : 'false'}" title="${cloudOpen ? 'Свернуть облачные диски' : 'Развернуть облачные диски'}">
                  ${ICONS.cloud}
                  <span>Облако</span>
                  <span class="nav-sec-chev ${cloudOpen ? 'open' : ''}">▾</span>
                </button>
                <button class="nav-plus-btn sl" data-open-connect="gdrive" title="Подключить Google Диск">${ICONS.plus}</button>
              </div>
              ${cloudOpen ? `
                <div class="nav-list">
                  ${cloudGdriveRowHtml}
                  ${clouds.map(c => `
                    <div class="nav-row sl ${pathEq(c.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(c.path)}" role="button" tabindex="0" title="${escapeHtml(c.path)}">
                      ${cloudIcon(c.provider)}
                      <span class="nr-label">${escapeHtml(c.name)}</span>
                      <button class="unpin-btn" data-hide-cloud="${escapeHtml(c.id)}" data-cloud-prov="${escapeHtml(c.provider)}" title="Убрать с боковой панели">${ICONS.close}</button>
                    </div>`).join('')}
                </div>` : ''}
            </div>` : ''}

          <div class="nav-sep"></div>

          ${tagsSectionHtml}
          <div class="nav-sep"></div>

          ${networkSectionHtml}
          ${shelfHtml}
        </div>
        ${footerHtml}
        ${resizerHtml}
      </aside>
    `;
  }

  /* =====================================================================
     FILE VIEWPORT (ESCAPED ic.label + DYNAMIC COLUMNS + THIS PC)
     ===================================================================== */
  function getDetailsColumnsSpec() {
    const vis = state.config.visible_columns || ['modified', 'type', 'size'];
    const cols = [];
    if (vis.includes('modified')) cols.push({ key: 'modified', label: 'Изменён', width: '124px', right: true, sort: 'modified' });
    if (vis.includes('created'))  cols.push({ key: 'created',  label: 'Создан',  width: '124px', right: true, sort: null });
    if (vis.includes('type'))     cols.push({ key: 'type',     label: 'Тип',     width: '124px', right: false, sort: 'type' });
    if (vis.includes('size'))     cols.push({ key: 'size',     label: 'Размер',  width: '90px',  right: true, sort: 'size' });
    if (vis.includes('ext'))      cols.push({ key: 'ext',      label: 'Расш.',   width: '72px',  right: false, sort: null });
    if (vis.includes('attrs'))    cols.push({ key: 'attrs',    label: 'Атриб.',  width: '66px',  right: true, sort: null });
    const template = `28px minmax(180px, 1.8fr) ${cols.map(c => c.width).join(' ')}`;
    return { cols, template };
  }

  function matchQuickCommandHint(raw) {
    const trimmed = String(raw || '').trim();
    if (!trimmed) return null;
    if (trimmed.startsWith('>')) {
      const cmd = trimmed.slice(1).trim();
      if (!cmd) return null;
      return { raw: trimmed, label: `Выполнить в cmd: ${cmd}`, explicit: true };
    }
    const parts = trimmed.split(/\s+/);
    const head = (parts[0] || '').toLowerCase();
    const rest = parts.slice(1).join(' ').trim();
    const map = {
      cmd: 'Открыть командную строку (cmd)',
      'cmd.exe': 'Открыть командную строку (cmd)',
      powershell: 'Открыть Windows PowerShell',
      'powershell.exe': 'Открыть Windows PowerShell',
      ps: 'Открыть Windows PowerShell',
      pwsh: 'Открыть PowerShell 7 (pwsh)',
      'pwsh.exe': 'Открыть PowerShell 7 (pwsh)',
      wt: 'Открыть Windows Terminal',
      'wt.exe': 'Открыть Windows Terminal',
      terminal: 'Открыть терминал',
      wsl: 'Открыть WSL',
      'wsl.exe': 'Открыть WSL',
      bash: 'Открыть Git Bash / Bash',
      'bash.exe': 'Открыть Bash',
      'git-bash': 'Открыть Git Bash',
      code: 'Открыть папку в VS Code',
      cursor: 'Открыть папку в Cursor',
      explorer: 'Открыть в Проводнике Windows',
      'explorer.exe': 'Открыть в Проводнике Windows',
      notepad: 'Запустить Блокнот',
      'notepad.exe': 'Запустить Блокнот',
      'notepad++': 'Запустить Notepad++',
      calc: 'Запустить Калькулятор',
      'calc.exe': 'Запустить Калькулятор',
      mspaint: 'Запустить Paint',
      'mspaint.exe': 'Запустить Paint',
      taskmgr: 'Открыть Диспетчер задач',
      'taskmgr.exe': 'Открыть Диспетчер задач',
      control: 'Открыть Панель управления',
      'control.exe': 'Открыть Панель управления',
      regedit: 'Открыть Редактор реестра',
      'regedit.exe': 'Открыть Редактор реестра',
      msconfig: 'Открыть Конфигурацию системы',
      'msconfig.exe': 'Открыть Конфигурацию системы',
      dxdiag: 'Запустить DxDiag',
      'dxdiag.exe': 'Запустить DxDiag',
      winver: 'Открыть сведения о Windows',
      'winver.exe': 'Открыть сведения о Windows',
      resmon: 'Открыть Монитор ресурсов',
      'resmon.exe': 'Открыть Монитор ресурсов',
      perfmon: 'Открыть Системный монитор',
      'perfmon.exe': 'Открыть Системный монитор',
      mstsc: 'Подключение к удалённому рабочему столу',
      'mstsc.exe': 'Подключение к удалённому рабочему столу',
      snippingtool: 'Открыть Ножницы',
      'snippingtool.exe': 'Открыть Ножницы',
      charmap: 'Открыть Таблицу символов',
      'charmap.exe': 'Открыть Таблицу символов',
      'services.msc': 'Открыть Службы Windows',
      'devmgmt.msc': 'Открыть Диспетчер устройств',
      'diskmgmt.msc': 'Открыть Управление дисками',
      'eventvwr.msc': 'Открыть Просмотр событий',
      'gpedit.msc': 'Открыть Редактор групповой политики',
      'taskschd.msc': 'Открыть Планировщик заданий',
      'appwiz.cpl': 'Открыть Программы и компоненты',
      'ncpa.cpl': 'Открыть Сетевые подключения',
      'sysdm.cpl': 'Открыть Свойства системы',
      'firewall.cpl': 'Открыть Брандмауэр Windows',
      'timedate.cpl': 'Открыть Дата и время',
      'intl.cpl': 'Открыть Региональные стандарты'
    };
    const label = map[head];
    if (!label) return null;
    const allowsArgs = ['cmd', 'cmd.exe', 'powershell', 'powershell.exe', 'pwsh', 'pwsh.exe', 'wt', 'wt.exe', 'wsl', 'wsl.exe'].includes(head);
    const allowsDot = ['code', 'cursor', 'explorer', 'explorer.exe'].includes(head);
    if (rest && !allowsArgs && !(allowsDot && rest === '.')) return null;
    return { raw: trimmed, label, explicit: false };
  }

  let quickCmdRunning = false;
  async function tryRunQuickCommand(raw, source = 'search', showNotFound = false) {
    const trimmed = String(raw || '').trim();
    if (!trimmed || quickCmdRunning) return false;
    quickCmdRunning = true;
    try {
      const res = await rika('run_quick_command', { command: trimmed, dir: currentPath() });
      if (res && res.launched) {
        if (source === 'search') collapseTopSearch(true);
        const dirName = res.cwd ? baseNameOf(res.cwd) : '';
        showToast(dirName ? `Запущено: ${res.label} (${dirName})` : `Запущено: ${res.label}`);
        return true;
      }
      if (showNotFound) {
        showToast('Команда не найдена на ПК');
        return true;
      }
    } catch (err) {
      showToast(err.message);
      return true;
    } finally {
      quickCmdRunning = false;
    }
    return false;
  }

  // Concurrent cached folder-size scanner (up to 3 folders at once so one huge
  // folder like C:\Windows never starves smaller siblings).
  let folderSizes = null;
  const MAX_CONCURRENT_FOLDER_SIZES = 3;

  function isLocalDrivePathJs(p) {
    if (!p || !/^[a-z]:[\\/]/i.test(p)) return false;
    const drvLetter = p.slice(0, 2).toUpperCase();
    const drv = state.drives.find(d => String(d.letter || '').toUpperCase() === drvLetter);
    return !drv || !drv.is_network;
  }

  function canShowFolderSizes() {
    const cur = currentPath();
    if (!state.config.show_folder_sizes || !state.listing || state.loadingDir ||
        !pathEq(cur, state.listing.path) || (state.search.trim() && state.config.search_subfolders)) return false;
    if (isTagPath(cur)) return true;
    return isLocalDrivePathJs(cur);
  }

  function stopFolderSizes() {
    const view = folderSizes;
    if (!view) return;
    folderSizes = null;
    view.observer?.disconnect();
    clearTimeout(view.timer);
    clearTimeout(view.sortTimer);
    if (view.inFlight?.size) rika('cancel_folder_size').catch(() => {});
  }

  function normalizeFolderSizeReply(raw) {
    if (typeof raw === 'number' && Number.isFinite(raw)) {
      return { bytes: raw, partial: false, skipped_dirs: 0 };
    }
    if (raw && typeof raw === 'object' && typeof raw.bytes === 'number') {
      return {
        bytes: raw.bytes,
        partial: Boolean(raw.partial),
        skipped_dirs: Number(raw.skipped_dirs) || 0
      };
    }
    return { bytes: null, partial: false, skipped_dirs: 0 };
  }

  function folderSizeTitle(rec) {
    if (!rec || rec.bytes === null) return 'Не удалось прочитать папку. F5 — повторить';
    if (rec.partial) {
      return `Размер без учёта защищённых подпапок (${rec.skipped_dirs}) и ссылок`;
    }
    return 'Размер содержимого без ссылок и точек повторного анализа';
  }

  function scheduleSizeSortIfNeeded(view) {
    if (view !== folderSizes) return;
    if ((state.activeSortBy || state.config.sort_by) !== 'size') return;
    clearTimeout(view.sortTimer);
    view.sortTimer = setTimeout(() => {
      if (view !== folderSizes || state.renamingPath) return;
      updateFileListOnly();
    }, 260);
  }

  function pumpFolderSizeQueue(view) {
    if (view !== folderSizes || view.timer || deleteInFlight) return;
    while (view.inFlight.size < MAX_CONCURRENT_FOLDER_SIZES) {
      let nextPath = null;
      for (const path of view.visible.keys()) {
        if (!view.results.has(path) && !view.inFlight.has(path) && isLocalDrivePathJs(path)) {
          nextPath = path;
          break;
        }
      }
      if (!nextPath) break;
      launchFolderSizeMeasure(view, nextPath);
    }
  }

  async function launchFolderSizeMeasure(view, path) {
    view.inFlight.add(path);
    let rec = null;
    try {
      const raw = await rika('folder_size', { path });
      rec = normalizeFolderSizeReply(raw);
    } catch (err) {
      if (err.message !== 'cancelled') {
        rec = { bytes: null, partial: false, skipped_dirs: 0 };
      }
    }
    view.inFlight.delete(path);
    if (view !== folderSizes) return;
    if (rec !== null) {
      view.results.set(path, rec);
      const listItem = state.listing?.entries?.find(e => e.path === path);
      if (listItem && typeof rec.bytes === 'number') {
        listItem._measuredSize = rec.bytes;
      }
      const cell = view.visible.get(path);
      if (cell) {
        cell.textContent = formatSize(rec.bytes);
        cell.title = folderSizeTitle(rec);
        view.observer.unobserve(cell);
        view.visible.delete(path);
      }
      if (state.selected.has(path)) renderStatusbar();
      scheduleSizeSortIfNeeded(view);
    }
    pumpFolderSizeQueue(view);
  }

  function bindFolderSizes(vp) {
    if (!canShowFolderSizes()) {
      stopFolderSizes();
      return;
    }
    if (folderSizes?.listing !== state.listing) stopFolderSizes();
    const view = folderSizes ||= {
      listing: state.listing,
      results: new Map(),
      visible: new Map(),
      inFlight: new Set()
    };
    if (view.first === vp.firstElementChild) return;
    view.first = vp.firstElementChild;
    view.observer?.disconnect();
    view.visible.clear();
    clearTimeout(view.timer);
    view.timer = null;
    const observer = new IntersectionObserver(records => {
      if (view !== folderSizes || view.observer !== observer) return;
      for (const { target, isIntersecting } of records) {
        const path = target.dataset.folderSize;
        if (view.results.has(path)) {
          const rec = view.results.get(path);
          target.textContent = formatSize(rec.bytes);
          target.title = folderSizeTitle(rec);
          observer.unobserve(target);
        } else if (isIntersecting) {
          view.visible.set(path, target);
        } else {
          view.visible.delete(path);
        }
      }
      clearTimeout(view.timer);
      view.timer = setTimeout(() => {
        view.timer = null;
        if (view.inFlight.size > 0 && [...view.inFlight].every(p => !view.visible.has(p))) {
          rika('cancel_folder_size').catch(() => {});
        }
        pumpFolderSizeQueue(view);
      }, 90);
    }, { root: vp });
    view.observer = observer;
    const cells = vp.querySelectorAll('[data-folder-size]');
    cells.forEach(cell => observer.observe(cell));
    if (!cells.length && view.inFlight.size) rika('cancel_folder_size').catch(() => {});
  }

  function renderFileViewportHtml() {
    const cur = currentPath();
    if (cur === '__PC__' && !state.search.trim()) {
      const clouds = allCloudDrives(false);
      const gd = state.gdriveStatus;
      return `
        <div class="group-header-btn" style="cursor:default">
          <span>Диски и накопители</span>
          <span class="gh-count num">${state.drives.length}</span>
          <span class="gh-line"></span>
          <button class="pill-btn sm tonal sl" data-open-connect="network" style="height:28px;font-size:11.5px">${ICONS.plus} Сетевой / Google Диск</button>
        </div>
        <div class="pc-drives-grid">
          ${state.drives.map(d => {
            const warn = d.used_pct >= 88;
            return `
              <div class="pc-drive-tile sl" data-drive-open="${escapeHtml(d.path)}">
                <div class="pc-drive-head">
                  <div class="pc-drive-ico ${warn ? 'warn' : d.is_network ? 'net' : d.is_removable ? 'usb' : ''}">${escapeHtml(d.letter)}</div>
                  <div style="min-width:0;flex:1">
                    <div class="pc-drive-title">${escapeHtml(d.label)} (${escapeHtml(d.letter)})</div>
                    <div class="pc-drive-kind">${escapeHtml(d.kind)} · ${escapeHtml(d.fs_name)}</div>
                  </div>
                  <span class="meta-pill num">${d.used_pct}%</span>
                </div>
                <div class="drive-bar" style="height:6px"><div class="drive-fill ${warn ? 'warn' : ''}" style="width:${d.used_pct}%"></div></div>
                <div style="display:flex;justify-content:space-between;font-size:11.5px;color:var(--on-surface-variant)" class="num">
                  <span>Свободно: <strong style="color:var(--on-surface)">${formatSize(d.free_bytes)}</strong></span>
                  <span>из ${formatSize(d.total_bytes)}</span>
                </div>
              </div>`;
          }).join('')}
        </div>

        ${(clouds.length || gd?.connected) ? `
          <div class="group-header-btn" style="cursor:default;margin-top:16px">
            <span>Облачные хранилища</span>
            <span class="gh-count num">${clouds.length + (gd?.connected ? 1 : 0)}</span>
            <span class="gh-line"></span>
          </div>
          <div class="pc-drives-grid">
            ${gd?.connected ? `
              <div class="pc-drive-tile sl" data-drive-open="__GDRIVE__/root">
                <div class="pc-drive-head">
                  <div class="pc-drive-ico cloud">${ICONS.gdrive}</div>
                  <div style="min-width:0;flex:1">
                    <div class="pc-drive-title">Google Диск (Облако)</div>
                    <div class="pc-drive-kind">${escapeHtml(gd.email || 'Подключён')} · без синхронизации</div>
                  </div>
                </div>
              </div>` : ''}
            ${clouds.map(c => `
              <div class="pc-drive-tile sl" data-drive-open="${escapeHtml(c.path)}">
                <div class="pc-drive-head">
                  <div class="pc-drive-ico cloud">${cloudIcon(c.provider)}</div>
                  <div style="min-width:0;flex:1">
                    <div class="pc-drive-title">${escapeHtml(c.name)}</div>
                    <div class="pc-drive-kind" title="${escapeHtml(c.path)}">${escapeHtml(c.path)}</div>
                  </div>
                </div>
              </div>`).join('')}
          </div>` : ''}
      `;
    }

    if (state.dirError) {
      if (isInTagView()) {
        const tag = getTagById(tagIdOf(cur));
        return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">
          <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--on-surface);margin-bottom:5px">Нет элементов с тегом «${escapeHtml(tag?.name || '')}»</div>
          <div style="font-size:12.5px">Нажмите ПКМ по любой папке или файлу → «Теги» или перетащите их на этот тег в боковой панели.</div>
        </div>`;
      }
      return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">
        <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--danger);margin-bottom:6px">Не удалось открыть папку</div>
        <div style="font-size:12.5px">${escapeHtml(state.dirError)}</div>
      </div>`;
    }

    if (state.loadingDir && !state.listing) {
      if (isInTagView()) {
        const tag = getTagById(tagIdOf(cur));
        return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">
          <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--on-surface);margin-bottom:5px">Нет элементов с тегом «${escapeHtml(tag?.name || '')}»</div>
          <div style="font-size:12.5px">Нажмите ПКМ по любой папке или файлу → «Теги» или перетащите их на этот тег в боковой панели.</div>
        </div>`;
      }
      return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">Загрузка…</div>`;
    }

    const qTrim = state.search.trim();
    const quickCmd = qTrim ? matchQuickCommandHint(state.search) : null;
    const isRegularLocalDir = cur !== '__PC__' && cur !== '__TRASH__' && cur !== '__SETTINGS__' && !isGDrivePath(cur);
    const items = state.subSearchLoading ? [] : getVisibleEntries();
    const quickCmdOnEnter = Boolean(
      quickCmd && (
        quickCmd.explicit ||
        (state.config.search_live && isRegularLocalDir && !state.subSearchLoading && items.length === 0)
      )
    );
    const quickCmdDir = isRegularLocalDir
      ? `В папке «${baseNameOf(cur)}»`
      : 'В домашней папке пользователя';
    const quickCmdBannerHtml = quickCmd ? `
      <button type="button" class="quick-cmd-banner sl" id="quickCmdLaunchBtn" data-quick-cmd="${escapeHtml(quickCmd.raw)}">
        <span class="quick-cmd-ico">${ICONS.terminal}</span>
        <span class="quick-cmd-body">
          <span class="quick-cmd-title">${escapeHtml(quickCmd.label)}</span>
          <span class="quick-cmd-sub">${escapeHtml(quickCmdDir)}</span>
        </span>
        <span class="quick-cmd-kbd">${quickCmdOnEnter ? 'Enter ↵' : 'Ctrl+Enter'}</span>
      </button>` : '';

    if (qTrim.startsWith('>')) {
      if (quickCmd) {
        return `${quickCmdBannerHtml}<div style="padding:36px 20px;text-align:center;color:var(--on-surface-variant);font-size:12.5px">Режим быстрой команды: нажмите <strong>Enter</strong> или кликните по карточке выше.</div>`;
      }
      return `<div style="padding:48px 20px;text-align:center;color:var(--on-surface-variant);font-size:12.5px">Введите команду после <code>&gt;</code>, например <code>&gt; dir</code> или <code>&gt; git status</code>.</div>`;
    }

    if (state.subSearchLoading) {
      return `${quickCmdBannerHtml}<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">${isInGDrive() ? 'Поиск на Google Диске…' : (cur === '__PC__' ? 'Поиск по компьютеру…' : 'Поиск во вложенных папках…')}</div>`;
    }

    const trashBannerHtml = isInTrash() ? (() => {
      const allTrash = state.listing?.entries || [];
      const totalSize = allTrash.reduce((s, e) => s + (e.is_dir ? 0 : (e.size || 0)), 0);
      return `
        <div class="trash-banner">
          <div class="trash-banner-left">
            <span class="trash-banner-ico">${ICONS.trash}</span>
            <div>
              <div class="trash-banner-title">Корзина Windows</div>
              <div class="trash-banner-sub num">${allTrash.length ? `Элементов: ${allTrash.length}${totalSize > 0 ? ` · ${formatSize(totalSize)}` : ''}` : 'Корзина пуста'}</div>
            </div>
          </div>
          ${allTrash.length ? `
            <div class="trash-banner-actions">
              <button class="pill-btn sm tonal sl" id="trashRestoreAllBtn">${ICONS.refresh} Восстановить всё</button>
              <button class="pill-btn sm danger sl" id="trashEmptyBtn">${ICONS.trash} Очистить корзину</button>
            </div>` : ''}
        </div>`;
    })() : '';

    if (!items.length) {
      if (qTrim) {
        const csOn = Boolean(state.config.search_case_sensitive && !isInGDrive());
        const subOff = !state.config.search_subfolders && cur !== '__PC__' && cur !== '__TRASH__' && !isInGDrive();
        const hint = csOn
          ? 'Включён учёт регистра (Aa) — заглавные и строчные буквы различаются.'
          : (subOff
            ? 'Поиск выполняется только в текущей папке. Можно включить поиск во вложенных папках.'
            : `По запросу «${qTrim}» ничего не найдено.`);
        return `${quickCmdBannerHtml}${trashBannerHtml}<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">
          <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--on-surface);margin-bottom:6px">Совпадений нет</div>
          <div style="font-size:12.5px">${escapeHtml(hint)}</div>
          <div class="search-empty-actions">
            ${csOn ? `<button class="pill-btn sm tonal sl" id="emptyDisableCaseBtn">Выключить учёт регистра</button>` : ''}
            ${subOff ? `<button class="pill-btn sm tonal sl" id="emptyEnableSubBtn">Искать во вложенных папках</button>` : ''}
            <button class="pill-btn sm sl" id="emptyClearSearchBtn">Очистить поиск</button>
          </div>
        </div>`;
      }
      if (isInTrash()) {
        return `${trashBannerHtml}<div style="padding:56px 20px;text-align:center;color:var(--on-surface-variant)">
          <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--on-surface);margin-bottom:5px">Корзина пуста</div>
          <div style="font-size:12.5px">Удалённые файлы и папки будут отображаться здесь — их можно восстановить или удалить навсегда.</div>
        </div>`;
      }
      if (isInTagView()) {
        const tag = getTagById(tagIdOf(cur));
        return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">
          <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--on-surface);margin-bottom:5px">Нет элементов с тегом «${escapeHtml(tag?.name || '')}»</div>
          <div style="font-size:12.5px">Нажмите ПКМ по любой папке или файлу → «Теги» или перетащите их на этот тег в боковой панели.</div>
        </div>`;
      }
      return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">
        <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--on-surface);margin-bottom:5px">Папка пуста</div>
        <div style="font-size:12.5px">Нажмите «+ Новая папка» снизу или вставьте файлы (Ctrl+V).</div>
      </div>`;
    }

    const cfg = state.config;
    const viewMode = state.activeViewMode || cfg.view_mode || 'list';
    const curSortBy = state.activeSortBy || cfg.sort_by || 'name';
    const curSortAsc = state.activeSortAsc !== false;
    const { cols, template } = getDetailsColumnsSpec();

    const showFolderSizes = canShowFolderSizes();
    const entrySize = (item, fallback) => {
      if (!item.is_dir) return formatSize(item.size);
      if (!showFolderSizes || !isLocalDrivePathJs(item.path)) return fallback;
      const rec = folderSizes?.listing === state.listing ? folderSizes.results.get(item.path) : undefined;
      if (rec !== undefined) return `<span title="${escapeHtml(folderSizeTitle(rec))}">${formatSize(rec.bytes)}</span>`;
      return `<span data-folder-size="${escapeHtml(item.path)}" title="Подсчёт размера папки…">…</span>`;
    };

    const renderBlock = (list) => {
      if (viewMode === 'grid') {
        return `<div class="file-grid">${list.map(item => {
          const ic = iconForEntry(item);
          const sel = state.selected.has(item.path);
          const isCut = state.cutPaths.has(item.path);
          const itemTags = tagsForPath(item.path);
          const tagCls = itemTags.length ? ' has-tag' : '';
          const tagStyle = itemTags.length ? ` style="--item-tag-c:${escapeHtml(tagColorCss(itemTags[0].color))}"` : '';
          const useThumb = cfg.show_thumbnails && !isGDrivePath(item.path) && !isTrashPath(item.path) && item.kind === 'image' && item.size < 12 * 1024 * 1024;
          const useVideoThumb = !useThumb && cfg.show_thumbnails && isVideoThumbEntry(item);
          const visual = useThumb
            ? renderFileVisual(ic, localFileUrl(item.path, item.modified_ms || 0), 'file-thumb-img')
            : useVideoThumb
              ? renderFileVisual(ic, videoThumbUrl(item.path, 256, item.modified_ms || 0), 'file-thumb-img')
              : renderFileVisual(ic, embeddedIconUrl(item, 64));
          const hitCls = visual.hit ? ((useThumb || useVideoThumb) ? ' has-thumb' : ' has-real-ico') : '';
          return `
            <div class="file-tile sl ${sel ? 'selected' : ''} ${isCut ? 'cut' : ''}${tagCls}"${tagStyle} data-entry-path="${escapeHtml(item.path)}">
              <div class="tile-visual ${ic.cls}${hitCls}">${visual.html}</div>
              ${state.renamingPath === item.path
                ? `<input class="rename-input" data-rename-path="${escapeHtml(item.path)}" value="${escapeHtml(item.name)}" />`
                : `<div class="tile-name" title="${escapeHtml(item.name)}">${escapeHtml(displayNameOf(item))}</div>`}
              ${itemTags.length ? `<div class="tile-tag-row">${renderInlineTagsHtml(itemTags, 1)}</div>` : ''}
              <div class="tile-sub num"><span>${escapeHtml(ic.label)}</span><span>${entrySize(item, 'Папка')}</span></div>
            </div>`;
        }).join('')}</div>`;
      }

      if (viewMode === 'compact') {
        return `<div class="file-compact">${list.map(item => {
          const ic = iconForEntry(item);
          const itemTags = tagsForPath(item.path);
          const tagCls = itemTags.length ? ' has-tag' : '';
          const tagStyle = itemTags.length ? ` style="--item-tag-c:${escapeHtml(tagColorCss(itemTags[0].color))}"` : '';
          return `
            <div class="compact-item sl ${state.selected.has(item.path) ? 'selected' : ''} ${state.cutPaths.has(item.path) ? 'cut' : ''}${tagCls}"${tagStyle} data-entry-path="${escapeHtml(item.path)}">
              ${renderFileIconBoxHtml(item, ic, 32)}
              ${state.renamingPath === item.path
                ? `<input class="rename-input" data-rename-path="${escapeHtml(item.path)}" value="${escapeHtml(item.name)}" />`
                : `<span class="c-name" title="${escapeHtml(item.name)}">${escapeHtml(displayNameOf(item))}</span>${itemTags.length ? renderInlineTagsHtml(itemTags, 1) : ''}`}
              <span class="c-size num">${entrySize(item, '')}</span>
            </div>`;
        }).join('')}</div>`;
      }

      const isDeepSearch = Boolean(state.search.trim() && (state.config.search_subfolders || cur === '__PC__') && !isInGDrive());
      const curLower = cur.toLowerCase();
      return `<div class="file-list">${list.map((item, idx) => {
        const ic = iconForEntry(item);
        const sel = state.selected.has(item.path);
        const pSel = idx > 0 && state.selected.has(list[idx - 1].path);
        const nSel = idx < list.length - 1 && state.selected.has(list[idx + 1].path);
        const selPos = sel ? (pSel && nSel ? 'sel-mid' : (!pSel && nSel ? 'sel-top' : (pSel && !nSel ? 'sel-bot' : ''))) : '';
        const itemTags = tagsForPath(item.path);
        const tagCls = itemTags.length ? ' has-tag' : '';
        const tagVar = itemTags.length ? `;--item-tag-c:${escapeHtml(tagColorCss(itemTags[0].color))}` : '';
        let searchLoc = '';
        let searchLocTitle = '';
        if (isTrashPath(item.path) && item.original_parent) {
          searchLoc = item.original_parent;
          searchLocTitle = item.original_parent;
        } else if ((isDeepSearch || isInTagView()) && item.path) {
          const par = parentOf(item.path);
          if (par && par.toLowerCase() !== curLower) {
            searchLocTitle = par;
            if (cur !== '__PC__' && !isInTagView() && par.toLowerCase().startsWith(curLower)) {
              searchLoc = par.slice(cur.length).replace(/^\\+/, '');
            } else {
              searchLoc = par;
            }
          }
        }
        return `
          <div class="file-row sl ${sel ? 'selected ' + selPos : ''} ${state.cutPaths.has(item.path) ? 'cut' : ''} ${item.is_hidden ? 'hidden-file' : ''}${tagCls}" style="grid-template-columns:${template}${tagVar}" data-entry-path="${escapeHtml(item.path)}">
            ${renderFileIconBoxHtml(item, ic, 32)}
            <div class="f-name ${item.is_dir ? 'is-folder' : ''}">
              ${state.renamingPath === item.path
                ? `<input class="rename-input" data-rename-path="${escapeHtml(item.path)}" value="${escapeHtml(item.name)}" />`
                : `<span title="${escapeHtml(item.path || item.name)}">${escapeHtml(displayNameOf(item))}</span>${itemTags.length ? renderInlineTagsHtml(itemTags, 2) : ''}${!item.is_dir && item.ext ? `<span class="f-badge">${escapeHtml(item.ext)}</span>` : ''}${searchLoc ? `<span class="f-search-loc" title="${escapeHtml(searchLocTitle || searchLoc)}">${escapeHtml(searchLoc)}</span>` : ''}`}
            </div>
            ${cols.map(c => {
              if (c.key === 'modified') return `<div class="f-col right num">${escapeHtml(formatDateMs(item.modified_ms, item.modified_str))}</div>`;
              if (c.key === 'created')  return `<div class="f-col right num">${escapeHtml(formatDateMs(item.created_ms, item.created_str))}</div>`;
              if (c.key === 'type')     return `<div class="f-col">${item.is_dir ? 'Папка' : escapeHtml(ic.label)}</div>`;
              if (c.key === 'size')     return `<div class="f-col right num">${entrySize(item, '—')}</div>`;
              if (c.key === 'ext')      return `<div class="f-col">${item.ext ? '.' + escapeHtml(item.ext) : '—'}</div>`;
              if (c.key === 'attrs')    return `<div class="f-col right num">${escapeHtml(item.attributes_str || '—')}</div>`;
              return '';
            }).join('')}
          </div>`;
      }).join('')}</div>`;
    };

    const colsHead = viewMode === 'list' ? `
      <div class="list-cols-head" style="grid-template-columns:${template}">
        <span></span>
        <button data-sort="name">Имя ${curSortBy === 'name' ? (curSortAsc ? '↑' : '↓') : ''}</button>
        ${cols.map(c => c.sort
          ? `<button class="${c.right ? 'right' : ''}" data-sort="${c.sort}">${c.label} ${curSortBy === c.sort ? (curSortAsc ? '↑' : '↓') : ''}</button>`
          : `<span class="${c.right ? 'right' : ''}">${c.label}</span>`
        ).join('')}
      </div>` : '';

    let groups = [];
    if (cfg.group_by_date) {
      const map = new Map();
      for (const it of items) {
        const b = getDateBucket(it.modified_ms);
        if (!map.has(b.key)) map.set(b.key, { key: 'date-' + b.key, label: b.label, order: b.order, items: [] });
        map.get(b.key).items.push(it);
      }
      groups = [...map.values()].sort((a, b) => a.order - b.order);
    } else if (cfg.smart_folder_split) {
      const dirs = items.filter(i => i.is_dir);
      const files = items.filter(i => !i.is_dir);
      if (dirs.length) groups.push({ key: 'grp-dirs', label: 'Папки', items: dirs });
      if (files.length) groups.push({ key: 'grp-files', label: 'Файлы', items: files });
    } else {
      return `${quickCmdBannerHtml}${trashBannerHtml}${colsHead}${renderBlock(items)}`;
    }

    return `
      ${quickCmdBannerHtml}
      ${trashBannerHtml}
      ${colsHead}
      ${groups.map(g => {
        const col = state.collapsedGroups.has(g.key);
        return `
          <button class="group-header-btn ${col ? 'collapsed' : ''}" data-toggle-group="${g.key}">
            <span class="gh-chev">▾</span>
            <span>${g.label}</span>
            <span class="gh-count num">${g.items.length}</span>
            <span class="gh-line"></span>
          </button>
          ${col ? '' : renderBlock(g.items)}
        `;
      }).join('')}
    `;
  }

  function renderFloatingDockHtml() {
    if (isInSettings()) return '';
    const searching = Boolean(state.search.trim());
    if (currentPath() === '__PC__' && !searching) return '';
    const entries = getVisibleEntries();
    const selEntries = entries.filter(e => state.selected.has(e.path));

    if (isInTrash()) {
      if (selEntries.length > 0) {
        const totalBytes = selEntries.reduce((s, x) => s + (x.is_dir ? 0 : x.size), 0);
        return `
          <div class="floating-dock selection-mode">
            <div class="dock-sel-meta num">
              <span>${selEntries.length}</span>
              ${totalBytes > 0 ? `<span class="dock-sel-size">${formatSize(totalBytes)}</span>` : ''}
            </div>
            <div class="dock-sep"></div>
            <button class="pill-btn sm primary sl" data-act="trash-restore">${ICONS.refresh} Восстановить</button>
            <button class="pill-btn sm danger sl" data-act="trash-purge">${ICONS.trash} Удалить навсегда</button>
            <button class="pill-btn icon sm sl" data-act="clear-sel" title="Снять выделение">${ICONS.close}</button>
          </div>`;
      }
      return '';
    }

    if (isInGDrive()) {
      if (selEntries.length > 0) {
        return `
          <div class="floating-dock selection-mode">
            <div class="dock-sel-meta num"><span>Облако: ${selEntries.length}</span></div>
            <div class="dock-sep"></div>
            ${selEntries.some(e => !e.is_dir) ? `<button class="pill-btn sm sl" data-act="gd-download-sel">${ICONS.download} Скачать</button>` : ''}
            <button class="pill-btn icon sm danger sl" data-act="delete" title="Удалить в корзину Google Диска">${ICONS.trash}</button>
            <button class="pill-btn icon sm sl" data-act="clear-sel" title="Снять выделение">${ICONS.close}</button>
          </div>`;
      }
      if (searching) return '';
      return `
        <div class="floating-dock">
          <button class="pill-btn primary sl" data-act="gd-upload">${ICONS.upload} Загрузить на Диск</button>
          <button class="pill-btn tonal sl" data-act="new-folder">${ICONS.newFolder} Новая папка</button>
        </div>`;
    }

    if (selEntries.length > 0) {
      const totalBytes = selEntries.reduce((s, x) => s + (x.is_dir ? 0 : x.size), 0);
      return `
        <div class="floating-dock selection-mode">
          <div class="dock-sel-meta num">
            <span>${selEntries.length}</span>
            ${totalBytes > 0 ? `<span class="dock-sel-size">${formatSize(totalBytes)}</span>` : ''}
          </div>
          <div class="dock-sep"></div>
          <button class="pill-btn icon sm sl" data-act="cut" title="Вырезать (Ctrl+X)">${ICONS.cut}</button>
          <button class="pill-btn icon sm sl" data-act="copy" title="Копировать (Ctrl+C)">${ICONS.copy}</button>
          <div class="dock-arc-group" aria-label="Архивация">
            <button class="dock-arc-btn sl" data-act="arc-zip" title="Сжать в ZIP">ZIP</button>
            <button class="dock-arc-btn sl" data-act="arc-7z" title="Сжать в 7-Zip (.7z)">7Z</button>
            ${state.hasWinrar ? `<button class="dock-arc-btn sl" data-act="arc-rar" title="Сжать в WinRAR">RAR</button>` : ''}
          </div>
          <button class="pill-btn icon sm sl" data-act="shelf-sel" title="Добавить на полку">${ICONS.shelf}</button>
          <button class="pill-btn icon sm sl" data-act="props-sel" title="Свойства и график">${ICONS.chart}</button>
          <button class="pill-btn icon sm danger sl" data-act="delete" title="Удалить в корзину (Shift+клик — навсегда)">${ICONS.trash}</button>
          <button class="pill-btn icon sm sl" data-act="clear-sel" title="Снять выделение">${ICONS.close}</button>
        </div>`;
    }

    if (searching || isInTagView()) return '';

    return `
      <div class="floating-dock">
        <button class="pill-btn primary sl" data-act="new-folder">${ICONS.newFolder} Новая папка</button>
        ${state.clipboardCount > 0 ? `<button class="pill-btn tonal sl" data-act="paste">${ICONS.paste} Вставить (${state.clipboardCount})</button>` : ''}
      </div>`;
  }

  function renderRightPaneHtml() {
    const mode = state.config.right_mode;
    if (mode === 'hidden' || isInSettings()) return '';

    if (mode === 'dual') {
      const list = state.dualPath === '__PC__'
        ? state.drives.map(d => ({ path: d.path, name: `${d.letter} ${d.label}`, is_dir: true, size: d.free_bytes, kind: 'folder', ext: '' }))
        : (state.dualListing?.entries || []);
      return `
        <aside class="right-pane" id="rightPane">
          <div class="preview-head">
            <button class="pill-btn icon sm sl" data-dual-up="1" title="На уровень вверх">${ICONS.up}</button>
            <div class="preview-title-wrap">
              <div class="preview-title" title="${escapeHtml(state.dualPath)}">${escapeHtml(baseNameOf(state.dualPath))}</div>
              <div class="preview-sub">2-я панель · двойной клик открывает</div>
            </div>
            <button class="pill-btn icon sm sl" data-rmode="hidden" title="Скрыть">${ICONS.close}</button>
          </div>
          <div class="dual-list">
            ${list.slice(0, 500).map(c => {
              const ic = iconForEntry(c);
              return `
                <div class="compact-item sl" data-dual-open="${escapeHtml(c.path)}" data-dual-isdir="${c.is_dir ? '1' : '0'}">
                  ${renderFileIconBoxHtml(c, ic, 32)}
                  <span class="c-name">${escapeHtml(c.name)}</span>
                  <span class="c-size num">${c.is_dir ? '' : formatSize(c.size)}</span>
                </div>`;
            }).join('')}
          </div>
          ${state.dualPath !== '__PC__' ? `
            <div class="preview-actions">
              <button class="pill-btn sm tonal sl" style="flex:1;justify-content:center" data-act="dual-copy">Копировать →</button>
              <button class="pill-btn sm sl" style="flex:1;justify-content:center" data-act="dual-move">Перенести →</button>
            </div>` : ''}
        </aside>
      `;
    }

    if (state.previewLoading) {
      return `<aside class="right-pane" id="rightPane">
        <div class="preview-folder-box" style="justify-content:center;align-items:center;color:var(--on-surface-variant)">Чтение предпросмотра…</div>
      </aside>`;
    }

    const prev = state.previewData;
    if (prev && prev.mode === 'trash') {
      const ic = iconForEntry({ is_dir: prev.is_dir, kind: 'doc', ext: prev.ext, name: prev.name });
      return `
        <aside class="right-pane" id="rightPane">
          <div class="preview-head">
            <div class="f-icon-box ${ic.cls}">${prev.is_dir ? ICONS.folder : ic.svg}</div>
            <div class="preview-title-wrap">
              <div class="preview-title" title="${escapeHtml(prev.name)}">${escapeHtml(prev.name)}</div>
              <div class="preview-sub num">${prev.is_dir ? 'Удалённая папка' : formatSize(prev.size)}</div>
            </div>
            <button class="pill-btn icon sm sl" data-rmode="hidden" title="Скрыть">${ICONS.close}</button>
          </div>
          <div class="preview-meta-row num">
            <span class="meta-pill">Корзина</span>
            ${prev.ext ? `<span class="meta-pill">${escapeHtml(prev.ext.toUpperCase())}</span>` : ''}
            ${prev.modified_str ? `<span class="meta-pill">Удалён: ${escapeHtml(prev.modified_str)}</span>` : ''}
          </div>
          <div class="preview-folder-box">
            <div style="font-size:11px;font-weight:700;text-transform:uppercase;letter-spacing:0.05em;color:var(--on-surface-variant)">Исходное расположение</div>
            <div style="font-size:12px;color:var(--on-surface);word-break:break-all;font-family:var(--font-mono);background:var(--surface-container);padding:10px 12px;border-radius:12px;user-select:text">${escapeHtml(prev.original_parent || 'Неизвестно')}</div>
          </div>
          <div class="preview-actions">
            <button class="pill-btn sm primary sl" style="flex:1;justify-content:center" data-act="trash-restore-prev">${ICONS.refresh} Восстановить</button>
            <button class="pill-btn icon sm danger sl" data-act="trash-purge-prev" title="Удалить навсегда">${ICONS.trash}</button>
          </div>
        </aside>`;
    }

    if (prev && prev.mode === 'cloud') {
      const ic = iconForEntry({ is_dir: prev.is_dir, kind: 'doc', ext: prev.ext, name: prev.name });
      return `
        <aside class="right-pane" id="rightPane">
          <div class="preview-head">
            <div class="f-icon-box ${ic.cls}">${prev.is_dir ? ICONS.folder : ICONS.gdrive}</div>
            <div class="preview-title-wrap">
              <div class="preview-title" title="${escapeHtml(prev.name)}">${escapeHtml(prev.name)}</div>
              <div class="preview-sub num">${prev.is_dir ? 'Облачная папка' : formatSize(prev.size)}</div>
            </div>
            <button class="pill-btn icon sm sl" data-rmode="hidden" title="Скрыть">${ICONS.close}</button>
          </div>
          <div class="preview-meta-row num">
            <span class="meta-pill tonal">Google Диск</span>
            ${prev.ext ? `<span class="meta-pill">${escapeHtml(prev.ext.toUpperCase())}</span>` : ''}
            ${prev.modified_str ? `<span class="meta-pill">${escapeHtml(prev.modified_str)}</span>` : ''}
          </div>
          <div class="preview-folder-box">
            <div style="font-size:12.5px;color:var(--on-surface-variant);line-height:1.55">
              Файл хранится в облаке без синхронизации на диск. Скачайте его на ПК или откройте в браузере.
            </div>
          </div>
          <div class="preview-actions">
            ${!prev.is_dir ? `<button class="pill-btn sm primary sl" style="flex:1;justify-content:center" data-act="gd-dl-prev">${ICONS.download} Скачать</button>` : ''}
            ${prev.web_view_link ? `<button class="pill-btn sm tonal sl" style="flex:1;justify-content:center" data-act="gd-web-prev">${ICONS.external} В браузере</button>` : ''}
          </div>
        </aside>`;
    }

    if (prev) {
      const ic = iconForEntry({
        is_dir: false,
        kind: prev.mode === 'image' ? 'image' : (prev.mode === 'video' ? 'media' : 'doc'),
        ext: prev.ext,
        name: prev.name
      });
      return `
        <aside class="right-pane" id="rightPane">
          <div class="preview-head">
            ${renderFileIconBoxHtml({ is_dir: false, path: prev.path, name: prev.name, ext: prev.ext }, ic, 32)}
            <div class="preview-title-wrap">
              <div class="preview-title" title="${escapeHtml(prev.name)}">${escapeHtml(prev.name)}</div>
              <div class="preview-sub num">${formatSize(prev.size)}</div>
            </div>
            <button class="pill-btn icon sm sl" data-rmode="hidden" title="Скрыть">${ICONS.close}</button>
          </div>
          <div class="preview-meta-row num">
            <span class="meta-pill">${escapeHtml(prev.encoding)}</span>
            ${prev.ext ? `<span class="meta-pill">${escapeHtml(prev.ext.toUpperCase())}</span>` : ''}
            ${prev.mode === 'text' ? `<span class="meta-pill">${prev.lines} строк${prev.truncated ? ' (фрагмент)' : ''}</span>` : ''}
          </div>
          ${(() => {
            const pTags = tagsForPath(prev.path);
            return pTags.length ? `<div class="preview-tags-strip">${pTags.map(t => `<span class="f-tag-label" style="--tag-c:${escapeHtml(tagColorCss(t.color))}">${escapeHtml(t.name)}</span>`).join('')}</div>` : '';
          })()}
          ${prev.mode === 'image' || prev.mode === 'video' ? `
            <div class="preview-folder-box">
              <div class="preview-img-box" ${prev.mode === 'image' ? 'data-act="open-prev-lightbox" style="cursor:zoom-in" title="Открыть в просмотрщике"' : ''}>
                <img class="preview-media" src="${prev.mode === 'image' ? localFileUrl(prev.path, prev.modified_ms) : videoThumbUrl(prev.path, 512, prev.modified_ms)}" decoding="async" draggable="false" alt="">
                <div class="preview-placeholder">${ic.svg}<span>Загрузка…</span></div>
              </div>
            </div>
          ` : prev.mode === 'text' ? `
            <div class="preview-code-wrap">${highlightCode(prev.content, prev.ext)}</div>
          ` : `
            <div class="preview-folder-box">
              <div style="font-size:13px;color:var(--on-surface-variant)">Бинарный файл — текстовый предпросмотр недоступен.</div>
            </div>
          `}
          <div class="preview-actions">
            <button class="pill-btn sm primary sl" style="flex:1;justify-content:center" data-act="open-prev">${ICONS.newWindow} Открыть</button>
            ${prev.mode === 'text' ? `<button class="pill-btn sm sl" data-act="copy-prev-txt" title="Копировать текст">${ICONS.copy}</button>` : ''}
            <button class="pill-btn sm sl" data-act="props-prev" title="Свойства файла">${ICONS.chart}</button>
          </div>
        </aside>
      `;
    }

    const fStats = state.folderMiniStats;
    const focusPath = state.previewPath || currentPath();
    return `
      <aside class="right-pane" id="rightPane">
        <div class="preview-head">
          <div class="f-icon-box folder">${isGDrivePath(focusPath) ? ICONS.gdrive : ICONS.folder}</div>
          <div class="preview-title-wrap">
            <div class="preview-title">${escapeHtml(baseNameOf(focusPath))}</div>
            <div class="preview-sub">${fStats ? `${fStats.file_count.toLocaleString('ru-RU')} файлов · ${fStats.dir_count.toLocaleString('ru-RU')} папок` : 'Предпросмотр файлов'}</div>
          </div>
          <button class="pill-btn icon sm sl" data-rmode="hidden" title="Скрыть">${ICONS.close}</button>
        </div>
        <div class="preview-folder-box">
          ${fStats && fStats.categories.length ? `
            <div class="mini-donut-card">
              <div style="position:relative;width:86px;height:86px;flex-shrink:0">
                ${renderDonutSvg(fStats.categories, fStats.total_bytes, 86, 12)}
                <div class="donut-center num"><strong style="font-size:10.5px">${formatSize(fStats.total_bytes)}</strong></div>
              </div>
              <div style="display:flex;flex-direction:column;gap:4px;min-width:0;flex:1">
                <div style="font-family:var(--font-display);font-size:12px;font-weight:700">Состав папки</div>
                ${fStats.categories.slice(0, 3).map(c => `
                  <div style="display:flex;align-items:center;gap:6px;font-size:11px">
                    <span class="cat-dot" style="width:8px;height:8px;background:${CAT_COLORS[c.key] || 'var(--primary)'}"></span>
                    <span style="flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${escapeHtml(c.label)}</span>
                    <span class="num" style="color:var(--on-surface-variant)">${Math.round((c.bytes / (fStats.total_bytes || 1)) * 100)}%</span>
                  </div>`).join('')}
              </div>
            </div>
          ` : ''}
          ${focusPath !== '__PC__' && !isGDrivePath(focusPath) ? `<button class="pill-btn tonal sl" style="justify-content:center" data-act="props-focus">${ICONS.chart} Открыть подробный график</button>` : ''}
          <div style="font-size:12px;color:var(--on-surface-variant);line-height:1.55;padding:0 4px">
            Кликните по любому текстовому файлу, исходнику, картинке или видео — предпросмотр появится здесь мгновенно.
          </div>
        </div>
      </aside>
    `;
  }

  function renderRightPaneOnly() {
    const old = document.getElementById('rightPane');
    if (!old) return;
    old.outerHTML = renderRightPaneHtml();
    bindRightPaneEvents();
  }

  function captureScrollState() {
    return {
      vp: document.getElementById('fileViewport')?.scrollTop || 0,
      st: document.getElementById('settingsMain')?.scrollTop || 0,
      nav: document.querySelector('.nav-scroll')?.scrollTop || 0,
      stNav: document.querySelector('.settings-nav-list')?.scrollTop || 0
    };
  }

  function restoreScrollState(sc) {
    if (!sc) return;
    const vp = document.getElementById('fileViewport');
    if (vp) vp.scrollTop = sc.vp;
    const st = document.getElementById('settingsMain');
    if (st) st.scrollTop = sc.st;
    const nav = document.querySelector('.nav-scroll');
    if (nav) nav.scrollTop = sc.nav;
    const stNav = document.querySelector('.settings-nav-list');
    if (stNav) stNav.scrollTop = sc.stNav;
  }

  function renderWorkspace() {
    clearStalePreview();
    const sc = captureScrollState();
    const ws = document.getElementById('workspace');
    const opStack = getOpProgressStack();
    if (opStack && ws && ws.contains(opStack)) {
      opStack.remove();
    }

    if (isInSettings()) {
      const updDot = state.updater.status === 'available' || state.updater.status === 'ready';
      ws.className = 'workspace settings-grid';
      ws.innerHTML = `
        <aside class="settings-nav">
          ${renderScopedBgHostHtml('sidebar')}
          <div class="settings-nav-list">
            ${SETTINGS_SECTIONS.map(s => `
              <button class="st-nav-item sl ${!state.settingsSearch.trim() && state.settingsSection === s.id ? 'active' : ''}" data-st-sec="${s.id}">
                ${s.icon}
                <span>${s.label}</span>
                ${s.id === 'about' && updDot ? '<span class="st-nav-dot"></span>' : ''}
              </button>`).join('')}
          </div>
          <div class="nav-footer">
            <button class="nav-settings-btn sl" id="stBackToFilesBtn">${ICONS.back} <span>Назад к файлам</span></button>
          </div>
          <div class="sidebar-resizer" id="sidebarResizer" title="Потяните для изменения ширины (двойной клик — сброс)"></div>
        </aside>
        <section class="settings-main" id="settingsMain">
          ${renderScopedBgHostHtml('canvas')}
          <div id="settingsMainBody">${renderSettingsMainHtml()}</div>
        </section>
      `;
      mountOpProgressStack();
      restoreScrollState(sc);
      return;
    }

    const noSb = state.config.sidebar_collapsed;
    const noRight = state.config.right_mode === 'hidden';
    const dockHtml = renderFloatingDockHtml();
    ws.className = `workspace${noSb ? ' no-sidebar' : ''}${noRight ? ' no-right' : ''}`;
    ws.innerHTML = `
      ${renderSidebarHtml()}
      <section class="center-canvas">
        ${renderScopedBgHostHtml('canvas')}
        <div class="file-viewport" id="fileViewport">${renderFileViewportHtml()}</div>
        <div class="floating-dock-slot" id="floatingDockSlot">${dockHtml}</div>
      </section>
      ${renderRightPaneHtml()}
    `;
    const dockSlotAfter = document.getElementById('floatingDockSlot');
    if (dockSlotAfter) dockSlotAfter.dataset.lastHtml = dockHtml;
    mountOpProgressStack();
    restoreScrollState(sc);
  }

  function getDockModeFromDom(dockSlot) {
    const dock = dockSlot?.querySelector('.floating-dock');
    if (!dock) return 'none';
    return dock.classList.contains('selection-mode') ? 'selection' : 'idle';
  }

  // Fast in-place selection update (zero innerHTML rebuild, zero thumbnail flicker,
  // zero IntersectionObserver teardown on click or arrow-key navigation!).
  function syncSelectionDomOnly() {
    if (clearStalePreview() && state.config.right_mode === 'preview') renderRightPaneOnly();
    const vp = document.getElementById('fileViewport');
    if (vp) {
      const lists = vp.querySelectorAll('.file-list');
      if (lists.length) {
        lists.forEach(listEl => {
          const rows = [...listEl.children].filter(n => n.classList.contains('file-row'));
          for (let i = 0; i < rows.length; i++) {
            const row = rows[i];
            const sel = state.selected.has(row.dataset.entryPath);
            const pSel = i > 0 && state.selected.has(rows[i - 1].dataset.entryPath);
            const nSel = i < rows.length - 1 && state.selected.has(rows[i + 1].dataset.entryPath);
            row.classList.toggle('selected', sel);
            row.classList.toggle('sel-top', sel && !pSel && nSel);
            row.classList.toggle('sel-mid', sel && pSel && nSel);
            row.classList.toggle('sel-bot', sel && pSel && !nSel);
          }
        });
      } else {
        vp.querySelectorAll('[data-entry-path]').forEach(node => {
          node.classList.toggle('selected', state.selected.has(node.dataset.entryPath));
        });
      }
    }
    const dockSlot = document.getElementById('floatingDockSlot');
    let dockChanged = false;
    if (dockSlot) {
      const nextDockHtml = renderFloatingDockHtml();
      if (dockSlot.dataset.lastHtml !== nextDockHtml) {
        const prevMode = getDockModeFromDom(dockSlot);
        dockSlot.innerHTML = nextDockHtml;
        dockSlot.dataset.lastHtml = nextDockHtml;
        const nextMode = getDockModeFromDom(dockSlot);
        if (prevMode !== 'none' && prevMode === nextMode) {
          dockSlot.querySelector('.floating-dock')?.classList.add('no-pop');
        }
        dockChanged = true;
      }
    }
    renderStatusbar();
    if (dockChanged) bindDockActionEvents();
  }

  // Incremental File List update (ZERO full-DOM thrashing during search typing!)
  function updateFileListOnly() {
    if (clearStalePreview() && state.config.right_mode === 'preview') renderRightPaneOnly();
    const vp = document.getElementById('fileViewport');
    const dockSlot = document.getElementById('floatingDockSlot');
    if (vp) {
      const prevTop = vp.scrollTop;
      vp.innerHTML = renderFileViewportHtml();
      vp.scrollTop = prevTop;
    }
    let dockChanged = false;
    if (dockSlot) {
      const nextDockHtml = renderFloatingDockHtml();
      if (dockSlot.dataset.lastHtml !== nextDockHtml) {
        const prevMode = getDockModeFromDom(dockSlot);
        dockSlot.innerHTML = nextDockHtml;
        dockSlot.dataset.lastHtml = nextDockHtml;
        const nextMode = getDockModeFromDom(dockSlot);
        if (prevMode !== 'none' && prevMode === nextMode) {
          dockSlot.querySelector('.floating-dock')?.classList.add('no-pop');
        }
        dockChanged = true;
      }
    }
    renderStatusbar();
    bindFileViewportEvents();
    if (dockChanged) bindDockActionEvents();
    springDnd?.onDomUpdated();
  }

  function renderStatusbar() {
    const cur = currentPath();
    if (cur === '__SETTINGS__') {
      document.getElementById('winStatusbar').innerHTML = `
        <div class="status-left">
          <span>Настройки Rika</span>
        </div>
        <div class="status-right num">
          <span>Rika v${escapeHtml(state.appVersion)}</span>
        </div>
      `;
      return;
    }

    const entries = getVisibleEntries();
    const total = cur === '__PC__' ? state.drives.length : entries.length;
    const sel = entries.filter(e => state.selected.has(e.path));
    const selBytes = sel.reduce((s, x) => {
      if (!x.is_dir) return s + (x.size || 0);
      const measured = effectiveItemSize(x);
      return measured > 0 ? s + measured : s;
    }, 0);

    const rightText = cur === '__PC__'
      ? `${state.drives.length} дисков · ${allCloudDrives(false).length + (state.gdriveStatus?.connected ? 1 : 0)} облаков`
      : cur === '__TRASH__'
        ? (() => {
            const trashBytes = (state.listing?.entries || []).reduce((acc, e) => acc + (e.size || 0), 0);
            return total > 0 ? `В Корзине: ${formatSize(trashBytes)}` : 'Корзина пуста';
          })()
        : (state.listing?.drive_free_bytes != null
            ? `${formatSize(state.listing.drive_free_bytes)} свободно на ${escapeHtml(state.listing.drive_letter)}`
            : '');

    document.getElementById('winStatusbar').innerHTML = `
      <div class="status-left num">
        <span>Элементов: <strong>${total}</strong></span>
        ${sel.length ? `<span>Выбрано: <strong>${sel.length}</strong>${selBytes > 0 ? ' (' + formatSize(selBytes) + ')' : ''}</span>` : ''}
        ${state.clipboardCount > 0 ? `<span class="clip-pill">${state.clipboardIsCut ? 'Вырезано' : 'В буфере'}: ${state.clipboardCount}</span>` : ''}
      </div>
      <div class="status-right num">
        <span>${rightText}</span>
      </div>
    `;
  }

  /* =====================================================================
     EVENT BINDINGS
     ===================================================================== */
  function bindRightPaneEvents() {
    const rp = document.getElementById('rightPane');
    if (!rp) return;
    syncAlreadyLoadedImages(rp);
    rp.querySelectorAll('[data-rmode]').forEach(el => {
      el.onclick = () => {
        rika('cancel_properties_scan', { scope: 'preview' }).catch(() => {});
        state.config.right_mode = 'hidden';
        persistConfig();
        render();
      };
    });
    rp.querySelectorAll('[data-dual-up]').forEach(el => {
      el.onclick = () => {
        if (springDnd?.shouldSuppressClick()) return;
        if (state.dualListing?.parent) loadDualDir(state.dualListing.parent);
        else loadDualDir('__PC__');
      };
    });
    rp.querySelectorAll('[data-dual-open]').forEach(el => {
      el.ondblclick = () => {
        if (el.dataset.dualIsdir === '1') loadDualDir(el.dataset.dualOpen);
        else rika('open_item', { path: el.dataset.dualOpen });
      };
      if (isDriveRootPath(el.dataset.dualOpen)) {
        el.oncontextmenu = e => {
          e.preventDefault();
          e.stopPropagation();
          showDriveContextMenu(el.dataset.dualOpen, e.clientX, e.clientY);
        };
      }
    });
    rp.querySelectorAll('[data-act]').forEach(el => {
      el.onclick = async () => {
        const a = el.dataset.act;
        if (a === 'open-prev-lightbox' && state.previewData?.mode === 'image') {
          const entry = getVisibleEntries().find(e => e.path === state.previewData.path) || {
            path: state.previewData.path,
            name: state.previewData.name,
            size: state.previewData.size,
            ext: state.previewData.ext,
            modified_ms: state.previewData.modified_ms || 0,
            is_dir: false
          };
          openPhotoLightbox(entry);
        }
        else if (a === 'open-prev' && state.previewData) {
          const entry = getVisibleEntries().find(e => e.path === state.previewData.path);
          if (entry && state.config.builtin_image_viewer !== false && isLightboxImageEntry(entry)) {
            openPhotoLightbox(entry);
          } else {
            const siblings = isLightboxImageEntry(entry)
              ? getDisplayedPhotoEntries().map(x => x.path)
              : undefined;
            rika('open_item', siblings ? { path: state.previewData.path, sibling_paths: siblings } : { path: state.previewData.path });
          }
        }
        else if (a === 'copy-prev-txt' && state.previewData) { rika('clipboard_set_text', { text: state.previewData.content }); showToast('Текст скопирован'); }
        else if (a === 'props-prev' && state.previewData) openPropertiesDialog(state.previewData.path);
        else if (a === 'props-focus') openPropertiesDialog(state.previewPath || currentPath());
        else if (a === 'gd-dl-prev' && state.previewData) downloadGDriveEntry(state.previewData, null);
        else if (a === 'gd-web-prev' && state.previewData?.web_view_link) rika('open_url', { url: state.previewData.web_view_link });
        else if (a === 'trash-restore-prev' && state.previewData) doTrashRestore([state.previewData.path]);
        else if (a === 'trash-purge-prev' && state.previewData) doTrashPurge([state.previewData.path]);
        else if (a === 'dual-copy' || a === 'dual-move') {
          const sources = [...state.selected];
          if (!sources.length) { showToast('Выберите файлы в левой панели'); return; }
          if (isInGDrive() || sources.some(isGDrivePath)) {
            const entries = getVisibleEntries().filter(x => sources.includes(x.path) && !x.is_dir);
            if (!entries.length) { showToast('Выберите облачные файлы для скачивания'); return; }
            for (const f of entries) await downloadGDriveEntry(f, state.dualPath);
            await loadDualDir(state.dualPath);
            return;
          }
          try {
            const isMove = a === 'dual-move';
            const res = await performCopyOrMoveWithConflicts({ sources, targetDir: state.dualPath, isMove });
            if (!res) return;
            showToast(formatTransferToast(isMove, (res.created || []).length, res.skipped || 0, '2-ю панель'));
            if (isMove) await refreshCurrentDir(true);
            await loadDualDir(state.dualPath);
          } catch (e) { showToast(e.message); }
        }
      };
    });
  }

  async function doGDrivePickAndUpload() {
    const cur = currentPath();
    if (!isGDrivePath(cur)) return;
    const fid = gdriveFolderIdOf(cur);
    try {
      showToast('Выберите файлы для загрузки на Google Диск…');
      const res = await rika('gdrive_pick_and_upload', { folder_id: fid });
      if (res.count > 0) {
        showToast(`Загружено на Google Диск: ${res.count}`);
        await refreshCurrentDir(true);
      }
    } catch (e) { showToast(e.message); }
  }

  function bindSidebarResizer() {
    const handle = document.getElementById('sidebarResizer');
    if (!handle) return;
    handle.ondblclick = e => {
      e.stopPropagation();
      state.config.sidebar_width = 256;
      document.documentElement.style.setProperty('--sidebar-w', '256px');
      persistConfig();
      showToast('Ширина боковой панели сброшена');
    };
    handle.onmousedown = e => {
      e.preventDefault();
      e.stopPropagation();
      const startX = e.clientX;
      const startW = state.config.sidebar_width || 256;
      const zoom = getUiZoom();
      handle.classList.add('dragging');
      document.body.style.cursor = 'col-resize';
      const cleanup = () => {
        window.removeEventListener('mousemove', onMove);
        window.removeEventListener('mouseup', onUp);
        window.removeEventListener('blur', onUp);
        handle.classList.remove('dragging');
        document.body.style.cursor = '';
      };
      const onMove = mv => {
        const dx = (mv.clientX - startX) / zoom;
        const nextW = Math.round(Math.max(200, Math.min(420, startW + dx)));
        state.config.sidebar_width = nextW;
        document.documentElement.style.setProperty('--sidebar-w', `${nextW}px`);
      };
      const onUp = () => {
        cleanup();
        persistConfig();
      };
      window.addEventListener('mousemove', onMove);
      window.addEventListener('mouseup', onUp);
      window.addEventListener('blur', onUp);
    };
  }

  function bindSettingsEvents() {
    const ws = document.getElementById('workspace');
    if (!ws) return;
    bindSidebarResizer();

    ws.querySelectorAll('[data-st-sec]').forEach(b => {
      b.onclick = () => {
        state.settingsSection = b.dataset.stSec;
        state.settingsSearch = '';
        render();
      };
    });
    ws.querySelectorAll('[data-st-jump]').forEach(b => {
      b.onclick = () => {
        state.settingsSection = b.dataset.stJump;
        state.settingsSearch = '';
        render();
      };
    });

    const backBtn = document.getElementById('stBackToFilesBtn');
    if (backBtn) backBtn.onclick = exitSettingsToFiles;

    const aboutLogo = document.getElementById('aboutRikaLogo');
    if (aboutLogo) aboutLogo.onclick = () => registerRicoLogoTap();

    ws.querySelectorAll('[data-st-theme]').forEach(b => {
      b.onclick = () => {
        state.config.theme = b.dataset.stTheme;
        applyThemeAndBackdrop();
        persistConfig();
        render();
      };
    });

    ws.querySelectorAll('[data-st-set]').forEach(b => {
      b.onclick = () => {
        const [k, v] = b.dataset.stSet.split(':');
        if (!k) return;
        state.config[k] = v;
        applyThemeAndBackdrop();
        persistConfig();
        render();
      };
    });

    ws.querySelectorAll('[data-st-set-num]').forEach(b => {
      b.onclick = () => {
        const [k, v] = b.dataset.stSetNum.split(':');
        if (!k) return;
        state.config[k] = Number(v);
        applyThemeAndBackdrop();
        persistConfig();
        render();
      };
    });

    // 5x2 Material You Accent Swatch Pills
    ws.querySelectorAll('[data-st-accent]').forEach(b => {
      b.onclick = () => {
        const id = b.dataset.stAccent;
        if (id === 'windows') {
          state.config.accent_mode = 'windows';
          state.config.hue = Math.round(state.winAccentHue ?? 242);
          state.config.custom_hex = oklchToHex(state.config.hue);
        } else {
          const p = ACCENT_PRESETS.find(x => x.id === id) || ACCENT_PRESETS[0];
          state.config.accent_mode = 'preset';
          state.config.accent_preset = p.id;
          state.config.hue = p.hue;
          state.config.custom_hex = p.hex;
        }
        applyThemeAndBackdrop();
        persistConfig();
        render();
      };
    });

    // Search result accent dropdown
    ws.querySelectorAll('[data-st-accent-select]').forEach(sel => {
      sel.onchange = () => {
        const v = sel.value;
        if (v === 'windows') {
          state.config.accent_mode = 'windows';
          state.config.hue = Math.round(state.winAccentHue ?? 242);
          state.config.custom_hex = oklchToHex(state.config.hue);
        } else if (v === 'custom') {
          state.config.accent_mode = 'custom';
        } else {
          const p = ACCENT_PRESETS.find(x => x.id === v) || ACCENT_PRESETS[0];
          state.config.accent_mode = 'preset';
          state.config.accent_preset = p.id;
          state.config.hue = p.hue;
          state.config.custom_hex = p.hex;
        }
        applyThemeAndBackdrop();
        persistConfig();
        render();
      };
    });

    const syncCustomAccentLiveUi = (hueVal, hexVal) => {
      ws.querySelectorAll('.accent-swatch-pill.active').forEach(el => el.classList.remove('active'));
      const degEl = document.getElementById('stHueDeg');
      if (degEl) degEl.textContent = `${Math.round(hueVal)}°`;
      const badgeTxt = document.getElementById('stAccentBadgeText');
      if (badgeTxt) badgeTxt.textContent = 'Свой цвет';
      const sw = document.getElementById('stHexSwatch');
      if (sw) sw.style.background = hexVal;
    };

    const hueSl = document.getElementById('stHueSlider');
    if (hueSl) hueSl.oninput = e => {
      const h = Number(e.target.value);
      const hex = oklchToHex(h);
      state.config.accent_mode = 'custom';
      state.config.hue = h;
      state.config.custom_hex = hex;
      const hi = document.getElementById('stHexInput');
      if (hi) hi.value = hex;
      applyThemeAndBackdrop();
      syncCustomAccentLiveUi(h, hex);
      persistConfig();
    };

    const hexInp = document.getElementById('stHexInput');
    if (hexInp) {
      const handleHexUpdate = (commitNormalize) => {
        const raw = hexInp.value.trim();
        const parsed = hexToOklch(raw);
        if (!parsed) return;
        const safe = sanitizeHex(raw);
        state.config.accent_mode = 'custom';
        state.config.hue = parsed.H;
        state.config.custom_hex = safe;
        if (commitNormalize) hexInp.value = safe;
        const sl = document.getElementById('stHueSlider');
        if (sl) sl.value = String(parsed.H);
        applyThemeAndBackdrop();
        syncCustomAccentLiveUi(parsed.H, safe);
        persistConfig();
      };
      hexInp.oninput = () => handleHexUpdate(false);
      hexInp.onchange = () => handleHexUpdate(true);
    }

    const bindSlider = (id, key, labelId, suffix, rerenderOnEnd = false) => {
      const el = document.getElementById(id);
      if (!el) return;
      el.oninput = e => {
        state.config[key] = Number(e.target.value);
        const lb = document.getElementById(labelId);
        if (lb) lb.textContent = `${state.config[key]}${suffix}`;
        applyThemeAndBackdrop();
        persistConfig();
      };
      if (rerenderOnEnd) {
        el.onchange = () => render();
      }
    };
    bindSlider('stBlurSlider', 'bg_blur', 'stBlurVal', ' px');
    bindSlider('stDimSlider', 'bg_dim', 'stDimVal', '%');
    bindSlider('stAlphaSlider', 'surface_opacity', 'stAlphaVal', '%');
    bindSlider('stScaleSlider', 'ui_scale', 'stScaleVal', '%', true);

    ws.querySelectorAll('[data-st-toggle]').forEach(b => {
      b.onclick = () => {
        const k = b.dataset.stToggle;
        state.config[k] = !state.config[k];
        persistConfig();
        render();
      };
    });

    ws.querySelectorAll('[data-st-select]').forEach(sel => {
      sel.onchange = () => {
        const k = sel.dataset.stSelect;
        let v = sel.value;
        if (k === 'ui_scale') v = Number(v);
        else if (k === 'sort_asc') v = v === 'true';
        state.config[k] = v;
        if (k === 'view_mode' || k === 'sort_by' || k === 'sort_asc') {
          applyFolderViewPref(currentPath());
        }
        applyThemeAndBackdrop();
        persistConfig();
        render();
      };
    });

    ws.querySelectorAll('[data-st-col]').forEach(b => {
      b.onclick = () => {
        const col = b.dataset.stCol;
        const set = new Set(state.config.visible_columns || []);
        if (set.has(col)) set.delete(col); else set.add(col);
        state.config.visible_columns = [...set];
        persistConfig();
        const body = document.getElementById('settingsMainBody');
        if (body) { body.innerHTML = renderSettingsMainHtml(); bindSettingsEvents(); }
      };
    });

    ws.querySelectorAll('[data-st-disconn]').forEach(b => {
      b.onclick = async () => {
        try {
          await rika('disconnect_network_drive', { letter: b.dataset.stDisconn });
          showToast(`Диск ${b.dataset.stDisconn} отключён`);
          await refreshNetworkAndCloud();
          render();
        } catch (e) { showToast(e.message); }
      };
    });
    ws.querySelectorAll('[data-st-rm-cloud]').forEach(b => {
      b.onclick = () => {
        state.config.cloud_drives = state.config.cloud_drives.filter(c => c.id !== b.dataset.stRmCloud);
        persistConfig();
        render();
      };
    });
    ws.querySelectorAll('[data-st-toggle-cloud]').forEach(b => {
      b.onclick = () => {
        toggleHiddenCloudId(b.dataset.stToggleCloud, b.dataset.cloudProv);
        render();
      };
    });

    ws.querySelectorAll('[data-goto]').forEach(el => {
      el.onclick = () => navigateTo(el.dataset.goto);
    });

    ws.querySelectorAll('[data-st-act]').forEach(b => {
      b.onclick = async () => {
        const a = b.dataset.stAct;
        if (a === 'clear-st-search') { state.settingsSearch = ''; render(); }
        else if (a === 'pick-bg') {
          try {
            const res = await rika('pick_bg_photo');
            if (res.path) {
              state.config.bg_photo_path = res.path;
              state.bgCacheBust++;
              applyThemeAndBackdrop();
              persistConfig();
              render();
              showToast('Фоновое фото установлено');
            }
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'clear-bg') {
          state.config.bg_photo_path = null;
          applyThemeAndBackdrop();
          persistConfig();
          render();
          showToast('Фоновое фото убрано');
        }
        else if (a === 'toggle-default-fm' || a === 'update-default-fm') {
          const enable = a === 'update-default-fm' ? true : !state.defaultFmStatus?.is_default;
          try {
            const st = await rika('set_default_file_manager', { enable });
            state.defaultFmStatus = st || { is_default: enable };
            showToast(state.defaultFmStatus.is_default
              ? 'Rika установлена проводником по умолчанию'
              : 'Возвращён стандартный Проводник Windows');
            render();
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'disconn-gdrive-api') {
          await rika('gdrive_disconnect');
          state.gdriveStatus = { connected: false, email: '', used_bytes: 0, limit_bytes: 0, has_client_id: false };
          showToast('Облачный Google Диск отключён');
          render();
        }
        else if (a === 'reset-folder-views') {
          state.config.folder_views = {};
          persistConfig();
          showToast('Сохранённые виды папок сброшены');
        }
        else if (a === 'connect-net') openConnectModal('network');
        else if (a === 'connect-gdrive') openConnectModal('gdrive');
        else if (a === 'show-config' && state.configPath) rika('show_in_explorer', { path: state.configPath });
        else if (a === 'open-github') rika('open_url', { url: 'https://github.com/GXUser7/Rika' });
        else if (a === 'open-release-notes') {
          const url = state.updater?.release_url || 'https://github.com/GXUser7/Rika/releases';
          rika('open_url', { url }).catch(e => showToast(e.message));
        }
        else if (a === 'upd-check') {
          state.updater = { ...state.updater, status: 'checking', error: null };
          updateUpdaterUiLive();
          try {
            const res = await rika('updater_check', { manual: true });
            if (res && typeof res === 'object') {
              state.updater = { ...state.updater, ...res };
              updateUpdaterUiLive();
            }
          } catch (e) {
            state.updater = { ...state.updater, status: 'failed', error: e.message };
            updateUpdaterUiLive();
          }
        }
        else if (a === 'upd-download') {
          try {
            const res = await rika('updater_download');
            if (res && typeof res === 'object') {
              state.updater = { ...state.updater, ...res };
              updateUpdaterUiLive();
            }
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'upd-cancel') {
          try {
            const res = await rika('updater_cancel');
            if (res && typeof res === 'object') state.updater = { ...state.updater, ...res };
            updateUpdaterUiLive();
            showToast('Загрузка обновления отменена');
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'upd-install') {
          try {
            showToast('Запускаем установку обновления…');
            await rika('updater_install');
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'rico-easter') openRicoEasterEgg();
        else if (a === 'export-cfg') {
          try {
            const res = await rika('export_config');
            if (res.path) showToast(`Настройки экспортированы: ${baseNameOf(res.path)}`);
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'import-cfg') {
          try {
            const cfg = await rika('import_config');
            if (cfg) {
              state.config = normalizeConfigClient(cfg);
              applyThemeAndBackdrop();
              render();
              showToast('Настройки импортированы');
            }
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'reset-cfg') {
          openModal(`
            <div class="simple-modal">
              <h3>Сбросить все настройки?</h3>
              <div style="font-size:13px;color:var(--on-surface-variant)">Все темы, колонки и параметры вернутся к значениям по умолчанию.</div>
              <div class="modal-footer">
                <button class="pill-btn sm sl" id="rsCancel">Отмена</button>
                <button class="pill-btn sm danger sl" id="rsOk">Сбросить</button>
              </div>
            </div>`);
          document.getElementById('rsCancel').onclick = closeModal;
          document.getElementById('rsOk').onclick = async () => {
            closeModal();
            try {
              const def = await rika('reset_config');
              state.config = normalizeConfigClient(def);
              applyFolderViewPref(currentPath());
              applyThemeAndBackdrop();
              render();
              showToast('Настройки сброшены');
            } catch (e) { showToast(e.message); }
          };
        }
      };
    });
  }

  function bindDockActionEvents() {
    const dockSlot = document.getElementById('floatingDockSlot');
    if (!dockSlot) return;
    dockSlot.querySelectorAll('[data-act]').forEach(el => {
      el.onclick = async e => {
        e.stopPropagation();
        const a = el.dataset.act;
        const entries = getVisibleEntries();
        if (a === 'new-folder') openNewFolderModal(currentPath());
        else if (a === 'trash-restore') doTrashRestore();
        else if (a === 'trash-purge') doTrashPurge();
        else if (a === 'gd-upload') doGDrivePickAndUpload();
        else if (a === 'gd-download-sel') {
          const selFiles = entries.filter(x => state.selected.has(x.path) && !x.is_dir);
          for (const f of selFiles) await downloadGDriveEntry(f, null);
        }
        else if (a === 'cut') doClipboardCopy(true);
        else if (a === 'copy') doClipboardCopy(false);
        else if (a === 'paste') doClipboardPaste();
        else if (a === 'delete') doDelete(undefined, { permanent: Boolean(e.shiftKey) });
        else if (a === 'arc-zip') doCompress('zip');
        else if (a === 'arc-7z') doCompress('7z');
        else if (a === 'arc-rar') doCompress('rar');
        else if (a === 'clear-sel') { state.selected.clear(); updateFileListOnly(); }
        else if (a === 'shelf-sel') addToShelf(entries.filter(x => state.selected.has(x.path)));
        else if (a === 'props-sel') {
          const sel = [...state.selected];
          openPropertiesDialog(sel.length === 1 ? sel[0] : currentPath());
        }
      };
    });
  }

  function bindFileViewportEvents() {
    const vp = document.getElementById('fileViewport');
    if (!vp) return;

    const btnQuickCmd = vp.querySelector('#quickCmdLaunchBtn');
    if (btnQuickCmd) btnQuickCmd.onclick = () => tryRunQuickCommand(btnQuickCmd.dataset.quickCmd || state.search, 'search', true);

    syncAlreadyLoadedImages(vp);
    bindFolderSizes(vp);

    const btnTrashAll = vp.querySelector('#trashRestoreAllBtn');
    if (btnTrashAll) btnTrashAll.onclick = () => doTrashRestore((state.listing?.entries || []).map(e => e.path));
    const btnTrashEmpty = vp.querySelector('#trashEmptyBtn');
    if (btnTrashEmpty) btnTrashEmpty.onclick = () => doTrashEmpty();

    const btnDisCase = vp.querySelector('#emptyDisableCaseBtn');
    if (btnDisCase) btnDisCase.onclick = () => {
      state.config.search_case_sensitive = false;
      persistConfig();
      renderTitlebar(); bindEvents();
      if (state.config.search_subfolders || isInGDrive() || currentPath() === '__PC__') triggerRecursiveOrCloudSearch();
      else updateFileListOnly();
    };
    const btnEnSub = vp.querySelector('#emptyEnableSubBtn');
    if (btnEnSub) btnEnSub.onclick = () => {
      state.config.search_subfolders = true;
      persistConfig();
      renderTitlebar(); bindEvents();
      triggerRecursiveOrCloudSearch();
    };
    const btnClr = vp.querySelector('#emptyClearSearchBtn');
    if (btnClr) btnClr.onclick = () => {
      collapseTopSearch(true);
    };
    const entries = getVisibleEntries();

    vp.querySelectorAll('[data-open-connect]').forEach(el => {
      el.onclick = () => openConnectModal(el.dataset.openConnect || 'network');
    });
    vp.querySelectorAll('[data-drive-open]').forEach(el => {
      el.onclick = () => {
        if (springDnd?.shouldSuppressClick()) return;
        navigateTo(el.dataset.driveOpen);
      };
      if (isDriveRootPath(el.dataset.driveOpen)) {
        el.oncontextmenu = e => {
          e.preventDefault();
          e.stopPropagation();
          showDriveContextMenu(el.dataset.driveOpen, e.clientX, e.clientY);
        };
      }
    });
    vp.querySelectorAll('[data-sort]').forEach(el => {
      el.onclick = () => {
        const col = el.dataset.sort;
        if (state.activeSortBy === col) state.activeSortAsc = !state.activeSortAsc;
        else { state.activeSortBy = col; state.activeSortAsc = true; }
        saveFolderViewPref();
        persistConfig();
        render();
      };
    });
    vp.querySelectorAll('[data-toggle-group]').forEach(el => {
      el.onclick = () => {
        const k = el.dataset.toggleGroup;
        state.collapsedGroups.has(k) ? state.collapsedGroups.delete(k) : state.collapsedGroups.add(k);
        updateFileListOnly();
      };
    });

    // Inline Rename with double-commit guard!
    vp.querySelectorAll('.rename-input').forEach(inp => {
      let committed = false;
      const finish = (doCommit) => {
        if (committed) return;
        committed = true;
        if (doCommit) commitRename(inp.dataset.renamePath, inp.value);
        else { state.renamingPath = null; render(); }
      };
      inp.onclick = e => e.stopPropagation();
      inp.ondblclick = e => e.stopPropagation();
      inp.onkeydown = e => {
        e.stopPropagation();
        if (e.key === 'Enter') { e.preventDefault(); finish(true); }
        if (e.key === 'Escape') { e.preventDefault(); finish(false); }
      };
      inp.onblur = () => finish(true);
    });

    // Blur any previously focused input/button when interacting with the file list so keyboard hotkeys
    // (Ctrl+C/X/V, Delete, F2, Space, Enter, Arrows) never stay trapped in #searchInput or a toolbar button.
    const blurFocusedControl = () => {
      const ae = document.activeElement;
      if (ae && ae !== document.body && typeof ae.blur === 'function') {
        ae.blur();
      }
    };

    // File Entries + Internal Pointer Drag & Drop (spring-loaded 3s dwell + edge auto-scroll + cloud move + blur/Esc cleanup!)
    let suppressNextClick = false;
    vp.querySelectorAll('[data-entry-path]').forEach(el => {
      const p = el.dataset.entryPath;
      const entry = entries.find(x => x.path === p);
      el.onmousedown = e => {
        if (e.button !== 0 || e.target.closest('input') || state.renamingPath) return;
        blurFocusedControl();
        if (isInTrash()) return;
        e.preventDefault();
        const sx = e.clientX, sy = e.clientY;
        const dragOriginPath = currentPath();
        const dragPaths = state.selected.has(p) ? [...state.selected] : [p];
        const dragEntries = entries.filter(x => dragPaths.includes(x.path));
        const dragFromGDrive = dragPaths.some(isGDrivePath);
        const localDragPaths = !dragFromGDrive ? dragPaths.filter(dp => dp && !dp.startsWith('__')) : [];
        let dragging = false;
        let externalArmed = false;
        let nativeDragStarted = false;
        let lastTargetEl = null;
        let lastClientX = sx;
        let lastClientY = sy;
        let lastIsCopy = Boolean(e.ctrlKey || e.metaKey);
        const ghost = document.getElementById('dragGhost');

        const clearHighlight = () => {
          if (lastTargetEl) {
            lastTargetEl.classList.remove('drop-target', 'drop-target-danger', 'drop-target-viewport');
            lastTargetEl = null;
          }
        };

        const cleanupDrag = (disarmExternal = true) => {
          window.removeEventListener('mousemove', onMove);
          window.removeEventListener('mouseup', onUp);
          window.removeEventListener('blur', onCancel);
          window.removeEventListener('keydown', onDragKey);
          window.removeEventListener('keyup', onDragKey);
          document.removeEventListener('mouseleave', onDocLeave);
          window.__rikaOnNativeDragStart = null;
          refreshActiveDragVisuals = null;
          springDnd?.endSession();
          clearHighlight();
          if (ghost) ghost.classList.remove('show', 'danger', 'spring-dwelling');
          if (disarmExternal && externalArmed) {
            externalArmed = false;
            rika('drag_disarm_external').catch(() => {});
          }
        };

        const handleNativeTakeover = () => {
          nativeDragStarted = true;
          externalArmed = false;
          cleanupDrag(false);
          dragging = false;
          suppressNextClick = true;
        };

        const startNativeOsDrag = () => {
          if (nativeDragStarted || !localDragPaths.length) return;
          handleNativeTakeover();
          rika('start_native_drag', { paths: localDragPaths }).catch(() => {
            setTimeout(() => { suppressNextClick = false; }, 60);
          });
        };

        window.__rikaOnNativeDragStart = () => {
          handleNativeTakeover();
        };
        window.__rikaOnNativeDragEnd = (res) => {
          setTimeout(() => { suppressNextClick = false; }, 60);
          if (res && res.dropped && res.effect === 'move') {
            state.selected.clear();
            refreshCurrentDir(true);
          }
        };

        const onCancel = () => {
          cleanupDrag(true);
          dragging = false;
          setTimeout(() => { suppressNextClick = false; }, 40);
        };

        const onDragKey = (ke) => {
          if (ke.type === 'keydown' && ke.key === 'Escape') {
            ke.preventDefault();
            onCancel();
            return;
          }
          if (!dragging || nativeDragStarted) return;
          const nextCopy = Boolean(ke.ctrlKey || ke.metaKey);
          if (nextCopy !== lastIsCopy) {
            lastIsCopy = nextCopy;
            refreshDragVisuals(lastClientX, lastClientY, lastIsCopy);
          }
        };

        const onDocLeave = (le) => {
          if (!dragging || nativeDragStarted) return;
          if ((le.buttons & 1) === 1 && localDragPaths.length) {
            startNativeOsDrag();
          }
        };

        const resolveDropTarget = (x, y) => {
          if (springDnd) {
            return springDnd.resolveDropTarget(x, y);
          }
          const hit = document.elementFromPoint(x, y);
          if (!hit) return null;
          const curNow = currentPath();
          const liveEntries = getVisibleEntries();
          const entryEl = hit.closest('[data-entry-path]');
          if (entryEl) {
            const tp = entryEl.dataset.entryPath;
            const te = liveEntries.find(q => q.path === tp);
            if (te && te.is_dir && !dragPaths.some(dp => pathEq(dp, tp))) {
              return { el: entryEl, kind: 'folder', path: tp, label: te.name };
            }
          }
          const gotoEl = hit.closest('[data-goto]');
          if (gotoEl && gotoEl.dataset.goto !== '__PC__' && gotoEl.dataset.goto !== '__SETTINGS__') {
            const gp = gotoEl.dataset.goto;
            if (gp === '__TRASH__') {
              if (!dragFromGDrive && !isInTrash()) {
                return { el: gotoEl, kind: 'trash', path: '__TRASH__', label: 'Корзину' };
              }
            } else if (isTagPath(gp)) {
              if (!dragFromGDrive && !isInTrash()) {
                return { el: gotoEl, kind: 'tag', path: gp, tagId: tagIdOf(gp), label: baseNameOf(gp) };
              }
            } else if (!dragPaths.some(dp => pathEq(dp, gp)) && !pathEq(gp, curNow)) {
              return { el: gotoEl, kind: 'folder', path: gp, label: baseNameOf(gp) };
            }
          }
          const favZone = hit.closest('#favGridDrop');
          if (favZone && dragEntries.some(x => x.is_dir && !isGDrivePath(x.path) && !isTrashPath(x.path))) {
            return { el: favZone, kind: 'pin', label: 'Избранное' };
          }
          const crumbEl = hit.closest('[data-crumb-path]');
          if (crumbEl && crumbEl.dataset.crumbPath !== '__PC__' && crumbEl.dataset.crumbPath !== '__SETTINGS__' && !pathEq(crumbEl.dataset.crumbPath, curNow)) {
            return { el: crumbEl, kind: 'folder', path: crumbEl.dataset.crumbPath, label: baseNameOf(crumbEl.dataset.crumbPath) };
          }
          const shelfEl = hit.closest('#shelfDrop');
          if (shelfEl && !dragFromGDrive) {
            return { el: shelfEl, kind: 'shelf', label: 'Полку' };
          }
          const rpEl = hit.closest('#rightPane');
          if (rpEl && state.config.right_mode === 'dual' && state.dualPath !== '__PC__' && !pathEq(state.dualPath, curNow)) {
            return { el: rpEl, kind: 'dual', path: state.dualPath, label: baseNameOf(state.dualPath) };
          }
          return null;
        };

        const refreshDragVisuals = (x, y, isCopy) => {
          if (!dragging || nativeDragStarted || !ghost) return;
          clearHighlight();
          const tgt = resolveDropTarget(x, y);
          const springSnap = springDnd ? springDnd.getSnapshot() : null;
          if (tgt) {
            const cls = tgt.kind === 'trash'
              ? 'drop-target-danger'
              : (tgt.kind === 'viewport' ? 'drop-target-viewport' : 'drop-target');
            tgt.el.classList.add(cls);
            lastTargetEl = tgt.el;
          }
          const cntLabel = dragPaths.length === 1 ? baseNameOf(dragPaths[0]) : `${dragPaths.length} эл.`;
          const isTrashDrop = tgt?.kind === 'trash';
          ghost.classList.toggle('danger', isTrashDrop);
          if (isTrashDrop) {
            ghost.innerHTML = `${ICONS.trash}<span class="drag-ghost-body"><span>Удалить в Корзину: ${escapeHtml(cntLabel)}</span></span>`;
          } else if (!tgt && springSnap?.springTarget?.ghostLabel) {
            const sp = springSnap.springTarget;
            const spIcon = sp.kind === 'back' ? ICONS.back
              : (sp.kind === 'forward' ? ICONS.forward
                : ((sp.kind === 'up' || sp.kind === 'dual-up') ? ICONS.up : ICONS.moveFolder));
            ghost.innerHTML = `${spIcon}<span class="drag-ghost-body"><span>${escapeHtml(sp.ghostLabel)}</span></span>`;
          } else {
            let actionTxt = isCopy ? 'Копировать' : 'Переместить';
            let ghostIcon = ICONS.moveFolder;
            if (tgt?.kind === 'pin') { actionTxt = 'Закрепить в Избранном:'; ghostIcon = ICONS.pinFill; }
            else if (tgt?.kind === 'tag') { actionTxt = 'Назначить тег:'; ghostIcon = ICONS.tag; }
            else if (tgt?.kind === 'shelf') actionTxt = 'На полку:';
            else if (tgt && dragFromGDrive && isGDrivePath(tgt.path)) actionTxt = 'Переместить в Google Диске:';
            else if (tgt && !dragFromGDrive && isGDrivePath(tgt.path)) actionTxt = 'Загрузить в Google Диск:';
            else if (tgt && dragFromGDrive && !isGDrivePath(tgt.path)) actionTxt = 'Скачать в папку:';
            ghost.innerHTML = `${ghostIcon}<span class="drag-ghost-body"><span>${actionTxt} ${escapeHtml(cntLabel)}${tgt ? ' → ' + escapeHtml(tgt.label) : ''}</span></span>`;
          }
          ghost.classList.add('show');
          if (springDnd) {
            springDnd.syncGhost(ghost);
            springDnd.positionGhost(ghost, x, y);
          } else {
            ghost.style.left = (x + 14) + 'px';
            ghost.style.top  = (y + 14) + 'px';
          }
        };

        const onMove = mv => {
          const dist = Math.hypot(mv.clientX - sx, mv.clientY - sy);
          if (!dragging && dist < 8) return;
          const justStarted = !dragging;
          dragging = true;
          suppressNextClick = true;
          lastClientX = mv.clientX;
          lastClientY = mv.clientY;
          lastIsCopy = Boolean(mv.ctrlKey || mv.metaKey);

          if (justStarted) {
            refreshActiveDragVisuals = () => refreshDragVisuals(lastClientX, lastClientY, lastIsCopy);
            springDnd?.startSession({
              dragPaths,
              dragEntries,
              originPath: dragOriginPath,
              fromGDrive: dragFromGDrive
            });
          }

          // Arm Win32 WindowFromPoint watcher ONCE so dragging onto ANY overlapping window
          // (like Telegram floating over Rika) or Windows Taskbar hands off to SHDoDragDrop in <=16ms!
          if (!externalArmed && !nativeDragStarted && localDragPaths.length) {
            externalArmed = true;
            rika('drag_arm_external', { paths: localDragPaths }).catch(() => {});
          }

          // Edge fallback in case cursor jumps straight past outer border.
          // Soften top edge near #winTitlebar so hovering `.win-tab` never prematurely hands off to OLE!
          const edge = 4;
          const topEdge = mv.target?.closest?.('#winTitlebar') ? 1 : edge;
          if (
            !nativeDragStarted &&
            localDragPaths.length &&
            (mv.buttons & 1) === 1 &&
            (mv.clientX <= edge || mv.clientY <= topEdge || mv.clientX >= window.innerWidth - edge || mv.clientY >= window.innerHeight - edge)
          ) {
            startNativeOsDrag();
            return;
          }

          springDnd?.updatePointer(mv.clientX, mv.clientY);
          refreshDragVisuals(mv.clientX, mv.clientY, lastIsCopy);
        };

        const onUp = async up => {
          const wasDragging = dragging;
          // Resolve drop target BEFORE cleanupDrag() clears springDnd session!
          const tgt = wasDragging ? resolveDropTarget(up.clientX, up.clientY) : null;
          cleanupDrag();
          dragging = false;
          if (!wasDragging) return;
          setTimeout(() => { suppressNextClick = false; }, 50);

          if (!tgt) return;

          if (tgt.kind === 'pin') {
            let added = 0;
            for (const de of dragEntries) {
              if (de.is_dir && !isGDrivePath(de.path) && !isTrashPath(de.path) && !isPinned(de.path)) {
                state.config.pinned_paths.push(normPath(de.path));
                added++;
              }
            }
            if (added) { persistConfig(); render(); showToast(`Закреплено в Избранном: ${added}`); }
            return;
          }
          if (tgt.kind === 'trash') {
            await doDelete(dragPaths, { permanent: Boolean(up.shiftKey) });
            return;
          }
          if (tgt.kind === 'tag' && tgt.tagId) {
            try {
              const res = await rika('tags_set_items', { paths: dragPaths, tag_id: tgt.tagId, assign: true });
              if (res?.state) state.tagsState = res.state;
              const tag = getTagById(tgt.tagId);
              showToast(`Тег «${tag?.name || tgt.label}» назначен (${dragPaths.length})`);
              render();
            } catch (err) { showToast(err.message); }
            return;
          }
          if (tgt.kind === 'shelf') {
            addToShelf(dragEntries);
            return;
          }
          // Cloud-to-cloud move inside Google Drive via gdrive_move!
          if (dragFromGDrive && isGDrivePath(tgt.path)) {
            const targetId = gdriveFolderIdOf(tgt.path);
            let moved = 0;
            showToast(`Перемещаем в «${tgt.label}»…`);
            try {
              for (const dp of dragPaths) {
                const fid = gdriveFolderIdOf(dp);
                if (fid === targetId) continue;
                await rika('gdrive_move', { file_id: fid, target_folder_id: targetId });
                moved++;
              }
              if (moved > 0) {
                state.selected.clear();
                showToast(`Перемещено в «${tgt.label}»: ${moved}`);
                await refreshCurrentDir(true);
              }
            } catch (err) { showToast(err.message); }
            return;
          }
          // Upload local files to Google Drive cloud
          if (isGDrivePath(tgt.path) && !dragFromGDrive) {
            const fid = gdriveFolderIdOf(tgt.path);
            showToast(`Загружаем в Google Диск (${dragPaths.length})…`);
            try {
              const res = await rika('gdrive_upload', { paths: dragPaths, folder_id: fid });
              showToast(`Загружено на Google Диск: ${res.count}`);
              if (tgt.kind === 'viewport' || pathEq(tgt.path, currentPath())) {
                await refreshCurrentDir(true);
              }
            } catch (err) { showToast(err.message); }
            return;
          }
          // Download Google Drive cloud files to local folder
          if (dragFromGDrive && !isGDrivePath(tgt.path)) {
            const filesOnly = dragEntries.filter(x => !x.is_dir);
            if (!filesOnly.length) { showToast('Выберите файлы для скачивания с Google Диска'); return; }
            for (const f of filesOnly) {
              await downloadGDriveEntry(f, tgt.path);
            }
            if (tgt.kind === 'viewport' || pathEq(tgt.path, currentPath())) {
              await refreshCurrentDir(true);
            }
            if (tgt.kind === 'dual') await loadDualDir(state.dualPath);
            return;
          }
          // Standard local move / copy (Ctrl = copy; supports conflict prompt & spring-opened viewport!)
          if (!dragFromGDrive && !isGDrivePath(tgt.path) && !isTagPath(tgt.path)) {
            const isCopy = up.ctrlKey || up.metaKey;
            try {
              const res = await performCopyOrMoveWithConflicts({
                sources: dragPaths,
                targetDir: tgt.path,
                isMove: !isCopy
              });
              if (!res) return;
              showToast(formatTransferToast(!isCopy, (res.created || []).length, res.skipped || 0, tgt.label));
              if (!isCopy) state.selected.clear();
              if (!isCopy || tgt.kind === 'viewport' || pathEq(tgt.path, currentPath())) {
                await refreshCurrentDir(true);
              }
              if (tgt.kind === 'dual' || (state.config.right_mode === 'dual' && pathEq(tgt.path, state.dualPath))) {
                await loadDualDir(state.dualPath);
              }
            } catch (err) { showToast(err.message); }
          }
        };

        window.addEventListener('mousemove', onMove);
        window.addEventListener('mouseup', onUp);
        window.addEventListener('blur', onCancel);
        window.addEventListener('keydown', onDragKey);
        window.addEventListener('keyup', onDragKey);
        document.addEventListener('mouseleave', onDocLeave);
      };

      el.onclick = e => {
        if (suppressNextClick || springDnd?.shouldSuppressClick()) return;
        e.stopPropagation();
        resetTypeAhead();
        hideContextMenu();
        if (state.config.single_click_open && !e.ctrlKey && !e.shiftKey && !e.metaKey) {
          openEntry(entry);
          return;
        }
        if (e.ctrlKey || e.metaKey) {
          state.selected.has(p) ? state.selected.delete(p) : state.selected.add(p);
          state.lastSelectedPath = p;
          state.selectionAnchorPath = p;
        } else if (e.shiftKey && (state.selectionAnchorPath || state.lastSelectedPath)) {
          const anchor = state.selectionAnchorPath || state.lastSelectedPath;
          const i1 = entries.findIndex(x => x.path === anchor);
          const i2 = entries.findIndex(x => x.path === p);
          if (i1 >= 0 && i2 >= 0) {
            const [lo, hi] = i1 < i2 ? [i1, i2] : [i2, i1];
            state.selected = new Set(entries.slice(lo, hi + 1).map(x => x.path));
            state.lastSelectedPath = p;
          }
        } else {
          state.selected = new Set([p]);
          state.lastSelectedPath = p;
          state.selectionAnchorPath = p;
        }
        syncSelectionDomOnly();
        loadPreviewForSelection();
      };
      el.ondblclick = e => { e.stopPropagation(); openEntry(entry); };
      el.oncontextmenu = e => {
        e.preventDefault(); e.stopPropagation();
        if (!state.selected.has(p)) {
          state.selected = new Set([p]);
          state.lastSelectedPath = p;
          updateFileListOnly();
          loadPreviewForSelection();
        }
        showContextMenu(e.clientX, e.clientY, entry);
      };
    });

    // Empty viewport context menu & content-space marquee selection with 60fps edge auto-scroll!
    vp.oncontextmenu = e => {
      if (e.target.closest('[data-entry-path]') || e.target.closest('[data-drive-open]')) return;
      e.preventDefault();
      showContextMenu(e.clientX, e.clientY, null);
    };
    vp.onmousedown = e => {
      if (e.button !== 0 || e.target.closest('[data-entry-path]') || e.target.closest('[data-drive-open]') || e.target.closest('button') || e.target.closest('input')) return;
      resetTypeAhead();
      blurFocusedControl();
      hideContextMenu();
      const sx = e.clientX, sy = e.clientY;
      let curX = sx, curY = sy;
      const rect = document.getElementById('marqueeRect');
      const rectScale = getRectScaleFactor();
      const scaleBox = (raw) => rectScale === 1
        ? { left: raw.left, right: raw.right, top: raw.top, bottom: raw.bottom }
        : { left: raw.left * rectScale, right: raw.right * rectScale, top: raw.top * rectScale, bottom: raw.bottom * rectScale };

      const vpRect = scaleBox(vp.getBoundingClientRect());
      const scrollScale = vp.clientHeight > 0 ? (vpRect.bottom - vpRect.top) / vp.clientHeight : 1;

      // Anchor in content space (moves WITH scrollTop/scrollLeft so off-screen items stay selected!)
      const startContentX = (sx - vpRect.left) + vp.scrollLeft * scrollScale;
      const startContentY = (sy - vpRect.top)  + vp.scrollTop  * scrollScale;

      // Snapshot all item hitboxes ONCE in content space (120fps zero-reflow hit testing!)
      const itemBoxes = [...vp.querySelectorAll('[data-entry-path]')].map(ie => {
        const b = scaleBox(ie.getBoundingClientRect());
        return {
          el: ie,
          path: ie.dataset.entryPath,
          left:   (b.left   - vpRect.left) + vp.scrollLeft * scrollScale,
          right:  (b.right  - vpRect.left) + vp.scrollLeft * scrollScale,
          top:    (b.top    - vpRect.top)  + vp.scrollTop  * scrollScale,
          bottom: (b.bottom - vpRect.top)  + vp.scrollTop  * scrollScale
        };
      });

      const additive = e.ctrlKey || e.metaKey || e.shiftKey;
      const toggleExisting = e.ctrlKey || e.metaKey;
      const baseSelected = additive ? new Set(state.selected) : null;
      const hadSelection = state.selected.size > 0;

      let dragged = false;
      let rafId = 0;
      let lastSelCount = state.selected.size;

      const updateMarquee = () => {
        if (!dragged) return;
        const curContentX = (curX - vpRect.left) + vp.scrollLeft * scrollScale;
        const curContentY = (curY - vpRect.top)  + vp.scrollTop  * scrollScale;

        const cLeft   = Math.min(startContentX, curContentX);
        const cRight  = Math.max(startContentX, curContentX);
        const cTop    = Math.min(startContentY, curContentY);
        const cBottom = Math.max(startContentY, curContentY);

        // Clip visible marquee overlay neatly to #fileViewport bounds
        const visLeft   = Math.max(vpRect.left,   Math.min(vpRect.right,  vpRect.left + cLeft   - vp.scrollLeft * scrollScale));
        const visRight  = Math.max(vpRect.left,   Math.min(vpRect.right,  vpRect.left + cRight  - vp.scrollLeft * scrollScale));
        const visTop    = Math.max(vpRect.top,    Math.min(vpRect.bottom, vpRect.top  + cTop    - vp.scrollTop  * scrollScale));
        const visBottom = Math.max(vpRect.top,    Math.min(vpRect.bottom, vpRect.top  + cBottom - vp.scrollTop  * scrollScale));

        rect.style.display = 'block';
        rect.style.left   = visLeft + 'px';
        rect.style.top    = visTop + 'px';
        rect.style.width  = Math.max(0, visRight - visLeft) + 'px';
        rect.style.height = Math.max(0, visBottom - visTop) + 'px';

        const ns = baseSelected ? new Set(baseSelected) : new Set();
        for (let i = 0; i < itemBoxes.length; i++) {
          const b = itemBoxes[i];
          const hit = !(b.right < cLeft || b.left > cRight || b.bottom < cTop || b.top > cBottom);
          if (hit) {
            if (toggleExisting && baseSelected && baseSelected.has(b.path)) ns.delete(b.path);
            else ns.add(b.path);
          }
          b.el.classList.toggle('selected', ns.has(b.path));
        }
        state.selected = ns;
        if (ns.size !== lastSelCount) {
          lastSelCount = ns.size;
          renderStatusbar();
        }
      };

      const EDGE_ZONE = 56;
      const autoScrollStep = () => {
        rafId = 0;
        if (!dragged) return;
        let vy = 0;
        if (curY < vpRect.top + EDGE_ZONE) {
          const t = Math.min(2.0, (vpRect.top + EDGE_ZONE - curY) / EDGE_ZONE);
          vy = -(4 + t * t * 14);
        } else if (curY > vpRect.bottom - EDGE_ZONE) {
          const t = Math.min(2.0, (curY - (vpRect.bottom - EDGE_ZONE)) / EDGE_ZONE);
          vy = 4 + t * t * 14;
        }
        if (vy !== 0) {
          const prev = vp.scrollTop;
          vp.scrollTop += vy;
          if (vp.scrollTop !== prev) {
            updateMarquee();
          }
          rafId = requestAnimationFrame(autoScrollStep);
        }
      };

      const ensureAutoScroll = () => {
        if (!dragged || rafId) return;
        if (curY < vpRect.top + EDGE_ZONE || curY > vpRect.bottom - EDGE_ZONE) {
          rafId = requestAnimationFrame(autoScrollStep);
        }
      };

      const onMove = mv => {
        curX = mv.clientX;
        curY = mv.clientY;
        const dx = curX - sx, dy = curY - sy;
        if (!dragged && Math.hypot(dx, dy) < 6) return;
        dragged = true;
        updateMarquee();
        ensureAutoScroll();
      };

      const onScroll = () => {
        if (dragged) updateMarquee();
      };

      const onUp = () => {
        if (rafId) { cancelAnimationFrame(rafId); rafId = 0; }
        window.removeEventListener('mousemove', onMove);
        window.removeEventListener('mouseup', onUp);
        window.removeEventListener('blur', onUp);
        vp.removeEventListener('scroll', onScroll);
        rect.style.display = 'none';
        if (!dragged) {
          if (additive || (!hadSelection && state.selected.size === 0)) {
            return;
          }
          state.selected.clear();
          state.lastSelectedPath = null;
        }
        updateFileListOnly();
        loadPreviewForSelection();
      };

      window.addEventListener('mousemove', onMove);
      window.addEventListener('mouseup', onUp);
      window.addEventListener('blur', onUp);
      vp.addEventListener('scroll', onScroll, { passive: true });
    };
  }

  let suppressFavClickUntil = 0;

  function bindFavoritesReorder() {
    const favDrop = document.getElementById('favGridDrop');
    if (!favDrop) return;
    const isGrid = favDrop.dataset.favMode === 'modern';
    const items = [...favDrop.querySelectorAll('[data-fav-idx]')];
    if (items.length < 2) return;

    items.forEach(itemEl => {
      itemEl.onmousedown = e => {
        if (e.button !== 0 || e.target.closest('[data-unpin-idx]')) return;
        const fromIdx = Number(itemEl.dataset.favIdx);
        if (!Number.isInteger(fromIdx) || fromIdx < 0) return;

        const sx = e.clientX, sy = e.clientY;
        const ghost = document.getElementById('dragGhost');
        const label = itemEl.dataset.favLabel || baseNameOf(itemEl.dataset.goto || '');
        const rectScale = getRectScaleFactor();
        const scaleBox = (raw) => rectScale === 1
          ? { left: raw.left, right: raw.right, top: raw.top, bottom: raw.bottom }
          : { left: raw.left * rectScale, right: raw.right * rectScale, top: raw.top * rectScale, bottom: raw.bottom * rectScale };

        let dragging = false;
        let currentDrop = null; // { el, place: 'before' | 'after', rawInsertIdx }

        const clearDropMarks = () => {
          if (currentDrop && currentDrop.el) {
            currentDrop.el.classList.remove('fav-drop-before', 'fav-drop-after');
          }
          currentDrop = null;
        };

        const cleanup = () => {
          window.removeEventListener('mousemove', onMove);
          window.removeEventListener('mouseup', onUp);
          window.removeEventListener('blur', onCancel);
          window.removeEventListener('keydown', onKey);
          clearDropMarks();
          itemEl.classList.remove('fav-dragging');
          document.body.classList.remove('fav-reordering');
          if (ghost) ghost.classList.remove('show');
        };

        const onCancel = () => {
          if (dragging) suppressFavClickUntil = performance.now() + 180;
          cleanup();
          dragging = false;
        };

        const onKey = ke => {
          if (ke.key === 'Escape') {
            ke.preventDefault();
            onCancel();
          }
        };

        const computeDropSlot = (cx, cy) => {
          const contBox = scaleBox(favDrop.getBoundingClientRect());
          const pad = 28;
          if (cx < contBox.left - pad || cx > contBox.right + pad || cy < contBox.top - pad || cy > contBox.bottom + pad) {
            return null;
          }

          const boxes = items.map(el => ({
            el,
            idx: Number(el.dataset.favIdx),
            box: scaleBox(el.getBoundingClientRect())
          }));

          let best = null;
          if (isGrid) {
            // Direct hit first, then nearest tile center inside the favorites grid
            best = boxes.find(b => cx >= b.box.left && cx <= b.box.right && cy >= b.box.top && cy <= b.box.bottom);
            if (!best) {
              let bestDist = Infinity;
              for (const b of boxes) {
                const mx = (b.box.left + b.box.right) * 0.5;
                const my = (b.box.top + b.box.bottom) * 0.5;
                const d = Math.hypot(cx - mx, cy - my);
                if (d < bestDist) { bestDist = d; best = b; }
              }
            }
            if (!best) return null;
            const midX = (best.box.left + best.box.right) * 0.5;
            const place = cx < midX ? 'before' : 'after';
            const rawInsertIdx = place === 'before' ? best.idx : best.idx + 1;
            if (rawInsertIdx === fromIdx || rawInsertIdx === fromIdx + 1) return null;
            return { el: best.el, place, rawInsertIdx };
          } else {
            // Classic vertical list: find row directly under cursor or nearest vertically
            best = boxes.find(b => cy >= b.box.top && cy <= b.box.bottom);
            if (!best) {
              let bestDy = Infinity;
              for (const b of boxes) {
                const my = (b.box.top + b.box.bottom) * 0.5;
                const dy = Math.abs(cy - my);
                if (dy < bestDy) { bestDy = dy; best = b; }
              }
            }
            if (!best) return null;
            const midY = (best.box.top + best.box.bottom) * 0.5;
            const place = cy < midY ? 'before' : 'after';
            const rawInsertIdx = place === 'before' ? best.idx : best.idx + 1;
            if (rawInsertIdx === fromIdx || rawInsertIdx === fromIdx + 1) return null;
            return { el: best.el, place, rawInsertIdx };
          }
        };

        const onMove = mv => {
          if (!dragging && Math.hypot(mv.clientX - sx, mv.clientY - sy) < 6) return;
          if (!dragging) {
            dragging = true;
            itemEl.classList.add('fav-dragging');
            document.body.classList.add('fav-reordering');
            if (ghost) {
              ghost.innerHTML = `${ICONS.pinFill} <span>${escapeHtml(label)}</span>`;
              ghost.classList.add('show');
            }
          }
          if (ghost) {
            ghost.style.left = (mv.clientX + 14) + 'px';
            ghost.style.top = (mv.clientY + 14) + 'px';
          }
          const nextDrop = computeDropSlot(mv.clientX, mv.clientY);
          if (
            currentDrop?.el !== nextDrop?.el ||
            currentDrop?.place !== nextDrop?.place
          ) {
            clearDropMarks();
            if (nextDrop) {
              nextDrop.el.classList.add(nextDrop.place === 'before' ? 'fav-drop-before' : 'fav-drop-after');
              currentDrop = nextDrop;
            }
          }
        };

        const onUp = () => {
          const drop = currentDrop;
          const wasDragging = dragging;
          cleanup();
          dragging = false;
          if (!wasDragging) return;
          suppressFavClickUntil = performance.now() + 180;
          if (!drop) return;

          const working = state.config.pinned_paths.length
            ? [...state.config.pinned_paths]
            : state.systemFolders.slice(0, 4).map(s => normPath(s.path));
          if (fromIdx < 0 || fromIdx >= working.length) return;

          const [moved] = working.splice(fromIdx, 1);
          let dstIdx = drop.rawInsertIdx;
          if (fromIdx < dstIdx) dstIdx -= 1;
          dstIdx = Math.max(0, Math.min(working.length, dstIdx));
          if (dstIdx === fromIdx) return;

          working.splice(dstIdx, 0, moved);
          state.config.pinned_paths = working;
          persistConfig();
          render();
        };

        window.addEventListener('mousemove', onMove);
        window.addEventListener('mouseup', onUp);
        window.addEventListener('blur', onCancel);
        window.addEventListener('keydown', onKey);
      };
    });
  }

  function bindEvents() {
    const app = document.getElementById('rikaApp');
    bindSidebarResizer();
    bindFavoritesReorder();

    // Tabs
    app.querySelectorAll('.win-tab').forEach(b => {
      b.onclick = e => {
        if (springDnd?.shouldSuppressClick()) return;
        const cid = e.target.closest('[data-close-tab]')?.dataset.closeTab;
        if (cid) { closeTab(cid); return; }
        if (state.activeTabId !== b.dataset.tabId) {
          saveTabScroll(activeTab());
          resetTypeAhead();
          state.activeTabId = b.dataset.tabId;
          state.selected.clear();
          const switchedTab = activeTab();
          refreshCurrentDir(false).then(() => {
            if (switchedTab) restoreTabScroll(switchedTab, switchedTab.path);
          });
        }
      };
    });
    const addTab = document.getElementById('addTabBtn');
    if (addTab) addTab.onclick = () => openInNewTab();

    const exitSet = document.getElementById('exitSettingsBtn');
    if (exitSet) exitSet.onclick = exitSettingsToFiles;

    // Titlebar & Sidebar actions (dock actions bound in bindDockActionEvents)
    app.querySelectorAll('[data-act]').forEach(el => {
      if (el.closest('#rightPane') || el.closest('#floatingDockSlot')) return;
      el.onclick = async e => {
        if (springDnd?.shouldSuppressClick()) return;
        e.stopPropagation();
        const a = el.dataset.act;
        if (a === 'back') { if (isInSettings()) exitSettingsToFiles(); else goBack(); }
        else if (a === 'forward') goForward();
        else if (a === 'up') goUp();
        else if (a === 'refresh') refreshCurrentDir(false, { forceRefresh: true });
        else if (a === 'toggle-sidebar') {
          if (isInSettings()) return;
          state.config.sidebar_collapsed = !state.config.sidebar_collapsed;
          persistConfig();
          render();
        }
        else if (a === 'pin-cur') togglePin(currentPath());
        else if (a === 'clear-shelf') { state.shelf = []; render(); }
        else if (a === 'shelf-copy' || a === 'shelf-move') {
          const dst = currentPath();
          if (dst === '__PC__' || dst === '__SETTINGS__' || isGDrivePath(dst) || isTagPath(dst)) {
            showToast('Откройте локальную папку для переноса с полки');
            return;
          }
          try {
            const isMove = a === 'shelf-move';
            const res = await performCopyOrMoveWithConflicts({
              sources: state.shelf.map(s => s.path),
              targetDir: dst,
              isMove
            });
            if (!res) return;
            state.shelf = [];
            showToast(formatTransferToast(isMove, (res.created || []).length, res.skipped || 0, null));
            await refreshCurrentDir(true);
          } catch (err) { showToast(err.message); }
        }
      };
    });

    // Breadcrumbs & inline path editor
    app.querySelectorAll('[data-crumb-path]').forEach(el => {
      el.onclick = e => {
        if (springDnd?.shouldSuppressClick()) return;
        e.stopPropagation();
        if (el.dataset.crumbPath === '__SETTINGS__') { state.settingsSearch = ''; render(); }
        else navigateTo(el.dataset.crumbPath);
      };
      if (isDriveRootPath(el.dataset.crumbPath)) {
        el.oncontextmenu = e => {
          e.preventDefault();
          e.stopPropagation();
          showDriveContextMenu(el.dataset.crumbPath, e.clientX, e.clientY);
        };
      }
    });
    const bw = document.getElementById('breadcrumbsWrap');
    if (bw && !state.editingPath && !isInSettings()) {
      bw.onclick = e => {
        if (e.target.closest('button')) return;
        state.editingPath = true;
        renderTopRibbon();
        bindEvents();
        const pi = document.getElementById('pathEditInput');
        if (pi) { pi.focus(); pi.select(); }
      };
    }
    const pi = document.getElementById('pathEditInput');
    if (pi) {
      pi.onkeydown = async e => {
        e.stopPropagation();
        if (e.key === 'Enter') {
          const v = pi.value.trim();
          state.editingPath = false;
          if (!v) { render(); return; }
          const isExplicitCmd = v.startsWith('>');
          const matchedCmd = matchQuickCommandHint(v);
          const looksLikePath = /^[A-Za-z]:/.test(v) || v.startsWith('\\\\') || v.startsWith('/');
          if ((isExplicitCmd || matchedCmd || !looksLikePath) && await tryRunQuickCommand(v, 'path', Boolean(matchedCmd))) {
            renderTopRibbon();
            bindEvents();
            return;
          }
          if (isExplicitCmd) {
            renderTopRibbon();
            bindEvents();
            return;
          }
          navigateTo(v);
        } else if (e.key === 'Escape') {
          state.editingPath = false;
          renderTopRibbon();
          bindEvents();
        }
      };
      pi.onblur = () => { state.editingPath = false; renderTopRibbon(); bindEvents(); };
    }

    // Unified Collapsible -> Expanding Top Search in Row 1 (NEVER tears down input or sidebar!)
    const sbox = document.getElementById('topSearchMorph');
    const si = document.getElementById('rikaSearchInput');
    const sclear = document.getElementById('searchClearBtn');
    if (sbox) {
      sbox.onclick = e => {
        if (e.target.closest('button')) return;
        if (!sbox.classList.contains('open')) {
          e.stopPropagation();
          openTopSearch(false);
        } else if (si && e.target !== si) {
          si.focus();
        }
      };
    }
    if (si) {
      si.oninput = e => {
        const val = e.target.value;
        state.searchOpen = true;
        if (sclear) sclear.title = val ? 'Очистить поиск (Esc)' : 'Свернуть поиск (Esc)';
        if (isInSettings()) {
          state.settingsSearch = val;
          const stBody = document.getElementById('settingsMainBody');
          if (stBody) {
            stBody.innerHTML = renderSettingsMainHtml();
            bindSettingsEvents();
          }
          document.querySelectorAll('.st-nav-item').forEach(btn => {
            btn.classList.toggle('active', !val.trim() && btn.dataset.stSec === state.settingsSection);
          });
          return;
        }
        state.search = val;
        if (!val.trim() || val.trim().startsWith('>')) {
          clearTimeout(subSearchTimer);
          state.subSearchResults = null;
          state.subSearchLoading = false;
          updateFileListOnly();
          return;
        }
        if (state.config.search_live) {
          if (state.config.search_subfolders || isInGDrive() || currentPath() === '__PC__') {
            triggerRecursiveOrCloudSearch();
          } else {
            updateFileListOnly();
          }
        }
      };
      si.onkeydown = async e => {
        if (e.key === 'Enter') {
          const raw = si.value.trim();
          const low = raw.toLowerCase();
          if (['кабум', 'kaboom', 'рико', 'riko', 'rico'].includes(low)) {
            e.preventDefault();
            openRicoEasterEgg();
            return;
          }
          if (!isInSettings()) {
            e.preventDefault();
            const cur = currentPath();
            const isExplicitCmd = raw.startsWith('>');
            const qc = matchQuickCommandHint(raw);
            const isRegularLocalDir = cur !== '__PC__' && cur !== '__TRASH__' && !isGDrivePath(cur);
            const zeroFileMatches = Boolean(
              state.config.search_live &&
              qc &&
              isRegularLocalDir &&
              !state.subSearchLoading &&
              getVisibleEntries().length === 0
            );
            const forceQuickCmd = isExplicitCmd || e.ctrlKey || e.metaKey;
            if (forceQuickCmd || zeroFileMatches) {
              if (await tryRunQuickCommand(raw, 'search', Boolean(qc))) return;
            }
            if (isExplicitCmd) return;
            if (state.config.search_subfolders || isInGDrive() || cur === '__PC__') triggerRecursiveOrCloudSearch();
            else updateFileListOnly();
          }
        } else if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          collapseTopSearch(true);
        }
      };
    }
    const scase = document.getElementById('searchCasePill');
    if (scase) scase.onclick = e => {
      e.preventDefault(); e.stopPropagation();
      state.config.search_case_sensitive = false;
      persistConfig();
      renderTitlebar(); bindEvents();
      if (state.search.trim()) {
        if (state.config.search_subfolders || isInGDrive() || currentPath() === '__PC__') triggerRecursiveOrCloudSearch();
        else updateFileListOnly();
      }
      showToast('Учёт регистра при поиске выключен');
    };
    if (sclear) sclear.onclick = e => {
      e.preventDefault(); e.stopPropagation();
      if (hasActiveSearchQuery()) {
        if (si) si.value = '';
        sclear.title = 'Свернуть поиск (Esc)';
        if (isInSettings()) {
          state.settingsSearch = '';
          const stBody = document.getElementById('settingsMainBody');
          if (stBody) { stBody.innerHTML = renderSettingsMainHtml(); bindSettingsEvents(); }
          document.querySelectorAll('.st-nav-item').forEach(btn => {
            btn.classList.toggle('active', btn.dataset.stSec === state.settingsSection);
          });
        } else {
          clearTimeout(subSearchTimer);
          state.search = '';
          state.subSearchResults = null;
          state.subSearchLoading = false;
          updateFileListOnly();
        }
        si?.focus();
      } else {
        collapseTopSearch(false);
      }
    };
    const sscope = document.getElementById('searchScopeBtn');
    if (sscope) sscope.onclick = e => {
      e.preventDefault(); e.stopPropagation();
      if (isInSettings() || isInGDrive()) return;
      state.config.search_subfolders = !state.config.search_subfolders;
      persistConfig();
      showToast(state.config.search_subfolders ? 'Поиск: текущая папка + подпапки' : 'Поиск: только текущая папка');
      if (state.search.trim()) triggerRecursiveOrCloudSearch();
      render();
    };

    // View & Right mode
    app.querySelectorAll('[data-view]').forEach(el => {
      el.onclick = () => {
        state.activeViewMode = el.dataset.view;
        saveFolderViewPref();
        persistConfig();
        render();
      };
    });
    app.querySelectorAll('[data-rmode]').forEach(el => {
      if (el.closest('#rightPane')) return;
      el.onclick = () => {
        const m = el.dataset.rmode;
        state.config.right_mode = (state.config.right_mode === m) ? 'hidden' : m;
        persistConfig();
        if (state.config.right_mode === 'dual' && !state.dualListing) {
          loadDualDir(currentPath());
        } else {
          render();
          if (state.config.right_mode === 'preview') loadPreviewForSelection();
        }
      };
    });

    // Sort popover
    const sortBtn = document.getElementById('sortMenuBtn');
    if (sortBtn) sortBtn.onclick = e => { e.stopPropagation(); state.sortMenuOpen = !state.sortMenuOpen; renderTopRibbon(); bindEvents(); };
    const sortPop = document.getElementById('sortPopover');
    if (sortPop) sortPop.onclick = e => e.stopPropagation();

    app.querySelectorAll('[data-sort-pick]').forEach(el => {
      el.onclick = () => {
        const col = el.dataset.sortPick;
        if (state.activeSortBy === col) state.activeSortAsc = !state.activeSortAsc;
        else { state.activeSortBy = col; state.activeSortAsc = true; }
        saveFolderViewPref();
        persistConfig();
        render();
      };
    });
    app.querySelectorAll('[data-toggle-cfg]').forEach(el => {
      el.onclick = () => {
        const k = el.dataset.toggleCfg;
        state.config[k] = !state.config[k];
        persistConfig();
        render();
      };
    });

    // Sidebar controls
    bindSidebarFooterEvents();

    app.querySelectorAll('[data-sb-toggle-sec]').forEach(btn => {
      btn.onclick = () => {
        const key = btn.dataset.sbToggleSec;
        if (!key) return;
        const curVal = key === 'sidebar_tags_open'
          ? Boolean(state.config[key])
          : state.config[key] !== false;
        state.config[key] = !curVal;
        persistConfig();
        render();
      };
    });
    const newTagBtn = document.getElementById('openNewTagBtn');
    if (newTagBtn) newTagBtn.onclick = () => openTagEditorModal();
    const newTagEmpty = document.getElementById('openNewTagEmptyBtn');
    if (newTagEmpty) newTagEmpty.onclick = () => openTagEditorModal();

    const connBtn = document.getElementById('openConnectModalBtn');
    if (connBtn) connBtn.onclick = () => openConnectModal('network');
    const connEmpty = document.getElementById('openConnectEmptyBtn');
    if (connEmpty) connEmpty.onclick = () => openConnectModal('network');

    app.querySelectorAll('[data-open-connect]').forEach(el => {
      if (el.closest('#fileViewport')) return;
      el.onclick = () => openConnectModal(el.dataset.openConnect || 'network');
    });

    // Sidebar navigation & unpin / disconnect / hide cloud (hidden_clouds single source of truth!)
    app.querySelectorAll('[data-goto]').forEach(el => {
      el.onclick = async e => {
        if (springDnd?.shouldSuppressClick()) return;
        if (el.hasAttribute('data-fav-idx') && performance.now() < suppressFavClickUntil) {
          e.preventDefault();
          e.stopPropagation();
          return;
        }
        const unpin = e.target.closest('[data-unpin-idx]');
        if (unpin) {
          e.stopPropagation();
          state.config.pinned_paths.splice(Number(unpin.dataset.unpinIdx), 1);
          persistConfig();
          showToast('Откреплено из избранного');
          render();
          return;
        }
        const dis = e.target.closest('[data-disconn-net]');
        if (dis) {
          e.stopPropagation();
          try {
            await rika('disconnect_network_drive', { letter: dis.dataset.disconnNet });
            showToast(`Диск ${dis.dataset.disconnNet} отключён`);
            await refreshNetworkAndCloud();
            render();
          } catch (err) { showToast(err.message); }
          return;
        }
        const rmSc = e.target.closest('[data-rm-net-sc]');
        if (rmSc) {
          e.stopPropagation();
          state.config.network_shortcuts.splice(Number(rmSc.dataset.rmNetSc), 1);
          persistConfig();
          render();
          return;
        }
        const hideC = e.target.closest('[data-hide-cloud]');
        if (hideC) {
          e.stopPropagation();
          toggleHiddenCloudId(hideC.dataset.hideCloud, hideC.dataset.cloudProv);
          showToast('Скрыто из боковой панели (вернуть можно в Настройки → Сеть и облако)');
          render();
          return;
        }
        navigateTo(el.dataset.goto);
      };
      if (el.dataset.goto === '__TRASH__') {
        el.oncontextmenu = e => {
          e.preventDefault();
          e.stopPropagation();
          showTrashSidebarContextMenu(e.clientX, e.clientY);
        };
      } else if (isTagPath(el.dataset.goto)) {
        el.oncontextmenu = e => {
          e.preventDefault();
          e.stopPropagation();
          const tag = getTagById(tagIdOf(el.dataset.goto));
          if (tag) showTagContextMenu(tag, e.clientX, e.clientY);
        };
      } else if (isDriveRootPath(el.dataset.goto)) {
        el.oncontextmenu = e => {
          e.preventDefault();
          e.stopPropagation();
          showDriveContextMenu(el.dataset.goto, e.clientX, e.clientY);
        };
      }
    });

    if (isInSettings()) {
      stopFolderSizes();
      bindSettingsEvents();
      return;
    }

    bindFileViewportEvents();
    bindDockActionEvents();
    bindRightPaneEvents();
  }

  function render() {
    applyThemeAndBackdrop();
    renderTitlebar();
    renderTopRibbon();
    renderWorkspace();
    renderStatusbar();
    bindEvents();
    springDnd?.onDomUpdated();
  }

  /* =====================================================================
     GLOBAL LISTENERS & SHORTCUTS
     ===================================================================== */
  document.getElementById('modalBackdrop').onclick = e => {
    if (e.target.id === 'modalBackdrop') closeModal();
  };
  document.addEventListener('click', e => {
    if (!e.target.closest('#ctxMenu')) hideContextMenu();
    if (state.sortMenuOpen && !e.target.closest('.sort-popover-wrap')) {
      state.sortMenuOpen = false;
      renderTopRibbon();
      bindEvents();
    }
    if (state.searchOpen && !e.target.closest('#topSearchMorph') && !hasActiveSearchQuery()) {
      collapseTopSearch(false);
    }
  });
  window.addEventListener('resize', () => {
    const track = document.getElementById('breadcrumbsTrack');
    if (track) track.scrollLeft = track.scrollWidth;
  });

  // Prevent Chromium/WebView2 HTML5 dragstart on images/links from hijacking real file drags!
  document.addEventListener('dragstart', e => {
    if (!e.target.closest('input, textarea')) e.preventDefault();
  }, true);

  document.addEventListener('contextmenu', e => {
    if (!e.target.closest('#fileViewport')) e.preventDefault();
  });

  // Side mouse buttons (XButton1 = 3 Back, XButton2 = 4 Forward) + BrowserBack/Forward keys
  let lastSideNavAt = 0;
  function handleSideNav(dir) {
    const now = performance.now();
    if (now - lastSideNavAt < 70) return;
    lastSideNavAt = now;
    if (document.getElementById('modalBackdrop')?.classList.contains('open')) return;
    hideContextMenu();
    if (dir === 'back') {
      if (isInSettings()) exitSettingsToFiles();
      else goBack();
    } else if (dir === 'forward') {
      if (!isInSettings()) goForward();
    }
  }
  function resolveMiddleClickNewTabTarget(rawTarget) {
    const el = rawTarget && (rawTarget.nodeType === 1 ? rawTarget : rawTarget.parentElement);
    if (!el || !el.closest) return null;
    if (document.getElementById('modalBackdrop')?.classList.contains('open')) return null;
    if (el.closest('input, textarea, select, [data-unpin-idx], [data-disconn-net], [data-rm-net-sc], [data-hide-cloud]')) {
      return null;
    }

    const entryEl = el.closest('[data-entry-path]');
    if (entryEl) {
      const p = entryEl.dataset.entryPath;
      if (!p || isTrashPath(p)) return null;
      const entry = getVisibleEntries().find(x => x.path === p);
      if (!entry || !entry.is_dir) return null;
      return { path: entry.path, gdriveName: isGDrivePath(entry.path) ? entry.name : null };
    }

    const driveEl = el.closest('[data-drive-open]');
    if (driveEl) {
      const p = driveEl.dataset.driveOpen;
      if (p && p !== '__SETTINGS__') return { path: p, gdriveName: null };
      return null;
    }

    const gotoEl = el.closest('[data-goto]');
    if (gotoEl) {
      const p = gotoEl.dataset.goto;
      if (p && p !== '__SETTINGS__') return { path: p, gdriveName: null };
      return null;
    }

    const crumbEl = el.closest('[data-crumb-path]');
    if (crumbEl) {
      const p = crumbEl.dataset.crumbPath;
      if (p && p !== '__SETTINGS__') return { path: p, gdriveName: null };
      return null;
    }

    const dualEl = el.closest('[data-dual-open]');
    if (dualEl && dualEl.dataset.dualIsdir === '1') {
      const p = dualEl.dataset.dualOpen;
      if (p && p !== '__SETTINGS__') return { path: p, gdriveName: null };
      return null;
    }

    return null;
  }

  let pendingMiddleTabTarget = null;
  window.addEventListener('mousedown', e => {
    if (e.button === 3 || e.button === 4) {
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    if (e.button === 1) {
      const tgt = resolveMiddleClickNewTabTarget(e.target);
      pendingMiddleTabTarget = tgt;
      if (tgt) {
        e.preventDefault();
        e.stopPropagation();
      }
    }
  }, true);
  window.addEventListener('mouseup', e => {
    if (e.button === 1) {
      const snap = pendingMiddleTabTarget;
      if (snap) {
        setTimeout(() => {
          if (pendingMiddleTabTarget === snap) pendingMiddleTabTarget = null;
        }, 0);
      }
      return;
    }
    if (e.button === 3) {
      e.preventDefault();
      e.stopPropagation();
      handleSideNav('back');
    } else if (e.button === 4) {
      e.preventDefault();
      e.stopPropagation();
      handleSideNav('forward');
    }
  }, true);
  window.addEventListener('auxclick', e => {
    if (e.button === 3 || e.button === 4) {
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    if (e.button === 1) {
      const downTgt = pendingMiddleTabTarget;
      pendingMiddleTabTarget = null;
      const upTgt = resolveMiddleClickNewTabTarget(e.target);
      if (downTgt && upTgt && pathEq(downTgt.path, upTgt.path)) {
        e.preventDefault();
        e.stopPropagation();
        hideContextMenu();
        openInNewTab(upTgt.path, upTgt.gdriveName);
      }
    }
  }, true);

  function isEditableTarget(target) {
    if (!target || target.nodeType !== 1) return false;
    const tag = target.tagName;
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable) return true;
    return Boolean(target.closest && target.closest('input, textarea, select, [contenteditable="true"]'));
  }

  function hasPreviewOrModalTextSelection() {
    const sel = window.getSelection && window.getSelection();
    if (!sel || sel.isCollapsed || !sel.toString().length) return false;
    const node = sel.anchorNode;
    const el = node && (node.nodeType === 1 ? node : node.parentElement);
    return Boolean(el && el.closest && el.closest('#rightPane, .preview-body, .rika-modal'));
  }

  function switchToTabIndex(idx) {
    if (!state.tabs.length) return;
    const wrapped = ((idx % state.tabs.length) + state.tabs.length) % state.tabs.length;
    const targetTab = state.tabs[wrapped];
    if (!targetTab || targetTab.id === state.activeTabId) return;
    saveTabScroll(activeTab());
    resetTypeAhead();
    state.activeTabId = targetTab.id;
    state.selected.clear();
    state.lastSelectedPath = null;
    refreshCurrentDir(false).then(() => restoreTabScroll(targetTab, targetTab.path));
  }

  const fileNavigationKeys = new Set(['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End']);

  // Compute layout position relative to `#fileViewport` using offset chains so nested
  // containers with `position: relative` work accurately and `:hover` transforms never skew it.
  function offsetInViewport(node, vp) {
    let top = 0;
    let left = 0;
    let cur = node;
    while (cur && cur !== vp) {
      top += cur.offsetTop || 0;
      left += cur.offsetLeft || 0;
      cur = cur.offsetParent;
    }
    return { top, left };
  }

  function adjacentFileRow(nodes, index, step, vp) {
    const curPos = offsetInViewport(nodes[index], vp);
    let i = index + step;
    while (nodes[i] && Math.abs(offsetInViewport(nodes[i], vp).top - curPos.top) <= 2) i += step;
    if (!nodes[i]) return index;

    // A group boundary or an incomplete last row may lack the current column.
    const rowTop = offsetInViewport(nodes[i], vp).top;
    let best = i;
    let bestDist = Math.abs(offsetInViewport(nodes[i], vp).left - curPos.left);
    for (; nodes[i] && Math.abs(offsetInViewport(nodes[i], vp).top - rowTop) <= 2; i += step) {
      const d = Math.abs(offsetInViewport(nodes[i], vp).left - curPos.left);
      if (d < bestDist) {
        best = i;
        bestDist = d;
      }
    }
    return best;
  }

  function moveFileSelectionByKeyboard(key, extendRange) {
    const vp = document.getElementById('fileViewport');
    if (!vp) return false;
    // The rendered order accounts for date groups and excludes collapsed groups.
    const nodes = [...vp.querySelectorAll('[data-entry-path]')];
    if (!nodes.length) return false;
    const horizontal = key === 'ArrowLeft' || key === 'ArrowRight';
    const list = nodes[0].classList.contains('file-row');
    if (horizontal && list) return false;

    resetTypeAhead();
    let curIdx = -1;
    if (state.selected.size && state.lastSelectedPath) {
      curIdx = nodes.findIndex(node => node.dataset.entryPath === state.lastSelectedPath);
    }
    if (curIdx < 0 && state.selected.size) {
      const last = [...state.selected].pop();
      curIdx = nodes.findIndex(node => node.dataset.entryPath === last);
    }
    const step = key === 'ArrowLeft' || key === 'ArrowUp' ? -1 : 1;
    let nextIdx;
    if (key === 'Home') nextIdx = 0;
    else if (key === 'End') nextIdx = nodes.length - 1;
    else if (curIdx < 0) nextIdx = step > 0 ? 0 : nodes.length - 1;
    else if (horizontal || list) nextIdx = Math.max(0, Math.min(nodes.length - 1, curIdx + step));
    else nextIdx = adjacentFileRow(nodes, curIdx, step, vp);

    const nextPath = nodes[nextIdx].dataset.entryPath;
    if (extendRange && curIdx >= 0) {
      let anchorIdx = state.selectionAnchorPath
        ? nodes.findIndex(node => node.dataset.entryPath === state.selectionAnchorPath)
        : curIdx;
      if (anchorIdx < 0) {
        anchorIdx = curIdx;
        state.selectionAnchorPath = nodes[curIdx].dataset.entryPath;
      }
      const lo = Math.min(anchorIdx, nextIdx);
      const hi = Math.max(anchorIdx, nextIdx);
      state.selected = new Set();
      for (let i = lo; i <= hi; i++) state.selected.add(nodes[i].dataset.entryPath);
    } else {
      state.selected = new Set([nextPath]);
      state.selectionAnchorPath = nextPath;
    }
    state.lastSelectedPath = nextPath;
    syncSelectionDomOnly();
    if (state.config.right_mode === 'preview') loadPreviewForSelection();
    nodes[nextIdx]?.scrollIntoView({ block: 'nearest' });
    return true;
  }

  // Layout-independent capture-phase keyboard shortcuts (matches physical e.code so Ctrl+C/X/V/A/F/L/T/W/N/R/,
  // work identically on Russian ЙЦУКЕН, English QWERTY, and CapsLock layouts!).
  window.addEventListener('keydown', e => {
    const code = e.code || '';
    const key = e.key || '';
    const k = key.toLowerCase();
    const mod = (e.ctrlKey || e.metaKey) && !e.altKey;
    const altOnly = e.altKey && !e.ctrlKey && !e.metaKey;
    const noMod = !e.ctrlKey && !e.metaKey && !e.altKey;

    if (key === 'BrowserBack') {
      e.preventDefault();
      handleSideNav('back');
      return;
    }
    if (key === 'BrowserForward') {
      e.preventDefault();
      handleSideNav('forward');
      return;
    }

    if (isLightboxOpen()) {
      if (key === 'Escape') { e.preventDefault(); closePhotoLightbox(); }
      else if (code === 'ArrowLeft' || key === 'ArrowLeft') { e.preventDefault(); stepPhotoLightbox(-1); }
      else if (code === 'ArrowRight' || key === 'ArrowRight' || code === 'Space' || key === ' ') { e.preventDefault(); stepPhotoLightbox(1); }
      else if (key === '+' || key === '=' || code === 'NumpadAdd') {
        e.preventDefault();
        lightboxState.zoom = Math.min(6, Number((lightboxState.zoom * 1.25).toFixed(2)));
        applyLightboxTransform();
      }
      else if (key === '-' || code === 'NumpadSubtract') {
        e.preventDefault();
        lightboxState.zoom = Math.max(0.25, Number((lightboxState.zoom / 1.25).toFixed(2)));
        if (lightboxState.zoom <= 1) { lightboxState.panX = 0; lightboxState.panY = 0; }
        applyLightboxTransform();
      }
      else if (key === '0' || code === 'Digit0' || code === 'Numpad0') {
        e.preventDefault();
        lightboxState.zoom = 1; lightboxState.panX = 0; lightboxState.panY = 0; lightboxState.rot = 0;
        applyLightboxTransform();
      }
      else if (code === 'KeyR' || k === 'r') {
        e.preventDefault();
        lightboxState.rot = (lightboxState.rot + 90) % 360;
        applyLightboxTransform();
      }
      else if (code === 'KeyO' || k === 'o') {
        e.preventDefault();
        document.getElementById('lbOpenSys')?.click();
      }
      else if (code === 'Delete' || key === 'Delete') {
        e.preventDefault();
        document.getElementById('lbDelete')?.click();
      }
      return;
    }

    const modalOpen = document.getElementById('modalBackdrop')?.classList.contains('open');
    if (modalOpen) {
      if (key === 'Escape') {
        e.preventDefault();
        closeModal();
      }
      return;
    }

    // Global shortcuts that work regardless of active input focus
    if ((mod && !e.shiftKey && (code === 'KeyF' || k === 'f')) || (noMod && !e.shiftKey && (code === 'F3' || key === 'F3'))) {
      e.preventDefault();
      openTopSearch(true);
      return;
    }
    if (mod && !e.shiftKey && (code === 'Comma' || key === ',')) {
      e.preventDefault();
      openSettingsTab('appearance');
      return;
    }
    if ((noMod && !e.shiftKey && (code === 'F5' || key === 'F5')) || (mod && !e.shiftKey && (code === 'KeyR' || k === 'r'))) {
      e.preventDefault();
      refreshCurrentDir(false, { forceRefresh: true });
      return;
    }
    if (mod && !e.shiftKey && (code === 'KeyL' || k === 'l') && !isInSettings()) {
      e.preventDefault();
      state.editingPath = true;
      renderTopRibbon(); bindEvents();
      const pi = document.getElementById('pathEditInput');
      if (pi) { pi.focus(); pi.select(); }
      return;
    }
    if (altOnly && !e.shiftKey && (code === 'KeyD' || k === 'd') && !isInSettings()) {
      e.preventDefault();
      state.editingPath = true;
      renderTopRibbon(); bindEvents();
      const pi = document.getElementById('pathEditInput');
      if (pi) { pi.focus(); pi.select(); }
      return;
    }
    if (mod && !e.shiftKey && (code === 'KeyT' || k === 't')) {
      e.preventDefault();
      openInNewTab();
      return;
    }
    if (mod && !e.shiftKey && (code === 'KeyW' || k === 'w' || code === 'F4' || key === 'F4')) {
      e.preventDefault();
      if (state.activeTabId) closeTab(state.activeTabId);
      return;
    }
    if (mod && (code === 'Tab' || key === 'Tab') && state.tabs.length > 1) {
      e.preventDefault();
      const idx = state.tabs.findIndex(t => t.id === state.activeTabId);
      switchToTabIndex((idx < 0 ? 0 : idx) + (e.shiftKey ? -1 : 1));
      return;
    }
    if (mod && !e.shiftKey && /^Digit[1-9]$/.test(code)) {
      const tabIdx = Number(code.slice(5)) - 1;
      if (tabIdx < state.tabs.length) {
        e.preventDefault();
        switchToTabIndex(tabIdx);
      }
      return;
    }

    // Do not hijack typing, copy/cut/paste, arrows, Space or Backspace inside inputs/textareas/selects
    if (isEditableTarget(e.target)) return;

    if (altOnly && (code === 'ArrowLeft' || key === 'ArrowLeft')) { e.preventDefault(); goBack(); }
    else if (altOnly && (code === 'ArrowRight' || key === 'ArrowRight')) { e.preventDefault(); goForward(); }
    else if (altOnly && (code === 'ArrowUp' || key === 'ArrowUp') && !isInSettings()) { e.preventDefault(); goUp(); }
    else if (altOnly && (code === 'Enter' || key === 'Enter') && !isInSettings()) {
      e.preventDefault();
      const sel = [...state.selected];
      openPropertiesDialog(sel.length === 1 ? sel[0] : currentPath());
    }
    else if (!isInSettings() && mod && !e.shiftKey && (code === 'KeyA' || k === 'a')) {
      e.preventDefault();
      const vis = getVisibleEntries();
      state.selected = new Set(vis.map(x => x.path));
      if (vis.length) state.lastSelectedPath = vis[vis.length - 1].path;
      updateFileListOnly();
    }
    else if (!isInSettings() && !isInTrash() && !isInTagView() && !state.search.trim() && mod && e.shiftKey && (code === 'KeyN' || k === 'n')) {
      e.preventDefault();
      openNewFolderModal(currentPath());
    }
    else if (!isInSettings() && mod && e.shiftKey && (code === 'KeyC' || k === 'c')) {
      const sel = [...state.selected];
      const text = sel.length ? sel.join('\r\n') : (currentPath() !== '__PC__' ? currentPath() : '');
      if (text) {
        e.preventDefault();
        rika('clipboard_set_text', { text })
          .then(() => showToast(sel.length > 1 ? `Скопировано путей: ${sel.length}` : 'Путь скопирован'))
          .catch(err => showToast(err.message));
      }
    }
    else if (!isInSettings() && ((mod && !e.shiftKey && (code === 'KeyC' || k === 'c' || code === 'Insert' || key === 'Insert')))) {
      if (hasPreviewOrModalTextSelection()) return;
      e.preventDefault();
      doClipboardCopy(false);
    }
    else if (!isInSettings() && mod && !e.shiftKey && (code === 'KeyX' || k === 'x')) {
      e.preventDefault();
      doClipboardCopy(true);
    }
    else if (!isInSettings() && mod && !e.shiftKey && (code === 'KeyZ' || k === 'z')) {
      e.preventDefault();
      doUndoLastAction();
    }
    else if (!isInSettings() && ((mod && !e.shiftKey && (code === 'KeyV' || k === 'v')) || (noMod && e.shiftKey && (code === 'Insert' || key === 'Insert')))) {
      e.preventDefault();
      doClipboardPaste();
    }
    else if (!isInSettings() && noMod && !e.shiftKey && (code === 'Delete' || key === 'Delete')) {
      e.preventDefault();
      doDelete(undefined, { permanent: false });
    }
    else if (!isInSettings() && noMod && e.shiftKey && (code === 'Delete' || key === 'Delete')) {
      e.preventDefault();
      doDelete(undefined, { permanent: true });
    }
    else if (!isInSettings() && noMod && !e.shiftKey && (code === 'F2' || key === 'F2')) {
      e.preventDefault();
      startRename();
    }
    else if (!isInSettings() && noMod && !e.shiftKey && (code === 'Backspace' || key === 'Backspace')) {
      e.preventDefault();
      goBack();
    }
    else if (!isInSettings() && noMod && (fileNavigationKeys.has(code) || fileNavigationKeys.has(key))) {
      const direction = fileNavigationKeys.has(code) ? code : key;
      if (moveFileSelectionByKeyboard(direction, e.shiftKey)) e.preventDefault();
    }
    else if (!isInSettings() && noMod && !e.shiftKey && (code === 'Enter' || key === 'Enter') && state.selected.size === 1) {
      if (e.target && e.target.closest && e.target.closest('button, a')) return;
      e.preventDefault();
      const p = [...state.selected][0];
      const entry = getVisibleEntries().find(x => x.path === p);
      openEntry(entry);
    }
    else if (!isInSettings() && noMod && !e.shiftKey && (code === 'Space' || key === ' ')) {
      if (e.target && e.target.closest && e.target.closest('button, a')) return;
      e.preventDefault();
      state.config.right_mode = state.config.right_mode === 'preview' ? 'hidden' : 'preview';
      persistConfig();
      render();
      if (state.config.right_mode === 'preview') loadPreviewForSelection();
    }
    else if (key === 'Escape') {
      e.preventDefault();
      resetTypeAhead();
      hideContextMenu();
      const hadSortMenu = state.sortMenuOpen;
      state.sortMenuOpen = false;
      if (state.editingPath || hadSortMenu) {
        state.editingPath = false;
        renderTopRibbon(); bindEvents();
      } else if (state.search) {
        collapseTopSearch(true);
      } else if (state.selected.size > 0) {
        state.selected.clear();
        state.lastSelectedPath = null;
        updateFileListOnly();
      }
    }
    else if (
      !isInSettings() &&
      !state.renamingPath &&
      !state.editingPath &&
      noMod &&
      !e.isComposing &&
      key.length === 1 &&
      key !== ' ' &&
      code !== 'Space' &&
      key.charCodeAt(0) >= 32
    ) {
      const entries = getVisibleEntries();
      if (!entries.length) return;
      e.preventDefault();
      hideContextMenu();
      const ch = key.toLowerCase();
      const prevBuf = state.typeAheadBuf || '';
      const nextBuf = prevBuf + ch;

      clearTimeout(state.typeAheadTimer);
      state.typeAheadTimer = setTimeout(() => {
        state.typeAheadBuf = '';
        state.typeAheadTimer = null;
      }, 900);

      let curIdx = -1;
      if (state.lastSelectedPath) {
        curIdx = entries.findIndex(x => x.path === state.lastSelectedPath);
      }
      if (curIdx < 0 && state.selected.size > 0) {
        const firstSel = [...state.selected][0];
        curIdx = entries.findIndex(x => x.path === firstSel);
      }

      const findPrefixFrom = (prefix, startIdx) => {
        const n = entries.length;
        for (let offset = 0; offset < n; offset++) {
          const i = (startIdx + offset) % n;
          if (String(entries[i].name || '').toLowerCase().startsWith(prefix)) {
            return entries[i];
          }
        }
        return null;
      };

      let match = null;
      if (nextBuf.length === 1) {
        const startIdx = (curIdx >= 0 && String(entries[curIdx].name || '').toLowerCase().startsWith(ch))
          ? (curIdx + 1) % entries.length
          : 0;
        match = findPrefixFrom(ch, startIdx);
        state.typeAheadBuf = ch;
      } else {
        const startIdx = curIdx >= 0 ? curIdx : 0;
        const exact = findPrefixFrom(nextBuf, startIdx);
        if (exact) {
          match = exact;
          state.typeAheadBuf = nextBuf;
        } else {
          const allSame = [...nextBuf].every(c => c === ch);
          if (allSame) {
            const nextStart = curIdx >= 0 ? (curIdx + 1) % entries.length : 0;
            match = findPrefixFrom(ch, nextStart);
          }
          state.typeAheadBuf = nextBuf;
        }
      }

      if (match) {
        state.selected = new Set([match.path]);
        state.lastSelectedPath = match.path;
        updateFileListOnly();
        loadPreviewForSelection();
        const vp = document.getElementById('fileViewport');
        if (vp) {
          for (const node of vp.querySelectorAll('[data-entry-path]')) {
            if (node.dataset.entryPath === match.path) {
              node.scrollIntoView({ block: 'nearest' });
              break;
            }
          }
        }
      }
    }
  }, true);

  /* =====================================================================
     FAST BOOTSTRAP (ASYNC NETWORK & CLOUD AFTER FIRST PAINT!)
     ===================================================================== */
  async function boot() {
    try {
      const data = await rika('bootstrap');
      state.config = normalizeConfigClient(data.config);
      state.configPath = data.config_path || '';
      state.drives = data.drives || [];
      state.systemFolders = data.system_folders || data.quick_access || [];
      state.userHome = data.user_home || null;
      state.installedApps = data.installed_apps || [];
      state.hasWinrar = Boolean(data.has_winrar ?? data.has_rar);
      state.has7zipCli = Boolean(data.has_7zip_cli ?? data.has_7z);
      if (Array.isArray(data.network_drives)) state.networkDrives = data.network_drives;
      if (Array.isArray(data.available_letters)) state.availableLetters = data.available_letters;
      if (data.cloud_env) state.cloudEnv = data.cloud_env;
      if (data.has_rclone != null) state.cloudEnv.has_rclone = Boolean(data.has_rclone);
      state.winLightTheme = Boolean(data.win_light_theme);
      if (data.win_accent_hue != null) state.winAccentHue = Number(data.win_accent_hue);
      if (data.gdrive_status) state.gdriveStatus = { ...state.gdriveStatus, ...data.gdrive_status };
      if (data.default_fm_status) state.defaultFmStatus = { ...state.defaultFmStatus, ...data.default_fm_status };
      if (data.app_version) state.appVersion = data.app_version;
      if (data.updater_state) state.updater = { ...state.updater, ...data.updater_state };
      if (data.tags_state && typeof data.tags_state === 'object') {
        state.tagsState = {
          tags: Array.isArray(data.tags_state.tags) ? data.tags_state.tags : [],
          by_path: data.tags_state.by_path && typeof data.tags_state.by_path === 'object' ? data.tags_state.by_path : {}
        };
      }
      state.undoLabel = typeof data.undo_label === 'string' && data.undo_label ? data.undo_label : null;

      const start = data.initial_path || '__PC__';
      state.tabs = [makeTab('tab-init', start)];
      state.activeTabId = 'tab-init';
      state.dualPath = isGDrivePath(start) || start === '__SETTINGS__' ? '__PC__' : start;

      applyFolderViewPref(start);
      applyThemeAndBackdrop();
      await refreshCurrentDir(false);

      // Load potentially slow network/cloud drives asynchronously AFTER first paint!
      refreshNetworkAndCloud().then(() => {
        if (!document.getElementById('modalBackdrop')?.classList.contains('open')) {
          render();
        }
      });

      if (!data.updater_state) {
        rika('updater_get_state').then(st => {
          if (st && typeof st === 'object') {
            state.updater = { ...state.updater, ...st };
            updateUpdaterUiLive();
          }
        }).catch(() => {});
      }
    } catch (err) {
      document.body.innerHTML = `<div style="padding:32px;color:var(--on-surface);background:var(--surface-solid);font-family:var(--font-ui)">Ошибка запуска Rika: ${escapeHtml(err.message)}</div>`;
    }
  }

  boot();
})();
