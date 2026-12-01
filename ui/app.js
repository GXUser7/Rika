(() => {
  'use strict';

  /* =====================================================================
     RUST IPC BRIDGE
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

  /* =====================================================================
     SVG LOGO (05 · Слои-спринт) & MATERIAL SYMBOLS ICONS
     ===================================================================== */
  const RIKA_LOGO_SVG = `<svg viewBox="0 0 64 64" fill="none" xmlns="http://www.w3.org/2000/svg">
    <path d="M7 18C7 13.58 10.58 10 15 10H24C26 10 27.9 11 29 12.6L30.8 15.2H43C47.42 15.2 51 18.78 51 23.2V37C51 41.42 47.42 45 43 45H15C10.58 45 7 41.42 7 37V18Z" fill="var(--primary-container)"/>
    <path d="M13 26C13 21.58 16.58 18 21 18H30C32 18 33.9 19 35 20.6L36.8 23.2H49C53.42 23.2 57 26.78 57 31.2V46C57 50.42 53.42 54 49 54H21C16.58 54 13 50.42 13 46V26Z" fill="var(--primary)"/>
    <path d="M31 32L39 38.5L31 45" stroke="var(--on-primary)" stroke-width="4.5" stroke-linecap="round" stroke-linejoin="round"/>
  </svg>`;

  const ICONS = {
    folder: `<svg class="ico-fill" viewBox="0 0 24 24"><path d="M4 20q-.825 0-1.412-.587T2 18V6q0-.825.588-1.412T4 4h5.175q.4 0 .763.15t.637.425L12 6h8q.825 0 1.413.588T22 8v10q0 .825-.587 1.413T20 20z"/></svg>`,
    folderOpen: `<svg class="ico" viewBox="0 0 24 24"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v1H3z"/><path d="M3 10h18l-1.5 8.5a2 2 0 0 1-2 1.5H6.5a2 2 0 0 1-2-1.5z"/></svg>`,
    folderTab: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 19a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h5l2 2h9a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2z"/><path d="M12 11v4m-2-2h4"/></svg>`,
    fileCode: `<svg class="ico" viewBox="0 0 24 24"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="m10 13-2 2 2 2m4-4 2 2-2 2"/></svg>`,
    fileText: `<svg class="ico" viewBox="0 0 24 24"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="M9 13h6M9 17h4"/></svg>`,
    fileJson: `<svg class="ico" viewBox="0 0 24 24"><path d="M8 4c-1.5 0-2 1-2 2.5V9c0 1.2-.8 2-2 2 1.2 0 2 .8 2 2v2.5C6 17 6.5 18 8 18m8-14c1.5 0 2 1 2 2.5V9c0 1.2.8 2 2 2-1.2 0-2 .8-2 2v2.5c0 1.5-.5 2.5-2 2.5"/></svg>`,
    fileArchive: `<svg class="ico" viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="3"/><path d="M12 4v16M10 8h2m0 3h2m-4 3h2"/></svg>`,
    fileImage: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="3"/><circle cx="9" cy="10" r="1.5"/><path d="m21 16-5-5-6 6-2-2-5 5"/></svg>`,
    fileMusic: `<svg class="ico" viewBox="0 0 24 24"><path d="M9 18V5l11-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="17" cy="16" r="3"/></svg>`,
    fileVideo: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="5" width="14" height="14" rx="2.5"/><path d="m17 10 4-2.5v9L17 14z"/></svg>`,
    desktop: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="12" rx="2.5"/><path d="M8 20h8M12 16v4"/></svg>`,
    download: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 4v11m0 0-4-4m4 4 4-4M4 19h16"/></svg>`,
    docs: `<svg class="ico" viewBox="0 0 24 24"><path d="M6 3h9l5 5v13a1 1 0 0 1-1 1H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M14 3v5h5M8 13h8M8 17h5"/></svg>`,
    pin: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 17v5M9 4h6l1 6 2 2v2H6v-2l2-2z"/></svg>`,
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
    copy: `<svg class="ico" viewBox="0 0 24 24"><rect x="9" y="9" width="11" height="11" rx="2.5"/><path d="M6 15H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v1"/></svg>`,
    paste: `<svg class="ico" viewBox="0 0 24 24"><path d="M9 4h6a1 1 0 0 1 1 1v2H8V5a1 1 0 0 1 1-1z"/><path d="M8 6H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-2"/></svg>`,
    trash: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"/></svg>`,
    rename: `<svg class="ico" viewBox="0 0 24 24"><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L8 18l-4 1 1-4z"/></svg>`,
    newWindow: `<svg class="ico" viewBox="0 0 24 24"><path d="M14 4h6v6M20 4 10 14"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/></svg>`,
    apps: `<svg class="ico" viewBox="0 0 24 24"><rect x="4" y="4" width="6" height="6" rx="1.5"/><rect x="14" y="4" width="6" height="6" rx="1.5"/><rect x="4" y="14" width="6" height="6" rx="1.5"/><rect x="14" y="14" width="6" height="6" rx="1.5"/></svg>`,
    shelf: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 13v5a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-5"/><path d="M3 13h5l2 2.5h4l2-2.5h5"/><path d="M12 4v7m0 0-3-3m3 3 3-3"/></svg>`,
    link: `<svg class="ico" viewBox="0 0 24 24"><path d="M10 13a4.5 4.5 0 0 0 6.4 0l2.2-2.2a4.5 4.5 0 0 0-6.4-6.4L11 5.6"/><path d="M14 11a4.5 4.5 0 0 0-6.4 0l-2.2 2.2a4.5 4.5 0 0 0 6.4 6.4l1.2-1.2"/></svg>`,
    explorer: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="5" width="18" height="14" rx="2.5"/><path d="M3 10h18M9 10v9"/></svg>`,
    terminal: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="m7 9 3 3-3 3m5 0h5"/></svg>`,
    archive: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 7h16v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"/><path d="M3 4h18v3H3z"/><path d="M10 12h4"/></svg>`,
    info: `<svg class="ico" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 11v5m0-8h.01"/></svg>`,
    chart: `<svg class="ico" viewBox="0 0 24 24"><path d="M21 12A9 9 0 1 1 12 3v9z"/><path d="M15.5 3.7A9 9 0 0 1 20.3 8.5L15.5 11z"/></svg>`,
    sort: `<svg class="ico" viewBox="0 0 24 24"><path d="M4 7h16M7 12h10M10 17h4"/></svg>`,
    palette: `<svg class="ico" viewBox="0 0 24 24"><path d="M12 3a9 9 0 0 0 0 18h1.5a2.5 2.5 0 0 0 0-5H13a1.5 1.5 0 0 1 0-3h3.5A4.5 4.5 0 0 0 21 8.5C21 5.46 16.97 3 12 3z"/><circle cx="7.5" cy="10.5" r="1"/><circle cx="10.5" cy="7.5" r="1"/><circle cx="15.5" cy="8.5" r="1"/></svg>`,
    close: `<svg class="ico" viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18"/></svg>`,
    min: `<svg class="ico" viewBox="0 0 24 24"><path d="M6 12h12"/></svg>`,
    max: `<svg class="ico" viewBox="0 0 24 24"><rect x="6" y="6" width="12" height="12" rx="2"/></svg>`
  };

  /* =====================================================================
     APPLICATION STATE
     ===================================================================== */
  const state = {
    config: {
      theme: 'dark',
      hue: 272,
      view_mode: 'list',
      sort_by: 'name',
      sort_asc: true,
      smart_folder_split: false,
      group_by_date: false,
      right_mode: 'preview',
      pinned_paths: [],
      bg_photo_path: null,
      bg_blur: 14,
      bg_dim: 42,
      surface_opacity: 84,
      show_hidden: false,
      last_path: null
    },
    drives: [],
    systemFolders: [],
    installedApps: [],
    hasWinrar: false,

    tabs: [],
    activeTabId: null,
    listing: null,             // current DirListing
    loadingDir: false,
    dirError: null,

    dualPath: '__PC__',
    dualListing: null,

    selected: new Set(),       // set of full paths
    lastSelectedPath: null,
    cutPaths: new Set(),       // locally dimmed after Ctrl+X
    clipboardCount: 0,
    clipboardIsCut: false,
    shelf: [],                 // [{ path, name, is_dir }]

    previewPath: null,
    previewData: null,
    previewLoading: false,
    folderMiniStats: null,     // quick analytics for selected/current folder

    search: '',
    editingPath: false,
    renamingPath: null,
    sortMenuOpen: false,
    collapsedGroups: new Set(),
    bgCacheBust: 1
  };

  /* =====================================================================
     UTILITIES
     ===================================================================== */
  const escapeHtml = (s) => String(s || '')
    .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

  const normPath = (p) => String(p || '').replace(/\//g, '\\').replace(/\\+$/, (m, off) => (off <= 2 ? '\\' : ''));
  const pathEq = (a, b) => normPath(a).toLowerCase() === normPath(b).toLowerCase();

  function baseNameOf(p) {
    if (!p || p === '__PC__') return 'Этот компьютер';
    const trimmed = p.replace(/\\+$/, '');
    const idx = trimmed.lastIndexOf('\\');
    return idx >= 0 ? trimmed.slice(idx + 1) : trimmed;
  }

  function formatSize(bytes) {
    if (bytes == null) return '—';
    if (bytes < 1024) return bytes + ' Б';
    if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + ' КБ';
    if (bytes < 1024 * 1024 * 1024) return (bytes / (1024 * 1024)).toFixed(2) + ' МБ';
    return (bytes / (1024 * 1024 * 1024)).toFixed(2) + ' ГБ';
  }

  function localFileUrl(path) {
    return `/local-file?path=${encodeURIComponent(path)}&v=${state.bgCacheBust}`;
  }

  function activeTab() {
    return state.tabs.find(t => t.id === state.activeTabId) || state.tabs[0];
  }
  function currentPath() {
    return activeTab()?.path || '__PC__';
  }

  function iconForEntry(e) {
    if (e.is_dir) return { svg: ICONS.folder, cls: 'folder', label: 'Папка' };
    const ext = (e.ext || '').toUpperCase();
    switch (e.kind) {
      case 'code':    return { svg: ICONS.fileCode, cls: 'code', label: ext || 'CODE' };
      case 'config':  return { svg: ICONS.fileJson, cls: 'config', label: ext || 'CFG' };
      case 'script':  return { svg: ICONS.fileCode, cls: 'script', label: ext || 'SH' };
      case 'archive': return { svg: ICONS.fileArchive, cls: 'archive', label: ext || 'ZIP' };
      case 'image':   return { svg: ICONS.fileImage, cls: 'image', label: ext || 'IMG' };
      case 'media':   return { svg: (e.ext === 'mp3' || e.ext === 'flac' || e.ext === 'wav' || e.ext === 'ogg') ? ICONS.fileMusic : ICONS.fileVideo, cls: 'media', label: ext || 'MEDIA' };
      case 'bin':     return { svg: ICONS.apps, cls: 'bin', label: ext || 'BIN' };
      default:        return { svg: ICONS.fileText, cls: 'doc', label: ext || 'FILE' };
    }
  }

  function iconForSysKey(key) {
    switch (key) {
      case 'desktop':   return ICONS.desktop;
      case 'downloads': return ICONS.download;
      case 'documents': return ICONS.docs;
      case 'pictures':  return ICONS.fileImage;
      case 'music':     return ICONS.fileMusic;
      case 'videos':    return ICONS.fileVideo;
      default:          return ICONS.folder;
    }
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
     THEME, APPEARANCE & CONFIG PERSISTENCE
     ===================================================================== */
  let saveCfgTimer = null;
  function persistConfig() {
    clearTimeout(saveCfgTimer);
    saveCfgTimer = setTimeout(() => {
      rika('save_config', state.config).catch(() => {});
    }, 180);
  }

  function applyThemeAndBackdrop() {
    const cfg = state.config;
    const root = document.documentElement;
    root.dataset.theme = cfg.theme === 'light' ? 'light' : 'dark';
    root.style.setProperty('--h', String(cfg.hue));
    root.dataset.warm = (cfg.hue >= 35 && cfg.hue <= 85) ? '1' : '0';
    root.style.setProperty('--bg-blur', `${cfg.bg_blur}px`);
    root.style.setProperty('--bg-dim', (cfg.bg_dim / 100).toFixed(2));
    root.style.setProperty('--surf-alpha', `${cfg.surface_opacity}%`);

    const img = document.getElementById('bgPhotoImg');
    if (cfg.bg_photo_path) {
      root.dataset.hasBg = '1';
      const targetSrc = localFileUrl(cfg.bg_photo_path);
      if (img.dataset.rawPath !== cfg.bg_photo_path) {
        img.dataset.rawPath = cfg.bg_photo_path;
        img.src = targetSrc;
      }
    } else {
      root.dataset.hasBg = '0';
      img.removeAttribute('src');
      delete img.dataset.rawPath;
    }
  }

  /* =====================================================================
     SNACKBAR & MODAL HELPERS
     ===================================================================== */
  let toastTimer = null;
  function showToast(msg) {
    const el = document.getElementById('rikaSnackbar');
    document.getElementById('snackbarMsg').textContent = msg;
    el.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove('show'), 2600);
  }

  function openModal(html) {
    const bd = document.getElementById('modalBackdrop');
    bd.innerHTML = html;
    bd.classList.add('open');
  }
  function closeModal() {
    document.getElementById('modalBackdrop').classList.remove('open');
  }

  /* =====================================================================
     NAVIGATION & DIRECTORY LOADING
     ===================================================================== */
  async function navigateTo(targetPath, recordHistory = true) {
    const tab = activeTab();
    if (!tab) return;
    const next = targetPath === '__PC__' ? '__PC__' : normPath(targetPath);

    tab.path = next;
    state.search = '';
    state.editingPath = false;
    state.renamingPath = null;
    state.selected.clear();
    state.lastSelectedPath = null;
    state.previewPath = null;
    state.previewData = null;
    state.folderMiniStats = null;
    state.dirError = null;
    hideContextMenu();

    if (recordHistory) {
      tab.history = tab.history.slice(0, tab.historyIdx + 1);
      if (tab.history[tab.history.length - 1] !== next) {
        tab.history.push(next);
        tab.historyIdx = tab.history.length - 1;
      }
    }

    state.config.last_path = next;
    persistConfig();

    await refreshCurrentDir(false);
  }

  async function refreshCurrentDir(silent = false) {
    const p = currentPath();
    if (p === '__PC__') {
      try {
        state.drives = await rika('list_drives');
      } catch (_) {}
      state.listing = null;
      state.loadingDir = false;
      render();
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
        watch: true
      });
      if (currentPath() !== p) return; // stale response guard
      state.listing = data;
      state.dirError = null;
      state.loadingDir = false;

      // Clean selection of removed paths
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

  async function loadDualDir(path) {
    state.dualPath = path === '__PC__' ? '__PC__' : normPath(path);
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
    if (!tab) return;
    if (tab.historyIdx > 0) {
      tab.historyIdx--;
      navigateTo(tab.history[tab.historyIdx], false);
    } else {
      goUp();
    }
  }

  function goForward() {
    const tab = activeTab();
    if (!tab) return;
    if (tab.historyIdx < tab.history.length - 1) {
      tab.historyIdx++;
      navigateTo(tab.history[tab.historyIdx], false);
    }
  }

  function goUp() {
    const p = currentPath();
    if (p === '__PC__') return;
    if (state.listing && state.listing.parent) {
      navigateTo(state.listing.parent);
    } else {
      navigateTo('__PC__');
    }
  }

  function openInNewTab(path) {
    if (state.tabs.length >= 8) { showToast('Открыто максимум вкладок (8)'); return; }
    const nt = { id: 't' + Date.now() + Math.random(), path, history: [path], historyIdx: 0 };
    state.tabs.push(nt);
    state.activeTabId = nt.id;
    navigateTo(path, false);
  }

  async function openEntry(entry) {
    if (!entry) return;
    if (entry.is_dir) {
      navigateTo(entry.path);
    } else {
      try {
        await rika('open_item', { path: entry.path });
      } catch (err) {
        showToast(err.message);
      }
    }
  }

  /* =====================================================================
     LIVE PREVIEW LOADER
     ===================================================================== */
  let previewReqSeq = 0;
  async function loadPreviewForSelection() {
    if (state.config.right_mode !== 'preview') return;
    const sel = [...state.selected];
    const entries = state.listing?.entries || [];

    if (sel.length === 1) {
      const item = entries.find(e => e.path === sel[0]);
      if (!item) return;
      if (item.is_dir) {
        state.previewPath = item.path;
        state.previewData = null;
        state.folderMiniStats = null;
        renderRightPaneOnly();
        const mySeq = ++previewReqSeq;
        try {
          const stats = await rika('analyze_properties', { path: item.path, sha256: false });
          if (mySeq !== previewReqSeq) return;
          state.folderMiniStats = stats;
          renderRightPaneOnly();
        } catch (_) {}
        return;
      }

      if (state.previewPath === item.path && state.previewData) return;
      state.previewPath = item.path;
      state.previewLoading = true;
      state.previewData = null;
      renderRightPaneOnly();
      const mySeq = ++previewReqSeq;
      try {
        const prev = await rika('read_preview', { path: item.path });
        if (mySeq !== previewReqSeq) return;
        state.previewData = prev;
        state.previewLoading = false;
        renderRightPaneOnly();
      } catch (err) {
        if (mySeq !== previewReqSeq) return;
        state.previewLoading = false;
        state.previewData = { path: item.path, name: item.name, ext: item.ext, mode: 'binary', size: item.size, encoding: 'ERR', lines: 0, content: '' };
        renderRightPaneOnly();
      }
    }
  }

  /* =====================================================================
     FILE OPERATIONS (REAL WINDOWS FS + CLIPBOARD + ARCHIVES)
     ===================================================================== */
  function isPinned(path) {
    return state.config.pinned_paths.some(p => pathEq(p, path));
  }

  function togglePin(path) {
    if (!path || path === '__PC__') return;
    const idx = state.config.pinned_paths.findIndex(p => pathEq(p, path));
    if (idx >= 0) {
      state.config.pinned_paths.splice(idx, 1);
      showToast(`Убрано из избранного: ${baseNameOf(path)}`);
    } else {
      state.config.pinned_paths.unshift(normPath(path));
      showToast(`Закреплено: ${baseNameOf(path)}`);
    }
    persistConfig();
    render();
  }

  async function doClipboardCopy(isCut, pathsOverride) {
    const paths = pathsOverride || [...state.selected];
    if (!paths.length) return;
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

  async function doClipboardPaste() {
    const target = currentPath();
    if (target === '__PC__') { showToast('Откройте папку или диск для вставки'); return; }
    try {
      const clip = await rika('clipboard_get_files');
      if (!clip.paths || !clip.paths.length) {
        showToast('В буфере обмена нет файлов');
        return;
      }
      const res = await rika('copy_or_move', {
        sources: clip.paths,
        target_dir: target,
        is_move: clip.is_cut
      });
      if (clip.is_cut) {
        state.cutPaths.clear();
        state.clipboardCount = 0;
        state.clipboardIsCut = false;
      }
      state.selected = new Set(res.created || []);
      showToast(clip.is_cut ? `Перемещено: ${res.created.length}` : `Вставлено: ${res.created.length}`);
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
    }
  }

  async function doDelete(pathsOverride) {
    const paths = pathsOverride || [...state.selected];
    if (!paths.length) return;
    try {
      const res = await rika('delete_items', { paths });
      state.selected.clear();
      showToast(`Отправлено в Корзину: ${res.count}`);
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
    }
  }

  async function doCompress(fmt, pathsOverride) {
    const target = currentPath();
    if (target === '__PC__') return;
    const sources = pathsOverride || [...state.selected];
    if (!sources.length) return;
    showToast(fmt === 'rar' ? 'Сжимаем через WinRAR…' : 'Сжимаем в ZIP…');
    try {
      const res = await rika(fmt === 'rar' ? 'compress_rar' : 'compress_zip', {
        sources,
        target_dir: target
      });
      state.selected = new Set([res.path]);
      showToast(`Создан архив: ${baseNameOf(res.path)}`);
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
    }
  }

  async function doExtract(archivePath, intoSubfolder) {
    showToast('Распаковка архива…');
    try {
      const res = await rika('extract_archive', {
        path: archivePath,
        into_subfolder: intoSubfolder
      });
      showToast(`Распаковано: ${baseNameOf(res.path)}`);
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
    }
  }

  async function doMoveToNewFolder(pathsOverride) {
    const parent = currentPath();
    if (parent === '__PC__') return;
    const paths = pathsOverride || [...state.selected];
    if (!paths.length) return;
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
    let added = 0;
    for (const e of entries) {
      if (!state.shelf.some(s => pathEq(s.path, e.path))) {
        state.shelf.push({ path: e.path, name: e.name, is_dir: e.is_dir });
        added++;
      }
    }
    showToast(added ? `Добавлено на полку: ${added}` : 'Уже на полке');
    render();
  }

  function openNewFolderModal(parentDir = currentPath()) {
    if (!parentDir || parentDir === '__PC__') { showToast('Откройте диск или папку'); return; }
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
    const go = async () => {
      const name = inp.value.trim();
      if (!name) return;
      closeModal();
      try {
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

  function startRename() {
    if (state.selected.size !== 1) return;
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
    if (!newName.trim() || newName.trim() === baseNameOf(oldPath)) {
      render();
      return;
    }
    try {
      const res = await rika('rename_item', { path: oldPath, new_name: newName.trim() });
      state.selected = new Set([res.path]);
      showToast(`Переименовано: ${baseNameOf(res.path)}`);
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
      render();
    }
  }

  /* =====================================================================
     CUSTOM PROPERTIES DIALOG (REAL MULTI-THREADED RUST ANALYTICS!)
     ===================================================================== */
  async function openPropertiesDialog(targetPath) {
    if (!targetPath || targetPath === '__PC__') return;
    openModal(`
      <div class="props-dialog" style="width:480px;align-items:center;padding:34px 24px">
        <div class="props-hero-ico">${ICONS.chart}</div>
        <div style="font-family:var(--font-display);font-size:15px;font-weight:700">Сканируем ${escapeHtml(baseNameOf(targetPath))}…</div>
        <div style="font-size:12.5px;color:var(--on-surface-variant)">Параллельный анализ состава файлов на Rust</div>
      </div>
    `);

    try {
      const p = await rika('analyze_properties', { path: targetPath, sha256: true });
      if (!document.getElementById('modalBackdrop').classList.contains('open')) return;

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
                    return `<div class="seg-part" style="width:${pct.toFixed(1)}%;background:${CAT_COLORS[c.key] || 'var(--primary)'}" title="${c.label}: ${formatSize(c.bytes)}"></div>`;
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
                            <span class="cat-name">${c.label}</span>
                            <span class="cat-count">${c.count} шт. · ${pct}%</span>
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
                  <span class="nav-sec-title">Самые тяжёлые файлы внутри (клик — перейти)</span>
                </div>
                <div class="heavy-list num">
                  ${p.top_heavy.map(h => {
                    const ic = iconForEntry({ is_dir: false, kind: h.kind, ext: '' });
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
              <button class="pill-btn sm sl" id="pZip">${ICONS.archive} Сжать в ZIP</button>
              ${state.hasWinrar ? `<button class="pill-btn sm sl" id="pRar">${ICONS.fileArchive} Сжать в RAR</button>` : ''}
              <button class="pill-btn sm sl" id="pWinProps">${ICONS.explorer} Windows</button>
              <button class="pill-btn sm primary sl" id="pDone">Готово</button>
            </div>
          </div>
        `);

        document.getElementById('pZip').onclick = () => { closeModal(); doCompress('zip', [p.path]); };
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
              <div class="props-hero-ico">${ICONS.fileText}</div>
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
                <div style="font-family:var(--font-mono);font-size:11px;word-break:break-all;background:var(--surface-cont-solid);padding:8px 10px;border-radius:10px;user-select:text">${p.sha256}</div>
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
      closeModal();
      showToast(err.message);
    }
  }

  /* =====================================================================
     APPEARANCE & CUSTOM BACKGROUND PHOTO SETTINGS MODAL
     ===================================================================== */
  function openAppearanceModal() {
    const cfg = state.config;
    const hasPhoto = Boolean(cfg.bg_photo_path);

    openModal(`
      <div class="settings-dialog">
        <div class="props-header">
          <div class="props-hero-ico">${ICONS.palette}</div>
          <div class="props-title-box">
            <h2>Оформление и фон</h2>
            <div class="props-path">Material 3 Expressive · Своё фото и блюр</div>
          </div>
          <button class="pill-btn icon sl" id="stClose">${ICONS.close}</button>
        </div>

        <div class="settings-sec">
          <div style="display:flex;align-items:center;justify-content:space-between">
            <span class="settings-sec-title">Тема и акцент</span>
            <div class="cbg">
              <button class="cbg-btn sl ${cfg.theme === 'dark' ? 'active' : ''}" data-set-theme="dark">Тёмная</button>
              <button class="cbg-btn sl ${cfg.theme === 'light' ? 'active' : ''}" data-set-theme="light">Светлая</button>
            </div>
          </div>
          <div class="swatches-row">
            ${[272, 152, 48, 238, 340, 195].map(h => `
              <button class="swatch ${cfg.hue === h ? 'active' : ''}" data-set-hue="${h}" style="background:oklch(0.72 0.14 ${h})"></button>
            `).join('')}
            <span class="num" id="hueLabel" style="margin-left:auto;font-size:12px;font-weight:700;color:var(--primary)">${cfg.hue}°</span>
          </div>
          <input type="range" min="0" max="360" value="${cfg.hue}" class="m3-range hue-bar" id="hueSlider">
        </div>

        <div class="settings-sec">
          <div style="display:flex;align-items:center;justify-content:space-between;gap:8px">
            <span class="settings-sec-title">Фото на фон</span>
            <div style="display:flex;gap:6px">
              <button class="pill-btn sm tonal sl" id="pickBgBtn">${ICONS.fileImage} Выбрать фото…</button>
              ${hasPhoto ? `<button class="pill-btn sm danger sl" id="clearBgBtn">Убрать</button>` : ''}
            </div>
          </div>

          <div class="bg-preview-box">
            ${hasPhoto ? `<img src="${localFileUrl(cfg.bg_photo_path)}" alt=""><div class="bpb-veil"></div>` : ''}
            <span class="bpb-label">${hasPhoto ? escapeHtml(baseNameOf(cfg.bg_photo_path)) : 'Сплошные поверхности M3E (без фото)'}</span>
          </div>

          <div class="slider-row">
            <div class="slider-head"><span>Размытие фото (Blur)</span><strong class="num" id="blurVal">${cfg.bg_blur} px</strong></div>
            <input type="range" min="0" max="32" value="${cfg.bg_blur}" class="m3-range" id="blurSlider" ${hasPhoto ? '' : 'disabled style="opacity:.45"'}>
          </div>

          <div class="slider-row">
            <div class="slider-head"><span>Затемнение фона</span><strong class="num" id="dimVal">${cfg.bg_dim}%</strong></div>
            <input type="range" min="0" max="85" value="${cfg.bg_dim}" class="m3-range" id="dimSlider" ${hasPhoto ? '' : 'disabled style="opacity:.45"'}>
          </div>

          <div class="slider-row">
            <div class="slider-head"><span>Плотность панелей поверх фото</span><strong class="num" id="alphaVal">${cfg.surface_opacity}%</strong></div>
            <input type="range" min="55" max="100" value="${cfg.surface_opacity}" class="m3-range" id="alphaSlider" ${hasPhoto ? '' : 'disabled style="opacity:.45"'}>
          </div>
        </div>

        <div class="settings-sec" style="padding:10px 14px">
          <button class="sp-switch-row" id="toggleHiddenBtn">
            <div class="sp-sw-text">
              <strong>Показывать скрытые и системные файлы</strong>
              <span>Файлы с атрибутом Hidden / System в Windows</span>
            </div>
            <span class="m3-switch ${cfg.show_hidden ? 'on' : ''}"></span>
          </button>
        </div>

        <div class="modal-footer">
          <button class="pill-btn sm primary sl" id="stDone">Готово</button>
        </div>
      </div>
    `);

    document.getElementById('stClose').onclick = closeModal;
    document.getElementById('stDone').onclick = closeModal;

    document.querySelectorAll('[data-set-theme]').forEach(b => {
      b.onclick = () => {
        state.config.theme = b.dataset.setTheme;
        applyThemeAndBackdrop();
        persistConfig();
        openAppearanceModal();
      };
    });

    document.querySelectorAll('[data-set-hue]').forEach(b => {
      b.onclick = () => {
        state.config.hue = Number(b.dataset.setHue);
        applyThemeAndBackdrop();
        persistConfig();
        openAppearanceModal();
      };
    });

    const hueSlider = document.getElementById('hueSlider');
    hueSlider.oninput = e => {
      state.config.hue = Number(e.target.value);
      document.getElementById('hueLabel').textContent = `${state.config.hue}°`;
      applyThemeAndBackdrop();
      persistConfig();
    };

    document.getElementById('pickBgBtn').onclick = async () => {
      try {
        const res = await rika('pick_bg_photo');
        if (res.path) {
          state.config.bg_photo_path = res.path;
          state.bgCacheBust++;
          applyThemeAndBackdrop();
          persistConfig();
          renderTitlebar();
          openAppearanceModal();
          showToast('Фото на фон установлено');
        }
      } catch (err) {
        showToast(err.message);
      }
    };

    const clearBtn = document.getElementById('clearBgBtn');
    if (clearBtn) clearBtn.onclick = () => {
      state.config.bg_photo_path = null;
      applyThemeAndBackdrop();
      persistConfig();
      renderTitlebar();
      openAppearanceModal();
      showToast('Возвращён чистый сплошной фон');
    };

    const blurSlider = document.getElementById('blurSlider');
    blurSlider.oninput = e => {
      state.config.bg_blur = Number(e.target.value);
      document.getElementById('blurVal').textContent = `${state.config.bg_blur} px`;
      applyThemeAndBackdrop();
      persistConfig();
    };

    const dimSlider = document.getElementById('dimSlider');
    dimSlider.oninput = e => {
      state.config.bg_dim = Number(e.target.value);
      document.getElementById('dimVal').textContent = `${state.config.bg_dim}%`;
      applyThemeAndBackdrop();
      persistConfig();
    };

    const alphaSlider = document.getElementById('alphaSlider');
    alphaSlider.oninput = e => {
      state.config.surface_opacity = Number(e.target.value);
      document.getElementById('alphaVal').textContent = `${state.config.surface_opacity}%`;
      applyThemeAndBackdrop();
      persistConfig();
    };

    document.getElementById('toggleHiddenBtn').onclick = () => {
      state.config.show_hidden = !state.config.show_hidden;
      persistConfig();
      refreshCurrentDir(true);
      openAppearanceModal();
    };
  }

  /* =====================================================================
     CUSTOM SPLIT-ISLAND CONTEXT MENU (Approved Style A · Острова)
     ===================================================================== */
  function showContextMenu(x, y, entry) {
    const menu = document.getElementById('ctxMenu');
    const curDir = currentPath();
    const flipLeft = x + 520 > window.innerWidth;

    if (entry) {
      const isFolder = entry.is_dir;
      const isArchive = !isFolder && (entry.ext === 'zip' || entry.ext === 'rar' || entry.ext === '7z');
      const fav = isFolder && isPinned(entry.path);

      const openWithItems = state.installedApps.map(app => `
        <button class="ctx-item sl" data-ctx-app="${escapeHtml(app.exe)}">
          ${app.icon === 'code' ? ICONS.fileCode : app.icon === 'archive' ? ICONS.fileArchive : app.icon === 'image' ? ICONS.fileImage : ICONS.fileText}
          <span>${escapeHtml(app.name)}</span>
        </button>`).join('');

      const openWithSub = `
        <div class="ctx-sub-wrap">
          <button class="ctx-item has-sub sl">${ICONS.apps} <span>Открыть с помощью</span></button>
          <div class="ctx-submenu ${flipLeft ? 'flip-left' : ''}">
            ${openWithItems}
            ${openWithItems ? '<div class="ctx-sep"></div>' : ''}
            <button class="ctx-item sl" data-ctx="open-with-win">${ICONS.newWindow} <span>Выбрать программу…</span></button>
          </div>
        </div>`;

      const createSub = isFolder ? `
        <div class="ctx-sub-wrap">
          <button class="ctx-item has-sub sl">${ICONS.plus} <span>Создать внутри</span></button>
          <div class="ctx-submenu ${flipLeft ? 'flip-left' : ''}">
            <button class="ctx-item sl" data-ctx="new-folder-in">${ICONS.newFolder} <span>Папку</span></button>
            <button class="ctx-item sl" data-ctx="new-txt-in">${ICONS.fileText} <span>Текстовый файл (.txt)</span></button>
            <button class="ctx-item sl" data-ctx="new-md-in">${ICONS.fileCode} <span>Markdown (.md)</span></button>
          </div>
        </div>` : '';

      const archiveRow = isArchive ? `
        <div class="ctx-inline-row">
          ${ICONS.archive}
          <span class="ctx-inline-label">Распаковать</span>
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
            ${state.hasWinrar ? `<button class="ctx-mpill sl" data-ctx="arc-rar">RAR</button>` : ''}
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
            <button class="ctx-qbtn danger sl" data-ctx="delete" title="Удалить в корзину (Del)">${ICONS.trash}</button>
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
            <button class="ctx-item sl" data-ctx="terminal">${ICONS.terminal} <span>Открыть в Терминале</span></button>
            ${createSub}
          ` : `
            <button class="ctx-item accent sl" data-ctx="open">${ICONS.folderOpen} <span>Открыть</span></button>
            ${openWithSub}
          `}
          ${archiveRow}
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
            <div class="ctx-submenu ${flipLeft ? 'flip-left' : ''}">
              <button class="ctx-item sl" data-ctx="show-win">${ICONS.explorer} <span>Показать в Проводнике</span></button>
              ${isFolder ? `<button class="ctx-item sl" data-ctx="search-in">${ICONS.search} <span>Поиск в этой папке</span></button>` : ''}
              <button class="ctx-item sl" data-ctx="dup">${ICONS.copy} <span>Дублировать здесь</span></button>
              ${!isFolder ? `<button class="ctx-item sl" data-ctx="sha">${ICONS.fileCode} <span>Копировать SHA-256</span></button>` : ''}
              <button class="ctx-item sl" data-ctx="win-props">${ICONS.explorer} <span>Свойства Windows</span></button>
            </div>
          </div>
        </div>
      `;
    } else {
      const canEdit = curDir !== '__PC__';
      menu.innerHTML = `
        <div class="ctx-island">
          ${canEdit ? `
            <button class="ctx-item accent sl" data-ctx="new-folder">${ICONS.newFolder} <span>Создать папку</span></button>
            <button class="ctx-item sl" data-ctx="new-txt">${ICONS.fileText} <span>Создать текстовый файл</span></button>
            <button class="ctx-item sl" data-ctx="paste">${ICONS.paste} <span>Вставить (Ctrl+V)</span></button>
            <button class="ctx-item sl" data-ctx="pin-cur">${isPinned(curDir) ? ICONS.pinFill : ICONS.pin} <span>${isPinned(curDir) ? 'Убрать из избранного' : 'Закрепить в избранном'}</span></button>
            <button class="ctx-item sl" data-ctx="terminal">${ICONS.terminal} <span>Открыть в Терминале</span></button>
          ` : ''}
          <button class="ctx-item sl" data-ctx="refresh">${ICONS.sort} <span>Обновить (F5)</span></button>
        </div>
        ${canEdit ? `
          <div class="ctx-island">
            <button class="ctx-item props-highlight sl" data-ctx="props-dir">${ICONS.chart} <span>Свойства папки и график</span></button>
            <button class="ctx-item sl" data-ctx="show-dir">${ICONS.explorer} <span>Показать в Проводнике</span></button>
          </div>` : ''}
      `;
    }

    menu.classList.add('open');
    const mw = menu.offsetWidth || 284;
    const mh = menu.offsetHeight || 380;
    menu.style.left = Math.max(8, Math.min(x, window.innerWidth - mw - 10)) + 'px';
    menu.style.top  = Math.max(8, Math.min(y, window.innerHeight - mh - 10)) + 'px';

    menu.querySelectorAll('[data-ctx-app]').forEach(btn => {
      btn.onclick = () => {
        const exe = btn.dataset.ctxApp;
        hideContextMenu();
        rika('open_with_app', { exe, path: entry.path }).catch(e => showToast(e.message));
      };
    });

    menu.querySelectorAll('[data-ctx]').forEach(btn => {
      btn.onclick = async () => {
        const a = btn.dataset.ctx;
        hideContextMenu();
        const selPaths = [...state.selected];
        const activePaths = selPaths.length ? selPaths : (entry ? [entry.path] : []);
        const entries = state.listing?.entries || [];

        if (a === 'open') openEntry(entry);
        else if (a === 'open-tab') openInNewTab(entry.path);
        else if (a === 'new-win') rika('open_new_window', { path: entry.path }).catch(e => showToast(e.message));
        else if (a === 'open-with-win') rika('open_with_dialog', { path: entry.path }).catch(e => showToast(e.message));
        else if (a === 'pin') togglePin(entry.path);
        else if (a === 'pin-cur') togglePin(curDir);
        else if (a === 'terminal') rika('open_in_terminal', { path: entry ? entry.path : curDir }).catch(e => showToast(e.message));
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
        else if (a === 'arc-rar') doCompress('rar', activePaths);
        else if (a === 'extract-here') doExtract(entry.path, false);
        else if (a === 'extract-sub') doExtract(entry.path, true);
        else if (a === 'move-new') doMoveToNewFolder(activePaths);
        else if (a === 'shelf') addToShelf(entries.filter(e => activePaths.includes(e.path)));
        else if (a === 'copy-path') { rika('clipboard_set_text', { text: entry.path }); showToast('Путь скопирован'); }
        else if (a === 'copy-rel') { rika('clipboard_set_text', { text: `.\\${entry.name}` }); showToast('Относительный путь скопирован'); }
        else if (a === 'props') openPropertiesDialog(entry.path);
        else if (a === 'props-dir') openPropertiesDialog(curDir);
        else if (a === 'show-win') rika('show_in_explorer', { path: entry.path });
        else if (a === 'show-dir') rika('open_item', { path: curDir });
        else if (a === 'search-in') { await navigateTo(entry.path); setTimeout(() => document.getElementById('rikaSearchInput')?.focus(), 50); }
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
        else if (a === 'delete') doDelete(activePaths);
        else if (a === 'refresh') refreshCurrentDir(false);
      };
    });
  }

  function hideContextMenu() {
    document.getElementById('ctxMenu').classList.remove('open');
  }

  /* =====================================================================
     SORTING & VISIBLE LIST
     ===================================================================== */
  function getVisibleEntries() {
    if (!state.listing) return [];
    let list = [...state.listing.entries];
    if (state.search.trim()) {
      const q = state.search.trim().toLowerCase();
      list = list.filter(e => e.name.toLowerCase().includes(q));
    }
    const cfg = state.config;
    list.sort((a, b) => {
      if (cfg.smart_folder_split) {
        if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
      }
      let cmp = 0;
      if (cfg.sort_by === 'name') cmp = a.name.localeCompare(b.name, 'ru', { numeric: true });
      else if (cfg.sort_by === 'size') cmp = a.size - b.size;
      else if (cfg.sort_by === 'type') cmp = (a.is_dir ? '0' : a.ext || 'z').localeCompare(b.is_dir ? '0' : b.ext || 'z', 'ru');
      else cmp = a.modified_ms - b.modified_ms;
      return cfg.sort_asc ? cmp : -cmp;
    });
    return list;
  }

  /* =====================================================================
     RENDERERS
     ===================================================================== */
  function renderTitlebar() {
    const tb = document.getElementById('winTitlebar');
    const hasBg = Boolean(state.config.bg_photo_path);
    tb.innerHTML = `
      <div class="win-app-id">
        <div class="win-logo">${RIKA_LOGO_SVG}</div>
        <span class="win-app-name">Rika</span>
      </div>
      <div class="win-tabs">
        ${state.tabs.map(t => `
          <button class="win-tab sl ${t.id === state.activeTabId ? 'active' : ''}" data-tab-id="${t.id}" title="${escapeHtml(t.path)}">
            ${ICONS.folder}
            <span class="tab-label">${escapeHtml(baseNameOf(t.path))}</span>
            ${state.tabs.length > 1 ? `<span class="tab-close" data-close-tab="${t.id}">${ICONS.close}</span>` : ''}
          </button>`).join('')}
        <button class="win-tab-add sl" id="addTabBtn" title="Новая вкладка (Ctrl+T)">${ICONS.plus}</button>
        <div class="win-drag-spacer" id="winDragSpacer"></div>
      </div>
      <div class="win-caption-btns">
        <button class="win-cap-btn accent-dot ${hasBg ? 'active-bg' : ''}" id="openAppearanceBtn" title="Оформление, цвета и фото на фон">${ICONS.palette}</button>
        <button class="win-cap-btn" id="winMinBtn" title="Свернуть">${ICONS.min}</button>
        <button class="win-cap-btn" id="winMaxBtn" title="Развернуть">${ICONS.max}</button>
        <button class="win-cap-btn close" id="winCloseBtn" title="Закрыть">${ICONS.close}</button>
      </div>
    `;

    tb.querySelectorAll('.win-tab').forEach(b => {
      b.onclick = e => {
        const cid = e.target.closest('[data-close-tab]')?.dataset.closeTab;
        if (cid) {
          state.tabs = state.tabs.filter(t => t.id !== cid);
          if (state.activeTabId === cid) {
            state.activeTabId = state.tabs[0].id;
            refreshCurrentDir(false);
          } else {
            renderTitlebar();
          }
          return;
        }
        if (state.activeTabId !== b.dataset.tabId) {
          state.activeTabId = b.dataset.tabId;
          state.selected.clear();
          refreshCurrentDir(false);
        }
      };
    });
    document.getElementById('addTabBtn').onclick = () => openInNewTab(currentPath());
    document.getElementById('openAppearanceBtn').onclick = openAppearanceModal;
    document.getElementById('winMinBtn').onclick = () => rika('win_minimize');
    document.getElementById('winMaxBtn').onclick = () => rika('win_maximize');
    document.getElementById('winCloseBtn').onclick = () => rika('win_close');

    const drag = document.getElementById('winDragSpacer');
    drag.onmousedown = e => { if (e.button === 0 && e.detail === 1) rika('win_drag'); };
    drag.ondblclick = () => rika('win_maximize');
  }

  function buildCrumbs(p) {
    const out = [{ label: 'ПК', path: '__PC__' }];
    if (!p || p === '__PC__') return out;
    const parts = p.split('\\').filter(Boolean);
    let acc = '';
    for (let i = 0; i < parts.length; i++) {
      acc = i === 0 ? parts[0] + '\\' : `${acc.replace(/\\$/, '')}\\${parts[i]}`;
      out.push({ label: parts[i], path: acc });
    }
    return out;
  }

  function renderTopRibbon() {
    const cfg = state.config;
    const cur = currentPath();
    const crumbs = buildCrumbs(cur);
    const pinned = cur !== '__PC__' && isPinned(cur);
    const groupOn = cfg.smart_folder_split || cfg.group_by_date;

    document.getElementById('topRibbon').innerHTML = `
      <div class="ribbon-left">
        <div class="cbg">
          <button class="cbg-btn sl icon-only" data-act="back" title="Назад (Alt+←)">${ICONS.back}</button>
          <button class="cbg-btn sl icon-only" data-act="forward" title="Вперёд (Alt+→)">${ICONS.forward}</button>
          <button class="cbg-btn sl icon-only" data-act="up" title="Вверх (Backspace)">${ICONS.up}</button>
        </div>
        <div class="breadcrumbs-wrap" id="breadcrumbsWrap" title="Кликните по пустому месту для ввода пути (Ctrl+L)">
          ${state.editingPath ? `
            <input class="path-edit-input" id="pathEditInput" value="${escapeHtml(cur === '__PC__' ? '' : cur)}" placeholder="Введите путь, например E:\\Projects" />
          ` : `
            <div class="breadcrumbs">
              ${crumbs.map((c, idx) => `
                ${idx > 0 ? '<span class="crumb-sep">›</span>' : ''}
                <button class="crumb-btn sl ${idx === crumbs.length - 1 ? 'current' : ''}" data-crumb-path="${escapeHtml(c.path)}">${escapeHtml(c.label)}</button>
              `).join('')}
            </div>
          `}
        </div>
        ${cur !== '__PC__' ? `
          <button class="pin-cur-btn sl ${pinned ? 'pinned' : ''}" data-act="pin-cur" title="${pinned ? 'Открепить папку' : 'Закрепить в быстром доступе'}">
            ${pinned ? ICONS.pinFill : ICONS.pin}
          </button>` : ''}
      </div>

      <div class="ribbon-right">
        <label class="search-pill">
          ${ICONS.search}
          <input type="text" id="rikaSearchInput" placeholder="Поиск в ${escapeHtml(baseNameOf(cur))}…" value="${escapeHtml(state.search)}" />
        </label>

        <div class="sort-popover-wrap">
          <button class="panel-toggle-btn sl ${groupOn ? 'on' : ''}" id="sortMenuBtn" title="Сортировка и группировка">
            ${ICONS.sort} <span>Сортировка</span> ${groupOn ? '<i class="pt-dot"></i>' : ''}
          </button>
          <div class="sort-popover ${state.sortMenuOpen ? 'open' : ''}" id="sortPopover">
            <div>
              <div class="sp-title">Сортировать по</div>
              <div class="sp-sort-grid">
                <button class="sp-chip sl ${cfg.sort_by === 'name' ? 'active' : ''}" data-sort-pick="name"><span>Имя</span><span>${cfg.sort_by === 'name' ? (cfg.sort_asc ? '↑' : '↓') : ''}</span></button>
                <button class="sp-chip sl ${cfg.sort_by === 'modified' ? 'active' : ''}" data-sort-pick="modified"><span>Дата</span><span>${cfg.sort_by === 'modified' ? (cfg.sort_asc ? '↑' : '↓') : ''}</span></button>
                <button class="sp-chip sl ${cfg.sort_by === 'size' ? 'active' : ''}" data-sort-pick="size"><span>Размер</span><span>${cfg.sort_by === 'size' ? (cfg.sort_asc ? '↑' : '↓') : ''}</span></button>
                <button class="sp-chip sl ${cfg.sort_by === 'type' ? 'active' : ''}" data-sort-pick="type"><span>Тип</span><span>${cfg.sort_by === 'type' ? (cfg.sort_asc ? '↑' : '↓') : ''}</span></button>
              </div>
            </div>
            <div class="sp-sep"></div>
            <div>
              <div class="sp-title">Группировка (по желанию)</div>
              <button class="sp-switch-row" data-toggle-cfg="smart_folder_split">
                <div class="sp-sw-text"><strong>Папки и файлы отдельно</strong><span>Умная сортировка двумя блоками</span></div>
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
          <button class="cbg-btn sl icon-only ${cfg.view_mode === 'list' ? 'active' : ''}" data-view="list" title="Список">${ICONS.viewList}</button>
          <button class="cbg-btn sl icon-only ${cfg.view_mode === 'grid' ? 'active' : ''}" data-view="grid" title="Плитки">${ICONS.viewGrid}</button>
          <button class="cbg-btn sl icon-only ${cfg.view_mode === 'compact' ? 'active' : ''}" data-view="compact" title="Компактный">${ICONS.viewCompact}</button>
        </div>
        <span class="ribbon-divider"></span>
        <button class="panel-toggle-btn sl ${cfg.right_mode === 'preview' ? 'on' : ''}" data-rmode="preview" title="Предпросмотр файла (Пробел)">
          ${ICONS.eye} <span>Превью</span> <i class="pt-dot"></i>
        </button>
        <button class="panel-toggle-btn sl ${cfg.right_mode === 'dual' ? 'on' : ''}" data-rmode="dual" title="Вторая панель для копирования/переноса">
          ${ICONS.split} <span>2 панели</span> <i class="pt-dot"></i>
        </button>
      </div>
    `;
  }

  function renderSidebarHtml() {
    const cur = currentPath();
    const drives = state.drives;
    const compactDrives = drives.length >= 4;

    return `
      <aside class="nav-island" aria-label="Быстрый доступ">
        <div>
          <div class="nav-sec-head">
            <span class="nav-sec-title">Закреплённые</span>
            <span class="nav-sec-badge num">${state.config.pinned_paths.length}</span>
          </div>
          <div class="nav-list">
            ${state.config.pinned_paths.length ? state.config.pinned_paths.map((pp, idx) => `
              <div class="nav-row sl ${pathEq(pp, cur) ? 'active' : ''}" data-goto="${escapeHtml(pp)}" role="button" tabindex="0" title="${escapeHtml(pp)}">
                ${ICONS.pinFill}
                <span class="nr-label">${escapeHtml(baseNameOf(pp))}</span>
                <button class="unpin-btn" data-unpin-idx="${idx}" title="Открепить">${ICONS.close}</button>
              </div>`).join('')
              : `<div style="font-size:11.5px;color:var(--on-surface-variant);padding:4px 10px">Нажми булавку или ПКМ → «В избранное»</div>`}
          </div>
        </div>

        <div>
          <div class="nav-sec-head"><span class="nav-sec-title">Системные папки</span></div>
          <div class="nav-list">
            ${state.systemFolders.map(sf => `
              <button class="nav-row sl ${pathEq(sf.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(sf.path)}">
                ${iconForSysKey(sf.key)}
                <span class="nr-label">${escapeHtml(sf.label)}</span>
              </button>`).join('')}
          </div>
        </div>

        ${state.shelf.length ? `
          <div class="shelf-island">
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
          </div>` : ''}

        <div style="margin-top:auto">
          <div class="nav-sec-head">
            <span class="nav-sec-title">Диски · ${drives.length}</span>
            <button class="nav-sec-badge sl" data-goto="__PC__">Все ›</button>
          </div>
          ${compactDrives ? `
            <div class="drive-mini-grid">
              ${drives.map(d => {
                const act = cur !== '__PC__' && cur.toUpperCase().startsWith(d.letter);
                const warn = d.used_pct >= 88;
                return `
                  <button class="drive-mini sl ${act ? 'active' : ''}" data-goto="${escapeHtml(d.path)}" title="${escapeHtml(d.label)} (${d.letter}) · ${formatSize(d.free_bytes)} свободно">
                    <div class="drive-mini-top">
                      <span class="drive-mini-letter">${d.letter}</span>
                      <span class="drive-mini-pct num">${d.used_pct}%</span>
                    </div>
                    <div class="drive-mini-sub">${escapeHtml(d.label)} · ${formatSize(d.free_bytes)}</div>
                    <div class="drive-bar"><div class="drive-fill ${warn ? 'warn' : ''}" style="width:${d.used_pct}%"></div></div>
                  </button>`;
              }).join('')}
            </div>
          ` : `
            <div class="drive-stack">
              ${drives.map(d => {
                const act = cur !== '__PC__' && cur.toUpperCase().startsWith(d.letter);
                const warn = d.used_pct >= 88;
                return `
                  <button class="drive-card sl ${act ? 'active' : ''}" data-goto="${escapeHtml(d.path)}">
                    <div class="drive-top"><span>${d.letter} ${escapeHtml(d.label)}</span><span class="num">${d.used_pct}%</span></div>
                    <div class="drive-bar"><div class="drive-fill ${warn ? 'warn' : ''}" style="width:${d.used_pct}%"></div></div>
                    <div class="drive-meta num">${formatSize(d.free_bytes)} свободно из ${formatSize(d.total_bytes)}</div>
                  </button>`;
              }).join('')}
            </div>
          `}
        </div>
      </aside>
    `;
  }

  function renderFileViewportHtml() {
    const cur = currentPath();
    if (cur === '__PC__') {
      return `
        <div class="group-header-btn" style="cursor:default">
          <span>Диски и накопители</span>
          <span class="gh-count num">${state.drives.length}</span>
          <span class="gh-line"></span>
        </div>
        <div class="pc-drives-grid">
          ${state.drives.map(d => {
            const warn = d.used_pct >= 88;
            return `
              <div class="pc-drive-tile sl" data-drive-open="${escapeHtml(d.path)}">
                <div class="pc-drive-head">
                  <div class="pc-drive-ico ${warn ? 'warn' : d.is_removable ? 'usb' : ''}">${d.letter}</div>
                  <div style="min-width:0;flex:1">
                    <div class="pc-drive-title">${escapeHtml(d.label)} (${d.letter})</div>
                    <div class="pc-drive-kind">${escapeHtml(d.kind)} · ${escapeHtml(d.fs_name)}</div>
                  </div>
                  <span class="meta-pill num">${d.used_pct}%</span>
                </div>
                <div class="drive-bar" style="height:7px"><div class="drive-fill ${warn ? 'warn' : ''}" style="width:${d.used_pct}%"></div></div>
                <div style="display:flex;justify-content:space-between;font-size:11.5px;color:var(--on-surface-variant)" class="num">
                  <span>Свободно: <strong style="color:var(--on-surface)">${formatSize(d.free_bytes)}</strong></span>
                  <span>из ${formatSize(d.total_bytes)}</span>
                </div>
              </div>`;
          }).join('')}
        </div>
      `;
    }

    if (state.dirError) {
      return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">
        <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--error);margin-bottom:6px">Не удалось открыть папку</div>
        <div style="font-size:12.5px">${escapeHtml(state.dirError)}</div>
      </div>`;
    }

    if (state.loadingDir && !state.listing) {
      return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">Загрузка…</div>`;
    }

    const items = getVisibleEntries();
    if (!items.length) {
      return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">
        <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--on-surface);margin-bottom:5px">${state.search ? 'Совпадений нет' : 'Папка пуста'}</div>
        <div style="font-size:12.5px">Нажми «+ Новая папка» снизу или вставь файлы (Ctrl+V).</div>
      </div>`;
    }

    const cfg = state.config;
    const renderBlock = (list) => {
      if (cfg.view_mode === 'grid') {
        return `<div class="file-grid">${list.map(item => {
          const ic = iconForEntry(item);
          const sel = state.selected.has(item.path);
          const isCut = state.cutPaths.has(item.path);
          const visual = item.kind === 'image' && item.size < 12 * 1024 * 1024
            ? `<img src="${localFileUrl(item.path)}" loading="lazy" alt="">`
            : ic.svg;
          return `
            <div class="file-tile sl ${sel ? 'selected' : ''} ${isCut ? 'cut' : ''}" data-entry-path="${escapeHtml(item.path)}">
              <div class="tile-visual ${ic.cls}">${visual}</div>
              ${state.renamingPath === item.path
                ? `<input class="rename-input" data-rename-path="${escapeHtml(item.path)}" value="${escapeHtml(item.name)}" />`
                : `<div class="tile-name" title="${escapeHtml(item.name)}">${escapeHtml(item.name)}</div>`}
              <div class="tile-sub num"><span>${ic.label}</span><span>${item.is_dir ? 'Папка' : formatSize(item.size)}</span></div>
            </div>`;
        }).join('')}</div>`;
      }

      if (cfg.view_mode === 'compact') {
        return `<div class="file-compact">${list.map(item => {
          const ic = iconForEntry(item);
          return `
            <div class="compact-item sl ${state.selected.has(item.path) ? 'selected' : ''} ${state.cutPaths.has(item.path) ? 'cut' : ''}" data-entry-path="${escapeHtml(item.path)}">
              <div class="f-icon-box ${ic.cls}">${ic.svg}</div>
              ${state.renamingPath === item.path
                ? `<input class="rename-input" data-rename-path="${escapeHtml(item.path)}" value="${escapeHtml(item.name)}" />`
                : `<span class="c-name" title="${escapeHtml(item.name)}">${escapeHtml(item.name)}</span>`}
              <span class="c-size num">${item.is_dir ? '' : formatSize(item.size)}</span>
            </div>`;
        }).join('')}</div>`;
      }

      return `<div class="file-list">${list.map((item, idx) => {
        const ic = iconForEntry(item);
        const sel = state.selected.has(item.path);
        const pSel = idx > 0 && state.selected.has(list[idx - 1].path);
        const nSel = idx < list.length - 1 && state.selected.has(list[idx + 1].path);
        const selPos = sel ? (pSel && nSel ? 'sel-mid' : (!pSel && nSel ? 'sel-top' : (pSel && !nSel ? 'sel-bot' : ''))) : '';
        return `
          <div class="file-row sl ${sel ? 'selected ' + selPos : ''} ${state.cutPaths.has(item.path) ? 'cut' : ''} ${item.is_hidden ? 'hidden-file' : ''}" data-entry-path="${escapeHtml(item.path)}">
            <div class="f-icon-box ${ic.cls}">${ic.svg}</div>
            <div class="f-name ${item.is_dir ? 'is-folder' : ''}">
              ${state.renamingPath === item.path
                ? `<input class="rename-input" data-rename-path="${escapeHtml(item.path)}" value="${escapeHtml(item.name)}" />`
                : `<span title="${escapeHtml(item.name)}">${escapeHtml(item.name)}</span>${!item.is_dir && item.ext ? `<span class="f-badge">${escapeHtml(item.ext)}</span>` : ''}`}
            </div>
            <div class="f-col">${item.is_dir ? 'Папка' : ic.label + '-файл'}</div>
            <div class="f-col right num">${item.is_dir ? '—' : formatSize(item.size)}</div>
            <div class="f-col right num">${escapeHtml(item.modified_str)}</div>
          </div>`;
      }).join('')}</div>`;
    };

    const colsHead = cfg.view_mode === 'list' ? `
      <div class="list-cols-head">
        <span></span>
        <button data-sort="name">Имя ${cfg.sort_by === 'name' ? (cfg.sort_asc ? '↑' : '↓') : ''}</button>
        <button data-sort="type">Тип ${cfg.sort_by === 'type' ? (cfg.sort_asc ? '↑' : '↓') : ''}</button>
        <button class="right" data-sort="size">Размер ${cfg.sort_by === 'size' ? (cfg.sort_asc ? '↑' : '↓') : ''}</button>
        <button class="right" data-sort="modified">Изменён ${cfg.sort_by === 'modified' ? (cfg.sort_asc ? '↑' : '↓') : ''}</button>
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
      return `${colsHead}${renderBlock(items)}`;
    }

    return `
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
    if (currentPath() === '__PC__') return '';
    const entries = state.listing?.entries || [];
    const selEntries = entries.filter(e => state.selected.has(e.path));

    if (selEntries.length > 0) {
      const totalBytes = selEntries.reduce((s, x) => s + (x.is_dir ? 0 : x.size), 0);
      return `
        <div class="floating-dock-wrap">
          <div class="floating-dock selection-mode">
            <div class="dock-sel-meta num">
              <span>Выбрано: ${selEntries.length}</span>
              ${totalBytes > 0 ? `<span class="dock-sel-size">${formatSize(totalBytes)}</span>` : ''}
            </div>
            <div class="dock-sep"></div>
            <button class="pill-btn sm sl" data-act="cut" title="Вырезать (Ctrl+X)">${ICONS.cut}</button>
            <button class="pill-btn sm sl" data-act="copy" title="Копировать (Ctrl+C)">${ICONS.copy}</button>
            <button class="pill-btn sm sl" data-act="arc-zip" title="Сжать в ZIP">${ICONS.archive} ZIP</button>
            ${state.hasWinrar ? `<button class="pill-btn sm sl" data-act="arc-rar" title="Сжать в RAR">${ICONS.fileArchive} RAR</button>` : ''}
            <button class="pill-btn sm sl" data-act="shelf-sel" title="На полку">${ICONS.shelf}</button>
            <button class="pill-btn sm sl" data-act="props-sel" title="Свойства и график">${ICONS.chart}</button>
            <button class="pill-btn sm danger sl" data-act="delete" title="Удалить в корзину">${ICONS.trash}</button>
            <button class="pill-btn icon sm sl" data-act="clear-sel" title="Снять выделение">${ICONS.close}</button>
          </div>
        </div>
      `;
    }

    return `
      <div class="floating-dock-wrap">
        <div class="floating-dock">
          <button class="pill-btn primary sl" data-act="new-folder">${ICONS.newFolder} Новая папка</button>
          ${state.clipboardCount > 0 ? `<button class="pill-btn tonal sl" data-act="paste">${ICONS.paste} Вставить (${state.clipboardCount})</button>` : ''}
        </div>
      </div>
    `;
  }

  function renderRightPaneHtml() {
    const mode = state.config.right_mode;
    if (mode === 'hidden') return `<aside class="right-pane collapsed" id="rightPane"></aside>`;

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
              <div class="preview-sub">2-я панель · клик по папке открывает</div>
            </div>
            <button class="pill-btn icon sm sl" data-rmode="hidden" title="Скрыть">${ICONS.close}</button>
          </div>
          <div style="flex:1;overflow-y:auto;padding:8px;display:flex;flex-direction:column;gap:3px">
            ${list.slice(0, 200).map(c => {
              const ic = iconForEntry(c);
              return `
                <div class="compact-item sl" style="background:var(--surface-container)" data-dual-open="${escapeHtml(c.path)}" data-dual-isdir="${c.is_dir ? '1' : '0'}">
                  <div class="f-icon-box ${ic.cls}">${ic.svg}</div>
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

    // PREVIEW PANE
    if (state.previewLoading) {
      return `<aside class="right-pane" id="rightPane">
        <div class="preview-folder-box" style="justify-content:center;align-items:center;color:var(--on-surface-variant)">Чтение предпросмотра…</div>
      </aside>`;
    }

    const prev = state.previewData;
    if (prev) {
      const ic = iconForEntry({ is_dir: false, kind: prev.mode === 'image' ? 'image' : 'doc', ext: prev.ext });
      return `
        <aside class="right-pane" id="rightPane">
          <div class="preview-head">
            <div class="f-icon-box ${ic.cls}">${ic.svg}</div>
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
          ${prev.mode === 'image' ? `
            <div class="preview-folder-box">
              <div class="preview-img-box"><img src="${localFileUrl(prev.path)}" alt=""></div>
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

    // Folder mini-analytics card or idle hint
    const fStats = state.folderMiniStats;
    const focusPath = state.previewPath || currentPath();
    return `
      <aside class="right-pane" id="rightPane">
        <div class="preview-head">
          <div class="f-icon-box folder">${ICONS.folder}</div>
          <div class="preview-title-wrap">
            <div class="preview-title">${escapeHtml(baseNameOf(focusPath))}</div>
            <div class="preview-sub">${fStats ? `${fStats.file_count} файлов · ${fStats.dir_count} папок` : 'Предпросмотр файлов'}</div>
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
                    <span style="flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${c.label}</span>
                    <span class="num" style="color:var(--on-surface-variant)">${Math.round((c.bytes / (fStats.total_bytes || 1)) * 100)}%</span>
                  </div>`).join('')}
              </div>
            </div>
          ` : ''}
          ${focusPath !== '__PC__' ? `<button class="pill-btn tonal sl" style="justify-content:center" data-act="props-focus">${ICONS.chart} Открыть подробный график</button>` : ''}
          <div style="font-size:12px;color:var(--on-surface-variant);line-height:1.55;padding:0 4px">
            Кликните по любому текстовому файлу, исходнику или картинке — предпросмотр появится здесь мгновенно.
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

  function renderWorkspace() {
    document.getElementById('workspace').innerHTML = `
      ${renderSidebarHtml()}
      <section class="center-canvas">
        <div class="file-viewport" id="fileViewport">${renderFileViewportHtml()}</div>
        ${renderFloatingDockHtml()}
      </section>
      ${renderRightPaneHtml()}
    `;
  }

  function renderStatusbar() {
    const cur = currentPath();
    const entries = state.listing?.entries || [];
    const total = cur === '__PC__' ? state.drives.length : entries.length;
    const sel = entries.filter(e => state.selected.has(e.path));
    const selBytes = sel.reduce((s, x) => s + (x.is_dir ? 0 : x.size), 0);

    const rightText = cur === '__PC__'
      ? `${state.drives.length} дисков подключено`
      : (state.listing?.drive_free_bytes != null
          ? `${formatSize(state.listing.drive_free_bytes)} свободно на ${state.listing.drive_letter}`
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
     EVENTS
     ===================================================================== */
  function bindRightPaneEvents() {
    const rp = document.getElementById('rightPane');
    if (!rp) return;
    rp.querySelectorAll('[data-rmode]').forEach(el => {
      el.onclick = () => { state.config.right_mode = 'hidden'; persistConfig(); render(); };
    });
    rp.querySelectorAll('[data-dual-up]').forEach(el => {
      el.onclick = () => {
        if (state.dualListing?.parent) loadDualDir(state.dualListing.parent);
        else loadDualDir('__PC__');
      };
    });
    rp.querySelectorAll('[data-dual-open]').forEach(el => {
      el.ondblclick = () => {
        if (el.dataset.dualIsdir === '1') loadDualDir(el.dataset.dualOpen);
        else rika('open_item', { path: el.dataset.dualOpen });
      };
    });
    rp.querySelectorAll('[data-act]').forEach(el => {
      el.onclick = async () => {
        const a = el.dataset.act;
        if (a === 'open-prev' && state.previewData) rika('open_item', { path: state.previewData.path });
        else if (a === 'copy-prev-txt' && state.previewData) { rika('clipboard_set_text', { text: state.previewData.content }); showToast('Текст скопирован'); }
        else if (a === 'props-prev' && state.previewData) openPropertiesDialog(state.previewData.path);
        else if (a === 'props-focus') openPropertiesDialog(state.previewPath || currentPath());
        else if (a === 'dual-copy' || a === 'dual-move') {
          const sources = [...state.selected];
          if (!sources.length) { showToast('Выберите файлы в левой панели'); return; }
          try {
            const isMove = a === 'dual-move';
            const res = await rika('copy_or_move', { sources, target_dir: state.dualPath, is_move: isMove });
            showToast(`${isMove ? 'Перенесено' : 'Скопировано'} во 2-ю панель: ${res.created.length}`);
            if (isMove) await refreshCurrentDir(true);
            await loadDualDir(state.dualPath);
          } catch (e) { showToast(e.message); }
        }
      };
    });
  }

  function bindEvents() {
    const app = document.getElementById('rikaApp');
    const entries = getVisibleEntries();

    // Ribbon & Dock actions
    app.querySelectorAll('[data-act]').forEach(el => {
      if (el.closest('#rightPane')) return;
      el.onclick = async e => {
        e.stopPropagation();
        const a = el.dataset.act;
        if (a === 'back') goBack();
        else if (a === 'forward') goForward();
        else if (a === 'up') goUp();
        else if (a === 'pin-cur') togglePin(currentPath());
        else if (a === 'new-folder') openNewFolderModal(currentPath());
        else if (a === 'cut') doClipboardCopy(true);
        else if (a === 'copy') doClipboardCopy(false);
        else if (a === 'paste') doClipboardPaste();
        else if (a === 'delete') doDelete();
        else if (a === 'arc-zip') doCompress('zip');
        else if (a === 'arc-rar') doCompress('rar');
        else if (a === 'clear-sel') { state.selected.clear(); render(); }
        else if (a === 'shelf-sel') addToShelf(entries.filter(x => state.selected.has(x.path)));
        else if (a === 'props-sel') {
          const sel = [...state.selected];
          openPropertiesDialog(sel.length === 1 ? sel[0] : currentPath());
        }
        else if (a === 'clear-shelf') { state.shelf = []; render(); }
        else if (a === 'shelf-copy' || a === 'shelf-move') {
          const dst = currentPath();
          if (dst === '__PC__') { showToast('Откройте папку для переноса с полки'); return; }
          try {
            const isMove = a === 'shelf-move';
            const res = await rika('copy_or_move', {
              sources: state.shelf.map(s => s.path),
              target_dir: dst,
              is_move: isMove
            });
            state.shelf = [];
            showToast(`${isMove ? 'Перенесено' : 'Скопировано'} с полки: ${res.created.length}`);
            await refreshCurrentDir(true);
          } catch (err) { showToast(err.message); }
        }
      };
    });

    // Breadcrumbs & inline path editor
    app.querySelectorAll('[data-crumb-path]').forEach(el => {
      el.onclick = e => { e.stopPropagation(); navigateTo(el.dataset.crumbPath); };
    });
    const bw = document.getElementById('breadcrumbsWrap');
    if (bw && !state.editingPath) {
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
      pi.onkeydown = e => {
        e.stopPropagation();
        if (e.key === 'Enter') {
          const v = pi.value.trim();
          state.editingPath = false;
          if (v) navigateTo(v); else render();
        } else if (e.key === 'Escape') {
          state.editingPath = false;
          render();
        }
      };
      pi.onblur = () => { state.editingPath = false; renderTopRibbon(); bindEvents(); };
    }

    // View & Right mode
    app.querySelectorAll('[data-view]').forEach(el => {
      el.onclick = () => { state.config.view_mode = el.dataset.view; persistConfig(); render(); };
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

    // Sort menu & column headers
    const sortBtn = document.getElementById('sortMenuBtn');
    if (sortBtn) sortBtn.onclick = e => { e.stopPropagation(); state.sortMenuOpen = !state.sortMenuOpen; renderTopRibbon(); bindEvents(); };
    const sortPop = document.getElementById('sortPopover');
    if (sortPop) sortPop.onclick = e => e.stopPropagation();

    app.querySelectorAll('[data-sort-pick], [data-sort]').forEach(el => {
      el.onclick = () => {
        const col = el.dataset.sortPick || el.dataset.sort;
        if (state.config.sort_by === col) state.config.sort_asc = !state.config.sort_asc;
        else { state.config.sort_by = col; state.config.sort_asc = true; }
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
    app.querySelectorAll('[data-toggle-group]').forEach(el => {
      el.onclick = () => {
        const k = el.dataset.toggleGroup;
        state.collapsedGroups.has(k) ? state.collapsedGroups.delete(k) : state.collapsedGroups.add(k);
        render();
      };
    });

    // Sidebar navigation & unpin
    app.querySelectorAll('[data-goto]').forEach(el => {
      el.onclick = e => {
        const unpin = e.target.closest('[data-unpin-idx]');
        if (unpin) {
          e.stopPropagation();
          state.config.pinned_paths.splice(Number(unpin.dataset.unpinIdx), 1);
          persistConfig();
          showToast('Откреплено от быстрого доступа');
          render();
          return;
        }
        navigateTo(el.dataset.goto);
      };
    });

    // This PC drive tiles
    app.querySelectorAll('[data-drive-open]').forEach(el => {
      el.onclick = () => navigateTo(el.dataset.driveOpen);
    });

    // Search filter
    const si = document.getElementById('rikaSearchInput');
    if (si) si.oninput = e => {
      state.search = e.target.value;
      const pos = e.target.selectionStart;
      render();
      const next = document.getElementById('rikaSearchInput');
      if (next) { next.focus(); next.setSelectionRange(pos, pos); }
    };

    // Inline Rename
    app.querySelectorAll('.rename-input').forEach(inp => {
      inp.onclick = e => e.stopPropagation();
      inp.ondblclick = e => e.stopPropagation();
      inp.onkeydown = e => {
        e.stopPropagation();
        if (e.key === 'Enter') commitRename(inp.dataset.renamePath, inp.value);
        if (e.key === 'Escape') { state.renamingPath = null; render(); }
      };
      inp.onblur = () => commitRename(inp.dataset.renamePath, inp.value);
    });

    // File Entries
    app.querySelectorAll('[data-entry-path]').forEach(el => {
      const p = el.dataset.entryPath;
      const entry = entries.find(x => x.path === p);
      el.onclick = e => {
        e.stopPropagation();
        hideContextMenu();
        if (e.ctrlKey || e.metaKey) {
          state.selected.has(p) ? state.selected.delete(p) : state.selected.add(p);
          state.lastSelectedPath = p;
        } else if (e.shiftKey && state.lastSelectedPath) {
          const i1 = entries.findIndex(x => x.path === state.lastSelectedPath);
          const i2 = entries.findIndex(x => x.path === p);
          if (i1 >= 0 && i2 >= 0) {
            const [lo, hi] = i1 < i2 ? [i1, i2] : [i2, i1];
            state.selected = new Set(entries.slice(lo, hi + 1).map(x => x.path));
          }
        } else {
          state.selected = new Set([p]);
          state.lastSelectedPath = p;
        }
        render();
        loadPreviewForSelection();
      };
      el.ondblclick = e => { e.stopPropagation(); openEntry(entry); };
      el.oncontextmenu = e => {
        e.preventDefault(); e.stopPropagation();
        if (!state.selected.has(p)) {
          state.selected = new Set([p]);
          state.lastSelectedPath = p;
          render();
          loadPreviewForSelection();
        }
        showContextMenu(e.clientX, e.clientY, entry);
      };
    });

    // Viewport empty click, context menu & marquee selection
    const vp = document.getElementById('fileViewport');
    if (vp) {
      vp.oncontextmenu = e => {
        if (e.target.closest('[data-entry-path]') || e.target.closest('[data-drive-open]')) return;
        e.preventDefault();
        showContextMenu(e.clientX, e.clientY, null);
      };
      vp.onmousedown = e => {
        if (e.button !== 0 || e.target.closest('[data-entry-path]') || e.target.closest('[data-drive-open]') || e.target.closest('button') || e.target.closest('input')) return;
        hideContextMenu();
        const sx = e.clientX, sy = e.clientY;
        const rect = document.getElementById('marqueeRect');
        let dragged = false;
        const onMove = mv => {
          const dx = mv.clientX - sx, dy = mv.clientY - sy;
          if (!dragged && Math.hypot(dx, dy) < 6) return;
          dragged = true;
          const x1 = Math.min(sx, mv.clientX), y1 = Math.min(sy, mv.clientY);
          const w = Math.abs(dx), h = Math.abs(dy);
          rect.style.display = 'block';
          rect.style.left = x1 + 'px'; rect.style.top = y1 + 'px';
          rect.style.width = w + 'px'; rect.style.height = h + 'px';
          const mb = { left: x1, right: x1 + w, top: y1, bottom: y1 + h };
          const ns = new Set();
          vp.querySelectorAll('[data-entry-path]').forEach(ie => {
            const b = ie.getBoundingClientRect();
            const hit = !(b.right < mb.left || b.left > mb.right || b.bottom < mb.top || b.top > mb.bottom);
            ie.classList.toggle('selected', hit);
            if (hit) ns.add(ie.dataset.entryPath);
          });
          state.selected = ns;
        };
        const onUp = () => {
          window.removeEventListener('mousemove', onMove);
          window.removeEventListener('mouseup', onUp);
          rect.style.display = 'none';
          if (!dragged) state.selected.clear();
          render();
          loadPreviewForSelection();
        };
        window.addEventListener('mousemove', onMove);
        window.addEventListener('mouseup', onUp);
      };
    }

    bindRightPaneEvents();
  }

  function render() {
    applyThemeAndBackdrop();
    renderTitlebar();
    renderTopRibbon();
    renderWorkspace();
    renderStatusbar();
    bindEvents();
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
  });
  document.addEventListener('contextmenu', e => {
    if (!e.target.closest('#fileViewport')) e.preventDefault();
  });

  document.addEventListener('keydown', e => {
    if (document.getElementById('modalBackdrop').classList.contains('open')) {
      if (e.key === 'Escape') closeModal();
      return;
    }
    if (e.target.tagName === 'INPUT') return;

    const k = e.key.toLowerCase();
    if (e.altKey && e.key === 'ArrowLeft') { e.preventDefault(); goBack(); }
    else if (e.altKey && e.key === 'ArrowRight') { e.preventDefault(); goForward(); }
    else if (e.altKey && e.key === 'Enter') {
      e.preventDefault();
      const sel = [...state.selected];
      openPropertiesDialog(sel.length === 1 ? sel[0] : currentPath());
    }
    else if ((e.ctrlKey || e.metaKey) && k === 'l') {
      e.preventDefault();
      state.editingPath = true;
      renderTopRibbon(); bindEvents();
      const pi = document.getElementById('pathEditInput');
      if (pi) { pi.focus(); pi.select(); }
    }
    else if ((e.ctrlKey || e.metaKey) && k === 'f') {
      e.preventDefault();
      document.getElementById('rikaSearchInput')?.focus();
    }
    else if ((e.ctrlKey || e.metaKey) && k === 't') {
      e.preventDefault();
      openInNewTab(currentPath());
    }
    else if ((e.ctrlKey || e.metaKey) && k === 'a') {
      e.preventDefault();
      state.selected = new Set(getVisibleEntries().map(x => x.path));
      render();
    }
    else if ((e.ctrlKey || e.metaKey) && e.shiftKey && k === 'n') {
      e.preventDefault(); openNewFolderModal(currentPath());
    }
    else if ((e.ctrlKey || e.metaKey) && k === 'c') { e.preventDefault(); doClipboardCopy(false); }
    else if ((e.ctrlKey || e.metaKey) && k === 'x') { e.preventDefault(); doClipboardCopy(true); }
    else if ((e.ctrlKey || e.metaKey) && k === 'v') { e.preventDefault(); doClipboardPaste(); }
    else if (e.key === 'Delete') { e.preventDefault(); doDelete(); }
    else if (e.key === 'F2') { e.preventDefault(); startRename(); }
    else if (e.key === 'F5') { e.preventDefault(); refreshCurrentDir(false); }
    else if (e.key === 'Backspace') { e.preventDefault(); goBack(); }
    else if (e.key === 'Enter' && state.selected.size === 1) {
      e.preventDefault();
      const p = [...state.selected][0];
      const entry = (state.listing?.entries || []).find(x => x.path === p);
      openEntry(entry);
    }
    else if (e.key === ' ') {
      e.preventDefault();
      state.config.right_mode = state.config.right_mode === 'preview' ? 'hidden' : 'preview';
      persistConfig();
      render();
      if (state.config.right_mode === 'preview') loadPreviewForSelection();
    }
    else if (e.key === 'Escape') {
      hideContextMenu();
      state.sortMenuOpen = false;
      state.selected.clear();
      render();
    }
  });

  /* =====================================================================
     BOOTSTRAP
     ===================================================================== */
  async function boot() {
    try {
      const data = await rika('bootstrap');
      state.config = { ...state.config, ...data.config };
      state.drives = data.drives || [];
      state.systemFolders = data.system_folders || [];
      state.installedApps = data.installed_apps || [];
      state.hasWinrar = Boolean(data.has_winrar);

      const start = data.initial_path || '__PC__';
      state.tabs = [{ id: 'tab-init', path: start, history: [start], historyIdx: 0 }];
      state.activeTabId = 'tab-init';
      state.dualPath = start;

      applyThemeAndBackdrop();
      await refreshCurrentDir(false);
    } catch (err) {
      document.body.innerHTML = `<div style="padding:32px;color:#fff;font-family:sans-serif">Ошибка запуска Rika: ${escapeHtml(err.message)}</div>`;
    }
  }

  boot();
})();
