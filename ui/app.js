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

  window.__rikaOsDrop = async (ev) => {
    const overlay = document.getElementById('osDropOverlay');
    const card = document.getElementById('osDropCard');
    if (!overlay || !card) return;
    if (ev.kind === 'leave') {
      overlay.classList.remove('show');
      return;
    }
    const cur = currentPath();
    if (cur === '__SETTINGS__' || cur === '__PC__') {
      if (ev.kind === 'drop') {
        overlay.classList.remove('show');
        showToast('Откройте папку или Google Диск для перетаскивания файлов');
      }
      return;
    }
    if (ev.kind === 'enter' || ev.kind === 'over') {
      const label = isGDrivePath(cur)
        ? `Загрузить в Google Диск (${baseNameOf(cur)})`
        : `Копировать в «${baseNameOf(cur)}»`;
      card.innerHTML = `${isGDrivePath(cur) ? ICONS.gdrive : ICONS.upload} <span>${escapeHtml(label)}</span>`;
      overlay.classList.add('show');
      return;
    }
    if (ev.kind === 'drop') {
      overlay.classList.remove('show');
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
          const res = await rika('copy_or_move', { sources: paths, target_dir: cur, is_move: false });
          state.selected = new Set(res.created || []);
          showToast(`Скопировано в папку: ${(res.created || []).length}`);
          await refreshCurrentDir(true);
        } catch (err) { showToast(err.message); }
      }
    }
  };

  /* =====================================================================
     CONSTANTS: ACCENTS, SIDEBAR THEMES, ICONS
     ===================================================================== */
  const RIKA_LOGO_SVG = `<svg viewBox="0 0 64 64" fill="none" xmlns="http://www.w3.org/2000/svg">
    <path d="M7 18C7 13.58 10.58 10 15 10H24C26 10 27.9 11 29 12.6L30.8 15.2H43C47.42 15.2 51 18.78 51 23.2V37C51 41.42 47.42 45 43 45H15C10.58 45 7 41.42 7 37V18Z" fill="var(--primary-container)"/>
    <path d="M13 26C13 21.58 16.58 18 21 18H30C32 18 33.9 19 35 20.6L36.8 23.2H49C53.42 23.2 57 26.78 57 31.2V46C57 50.42 53.42 54 49 54H21C16.58 54 13 50.42 13 46V26Z" fill="var(--primary)"/>
    <path d="M31 32L39 38.5L31 45" stroke="var(--on-primary)" stroke-width="4.5" stroke-linecap="round" stroke-linejoin="round"/>
  </svg>`;

  const ACCENT_PRESETS = [
    { id: 'orange',   label: 'Оранжевый',  hue: 46,  hex: '#E67E22' },
    { id: 'blue',     label: 'Синий',      hue: 245, hex: '#3B82F6' },
    { id: 'indigo',   label: 'Индиго',     hue: 266, hex: '#6366F1' },
    { id: 'purple',   label: 'Фиолетовый', hue: 298, hex: '#8E4EC6' },
    { id: 'pink',     label: 'Розовый',    hue: 345, hex: '#EC4899' },
    { id: 'red',      label: 'Красный',    hue: 25,  hex: '#EF4444' },
    { id: 'amber',    label: 'Янтарный',   hue: 74,  hex: '#F59E0B' },
    { id: 'green',    label: 'Зелёный',    hue: 148, hex: '#22C55E' },
    { id: 'teal',     label: 'Бирюзовый',  hue: 185, hex: '#14B8A6' },
    { id: 'graphite', label: 'Графит',     hue: 260, hex: '#71717A' },
    { id: 'windows',  label: 'Windows',    hue: 215, hex: '#0EA5E9' }
  ];

  const SIDEBAR_THEMES = [
    { id: 'default',  label: 'По умолчанию', bg: '#16161b', main: '#1f1f26', accent: 'var(--primary)' },
    { id: 'obsidian', label: 'Обсидиан',     bg: '#09090c', main: '#1a1a21', accent: '#a855f7' },
    { id: 'tinted',   label: 'Акцентный',    bg: 'color-mix(in oklab, var(--primary) 28%, #141418)', main: '#1e1e24', accent: 'var(--primary)' },
    { id: 'glass',    label: 'Стекло',       bg: 'rgba(255,255,255,0.09)', main: '#1e1e26', accent: '#38bdf8' },
    { id: 'graphite', label: 'Графит',       bg: '#232327', main: '#1b1b1f', accent: '#9ca3af' },
    { id: 'ocean',    label: 'Океан',        bg: '#0f1b2d', main: '#182230', accent: '#38bdf8' },
    { id: 'emerald',  label: 'Изумруд',      bg: '#0d211b', main: '#162621', accent: '#34d399' },
    { id: 'warm',     label: 'Тёплый',       bg: '#231b16', main: '#26201c', accent: '#f59e0b' },
    { id: 'custom',   label: 'Свой оттенок', bg: 'oklch(0.24 0.05 var(--sb-h))', main: '#1b1b22', accent: 'oklch(0.72 0.14 var(--sb-h))' }
  ];

  const ICONS = {
    folder: `<svg class="ico-fill" viewBox="0 0 24 24"><path d="M4 20q-.825 0-1.412-.587T2 18V6q0-.825.588-1.412T4 4h5.175q.4 0 .763.15t.637.425L12 6h8q.825 0 1.413.588T22 8v10q0 .825-.587 1.413T20 20z"/></svg>`,
    folderOpen: `<svg class="ico" viewBox="0 0 24 24"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v1H3z"/><path d="M3 10h18l-1.5 8.5a2 2 0 0 1-2 1.5H6.5a2 2 0 0 1-2-1.5z"/></svg>`,
    fileCode: `<svg class="ico" viewBox="0 0 24 24"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="m10 13-2 2 2 2m4-4 2 2-2 2"/></svg>`,
    fileText: `<svg class="ico" viewBox="0 0 24 24"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="M9 13h6M9 17h4"/></svg>`,
    fileJson: `<svg class="ico" viewBox="0 0 24 24"><path d="M8 4c-1.5 0-2 1-2 2.5V9c0 1.2-.8 2-2 2 1.2 0 2 .8 2 2v2.5C6 17 6.5 18 8 18m8-14c1.5 0 2 1 2 2.5V9c0 1.2.8 2 2 2-1.2 0-2 .8-2 2v2.5c0 1.5-.5 2.5-2 2.5"/></svg>`,
    fileArchive: `<svg class="ico" viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="3"/><path d="M12 4v16M10 8h2m0 3h2m-4 3h2"/></svg>`,
    fileImage: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="3"/><circle cx="9" cy="10" r="1.5"/><path d="m21 16-5-5-6 6-2-2-5 5"/></svg>`,
    fileMusic: `<svg class="ico" viewBox="0 0 24 24"><path d="M9 18V5l11-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="17" cy="16" r="3"/></svg>`,
    fileVideo: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="5" width="14" height="14" rx="2.5"/><path d="m17 10 4-2.5v9L17 14z"/></svg>`,
    desktop: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="12" rx="2.5"/><path d="M8 20h8M12 16v4"/></svg>`,
    download: `<svg class="ico" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 8v8m0 0-3-3m3 3 3-3"/></svg>`,
    docs: `<svg class="ico" viewBox="0 0 24 24"><path d="M6 3h9l5 5v13a1 1 0 0 1-1 1H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M14 3v5h5M8 13h8M8 17h5"/></svg>`,
    home: `<svg class="ico" viewBox="0 0 24 24"><path d="m3 10.5 9-7.5 9 7.5"/><path d="M5 9.5V19a1.5 1.5 0 0 0 1.5 1.5h11A1.5 1.5 0 0 0 19 19V9.5"/></svg>`,
    user: `<svg class="ico" viewBox="0 0 24 24"><circle cx="12" cy="8" r="4"/><path d="M4 20c0-4 3.6-6.5 8-6.5s8 2.5 8 6.5"/></svg>`,
    drive: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="6" width="18" height="12" rx="3"/><path d="M7 15h.01M11 15h6"/></svg>`,
    pc: `<svg class="ico" viewBox="0 0 24 24"><rect x="3" y="5" width="18" height="13" rx="2.5"/><path d="M8 21h8M12 18v3"/></svg>`,
    globe: `<svg class="ico" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/></svg>`,
    cloud: `<svg class="ico" viewBox="0 0 24 24"><path d="M7.5 18h10a4 4 0 0 0 .8-7.9A5.5 5.5 0 0 0 7.6 8.3 4.2 4.2 0 0 0 7.5 18z"/></svg>`,
    gdrive: `<svg style="width:16px;height:16px;flex-shrink:0" viewBox="0 0 24 24"><path fill="#0F9D58" d="M8.5 3.5h7l6 10.5-3.5 6h-7l6-10.5z" opacity="0"/><path fill="#4285F4" d="M7.7 19.5h11.6l3.2-5.5H10.9z"/><path fill="#FBBC05" d="M15.6 3.5H8.9l6.7 11.5h6.7z"/><path fill="#34A853" d="M8.9 3.5 2.2 15l3.3 5.5L12.2 9z"/></svg>`,
    onedrive: `<svg style="width:16px;height:16px;flex-shrink:0" viewBox="0 0 24 24"><path fill="#38BDF8" d="M9.8 18.5h8.7a3.6 3.6 0 0 0 .5-7.1A5.2 5.2 0 0 0 9.1 9.6a3.9 3.9 0 0 0 .7 8.9z"/></svg>`,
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
      accent_preset: 'purple',
      hue: 298,
      custom_hex: '#8E4EC6',
      sidebar_theme: 'default',
      sidebar_hue: 272,
      sidebar_bg_photo_path: null,
      sidebar_bg_blur: 14,
      sidebar_bg_dim: 42,
      sidebar_opacity: 84,
      sidebar_style: 'modern',
      sidebar_width: 252,
      sidebar_collapsed: false,
      font_family: 'default',
      ui_scale: 100,
      list_density: 'standard',
      language: 'ru',
      bg_photo_path: null,
      bg_blur: 14,
      bg_dim: 42,
      surface_opacity: 84,
      one_tab_per_folder: false,
      ctrl_t_mode: 'pc',
      last_tab_action: 'close',
      show_recycle_bin: true,
      expand_this_pc_current: false,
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
      single_click_open: false,
      confirm_delete: false,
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
      show_onedrive: true,
      gdrive_auth: { connected: false, email: '', client_id: '', client_secret: '', access_token: '', refresh_token: '', expires_at: 0, used_bytes: 0, limit_bytes: 0 },
      folder_views: {},
      last_path: null
    },
    gdriveCrumbs: [{ id: 'root', name: 'Google Диск' }],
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
    winAccentHue: 215,

    tabs: [],
    activeTabId: null,
    listing: null,
    loadingDir: false,
    dirError: null,

    dualPath: '__PC__',
    dualListing: null,

    selected: new Set(),
    lastSelectedPath: null,
    cutPaths: new Set(),
    clipboardCount: 0,
    clipboardIsCut: false,
    shelf: [],

    previewPath: null,
    previewData: null,
    previewLoading: false,
    folderMiniStats: null,

    search: '',
    subSearchResults: null,
    subSearchLoading: false,
    settingsSearch: '',
    settingsSection: 'appearance',
    settingsExpanded: { theme: true, accent: true, sidebarTheme: false, bgImage: false, backup: false },

    sidebarThisPcOpen: true,
    sidebarNetworkOpen: true,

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

  function baseNameOf(p) {
    if (!p || p === '__PC__') return 'Этот компьютер';
    if (p === '__SETTINGS__') return 'Настройки';
    if (p === '__RICO_BG__') return 'Пингвин Рико 🐧';
    if (isGDrivePath(p)) {
      const fid = gdriveFolderIdOf(p);
      const hit = state.gdriveCrumbs.find(c => c.id === fid);
      return hit ? hit.name : 'Google Диск';
    }
    const trimmed = p.replace(/\\+$/, '');
    const idx = trimmed.lastIndexOf('\\');
    return idx >= 0 ? trimmed.slice(idx + 1) : trimmed;
  }

  function formatSize(bytes) {
    if (bytes == null) return '—';
    const k = state.config.size_units === 'si' ? 1000 : 1024;
    if (bytes < k) return bytes + ' Б';
    if (bytes < k * k) return (bytes / k).toFixed(1) + ' КБ';
    if (bytes < k * k * k) return (bytes / (k * k)).toFixed(2) + ' МБ';
    return (bytes / (k * k * k)).toFixed(2) + ' ГБ';
  }

  function formatSizeCompactGb(bytes) {
    if (bytes == null) return '';
    const k = state.config.size_units === 'si' ? 1000 : 1024;
    const gb = bytes / (k * k * k);
    if (gb >= 1000) return (gb / 1000).toFixed(1) + ' ТБ';
    if (gb >= 10) return Math.round(gb) + ' ГБ';
    return gb.toFixed(1) + ' ГБ';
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

  function hexToHue(hex) {
    const clean = String(hex || '').replace('#', '').trim();
    if (!/^[0-9a-fA-F]{6}$/.test(clean)) return null;
    const r = parseInt(clean.slice(0, 2), 16) / 255;
    const g = parseInt(clean.slice(2, 4), 16) / 255;
    const b = parseInt(clean.slice(4, 6), 16) / 255;
    const max = Math.max(r, g, b), min = Math.min(r, g, b);
    const d = max - min;
    if (d < 1e-4) return 260;
    let h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    h = Math.round(h * 60);
    if (h < 0) h += 360;
    return h;
  }

  function hueToApproxHex(hue) {
    const h = ((Number(hue) % 360) + 360) % 360;
    const s = 0.65, l = 0.56;
    const c = (1 - Math.abs(2 * l - 1)) * s;
    const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
    const m = l - c / 2;
    let r = 0, g = 0, b = 0;
    if (h < 60) [r, g, b] = [c, x, 0];
    else if (h < 120) [r, g, b] = [x, c, 0];
    else if (h < 180) [r, g, b] = [0, c, x];
    else if (h < 240) [r, g, b] = [0, x, c];
    else if (h < 300) [r, g, b] = [x, 0, c];
    else [r, g, b] = [c, 0, x];
    const toHex = (v) => Math.round((v + m) * 255).toString(16).padStart(2, '0').toUpperCase();
    return `#${toHex(r)}${toHex(g)}${toHex(b)}`;
  }

  function localFileUrl(path) {
    if (path === '__RICO_BG__') return '/assets/rico.jpg';
    return `/local-file?path=${encodeURIComponent(path)}&v=${state.bgCacheBust}`;
  }

  function activeTab() {
    return state.tabs.find(t => t.id === state.activeTabId) || state.tabs[0];
  }
  function currentPath() {
    return activeTab()?.path || '__PC__';
  }
  function isInSettings() {
    return currentPath() === '__SETTINGS__';
  }

  function allCloudDrives(includeHidden = false) {
    const list = [];
    const seen = new Set();
    const hiddenSet = new Set(state.config.hidden_clouds || []);
    const showOneDrive = state.config.show_onedrive !== false;

    for (const c of (state.cloudEnv?.detected_clouds || [])) {
      const k = normPath(c.path).toLowerCase();
      if (seen.has(k)) continue;
      seen.add(k);
      const isHidden = hiddenSet.has(c.id) || (c.provider === 'onedrive' && !showOneDrive);
      if (includeHidden || !isHidden) list.push({ ...c, hidden: isHidden });
    }
    for (const c of (state.config.cloud_drives || [])) {
      const k = normPath(c.path).toLowerCase();
      if (seen.has(k)) continue;
      seen.add(k);
      const isHidden = hiddenSet.has(c.id);
      if (includeHidden || !isHidden) list.push({ ...c, auto_detected: false, hidden: isHidden });
    }
    return list;
  }

  function iconForEntry(e) {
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
     THEME, SIDEBAR THEME & CONFIG PERSISTENCE
     ===================================================================== */
  let saveCfgTimer = null;
  function persistConfig() {
    clearTimeout(saveCfgTimer);
    saveCfgTimer = setTimeout(() => {
      rika('save_config', state.config).catch(() => {});
    }, 180);
  }

  function resolveEffectiveTheme(t) {
    if (t === 'system') return state.winLightTheme ? 'light' : 'dark';
    if (t === 'light' || t === 'dark_gray') return t;
    return 'dark';
  }

  function applyThemeAndBackdrop() {
    const cfg = state.config;
    const root = document.documentElement;
    const effTheme = resolveEffectiveTheme(cfg.theme);
    root.dataset.theme = effTheme;
    root.dataset.accent = cfg.accent_preset || 'purple';
    root.dataset.sidebarTheme = cfg.sidebar_theme || 'default';
    root.dataset.density = cfg.list_density || 'standard';
    root.dataset.font = cfg.font_family || 'default';

    const effectiveHue = cfg.accent_preset === 'windows' && state.winAccentHue != null
      ? state.winAccentHue
      : cfg.hue;
    root.style.setProperty('--h', String(effectiveHue));
    root.dataset.warm = (effectiveHue >= 35 && effectiveHue <= 85) ? '1' : '0';
    root.style.setProperty('--bg-blur', `${cfg.bg_blur}px`);
    root.style.setProperty('--bg-dim', (cfg.bg_dim / 100).toFixed(2));
    root.style.setProperty('--surf-alpha', `${cfg.surface_opacity}%`);
    root.style.setProperty('--sb-h', String(cfg.sidebar_hue ?? 272));
    root.style.setProperty('--sb-blur', `${cfg.sidebar_bg_blur ?? 14}px`);
    root.style.setProperty('--sb-dim', ((cfg.sidebar_bg_dim ?? 42) / 100).toFixed(2));
    root.style.setProperty('--sb-alpha', `${cfg.sidebar_opacity ?? 84}%`);
    root.style.setProperty('--sidebar-w', `${Math.max(185, Math.min(440, cfg.sidebar_width || 252))}px`);
    root.dataset.hasSbBg = cfg.sidebar_bg_photo_path ? '1' : '0';
    root.style.setProperty('--ui-zoom', String((cfg.ui_scale || 100) / 100));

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
    toastTimer = setTimeout(() => el.classList.remove('show'), 2800);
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
     NAVIGATION, TABS & DIRECTORY LOADING
     ===================================================================== */
  function openSettingsTab(section = null) {
    if (section) state.settingsSection = section;
    const existing = state.tabs.find(t => t.path === '__SETTINGS__');
    if (existing) {
      state.activeTabId = existing.id;
      render();
      return;
    }
    const nt = { id: 't-set-' + Date.now(), path: '__SETTINGS__', history: ['__SETTINGS__'], historyIdx: 0 };
    state.tabs.push(nt);
    state.activeTabId = nt.id;
    state.selected.clear();
    state.editingPath = false;
    render();
  }

  function applyFolderViewPref(path) {
    if (!state.config.remember_folder_views || !path || path === '__PC__' || path === '__SETTINGS__') return;
    const pref = state.config.folder_views?.[normPath(path).toLowerCase()];
    if (!pref) return;
    if (pref.view_mode) state.config.view_mode = pref.view_mode;
    if (pref.sort_by) state.config.sort_by = pref.sort_by;
    if (typeof pref.sort_asc === 'boolean') state.config.sort_asc = pref.sort_asc;
  }

  function saveFolderViewPref() {
    const cur = currentPath();
    if (!state.config.remember_folder_views || !cur || cur === '__PC__' || cur === '__SETTINGS__') return;
    if (!state.config.folder_views) state.config.folder_views = {};
    state.config.folder_views[normPath(cur).toLowerCase()] = {
      view_mode: state.config.view_mode,
      sort_by: state.config.sort_by,
      sort_asc: state.config.sort_asc
    };
  }

  async function navigateTo(targetPath, recordHistory = true, gdriveFolderName = null) {
    if (targetPath === '__SETTINGS__') {
      openSettingsTab();
      return;
    }

    const next = (targetPath === '__PC__' || isGDrivePath(targetPath)) ? targetPath : normPath(targetPath);

    if (isGDrivePath(next)) {
      const fid = gdriveFolderIdOf(next);
      if (fid === 'root') {
        state.gdriveCrumbs = [{ id: 'root', name: 'Google Диск' }];
      } else {
        const idx = state.gdriveCrumbs.findIndex(c => c.id === fid);
        if (idx >= 0) {
          state.gdriveCrumbs = state.gdriveCrumbs.slice(0, idx + 1);
        } else {
          state.gdriveCrumbs.push({ id: fid, name: gdriveFolderName || 'Папка' });
        }
      }
    }

    if (state.config.one_tab_per_folder) {
      const dup = state.tabs.find(t => t.id !== state.activeTabId && pathEq(t.path, next));
      if (dup) {
        state.activeTabId = dup.id;
        await refreshCurrentDir(false);
        return;
      }
    }

    let tab = activeTab();
    if (!tab) return;
    if (tab.path === '__SETTINGS__') {
      const nonSet = state.tabs.find(t => t.path !== '__SETTINGS__');
      if (nonSet) {
        state.activeTabId = nonSet.id;
        tab = nonSet;
      }
    }

    tab.path = next;
    state.search = '';
    state.subSearchResults = null;
    state.editingPath = false;
    state.renamingPath = null;
    state.selected.clear();
    state.lastSelectedPath = null;
    state.previewPath = null;
    state.previewData = null;
    state.folderMiniStats = null;
    state.dirError = null;
    hideContextMenu();

    applyFolderViewPref(next);

    if (recordHistory) {
      tab.history = tab.history.slice(0, tab.historyIdx + 1);
      if (tab.history[tab.history.length - 1] !== next) {
        tab.history.push(next);
        tab.historyIdx = tab.history.length - 1;
      }
    }

    if (!isGDrivePath(next)) {
      state.config.last_path = next;
      persistConfig();
    }

    const vp = document.getElementById('fileViewport');
    if (vp) vp.scrollTop = 0;

    await refreshCurrentDir(false);
  }

  async function refreshNetworkAndCloud() {
    try {
      const data = await rika('list_network_and_cloud');
      state.drives = data.drives || [];
      state.networkDrives = data.network_drives || [];
      state.availableLetters = data.available_letters || [];
      state.cloudEnv = data.cloud_env || state.cloudEnv;
    } catch (_) {}
  }

  async function refreshCurrentDir(silent = false) {
    const p = currentPath();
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
    if (isGDrivePath(p)) {
      if (!silent) {
        state.loadingDir = true;
        render();
      }
      try {
        const fid = gdriveFolderIdOf(p);
        const data = await rika('gdrive_list', { folder_id: fid });
        if (currentPath() !== p) return;
        state.config.gdrive_auth.used_bytes = data.used_bytes;
        state.config.gdrive_auth.limit_bytes = data.limit_bytes;
        if (data.email) state.config.gdrive_auth.email = data.email;
        state.listing = {
          path: p,
          name: baseNameOf(p),
          parent: state.gdriveCrumbs.length > 1 ? `__GDRIVE__/${state.gdriveCrumbs[state.gdriveCrumbs.length - 2].id}` : '__PC__',
          entries: data.entries || [],
          drive_free_bytes: data.limit_bytes > data.used_bytes ? data.limit_bytes - data.used_bytes : 0,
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
        watch: true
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
  function triggerRecursiveSearch() {
    clearTimeout(subSearchTimer);
    const cur = currentPath();
    const q = state.search.trim();
    if (!state.config.search_subfolders || !q || cur === '__PC__' || cur === '__SETTINGS__') {
      state.subSearchResults = null;
      state.subSearchLoading = false;
      return;
    }
    state.subSearchLoading = true;
    subSearchTimer = setTimeout(async () => {
      try {
        const res = await rika('search_dir', {
          path: cur,
          query: q,
          show_hidden: state.config.show_hidden,
          case_sensitive: state.config.search_case_sensitive
        });
        if (currentPath() === cur && state.search.trim() === q) {
          state.subSearchResults = res;
          state.subSearchLoading = false;
          renderWorkspace();
          renderStatusbar();
          bindEvents();
        }
      } catch (_) {
        state.subSearchLoading = false;
      }
    }, 240);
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
    if (!tab || tab.path === '__SETTINGS__') return;
    if (tab.historyIdx > 0) {
      tab.historyIdx--;
      navigateTo(tab.history[tab.historyIdx], false);
    } else {
      goUp();
    }
  }

  function goForward() {
    const tab = activeTab();
    if (!tab || tab.path === '__SETTINGS__') return;
    if (tab.historyIdx < tab.history.length - 1) {
      tab.historyIdx++;
      navigateTo(tab.history[tab.historyIdx], false);
    }
  }

  function goUp() {
    const p = currentPath();
    if (p === '__PC__' || p === '__SETTINGS__') return;
    if (state.listing && state.listing.parent) {
      navigateTo(state.listing.parent);
    } else {
      navigateTo('__PC__');
    }
  }

  function openInNewTab(pathOverride) {
    if (state.tabs.length >= 10) { showToast('Открыто максимум вкладок (10)'); return; }
    let target = pathOverride;
    if (!target) {
      const m = state.config.ctrl_t_mode;
      if (m === 'home' && state.userHome?.path) target = state.userHome.path;
      else if (m === 'current' && currentPath() !== '__SETTINGS__') target = currentPath();
      else target = '__PC__';
    }
    const nt = { id: 't' + Date.now() + Math.random(), path: target, history: [target], historyIdx: 0 };
    state.tabs.push(nt);
    state.activeTabId = nt.id;
    navigateTo(target, false);
  }

  function closeTab(tabId) {
    if (state.tabs.length <= 1) {
      if (state.config.last_tab_action === 'close') {
        rika('win_close');
      } else {
        navigateTo('__PC__');
      }
      return;
    }
    state.tabs = state.tabs.filter(t => t.id !== tabId);
    if (state.activeTabId === tabId) {
      state.activeTabId = state.tabs[state.tabs.length - 1].id;
      refreshCurrentDir(false);
    } else {
      renderTopRibbon();
      bindEvents();
    }
  }

  async function openEntry(entry) {
    if (!entry) return;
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
    } else {
      try {
        await rika('open_item', { path: entry.path });
      } catch (err) {
        showToast(err.message);
      }
    }
  }

  async function downloadGDriveEntry(entry, destDir = null) {
    showToast(`Скачиваем «${entry.name}» с Google Диска…`);
    try {
      const res = await rika('gdrive_download', {
        file_id: entry.id,
        name: entry.name,
        mime_type: entry.mime_type || '',
        dest_dir: destDir || ''
      });
      if (res.path) showToast(`Скачано: ${baseNameOf(res.path)}`);
    } catch (err) {
      showToast(err.message);
    }
  }

  /* =====================================================================
     LIVE PREVIEW LOADER
     ===================================================================== */
  let previewReqSeq = 0;
  async function loadPreviewForSelection() {
    if (state.config.right_mode !== 'preview' || isInSettings()) return;
    const sel = [...state.selected];
    const entries = getVisibleEntries();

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
      } catch (_) {
        if (mySeq !== previewReqSeq) return;
        state.previewLoading = false;
        state.previewData = { path: item.path, name: item.name, ext: item.ext, mode: 'binary', size: item.size, encoding: 'ERR', lines: 0, content: '' };
        renderRightPaneOnly();
      }
    }
  }

  /* =====================================================================
     FILE OPERATIONS + ARCHIVES (ZIP / 7Z / RAR)
     ===================================================================== */
  function isPinned(path) {
    return state.config.pinned_paths.some(p => pathEq(p, path));
  }

  function togglePin(path) {
    if (!path || path === '__PC__' || path === '__SETTINGS__') return;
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
      const res = await rika('copy_or_move', { sources: clip.paths, target_dir: target, is_move: clip.is_cut });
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
    const isCloud = isInGDrive() || paths.every(isGDrivePath);
    const exec = async () => {
      try {
        if (isCloud) {
          const ids = paths.map(p => gdriveFolderIdOf(p));
          const res = await rika('gdrive_delete', { ids });
          state.selected.clear();
          showToast(`Удалено в корзину Google Диска: ${res.count}`);
          await refreshCurrentDir(true);
          return;
        }
        const res = await rika('delete_items', { paths });
        state.selected.clear();
        showToast(`Отправлено в Корзину: ${res.count}`);
        await refreshCurrentDir(true);
      } catch (err) {
        showToast(err.message);
      }
    };
    if (state.config.confirm_delete) {
      openModal(`
        <div class="simple-modal">
          <h3>Удалить в Корзину?</h3>
          <div style="font-size:13px;color:var(--on-surface-variant)">Выбрано элементов: <strong>${paths.length}</strong></div>
          <div class="modal-footer">
            <button class="pill-btn sm sl" id="delCancel">Отмена</button>
            <button class="pill-btn sm danger sl" id="delOk">Удалить</button>
          </div>
        </div>`);
      document.getElementById('delCancel').onclick = closeModal;
      document.getElementById('delOk').onclick = () => { closeModal(); exec(); };
    } else {
      await exec();
    }
  }

  async function doCompress(fmt, pathsOverride) {
    const target = currentPath();
    if (target === '__PC__' || target === '__SETTINGS__') return;
    const sources = pathsOverride || [...state.selected];
    if (!sources.length) return;
    const label = fmt === 'rar' ? 'WinRAR' : fmt === '7z' ? '7-Zip (.7z)' : 'ZIP';
    showToast(`Сжимаем в ${label}…`);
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
    showToast('Распаковка архива…');
    try {
      const res = await rika('extract_archive', { path: archivePath, into_subfolder: intoSubfolder });
      showToast(`Распаковано: ${baseNameOf(res.path)}`);
      await refreshCurrentDir(true);
    } catch (err) {
      showToast(err.message);
    }
  }

  async function doMoveToNewFolder(pathsOverride) {
    const parent = currentPath();
    if (parent === '__PC__' || parent === '__SETTINGS__') return;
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
    if (!parentDir || parentDir === '__PC__' || parentDir === '__SETTINGS__') { showToast('Откройте диск или папку'); return; }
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
      if (isGDrivePath(oldPath)) {
        await rika('gdrive_rename', { file_id: gdriveFolderIdOf(oldPath), new_name: newName.trim() });
        showToast(`Переименовано в Google Диске: ${newName.trim()}`);
        await refreshCurrentDir(true);
        return;
      }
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
     NETWORK DRIVE & GOOGLE DRIVE CONNECTION MODAL
     ===================================================================== */
  async function openConnectModal(initialTab = 'network') {
    await refreshNetworkAndCloud();
    let activeTabMode = initialTab;

    const renderModal = () => {
      const letters = state.availableLetters.length ? state.availableLetters : ['Z:', 'Y:', 'X:', 'W:', 'V:', 'G:'];
      const clouds = allCloudDrives();
      const env = state.cloudEnv;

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
                    ${letters.map(l => `<option value="${l}">${l}</option>`).join('')}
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
              <!-- DIRECT CLOUD-ONLY GOOGLE DRIVE (NO LOCAL SYNC!) -->
              <div class="cloud-card" style="flex-direction:column;align-items:stretch;gap:10px;border-color:color-mix(in oklab, var(--primary) 42%, var(--outline-soft))">
                <div style="display:flex;align-items:center;justify-content:space-between;gap:10px">
                  <div class="cloud-card-left">
                    ${ICONS.gdrive}
                    <div style="min-width:0">
                      <div class="cloud-card-title">Облачный Google Диск (без сохранения на ПК)</div>
                      <div class="cloud-card-sub">Закидывайте файлы прямо в облако и скачивайте только нужные — без синхронизации</div>
                    </div>
                  </div>
                  ${state.config.gdrive_auth?.connected ? `<span class="meta-pill" style="background:var(--primary-container);color:var(--on-primary-container)">Подключён</span>` : ''}
                </div>

                ${state.config.gdrive_auth?.connected ? `
                  <div style="display:flex;align-items:center;justify-content:space-between;gap:10px;padding:8px 10px;border-radius:10px;background:var(--surface-container)">
                    <div style="min-width:0">
                      <div style="font-size:12.5px;font-weight:600">${escapeHtml(state.config.gdrive_auth.email || 'Google Диск')}</div>
                      <div style="font-size:11px;color:var(--on-surface-variant)" class="num">Занято ${formatSize(state.config.gdrive_auth.used_bytes)} из ${formatSize(state.config.gdrive_auth.limit_bytes || 15 * 1024 * 1024 * 1024)}</div>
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
                      <input class="field-input" id="gdClientId" value="${escapeHtml(state.config.gdrive_auth?.client_id || '')}" placeholder="12345...apps.googleusercontent.com" />
                    </div>
                    <div class="field-box">
                      <label class="field-label">Client Secret (если есть)</label>
                      <input class="field-input" id="gdClientSecret" type="password" value="${escapeHtml(state.config.gdrive_auth?.client_secret || '')}" placeholder="GOCSPX-..." />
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
                    <div class="cloud-card-title">Локальная папка / Google Drive для ПК (режим стриминга)</div>
                    <div class="cloud-card-sub">${env.has_gdrive_desktop ? 'Google Drive для ПК установлен' : 'Выбрать смонтированный диск (G:\\) или запустить клиент'}</div>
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
                    <div class="cloud-card-title">Монтирование через rclone (без хранения на ПК)</div>
                    <span class="meta-pill">rclone найден</span>
                  </div>
                  ${env.rclone_remotes.length ? `
                    <div class="form-grid">
                      <select class="st-select" id="ncRcloneLetter" style="min-width:0;width:100%">
                        ${letters.map(l => `<option value="${l}">${l}</option>`).join('')}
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
      const dlG = document.getElementById('ncDownloadGdrive');
      if (dlG) dlG.onclick = () => rika('open_url', { url: 'https://www.google.com/drive/download/' });
      const webG = document.getElementById('ncWebGdrive');
      if (webG) webG.onclick = () => rika('open_url', { url: 'https://drive.google.com/' });

      const openCloudGd = document.getElementById('ncOpenCloudGdrive');
      if (openCloudGd) openCloudGd.onclick = () => { closeModal(); navigateTo('__GDRIVE__/root'); };

      const disconnCloudGd = document.getElementById('ncDisconnCloudGdrive');
      if (disconnCloudGd) disconnCloudGd.onclick = async () => {
        await rika('gdrive_disconnect');
        state.config.gdrive_auth = { connected: false, email: '', client_id: '', client_secret: '', access_token: '', refresh_token: '', expires_at: 0, used_bytes: 0, limit_bytes: 0 };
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
          const auth = await rika('gdrive_connect_oauth', { client_id: cid, client_secret: csec });
          state.config.gdrive_auth = auth;
          closeModal();
          showToast(`Google Диск подключён (${auth.email})`);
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
          const auth = await rika('gdrive_connect_token', { token: tok });
          state.config.gdrive_auth = auth;
          closeModal();
          showToast(`Google Диск подключён (${auth.email})`);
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
     RICO PENGUIN EASTER EGG ("Кабум? — Да, Рико, кабум!")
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
        <div class="rico-sub">Секретная пасхалка Rika · вы нашли легендарного Рико 🐧</div>
        <div style="display:flex;gap:8px;justify-content:center;flex-wrap:wrap;margin-top:2px">
          <button class="pill-btn sm tonal sl" id="ricoKaboomBtn">💥 Ещё раз КАБУМ!</button>
          <button class="pill-btn sm outline sl" id="ricoSetBgBtn">🖼️ На фон боковой панели</button>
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
      state.config.sidebar_bg_photo_path = '__RICO_BG__';
      state.config.sidebar_bg_blur = 3;
      state.config.sidebar_bg_dim = 48;
      state.config.sidebar_opacity = 62;
      applyThemeAndBackdrop();
      persistConfig();
      closeModal();
      render();
      showToast('Рико теперь охраняет вашу боковую панель! 🐧');
    };
  }

  /* =====================================================================
     CUSTOM PROPERTIES DIALOG (WITH 7-ZIP + RUST ANALYTICS)
     ===================================================================== */
  async function openPropertiesDialog(targetPath) {
    if (!targetPath || targetPath === '__PC__' || targetPath === '__SETTINGS__') return;
    openModal(`
      <div class="props-dialog" style="width:460px;align-items:center;padding:34px 24px">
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
                  <span class="nav-sec-title">Самые тяжёлые файлы внутри</span>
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
     CUSTOM SPLIT-ISLAND CONTEXT MENU (WITH 7-ZIP)
     ===================================================================== */
  function showContextMenu(x, y, entry) {
    const menu = document.getElementById('ctxMenu');
    const curDir = currentPath();
    const cfg = state.config;
    const flipLeft = x + 520 > window.innerWidth;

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
            <button class="ctx-item sl" style="color:var(--error)" data-ctx="delete">${ICONS.trash} <span>Удалить в корзину Диска</span></button>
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
      const mw = menu.offsetWidth || 288;
      const mh = menu.offsetHeight || 220;
      menu.style.left = Math.max(8, Math.min(x, window.innerWidth - mw - 10)) + 'px';
      menu.style.top  = Math.max(8, Math.min(y, window.innerHeight - mh - 10)) + 'px';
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
          else if (a === 'delete') doDelete(entry ? [entry.path] : undefined);
          else if (a === 'refresh') refreshCurrentDir(false);
        };
      });
      return;
    }

    if (entry) {
      const isFolder = entry.is_dir;
      const isArchive = !isFolder && ['zip', '7z', 'rar', 'tar', 'gz', 'tgz', 'xz', 'bz2', 'iso', 'cab'].includes(entry.ext);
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
            ${cfg.ctx_show_terminal ? `<button class="ctx-item sl" data-ctx="terminal">${ICONS.terminal} <span>Открыть в Терминале</span></button>` : ''}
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
              ${cfg.ctx_show_explorer ? `<button class="ctx-item sl" data-ctx="show-win">${ICONS.explorer} <span>Показать в Проводнике</span></button>` : ''}
              ${isFolder ? `<button class="ctx-item sl" data-ctx="search-in">${ICONS.search} <span>Поиск в этой папке</span></button>` : ''}
              <button class="ctx-item sl" data-ctx="dup">${ICONS.copy} <span>Дублировать здесь</span></button>
              ${!isFolder && cfg.ctx_show_sha ? `<button class="ctx-item sl" data-ctx="sha">${ICONS.fileCode} <span>Копировать SHA-256</span></button>` : ''}
              <button class="ctx-item sl" data-ctx="win-props">${ICONS.explorer} <span>Свойства Windows</span></button>
            </div>
          </div>
        </div>
      `;
    } else {
      const canEdit = curDir !== '__PC__' && curDir !== '__SETTINGS__';
      menu.innerHTML = `
        <div class="ctx-island">
          ${canEdit ? `
            <button class="ctx-item accent sl" data-ctx="new-folder">${ICONS.newFolder} <span>Создать папку</span></button>
            <button class="ctx-item sl" data-ctx="new-txt">${ICONS.fileText} <span>Создать текстовый файл</span></button>
            <button class="ctx-item sl" data-ctx="paste">${ICONS.paste} <span>Вставить (Ctrl+V)</span></button>
            <button class="ctx-item sl" data-ctx="pin-cur">${isPinned(curDir) ? ICONS.pinFill : ICONS.pin} <span>${isPinned(curDir) ? 'Убрать из избранного' : 'Закрепить в избранном'}</span></button>
            ${cfg.ctx_show_terminal ? `<button class="ctx-item sl" data-ctx="terminal">${ICONS.terminal} <span>Открыть в Терминале</span></button>` : ''}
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
    const mw = menu.offsetWidth || 288;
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
        const entries = getVisibleEntries();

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
        else if (a === 'arc-7z') doCompress('7z', activePaths);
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
     SORTING & VISIBLE ENTRIES
     ===================================================================== */
  function getVisibleEntries() {
    if (state.config.search_subfolders && state.search.trim() && Array.isArray(state.subSearchResults)) {
      return sortEntries([...state.subSearchResults]);
    }
    if (!state.listing) return [];
    let list = [...state.listing.entries];
    if (state.search.trim()) {
      const q = state.config.search_case_sensitive ? state.search.trim() : state.search.trim().toLowerCase();
      list = list.filter(e => {
        const name = state.config.search_case_sensitive ? e.name : e.name.toLowerCase();
        return name.includes(q);
      });
    }
    return sortEntries(list);
  }

  function sortEntries(list) {
    const cfg = state.config;
    const fp = cfg.smart_folder_split ? 'before' : (cfg.folders_placement || 'before');
    list.sort((a, b) => {
      if (fp === 'before' && a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
      if (fp === 'after' && a.is_dir !== b.is_dir) return a.is_dir ? 1 : -1;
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
     SETTINGS SECTIONS + FULL SEARCHABLE CATALOG
     ===================================================================== */
  const SETTINGS_SECTIONS = [
    { id: 'appearance', label: 'Оформление',        icon: ICONS.contrast },
    { id: 'files',      label: 'Файлы и папки',     icon: ICONS.docs },
    { id: 'sorting',    label: 'Сортировка и вид',  icon: ICONS.sort },
    { id: 'startup',    label: 'Запуск',            icon: ICONS.power },
    { id: 'search',     label: 'Поиск',             icon: ICONS.search },
    { id: 'context',    label: 'Контекстное меню',  icon: ICONS.menuBox },
    { id: 'shortcuts',  label: 'Горячие клавиши',   icon: ICONS.bolt },
    { id: 'network',    label: 'Сеть и облако',     icon: ICONS.globe },
    { id: 'about',      label: 'О программе',       icon: ICONS.info }
  ];

  function buildSettingsSearchIndex() {
    const cfg = state.config;
    const toggleRow = (key, title, sub, icon = ICONS.settings) => `
      <div class="st-row">
        <div class="st-row-left">
          <span class="st-row-ico">${icon}</span>
          <div class="st-row-text"><span class="st-row-title">${title}</span>${sub ? `<span class="st-row-sub">${sub}</span>` : ''}</div>
        </div>
        <div class="st-row-right">
          <button data-st-toggle="${key}"><span class="m3-switch ${cfg[key] ? 'on' : ''}"></span></button>
        </div>
      </div>`;

    const selectRow = (key, title, sub, options, icon = ICONS.settings) => `
      <div class="st-row">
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

    return [
      { sec: 'appearance', title: 'Тема (Светлая, Тёмная, Тёмно-серая, Системная)', kw: 'theme тема светлая темная серая системная dark light system', html: selectRow('theme', 'Тема оформления', 'Светлая, тёмная, тёмно-серая или системная Windows', [['light','Светлая'],['dark','Тёмная'],['dark_gray','Тёмно-серая'],['system','Системная']], ICONS.contrast) },
      { sec: 'appearance', title: 'Акцентный цвет', kw: 'accent color цвет акцент фиолетовый синий hex custom purple orange blue green', html: selectRow('accent_preset', 'Акцентный цвет', 'Выделение, фокус и кнопки', ACCENT_PRESETS.map(a => [a.id, a.label]), ICONS.droplet) },
      { sec: 'appearance', title: 'Тема боковой панели, фото и размытие', kw: 'sidebar theme tint photo blur dim боковая панель цвет фото размытие затемнение фон оттенок обсидиан стекло гранит океан изумруд background tint', html: selectRow('sidebar_theme', 'Тема боковой и верхней панели', 'Цвет, оттенок и фоновое фото боковой панели', SIDEBAR_THEMES.map(s => [s.id, s.label]), ICONS.sidebar) },
      { sec: 'appearance', title: 'Показывать OneDrive в боковой панели', kw: 'onedrive уандрайв убрать скрыть боковая панель облако cloud', html: toggleRow('show_onedrive', 'Показывать OneDrive в боковой панели', 'Отключите, чтобы скрыть OneDrive из левой панели', ICONS.onedrive) },
      { sec: 'appearance', title: 'Стиль боковой панели', kw: 'sidebar style layout сетка arke rika классическая боковая панель', html: selectRow('sidebar_style', 'Стиль боковой панели', 'Современная сетка (Arke) или классический список Rika', [['modern','Сетка (Arke)'],['classic','Классическая (Rika)']], ICONS.sidebar) },
      { sec: 'appearance', title: 'Фоновое изображение и размытие', kw: 'background image photo blur dim фон фото картинка размытие затемнение', html: `<div class="st-row"><div class="st-row-left"><span class="st-row-ico">${ICONS.fileImage}</span><div class="st-row-text"><span class="st-row-title">Фоновое изображение</span><span class="st-row-sub">${cfg.bg_photo_path ? escapeHtml(baseNameOf(cfg.bg_photo_path)) : 'Не выбрано'}</span></div></div><div class="st-row-right"><button class="pill-btn sm tonal sl" data-st-act="pick-bg">Выбрать фото…</button>${cfg.bg_photo_path ? `<button class="pill-btn sm danger sl" data-st-act="clear-bg">Убрать</button>` : ''}</div></div>` },
      { sec: 'appearance', title: 'Шрифт интерфейса', kw: 'font шрифт onest segoe unbounded mono', html: selectRow('font_family', 'Шрифт', 'Rika File Explorer Aa 123', [['default','Onest (По умолчанию)'],['segoe','Segoe UI'],['system','Системный'],['unbounded','Unbounded'],['mono','Cascadia Mono']], ICONS.font) },
      { sec: 'appearance', title: 'Масштаб интерфейса', kw: 'scale zoom масштаб размер интерфейса 90 100 110 120', html: selectRow('ui_scale', 'Масштаб интерфейса', 'Размер элементов окна', [['90','90%'],['100','100%'],['110','110%'],['120','120%']], ICONS.apps) },
      { sec: 'appearance', title: 'Плотность списка', kw: 'density list плотность компактная стандартная свободная', html: selectRow('list_density', 'Плотность списка', 'Высота строк в списке файлов', [['compact','Компактная'],['standard','Стандартная'],['comfortable','Свободная']], ICONS.viewList) },
      { sec: 'appearance', title: 'Одна вкладка на папку', kw: 'tabs вкладки одна вкладка one tab per folder', html: toggleRow('one_tab_per_folder', 'Одна вкладка на папку', 'Переключаться на открытую вкладку вместо дублирования', ICONS.split) },
      { sec: 'appearance', title: 'Действие Ctrl+T', kw: 'ctrl+t новая вкладка new tab', html: selectRow('ctrl_t_mode', 'Ctrl+T', 'Что открывать в новой вкладке', [['pc','Этот компьютер'],['current','Текущую папку'],['home','Домашнюю папку']], ICONS.plus) },
      { sec: 'appearance', title: 'Закрытие последней вкладки', kw: 'close tab последняя вкладка закрыть окно', html: selectRow('last_tab_action', 'При закрытии последней вкладки', 'Поведение окна', [['close','Закрыть окно'],['pc','Открыть «Этот компьютер»']], ICONS.close) },
      { sec: 'appearance', title: 'Корзина в боковой панели', kw: 'recycle bin корзина боковая панель', html: toggleRow('show_recycle_bin', 'Показывать Корзину в боковой панели', 'Быстрый доступ к Корзине Windows', ICONS.trash) },

      { sec: 'files', title: 'Скрытые и системные файлы', kw: 'hidden system скрытые системные файлы', html: toggleRow('show_hidden', 'Показывать скрытые и системные файлы', 'Файлы с атрибутами Hidden и System', ICONS.eye) },
      { sec: 'files', title: 'Показывать расширения файлов', kw: 'extensions расширения файлов .txt .rs', html: toggleRow('show_extensions', 'Показывать расширения файлов', 'Отображать .txt, .png, .7z в именах', ICONS.fileCode) },
      { sec: 'files', title: 'Миниатюры изображений', kw: 'thumbnails preview миниатюры превью картинки', html: toggleRow('show_thumbnails', 'Миниатюры изображений в плитках', 'Загружать превью фото в режиме плиток', ICONS.fileImage) },
      { sec: 'files', title: 'Открытие одиночным кликом', kw: 'single click double click клик открытие', html: toggleRow('single_click_open', 'Открывать папки и файлы одним кликом', 'Вместо двойного клика', ICONS.folderOpen) },
      { sec: 'files', title: 'Подтверждение удаления', kw: 'confirm delete подтверждение удаление корзина', html: toggleRow('confirm_delete', 'Подтверждать удаление в Корзину', 'Спрашивать перед отправкой файлов в Корзину', ICONS.trash) },

      { sec: 'sorting', title: 'Режим просмотра', kw: 'view mode вид таблица список плитки компактный details grid', html: selectRow('view_mode', 'Вид по умолчанию', 'Список, плитки или компактный', [['list','Таблица (Список)'],['grid','Плитки'],['compact','Компактный']], ICONS.viewList) },
      { sec: 'sorting', title: 'Сортировка по столбцу', kw: 'sort сортировка имя дата размер тип name date size type', html: selectRow('sort_by', 'Сортировать по', 'Для папок без собственной сортировки', [['name','Имя'],['modified','Дата изменения'],['size','Размер'],['type','Тип']], ICONS.sort) },
      { sec: 'sorting', title: 'Порядок сортировки', kw: 'order ascending descending порядок возрастанию убыванию', html: selectRow('sort_asc', 'Порядок сортировки', 'Направление сортировки', [['true','По возрастанию'],['false','По убыванию']], ICONS.up) },
      { sec: 'sorting', title: 'Расположение папок', kw: 'folders before files папки перед файлами после', html: selectRow('folders_placement', 'Папки', 'Расположение папок относительно файлов', [['before','Перед файлами'],['mixed','Вместе с файлами'],['after','После файлов']], ICONS.folder) },
      { sec: 'sorting', title: 'Запоминать вид для каждой папки', kw: 'remember folder views запоминать вид папки', html: toggleRow('remember_folder_views', 'Запоминать вид для каждой папки', 'Папки открываются с последним выбранным видом и сортировкой', ICONS.folderOpen) },
      { sec: 'sorting', title: 'Видимые столбцы таблицы', kw: 'visible columns столбцы колонки дата создания тип размер расширение атрибуты', html: `<div class="st-row"><div class="st-row-left"><span class="st-row-ico">${ICONS.columns}</span><div class="st-row-text"><span class="st-row-title">Видимые столбцы</span><span class="st-row-sub">Имя отображается всегда</span></div></div><div class="col-chips-wrap">${[['modified','Дата изм.'],['created','Дата созд.'],['type','Тип'],['size','Размер'],['ext','Расширение'],['attrs','Атрибуты']].map(([k, l]) => `<button class="col-chip ${(cfg.visible_columns || []).includes(k) ? 'on' : ''}" data-st-col="${k}">${l}</button>`).join('')}</div></div>` },
      { sec: 'sorting', title: 'Формат даты', kw: 'date format формат даты iso', html: selectRow('date_format', 'Формат даты', 'Как отображать дату в списке', [['full','Полный (01.12.2026 23:45)'],['iso','ISO (2026/12/01 23:45)'],['short','Короткий (01.12.26)']], ICONS.clock) },
      { sec: 'sorting', title: 'Единицы размера файлов', kw: 'file size units 1024 1000 binary si размер кб мб', html: selectRow('size_units', 'Единицы размера', 'Способ подсчёта КБ/МБ/ГБ', [['binary','1 КБ = 1024 байт (Windows)'],['si','1 КБ = 1000 байт (SI)']], ICONS.drive) },
      { sec: 'sorting', title: 'Группировать по дате', kw: 'group items date группировка дата сегодня вчера', html: toggleRow('group_by_date', 'Группировать элементы по дате', 'Сегодня, Вчера, На этой неделе…', ICONS.viewList) },
      { sec: 'sorting', title: 'Папки и файлы отдельными блоками', kw: 'smart folder split разделять папки файлы', html: toggleRow('smart_folder_split', 'Разделять папки и файлы на блоки', 'Отдельные сворачиваемые секции Папки и Файлы', ICONS.folder) },

      { sec: 'startup', title: 'Стартовая папка при запуске', kw: 'startup запуск стартовая папка последний путь этот компьютер', html: selectRow('startup_mode', 'При запуске открывать', 'Какой раздел показывать в первой вкладке', [['last','Последнюю открытую папку'],['pc','Этот компьютер'],['home','Домашнюю папку']], ICONS.power) },
      { sec: 'startup', title: 'Правая панель по умолчанию', kw: 'preview dual pane превью вторая панель правая', html: selectRow('right_mode', 'Правая панель', 'Режим панели справа', [['preview','Предпросмотр'],['dual','Две панели'],['hidden','Скрыта']], ICONS.eye) },

      { sec: 'search', title: 'Живой поиск при вводе', kw: 'live search живой поиск фильтрация', html: toggleRow('search_live', 'Живой поиск при вводе', 'Фильтровать файлы мгновенно без нажатия Enter', ICONS.search) },
      { sec: 'search', title: 'Поиск во вложенных папках', kw: 'subfolders recursive вложенные папки рекурсивный поиск', html: toggleRow('search_subfolders', 'Искать во вложенных папках', 'Рекурсивный поиск по подпапкам через Rust', ICONS.folderOpen) },
      { sec: 'search', title: 'Учитывать регистр при поиске', kw: 'case sensitive регистр поиск', html: toggleRow('search_case_sensitive', 'Учитывать регистр букв', 'Различать заглавные и строчные символы', ICONS.font) },

      { sec: 'context', title: 'Открыть в Терминале в меню', kw: 'context menu terminal терминал контекстное меню', html: toggleRow('ctx_show_terminal', 'Показывать «Открыть в Терминале»', 'В контекстном меню папок', ICONS.terminal) },
      { sec: 'context', title: 'Сжатие 7-Zip (.7z) в меню', kw: '7zip 7z архив сжатие контекстное меню', html: toggleRow('ctx_show_7z', 'Показывать сжатие в 7-Zip (.7z)', 'Встроенный движок + 7z.exe', ICONS.fileArchive) },
      { sec: 'context', title: 'Сжатие WinRAR (.rar) в меню', kw: 'winrar rar архив контекстное меню', html: toggleRow('ctx_show_rar', 'Показывать сжатие в WinRAR (.rar)', 'Если установлен WinRAR', ICONS.archive) },
      { sec: 'context', title: 'Копировать SHA-256 в меню', kw: 'sha256 hash хэш контекстное меню', html: toggleRow('ctx_show_sha', 'Показывать «Копировать SHA-256»', 'В подменю дополнительных опций файла', ICONS.fileCode) },
      { sec: 'context', title: 'Показать в Проводнике Windows', kw: 'explorer проводник windows контекстное меню', html: toggleRow('ctx_show_explorer', 'Показывать «Показать в Проводнике»', 'Открытие файла в стандартном Explorer', ICONS.explorer) },

      { sec: 'network', title: 'Подключить сетевой диск (SMB / WebDAV)', kw: 'network drive smb unc webdav сетевой диск подключить', html: `<div class="st-row"><div class="st-row-left"><span class="st-row-ico">${ICONS.globe}</span><div class="st-row-text"><span class="st-row-title">Подключить сетевой диск</span><span class="st-row-sub">SMB (\\\\server\\share), WebDAV или сетевой ярлык</span></div></div><div class="st-row-right"><button class="pill-btn sm primary sl" data-st-act="connect-net">Подключить…</button></div></div>` },
      { sec: 'network', title: 'Подключить Google Диск', kw: 'google drive gdrive гугл драйв гугл диск облако cloud onedrive', html: `<div class="st-row"><div class="st-row-left"><span class="st-row-ico">${ICONS.gdrive}</span><div class="st-row-text"><span class="st-row-title">Подключить Google Диск</span><span class="st-row-sub">Автоопределение Google Drive для ПК, выбор папки или rclone</span></div></div><div class="st-row-right"><button class="pill-btn sm tonal sl" data-st-act="connect-gdrive">Настроить…</button></div></div>` },

      { sec: 'about', title: 'Файл настроек (config.json)', kw: 'settings file config json файл настроек', html: `<div class="st-row"><div class="st-row-left"><span class="st-row-ico">${ICONS.docs}</span><div class="st-row-text"><span class="st-row-title">Файл настроек</span><span class="st-row-sub">${escapeHtml(state.configPath)}</span></div></div><div class="st-row-right"><button class="pill-btn sm outline sl" data-st-act="show-config">Показать файл</button></div></div>` },
      { sec: 'about', title: 'Экспорт и импорт настроек', kw: 'backup export import экспорт импорт резервная копия', html: `<div class="st-row"><div class="st-row-left"><span class="st-row-ico">${ICONS.archive}</span><div class="st-row-text"><span class="st-row-title">Резервная копия настроек</span><span class="st-row-sub">Перенос конфигурации на другой компьютер</span></div></div><div class="st-row-right"><button class="pill-btn sm outline sl" data-st-act="export-cfg">Экспорт</button><button class="pill-btn sm outline sl" data-st-act="import-cfg">Импорт</button></div></div>` },
      { sec: 'about', title: 'Сбросить все настройки', kw: 'reset сброс настроек по умолчанию', html: `<div class="st-row"><div class="st-row-left"><span class="st-row-ico">${ICONS.trash}</span><div class="st-row-text"><span class="st-row-title">Сбросить настройки Rika</span><span class="st-row-sub">Вернуть все параметры к значениям по умолчанию</span></div></div><div class="st-row-right"><button class="pill-btn sm danger-outline sl" data-st-act="reset-cfg">Сбросить…</button></div></div>` },
      { sec: 'about', title: 'Пингвин Рико — Кабум?', kw: 'рико riko rico кабум kaboom пингвин penguin пасхалка easter', html: `<div class="st-row"><div class="st-row-left"><span class="st-row-ico">${ICONS.bolt}</span><div class="st-row-text"><span class="st-row-title">🐧 Кабум? — Секретный протокол Рико</span><span class="st-row-sub">Пасхалка проводника Rika</span></div></div><div class="st-row-right"><button class="pill-btn sm primary sl" data-st-act="rico-easter">💥 Кабум!</button></div></div>` }
    ];
  }

  function renderThemePreviewCard(id, label, active) {
    const pal = {
      light:     { outer: '#f4f4f7', sb: '#e6e7ec', main: '#ffffff', ink: '#18181b', accent: 'var(--primary)' },
      dark:      { outer: '#111116', sb: '#181820', main: '#22222b', ink: '#e4e4e7', accent: 'var(--primary)' },
      dark_gray: { outer: '#1d1d21', sb: '#26262b', main: '#303037', ink: '#e4e4e7', accent: 'var(--primary)' },
      system:    { outer: 'linear-gradient(90deg, #f4f4f7 50%, #141419 50%)', sb: 'rgba(128,128,140,.22)', main: 'rgba(128,128,140,.18)', ink: '#a1a1aa', accent: 'var(--primary)' }
    }[id];
    return `
      <button class="visual-card ${active ? 'active' : ''}" data-st-theme="${id}">
        <div class="vc-preview" style="background:${pal.outer};color:${pal.ink}">
          <div class="vc-sb" style="background:${pal.sb}"><i></i><i></i><i></i></div>
          <div class="vc-main" style="background:${pal.main}">
            <div class="vc-bar" style="background:${pal.ink};opacity:.65"></div>
            <div class="vc-lines"><i></i><i style="width:72%"></i></div>
            <div class="vc-pill" style="background:${pal.accent}"></div>
          </div>
        </div>
        <div class="vc-label">${label}</div>
      </button>`;
  }

  function renderAccentPreviewCard(preset, active) {
    return `
      <button class="visual-card ${active ? 'active' : ''}" data-st-accent="${preset.id}">
        <div class="vc-preview" style="background:#141418;color:#d4d4d8">
          <div class="vc-sb" style="background:#1c1c22"><i></i><i></i><i></i></div>
          <div class="vc-main" style="background:#212128;border-top:3px solid ${preset.hex}">
            <div class="vc-bar" style="background:#a1a1aa;opacity:.55"></div>
            <div class="vc-lines"><i></i><i style="width:65%"></i></div>
            <div class="vc-pill" style="background:${preset.hex}"></div>
          </div>
        </div>
        <div class="vc-label">${preset.label}</div>
      </button>`;
  }

  function renderSidebarThemeCard(st, active) {
    return `
      <button class="visual-card ${active ? 'active' : ''}" data-st-sbtheme="${st.id}">
        <div class="vc-preview" style="background:${st.main};color:#e4e4e7">
          <div class="vc-sb" style="background:${st.bg};border:1px solid rgba(255,255,255,.1)"><i></i><i></i><i></i></div>
          <div class="vc-main" style="background:rgba(255,255,255,.04)">
            <div class="vc-bar" style="background:${st.accent};opacity:.8"></div>
            <div class="vc-lines"><i></i><i style="width:70%"></i></div>
          </div>
        </div>
        <div class="vc-label">${st.label}</div>
      </button>`;
  }

  function renderSettingsMainHtml() {
    const cfg = state.config;
    const q = state.settingsSearch.trim().toLowerCase();

    // CONTEXTUAL SETTINGS SEARCH!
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
            <button class="pill-btn sm sl" style="background:rgba(0,0,0,.22);color:inherit" data-st-act="clear-st-search">Сбросить поиск</button>
          </div>
          ${matches.length ? `
            <div class="st-card">
              ${matches.map(m => `
                <div style="position:relative">
                  <div style="padding:8px 16px 0;display:flex;align-items:center;justify-content:space-between">
                    <button class="st-sec-tag" style="margin-left:0" data-st-jump="${m.sec}">${secName(m.sec)} ›</button>
                  </div>
                  ${m.html}
                </div>
              `).join('')}
            </div>
          ` : `
            <div style="padding:48px 16px;text-align:center;color:var(--on-surface-variant)">
              <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--on-surface);margin-bottom:6px">Ничего не найдено</div>
              <div style="font-size:12.5px">Попробуйте запросы: «тема», «боковая панель», «цвет», «7z», «гугл», «шрифт», «столбцы».</div>
            </div>
          `}
        </div>`;
    }

    const sec = state.settingsSection;
    const exp = state.settingsExpanded;

    if (sec === 'appearance') {
      const themeNames = { light: 'Светлая', dark: 'Тёмная', dark_gray: 'Тёмно-серая', system: 'Системная' };
      const curAcc = ACCENT_PRESETS.find(a => a.id === cfg.accent_preset);
      const curAccLabel = curAcc ? curAcc.label : 'Свой';
      const curAccHex = curAcc ? curAcc.hex : (cfg.custom_hex || hueToApproxHex(cfg.hue));
      const curSbTheme = SIDEBAR_THEMES.find(s => s.id === cfg.sidebar_theme) || SIDEBAR_THEMES[0];
      const hasPhoto = Boolean(cfg.bg_photo_path);

      return `
        <div class="st-inner">
          <h1 class="st-page-title">Оформление</h1>
          <div class="st-group-label">Тема и цвет</div>

          <div class="st-card">
            <!-- Theme -->
            <div class="st-row expandable" data-st-exp="theme">
              <div class="st-row-left">
                <span class="st-row-ico">${ICONS.contrast}</span>
                <div class="st-row-text">
                  <span class="st-row-title">Тема</span>
                  <span class="st-row-sub">Светлая, тёмная, тёмно-серая или как в Windows</span>
                </div>
              </div>
              <div class="st-row-right">
                <span class="st-row-val">${themeNames[cfg.theme] || 'Тёмная'}</span>
                <span class="st-chev ${exp.theme ? 'open' : ''}">▾</span>
              </div>
            </div>
            ${exp.theme ? `
              <div class="st-expand-body">
                <div class="theme-cards-grid">
                  ${renderThemePreviewCard('light', 'Светлая', cfg.theme === 'light')}
                  ${renderThemePreviewCard('dark', 'Тёмная', cfg.theme === 'dark')}
                  ${renderThemePreviewCard('dark_gray', 'Тёмно-серая', cfg.theme === 'dark_gray')}
                  ${renderThemePreviewCard('system', 'Системная', cfg.theme === 'system')}
                </div>
              </div>` : ''}

            <!-- Accent Color -->
            <div class="st-row expandable" data-st-exp="accent">
              <div class="st-row-left">
                <span class="st-row-ico">${ICONS.droplet}</span>
                <div class="st-row-text">
                  <span class="st-row-title">Акцентный цвет</span>
                  <span class="st-row-sub">Выделение, фокус и активные кнопки</span>
                </div>
              </div>
              <div class="st-row-right">
                <span class="st-row-val"><i class="st-swatch-dot" style="background:${curAccHex}"></i> ${curAccLabel}</span>
                <span class="st-chev ${exp.accent ? 'open' : ''}">▾</span>
              </div>
            </div>
            ${exp.accent ? `
              <div class="st-expand-body">
                <div class="accent-cards-grid">
                  ${ACCENT_PRESETS.map(p => renderAccentPreviewCard(p, cfg.accent_preset === p.id)).join('')}
                </div>
                <div class="custom-accent-row">
                  <span>Свой цвет</span>
                  <input type="range" min="0" max="360" value="${cfg.hue}" class="m3-range hue-bar" id="stHueSlider" style="flex:1">
                  <input type="text" class="hex-input" id="stHexInput" value="${escapeHtml(cfg.custom_hex || curAccHex)}" maxlength="7" />
                </div>
              </div>` : ''}

            <!-- Sidebar & Topbar Theme (Same full customization as Background!) -->
            <div class="st-row expandable" data-st-exp="sidebarTheme">
              <div class="st-row-left">
                <span class="st-row-ico">${ICONS.sidebar}</span>
                <div class="st-row-text">
                  <span class="st-row-title">Тема боковой панели и шапки</span>
                  <span class="st-row-sub">Цвет, своё фото, размытие и плотность — как настройка фона</span>
                </div>
              </div>
              <div class="st-row-right">
                <span class="st-row-val"><i class="st-swatch-dot" style="background:${curSbTheme.bg}"></i> ${cfg.sidebar_bg_photo_path ? escapeHtml(baseNameOf(cfg.sidebar_bg_photo_path)) : curSbTheme.label}</span>
                <span class="st-chev ${exp.sidebarTheme ? 'open' : ''}">▾</span>
              </div>
            </div>
            ${exp.sidebarTheme ? `
              <div class="st-expand-body">
                <div class="sb-theme-grid">
                  ${SIDEBAR_THEMES.map(st => renderSidebarThemeCard(st, (cfg.sidebar_theme || 'default') === st.id)).join('')}
                </div>
                <div class="custom-accent-row">
                  <span>Свой оттенок панели</span>
                  <input type="range" min="0" max="360" value="${cfg.sidebar_hue ?? 272}" class="m3-range hue-bar" id="stSbHueSlider" style="flex:1">
                  <strong class="num" id="stSbHueVal" style="font-size:12px;color:var(--primary);min-width:34px;text-align:right">${cfg.sidebar_hue ?? 272}°</strong>
                </div>

                <div class="sp-sep"></div>
                <div style="display:flex;align-items:center;justify-content:space-between;gap:8px">
                  <span style="font-size:12.5px;font-weight:600">Фоновое фото боковой панели</span>
                  <div style="display:flex;gap:6px">
                    <button class="pill-btn sm tonal sl" data-st-act="pick-sb-bg">${ICONS.fileImage} Выбрать фото…</button>
                    ${cfg.sidebar_bg_photo_path ? `<button class="pill-btn sm danger sl" data-st-act="clear-sb-bg">Убрать</button>` : ''}
                  </div>
                </div>
                <div class="bg-preview-box">
                  ${cfg.sidebar_bg_photo_path ? `<img src="${localFileUrl(cfg.sidebar_bg_photo_path)}" alt="" style="filter:blur(var(--sb-blur))"><div class="bpb-veil" style="background:color-mix(in oklab, var(--surface-solid) calc(var(--sb-dim) * 100%), transparent)"></div>` : ''}
                  <span class="bpb-label">${cfg.sidebar_bg_photo_path ? escapeHtml(baseNameOf(cfg.sidebar_bg_photo_path)) : 'Сплошная тема боковой панели (без фото)'}</span>
                </div>
                <div class="slider-row">
                  <div class="slider-head"><span>Размытие фона панели (Blur)</span><strong class="num" id="stSbBlurVal">${cfg.sidebar_bg_blur ?? 14} px</strong></div>
                  <input type="range" min="0" max="32" value="${cfg.sidebar_bg_blur ?? 14}" class="m3-range" id="stSbBlurSlider" ${cfg.sidebar_bg_photo_path ? '' : 'disabled style="opacity:.45"'}>
                </div>
                <div class="slider-row">
                  <div class="slider-head"><span>Затемнение боковой панели</span><strong class="num" id="stSbDimVal">${cfg.sidebar_bg_dim ?? 42}%</strong></div>
                  <input type="range" min="0" max="85" value="${cfg.sidebar_bg_dim ?? 42}" class="m3-range" id="stSbDimSlider" ${cfg.sidebar_bg_photo_path ? '' : 'disabled style="opacity:.45"'}>
                </div>
                <div class="slider-row">
                  <div class="slider-head"><span>Плотность боковой панели</span><strong class="num" id="stSbAlphaVal">${cfg.sidebar_opacity ?? 84}%</strong></div>
                  <input type="range" min="45" max="100" value="${cfg.sidebar_opacity ?? 84}" class="m3-range" id="stSbAlphaSlider" ${cfg.sidebar_bg_photo_path ? '' : 'disabled style="opacity:.45"'}>
                </div>
              </div>` : ''}
          </div>

          <div class="st-group-label">Макет и фон</div>
          <div class="st-card">
            <!-- Background image -->
            <div class="st-row expandable" data-st-exp="bgImage">
              <div class="st-row-left">
                <span class="st-row-ico">${ICONS.fileImage}</span>
                <div class="st-row-text">
                  <span class="st-row-title">Фоновое изображение</span>
                  <span class="st-row-sub">Отображается за списком файлов с размытием</span>
                </div>
              </div>
              <div class="st-row-right">
                <span class="st-row-val">${hasPhoto ? escapeHtml(baseNameOf(cfg.bg_photo_path)) : 'Нет'}</span>
                <span class="st-chev ${exp.bgImage ? 'open' : ''}">▾</span>
              </div>
            </div>
            ${exp.bgImage ? `
              <div class="st-expand-body">
                <div style="display:flex;gap:8px;justify-content:flex-end">
                  <button class="pill-btn sm tonal sl" data-st-act="pick-bg">${ICONS.fileImage} Выбрать фото…</button>
                  ${hasPhoto ? `<button class="pill-btn sm danger sl" data-st-act="clear-bg">Убрать фото</button>` : ''}
                </div>
                <div class="bg-preview-box">
                  ${hasPhoto ? `<img src="${localFileUrl(cfg.bg_photo_path)}" alt=""><div class="bpb-veil"></div>` : ''}
                  <span class="bpb-label">${hasPhoto ? escapeHtml(baseNameOf(cfg.bg_photo_path)) : 'Сплошные поверхности (без фото)'}</span>
                </div>
                <div class="slider-row">
                  <div class="slider-head"><span>Размытие (Blur)</span><strong class="num" id="stBlurVal">${cfg.bg_blur} px</strong></div>
                  <input type="range" min="0" max="32" value="${cfg.bg_blur}" class="m3-range" id="stBlurSlider" ${hasPhoto ? '' : 'disabled style="opacity:.45"'}>
                </div>
                <div class="slider-row">
                  <div class="slider-head"><span>Затемнение фона</span><strong class="num" id="stDimVal">${cfg.bg_dim}%</strong></div>
                  <input type="range" min="0" max="85" value="${cfg.bg_dim}" class="m3-range" id="stDimSlider" ${hasPhoto ? '' : 'disabled style="opacity:.45"'}>
                </div>
                <div class="slider-row">
                  <div class="slider-head"><span>Плотность панелей</span><strong class="num" id="stAlphaVal">${cfg.surface_opacity}%</strong></div>
                  <input type="range" min="55" max="100" value="${cfg.surface_opacity}" class="m3-range" id="stAlphaSlider" ${hasPhoto ? '' : 'disabled style="opacity:.45"'}>
                </div>
              </div>` : ''}

            <!-- Font -->
            <div class="st-row">
              <div class="st-row-left">
                <span class="st-row-ico">${ICONS.font}</span>
                <div class="st-row-text">
                  <span class="st-row-title">Шрифт</span>
                  <span class="st-row-sub">Rika File Explorer Aa 123</span>
                </div>
              </div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="font_family">
                  <option value="default" ${cfg.font_family === 'default' ? 'selected' : ''}>Onest (По умолчанию)</option>
                  <option value="segoe" ${cfg.font_family === 'segoe' ? 'selected' : ''}>Segoe UI</option>
                  <option value="system" ${cfg.font_family === 'system' ? 'selected' : ''}>Системный</option>
                  <option value="unbounded" ${cfg.font_family === 'unbounded' ? 'selected' : ''}>Unbounded</option>
                  <option value="mono" ${cfg.font_family === 'mono' ? 'selected' : ''}>Cascadia Mono</option>
                </select>
              </div>
            </div>

            <!-- Scale & Density -->
            <div class="st-row">
              <div class="st-row-left">
                <span class="st-row-ico">${ICONS.viewList}</span>
                <div class="st-row-text"><span class="st-row-title">Масштаб интерфейса</span></div>
              </div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="ui_scale">
                  <option value="90" ${cfg.ui_scale === 90 ? 'selected' : ''}>90%</option>
                  <option value="100" ${cfg.ui_scale === 100 ? 'selected' : ''}>100%</option>
                  <option value="110" ${cfg.ui_scale === 110 ? 'selected' : ''}>110%</option>
                  <option value="120" ${cfg.ui_scale === 120 ? 'selected' : ''}>120%</option>
                </select>
              </div>
            </div>
            <div class="st-row">
              <div class="st-row-left">
                <span class="st-row-ico"></span>
                <div class="st-row-text"><span class="st-row-title">Плотность списка</span></div>
              </div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="list_density">
                  <option value="compact" ${cfg.list_density === 'compact' ? 'selected' : ''}>Компактная</option>
                  <option value="standard" ${cfg.list_density === 'standard' ? 'selected' : ''}>Стандартная</option>
                  <option value="comfortable" ${cfg.list_density === 'comfortable' ? 'selected' : ''}>Свободная</option>
                </select>
              </div>
            </div>

            <!-- Tabs & Sidebar -->
            <div class="st-row">
              <div class="st-row-left">
                <span class="st-row-ico">${ICONS.sidebar}</span>
                <div class="st-row-text"><span class="st-row-title">Стиль боковой панели</span></div>
              </div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="sidebar_style">
                  <option value="modern" ${cfg.sidebar_style === 'modern' ? 'selected' : ''}>Сетка (Arke)</option>
                  <option value="classic" ${cfg.sidebar_style === 'classic' ? 'selected' : ''}>Классическая (Rika)</option>
                </select>
              </div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico"></span><div class="st-row-text"><span class="st-row-title">Одна вкладка на папку</span></div></div>
              <div class="st-row-right"><button data-st-toggle="one_tab_per_folder"><span class="m3-switch ${cfg.one_tab_per_folder ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico"></span><div class="st-row-text"><span class="st-row-title">Ctrl+T</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="ctrl_t_mode">
                  <option value="pc" ${cfg.ctrl_t_mode === 'pc' ? 'selected' : ''}>Новая вкладка (Этот компьютер)</option>
                  <option value="current" ${cfg.ctrl_t_mode === 'current' ? 'selected' : ''}>Новая вкладка (Текущая папка)</option>
                  <option value="home" ${cfg.ctrl_t_mode === 'home' ? 'selected' : ''}>Новая вкладка (Домашняя)</option>
                </select>
              </div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico"></span><div class="st-row-text"><span class="st-row-title">При закрытии последней вкладки</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="last_tab_action">
                  <option value="close" ${cfg.last_tab_action === 'close' ? 'selected' : ''}>Закрыть окно</option>
                  <option value="pc" ${cfg.last_tab_action === 'pc' ? 'selected' : ''}>Открыть «Этот компьютер»</option>
                </select>
              </div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico"></span><div class="st-row-text"><span class="st-row-title">Показывать Корзину в боковой панели</span></div></div>
              <div class="st-row-right"><button data-st-toggle="show_recycle_bin"><span class="m3-switch ${cfg.show_recycle_bin ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico"></span><div class="st-row-text"><span class="st-row-title">Показывать OneDrive в боковой панели</span></div></div>
              <div class="st-row-right"><button data-st-toggle="show_onedrive"><span class="m3-switch ${cfg.show_onedrive !== false ? 'on' : ''}"></span></button></div>
            </div>

            <!-- Language -->
            <div class="st-row">
              <div class="st-row-left">
                <span class="st-row-ico">${ICONS.globe}</span>
                <div class="st-row-text"><span class="st-row-title">Язык</span></div>
              </div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="language">
                  <option value="ru" ${cfg.language === 'ru' ? 'selected' : ''}>Русский</option>
                  <option value="system" ${cfg.language === 'system' ? 'selected' : ''}>Системный</option>
                </select>
              </div>
            </div>
          </div>
        </div>`;
    }

    if (sec === 'sorting') {
      const cols = cfg.visible_columns || ['modified', 'type', 'size'];
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Сортировка и вид</h1>
          <div class="st-group-label">Новые вкладки</div>
          <div class="st-card">
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.viewList}</span><div class="st-row-text"><span class="st-row-title">Вид</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="view_mode">
                  <option value="list" ${cfg.view_mode === 'list' ? 'selected' : ''}>Таблица (Список)</option>
                  <option value="grid" ${cfg.view_mode === 'grid' ? 'selected' : ''}>Плитки</option>
                  <option value="compact" ${cfg.view_mode === 'compact' ? 'selected' : ''}>Компактный</option>
                </select>
              </div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.sort}</span><div class="st-row-text"><span class="st-row-title">Сортировать по</span><span class="st-row-sub">Для папок, которые вы ещё не сортировали</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="sort_by">
                  <option value="name" ${cfg.sort_by === 'name' ? 'selected' : ''}>Имя</option>
                  <option value="modified" ${cfg.sort_by === 'modified' ? 'selected' : ''}>Дата изменения</option>
                  <option value="size" ${cfg.sort_by === 'size' ? 'selected' : ''}>Размер</option>
                  <option value="type" ${cfg.sort_by === 'type' ? 'selected' : ''}>Тип</option>
                </select>
              </div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.up}</span><div class="st-row-text"><span class="st-row-title">Порядок</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="sort_asc">
                  <option value="true" ${cfg.sort_asc ? 'selected' : ''}>По возрастанию</option>
                  <option value="false" ${!cfg.sort_asc ? 'selected' : ''}>По убыванию</option>
                </select>
              </div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.folder}</span><div class="st-row-text"><span class="st-row-title">Папки</span></div></div>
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
          <div class="st-card">
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.folderOpen}</span><div class="st-row-text"><span class="st-row-title">Запоминать вид для каждой папки</span><span class="st-row-sub">Папки открываются с последним выбранным видом и сортировкой</span></div></div>
              <div class="st-row-right">
                <button class="pill-btn sm outline sl" data-st-act="reset-folder-views">Сбросить виды</button>
                <button data-st-toggle="remember_folder_views"><span class="m3-switch ${cfg.remember_folder_views ? 'on' : ''}"></span></button>
              </div>
            </div>
          </div>

          <div class="st-group-label">Режим таблицы</div>
          <div class="st-card">
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.columns}</span><div class="st-row-text"><span class="st-row-title">Видимые столбцы</span><span class="st-row-sub">Имя всегда отображается</span></div></div>
              <div class="col-chips-wrap">
                ${[['modified','Дата изменения'],['created','Дата создания'],['type','Тип'],['size','Размер'],['ext','Расширение'],['attrs','Атрибуты']].map(([k, l]) =>
                  `<button class="col-chip ${cols.includes(k) ? 'on' : ''}" data-st-col="${k}">${l}</button>`
                ).join('')}
              </div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.clock}</span><div class="st-row-text"><span class="st-row-title">Формат даты</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="date_format">
                  <option value="full" ${cfg.date_format === 'full' ? 'selected' : ''}>Полный (01.12.2026 23:45)</option>
                  <option value="iso" ${cfg.date_format === 'iso' ? 'selected' : ''}>ISO (2026/12/01 23:45)</option>
                  <option value="short" ${cfg.date_format === 'short' ? 'selected' : ''}>Короткий (01.12.26)</option>
                </select>
              </div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.drive}</span><div class="st-row-text"><span class="st-row-title">Единицы размера файлов</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="size_units">
                  <option value="binary" ${cfg.size_units === 'binary' ? 'selected' : ''}>1 КБ = 1024 байт (как в Windows)</option>
                  <option value="si" ${cfg.size_units === 'si' ? 'selected' : ''}>1 КБ = 1000 байт (SI)</option>
                </select>
              </div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.viewList}</span><div class="st-row-text"><span class="st-row-title">Группировать элементы по дате</span><span class="st-row-sub">Сегодня, Вчера, На этой неделе…</span></div></div>
              <div class="st-row-right"><button data-st-toggle="group_by_date"><span class="m3-switch ${cfg.group_by_date ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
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
          <div class="st-card">
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.eye}</span><div class="st-row-text"><span class="st-row-title">Показывать скрытые и системные файлы</span><span class="st-row-sub">Файлы с атрибутами Hidden и System в Windows</span></div></div>
              <div class="st-row-right"><button data-st-toggle="show_hidden"><span class="m3-switch ${cfg.show_hidden ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileCode}</span><div class="st-row-text"><span class="st-row-title">Показывать расширения файлов</span><span class="st-row-sub">Отображать .txt, .png, .7z в именах файлов</span></div></div>
              <div class="st-row-right"><button data-st-toggle="show_extensions"><span class="m3-switch ${cfg.show_extensions ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileImage}</span><div class="st-row-text"><span class="st-row-title">Миниатюры изображений</span><span class="st-row-sub">Показывать превью картинок в режиме плиток</span></div></div>
              <div class="st-row-right"><button data-st-toggle="show_thumbnails"><span class="m3-switch ${cfg.show_thumbnails ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.folderOpen}</span><div class="st-row-text"><span class="st-row-title">Открывать одиночным кликом</span><span class="st-row-sub">Открывать папки и файлы одним нажатием вместо двойного</span></div></div>
              <div class="st-row-right"><button data-st-toggle="single_click_open"><span class="m3-switch ${cfg.single_click_open ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.trash}</span><div class="st-row-text"><span class="st-row-title">Подтверждать удаление в Корзину</span><span class="st-row-sub">Показывать диалог подтверждения перед удалением</span></div></div>
              <div class="st-row-right"><button data-st-toggle="confirm_delete"><span class="m3-switch ${cfg.confirm_delete ? 'on' : ''}"></span></button></div>
            </div>
          </div>

          <div class="st-group-label">Поддержка архивов</div>
          <div class="st-card">
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileArchive}</span><div class="st-row-text"><span class="st-row-title">7-Zip (.7z, .tar, .gz, .xz, .iso)</span><span class="st-row-sub">${state.has7zipCli ? 'Найден системный 7z.exe + встроенный Rust-движок' : 'Работает встроенный Rust-движок (sevenz-rust) — 7z.exe не требуется'}</span></div></div>
              <div class="st-row-right"><span class="meta-pill" style="background:var(--primary-container);color:var(--on-primary-container)">Активно</span></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.archive}</span><div class="st-row-text"><span class="st-row-title">ZIP (.zip)</span><span class="st-row-sub">Встроенное быстрое сжатие и распаковка</span></div></div>
              <div class="st-row-right"><span class="meta-pill" style="background:var(--primary-container);color:var(--on-primary-container)">Активно</span></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.archive}</span><div class="st-row-text"><span class="st-row-title">WinRAR (.rar)</span><span class="st-row-sub">${state.hasWinrar ? 'WinRAR найден в системе' : 'Не установлен (распаковка .rar доступна через 7-Zip)'}</span></div></div>
              <div class="st-row-right"><span class="meta-pill">${state.hasWinrar ? 'Найден' : 'Не найден'}</span></div>
            </div>
          </div>
        </div>`;
    }

    if (sec === 'startup') {
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Запуск</h1>
          <div class="st-card">
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.power}</span><div class="st-row-text"><span class="st-row-title">При запуске открывать</span><span class="st-row-sub">Стартовое расположение при открытии Rika</span></div></div>
              <div class="st-row-right">
                <select class="st-select" data-st-select="startup_mode">
                  <option value="last" ${cfg.startup_mode === 'last' ? 'selected' : ''}>Последнюю открытую папку</option>
                  <option value="pc" ${cfg.startup_mode === 'pc' ? 'selected' : ''}>Этот компьютер</option>
                  <option value="home" ${cfg.startup_mode === 'home' ? 'selected' : ''}>Домашнюю папку</option>
                </select>
              </div>
            </div>
            <div class="st-row">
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
        </div>`;
    }

    if (sec === 'search') {
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Поиск</h1>
          <div class="st-card">
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.search}</span><div class="st-row-text"><span class="st-row-title">Живой поиск при вводе</span><span class="st-row-sub">Мгновенная фильтрация списка без нажатия Enter</span></div></div>
              <div class="st-row-right"><button data-st-toggle="search_live"><span class="m3-switch ${cfg.search_live ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.folderOpen}</span><div class="st-row-text"><span class="st-row-title">Искать во вложенных папках</span><span class="st-row-sub">Рекурсивный поиск до 6 уровней в глубину на Rust</span></div></div>
              <div class="st-row-right"><button data-st-toggle="search_subfolders"><span class="m3-switch ${cfg.search_subfolders ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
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
          <div class="st-card">
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.terminal}</span><div class="st-row-text"><span class="st-row-title">Открыть в Терминале</span></div></div>
              <div class="st-row-right"><button data-st-toggle="ctx_show_terminal"><span class="m3-switch ${cfg.ctx_show_terminal ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileArchive}</span><div class="st-row-text"><span class="st-row-title">Сжать в 7-Zip (.7z)</span></div></div>
              <div class="st-row-right"><button data-st-toggle="ctx_show_7z"><span class="m3-switch ${cfg.ctx_show_7z ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.archive}</span><div class="st-row-text"><span class="st-row-title">Сжать в WinRAR (.rar)</span></div></div>
              <div class="st-row-right"><button data-st-toggle="ctx_show_rar"><span class="m3-switch ${cfg.ctx_show_rar ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.fileCode}</span><div class="st-row-text"><span class="st-row-title">Копировать SHA-256</span></div></div>
              <div class="st-row-right"><button data-st-toggle="ctx_show_sha"><span class="m3-switch ${cfg.ctx_show_sha ? 'on' : ''}"></span></button></div>
            </div>
            <div class="st-row">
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
        ['Выделить всё', 'Ctrl + A'],
        ['Переименовать', 'F2'],
        ['Обновить папку', 'F5'],
        ['Назад / Вперёд', 'Alt + ← / →'],
        ['Свойства и график', 'Alt + Enter'],
        ['Предпросмотр файла', 'Пробел'],
        ['Удалить в Корзину', 'Delete']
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
      const gd = cfg.gdrive_auth;
      return `
        <div class="st-inner">
          <h1 class="st-page-title">Сеть и облако</h1>
          <div class="st-group-label">Быстрое подключение</div>
          <div class="st-card">
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.globe}</span><div class="st-row-text"><span class="st-row-title">Сетевой диск (SMB / WebDAV / UNC)</span><span class="st-row-sub">Подключение сетевых папок по букве диска или прямому пути</span></div></div>
              <div class="st-row-right"><button class="pill-btn sm primary sl" data-st-act="connect-net">${ICONS.plus} Подключить</button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.gdrive}</span><div class="st-row-text"><span class="st-row-title">Облачный Google Диск (без сохранения на ПК)</span><span class="st-row-sub">${gd?.connected ? `Подключён: ${escapeHtml(gd.email)}` : 'Загрузка и скачивание файлов напрямую с Google Диска'}</span></div></div>
              <div class="st-row-right"><button class="pill-btn sm tonal sl" data-st-act="connect-gdrive">${gd?.connected ? 'Управление' : ICONS.plus + ' Настроить'}</button></div>
            </div>
            <div class="st-row">
              <div class="st-row-left"><span class="st-row-ico">${ICONS.onedrive}</span><div class="st-row-text"><span class="st-row-title">Показывать OneDrive в боковой панели</span><span class="st-row-sub">Отключите, если не пользуетесь OneDrive</span></div></div>
              <div class="st-row-right"><button data-st-toggle="show_onedrive"><span class="m3-switch ${cfg.show_onedrive !== false ? 'on' : ''}"></span></button></div>
            </div>
          </div>

          <div class="st-group-label">Активные подключения</div>
          <div class="st-card">
            ${gd?.connected ? `
              <div class="st-row">
                <div class="st-row-left"><span class="st-row-ico">${ICONS.gdrive}</span><div class="st-row-text"><span class="st-row-title">Google Диск (Облако · без синхронизации)</span><span class="st-row-sub">${escapeHtml(gd.email)}</span></div></div>
                <div class="st-row-right">
                  <button class="pill-btn sm outline sl" data-goto="__GDRIVE__/root">Открыть</button>
                  <button class="pill-btn sm danger-outline sl" data-st-act="disconn-gdrive-api">Выйти</button>
                </div>
              </div>` : ''}
            ${state.networkDrives.map(nd => `
              <div class="st-row">
                <div class="st-row-left"><span class="st-row-ico">${ICONS.globe}</span><div class="st-row-text"><span class="st-row-title">${escapeHtml(nd.letter)} (${escapeHtml(nd.status)})</span><span class="st-row-sub">${escapeHtml(nd.remote)}</span></div></div>
                <div class="st-row-right">
                  <button class="pill-btn sm outline sl" data-goto="${escapeHtml(nd.path)}">Открыть</button>
                  <button class="pill-btn sm danger-outline sl" data-st-disconn="${escapeHtml(nd.letter)}">Отключить</button>
                </div>
              </div>`).join('')}
            ${clouds.map(c => `
              <div class="st-row">
                <div class="st-row-left"><span class="st-row-ico">${cloudIcon(c.provider)}</span><div class="st-row-text"><span class="st-row-title">${escapeHtml(c.name)} ${c.hidden ? '<span class="meta-pill">Скрыт</span>' : ''}</span><span class="st-row-sub">${escapeHtml(c.path)}</span></div></div>
                <div class="st-row-right">
                  ${!c.hidden ? `<button class="pill-btn sm outline sl" data-goto="${escapeHtml(c.path)}">Открыть</button>` : ''}
                  ${c.auto_detected
                    ? `<button class="pill-btn sm outline sl" data-st-toggle-cloud="${escapeHtml(c.id)}" data-cloud-prov="${escapeHtml(c.provider)}">${c.hidden ? 'Показать' : 'Скрыть'}</button>`
                    : `<button class="pill-btn sm danger-outline sl" data-st-rm-cloud="${escapeHtml(c.id)}">Убрать</button>`}
                </div>
              </div>`).join('')}
            ${(!gd?.connected && !state.networkDrives.length && !clouds.length) ? `
              <div class="st-row"><div class="st-row-text"><span class="st-row-sub">Пока нет подключённых сетевых или облачных дисков.</span></div></div>` : ''}
          </div>
        </div>`;
    }

    // ABOUT (Image 4)
    return `
      <div class="st-inner">
        <h1 class="st-page-title">О программе</h1>
        <div class="about-hero">
          <div class="about-logo" id="aboutRikaLogo" style="cursor:pointer" title="Rika">${RIKA_LOGO_SVG}</div>
          <div class="about-info">
            <h2>Rika</h2>
            <p>Быстрый и лёгкий проводник для Windows на Rust</p>
            <div class="about-meta">Версия 0.2.0 · Stable · 7-Zip + Сеть + Облако</div>
            <div class="about-links">
              <button class="pill-btn sm outline sl" data-st-act="open-github">Открыть на GitHub</button>
              <button class="link-btn" data-st-act="open-github">Исходный код</button>
            </div>
          </div>
        </div>

        <div class="st-card">
          <div class="st-row">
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

          <div class="st-row expandable" data-st-exp="backup">
            <div class="st-row-left">
              <span class="st-row-ico">${ICONS.refresh}</span>
              <div class="st-row-text">
                <span class="st-row-title">Резервная копия настроек</span>
                <span class="st-row-sub">Перенесите настройки на другой ПК или восстановите их</span>
              </div>
            </div>
            <div class="st-row-right">
              <span class="st-row-val">Экспорт · Импорт</span>
              <span class="st-chev ${exp.backup ? 'open' : ''}">▾</span>
            </div>
          </div>
          ${exp.backup ? `
            <div class="st-expand-body" style="flex-direction:row;justify-content:flex-end">
              <button class="pill-btn sm outline sl" data-st-act="export-cfg">Экспорт в JSON…</button>
              <button class="pill-btn sm tonal sl" data-st-act="import-cfg">Импорт из JSON…</button>
            </div>` : ''}

          <div class="st-row">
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
     ROW 1: TITLEBAR WITH SEARCH ABOVE TABS (IMAGE 9 + GRID ALIGNED!)
     ===================================================================== */
  function buildCrumbs(p) {
    if (p === '__SETTINGS__') {
      const secObj = SETTINGS_SECTIONS.find(s => s.id === state.settingsSection);
      return [
        { label: 'Настройки', path: '__SETTINGS__' },
        ...(secObj ? [{ label: secObj.label, path: '__SETTINGS__' }] : [])
      ];
    }
    if (isGDrivePath(p)) {
      return [
        { label: 'Этот ПК', path: '__PC__' },
        ...state.gdriveCrumbs.map(c => ({ label: c.name, path: `__GDRIVE__/${c.id}` }))
      ];
    }
    const out = [{ label: 'Этот ПК', path: '__PC__' }];
    if (!p || p === '__PC__') return out;
    const parts = p.split('\\').filter(Boolean);
    let acc = '';
    for (let i = 0; i < parts.length; i++) {
      acc = i === 0 ? parts[0] + '\\' : `${acc.replace(/\\$/, '')}\\${parts[i]}`;
      out.push({ label: parts[i], path: acc });
    }
    return out;
  }

  function renderTitlebar() {
    const tb = document.getElementById('winTitlebar');
    const cur = currentPath();
    const inSet = isInSettings();
    const crumbs = buildCrumbs(cur);
    const pinned = !inSet && cur !== '__PC__' && isPinned(cur);
    const searchVal = inSet ? state.settingsSearch : state.search;
    const searchPh = inSet
      ? 'Поиск по настройкам…'
      : (cur === '__PC__' ? 'Поиск на этом ПК…' : `Поиск в ${baseNameOf(cur)}…`);
    const scopeLabel = inSet
      ? 'Настройки'
      : (cur === '__PC__' ? 'Этот ПК' : baseNameOf(cur));
    const scopeIcon = inSet ? ICONS.settings : (cur === '__PC__' ? ICONS.pc : ICONS.folder);

    tb.innerHTML = `
      <div class="tb-left-col" data-drag-zone="1">
        <button class="win-app-id sl" id="logoHomeBtn" title="Этот компьютер">
          <div class="win-logo">${RIKA_LOGO_SVG}</div>
          <span class="win-app-name">Rika</span>
        </button>
        <div class="tb-nav-group">
          <button class="tb-icon-btn sl" data-act="back" title="Назад (Alt+←)">${ICONS.back}</button>
          <button class="tb-icon-btn sl" data-act="forward" title="Вперёд (Alt+→)">${ICONS.forward}</button>
          <button class="tb-icon-btn sl" data-act="refresh" title="Обновить (F5)">${ICONS.refresh}</button>
          <button class="tb-icon-btn sl ${!state.config.sidebar_collapsed ? 'active' : ''}" data-act="toggle-sidebar" title="Показать / скрыть боковую панель">${ICONS.sidebar}</button>
        </div>
      </div>

      <div class="tb-center-col" data-drag-zone="1">
        <div class="tb-location-bar">
          <div class="breadcrumbs-wrap" id="breadcrumbsWrap" title="${inSet ? 'Раздел настроек' : 'Кликните для ввода пути (Ctrl+L)'}">
            ${state.editingPath && !inSet ? `
              <input class="path-edit-input" id="pathEditInput" value="${escapeHtml(cur === '__PC__' ? '' : cur)}" placeholder="Введите путь, например E:\\Projects или \\\\server\\share" />
            ` : `
              <div class="breadcrumbs">
                ${crumbs.slice(-4).map((c, idx, arr) => `
                  ${idx > 0 ? '<span class="crumb-sep">›</span>' : ''}
                  <button class="crumb-btn sl ${idx === arr.length - 1 ? 'current' : ''}" data-crumb-path="${escapeHtml(c.path)}">
                    ${idx === 0 ? (inSet ? ICONS.settings : ICONS.home) : ''}
                    <span>${escapeHtml(c.label)}</span>
                  </button>
                `).join('')}
              </div>
            `}
          </div>
          ${!inSet && cur !== '__PC__' ? `
            <button class="pin-cur-btn sl ${pinned ? 'pinned' : ''}" data-act="pin-cur" title="${pinned ? 'Открепить' : 'В избранное'}">
              ${pinned ? ICONS.pinFill : ICONS.pin}
            </button>` : ''}
        </div>

        <label class="unified-search ${inSet ? 'settings-mode' : ''}">
          ${ICONS.search}
          <input type="text" id="rikaSearchInput" placeholder="${escapeHtml(searchPh)}" value="${escapeHtml(searchVal)}" />
          ${searchVal ? `<button type="button" class="search-clear-btn" id="searchClearBtn" title="Очистить">${ICONS.close}</button>` : ''}
          <button type="button" class="search-scope-pill" id="searchScopeBtn" title="${inSet ? 'Режим поиска по настройкам' : (state.config.search_subfolders ? 'Поиск с подпапками (нажмите чтобы переключить)' : 'Поиск в текущей папке (нажмите для поиска в подпапках)')}">
            ${scopeIcon}
            <span>${escapeHtml(scopeLabel)}${!inSet && state.config.search_subfolders ? ' +' : ''}</span>
          </button>
        </label>

        <div class="tb-drag-spacer" data-drag-zone="1"></div>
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
      if (e.target.closest('button, input, label, select, .breadcrumbs-wrap')) return;
      rika('win_drag');
    };
    tb.ondblclick = e => {
      if (e.target.closest('button, input, label, select, .breadcrumbs-wrap')) return;
      rika('win_maximize');
    };
  }

  /* =====================================================================
     ROW 2: TABS BAR + COMPACT TOOLBAR (BELOW SEARCH!)
     ===================================================================== */
  function renderTopRibbon() {
    const cfg = state.config;
    const inSet = isInSettings();
    const groupOn = cfg.smart_folder_split || cfg.group_by_date;

    document.getElementById('topRibbon').innerHTML = `
      <div class="win-tabs">
        ${state.tabs.map(t => {
          const isSet = t.path === '__SETTINGS__';
          const isPc = t.path === '__PC__';
          const ico = isSet ? ICONS.settings : (isPc ? ICONS.home : ICONS.folder);
          return `
            <button class="win-tab sl ${t.id === state.activeTabId ? 'active' : ''} ${isSet ? 'settings-tab' : ''}" data-tab-id="${t.id}" title="${escapeHtml(t.path)}">
              ${ico}
              <span class="tab-label">${escapeHtml(baseNameOf(t.path))}</span>
              ${state.tabs.length > 1 ? `<span class="tab-close" data-close-tab="${t.id}">${ICONS.close}</span>` : ''}
            </button>`;
        }).join('')}
        <button class="win-tab-add sl" id="addTabBtn" title="Новая вкладка (Ctrl+T)">${ICONS.plus}</button>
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
                  <button class="sp-chip sl ${cfg.sort_by === 'name' ? 'active' : ''}" data-sort-pick="name"><span>Имя</span><span>${cfg.sort_by === 'name' ? (cfg.sort_asc ? '↑' : '↓') : ''}</span></button>
                  <button class="sp-chip sl ${cfg.sort_by === 'modified' ? 'active' : ''}" data-sort-pick="modified"><span>Дата</span><span>${cfg.sort_by === 'modified' ? (cfg.sort_asc ? '↑' : '↓') : ''}</span></button>
                  <button class="sp-chip sl ${cfg.sort_by === 'size' ? 'active' : ''}" data-sort-pick="size"><span>Размер</span><span>${cfg.sort_by === 'size' ? (cfg.sort_asc ? '↑' : '↓') : ''}</span></button>
                  <button class="sp-chip sl ${cfg.sort_by === 'type' ? 'active' : ''}" data-sort-pick="type"><span>Тип</span><span>${cfg.sort_by === 'type' ? (cfg.sort_asc ? '↑' : '↓') : ''}</span></button>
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
            <button class="cbg-btn sl icon-only ${cfg.view_mode === 'list' ? 'active' : ''}" data-view="list" title="Таблица">${ICONS.viewList}</button>
            <button class="cbg-btn sl icon-only ${cfg.view_mode === 'grid' ? 'active' : ''}" data-view="grid" title="Плитки">${ICONS.viewGrid}</button>
            <button class="cbg-btn sl icon-only ${cfg.view_mode === 'compact' ? 'active' : ''}" data-view="compact" title="Компактный">${ICONS.viewCompact}</button>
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
  }

  /* =====================================================================
     SIDEBAR RENDERER (MODERN ARKE GRID + CLASSIC RIKA + 8 THEMES)
     ===================================================================== */
  function renderSidebarBgHostHtml() {
    const p = state.config.sidebar_bg_photo_path;
    if (!p) return '';
    return `<div class="sb-bg-host" aria-hidden="true"><img class="sb-bg-img" src="${localFileUrl(p)}" alt=""><div class="sb-bg-veil"></div></div>`;
  }

  function renderSidebarHtml() {
    if (state.config.sidebar_collapsed) return '';
    const cur = currentPath();
    const cfg = state.config;
    const drives = state.drives;
    const clouds = allCloudDrives(false);
    const gd = cfg.gdrive_auth;
    const netCount = state.networkDrives.length + (cfg.network_shortcuts?.length || 0);
    const sbBgHtml = renderSidebarBgHostHtml();
    const resizerHtml = `<div class="sidebar-resizer" id="sidebarResizer" title="Потяните для изменения ширины (двойной клик — сброс)"></div>`;

    const cloudGdriveRowHtml = gd?.connected ? (() => {
      const lim = gd.limit_bytes || (15 * 1024 * 1024 * 1024);
      const free = lim > gd.used_bytes ? lim - gd.used_bytes : 0;
      const pct = Math.min(100, Math.round((gd.used_bytes / lim) * 100));
      return `
        <button class="sb-drive-row sl ${isGDrivePath(cur) ? 'active' : ''}" data-goto="__GDRIVE__/root" title="Google Диск (Облако · ${escapeHtml(gd.email)}) · без синхронизации на ПК">
          <div class="sb-drive-top">
            ${ICONS.gdrive}
            <span class="sb-drive-name">Google Диск (Облако)</span>
            <span class="sb-drive-free num">${formatSizeCompactGb(free)}</span>
          </div>
          <div class="sb-drive-bar-wrap">
            <div class="sb-drive-bar"><div class="sb-drive-fill ${pct >= 88 ? 'warn' : ''}" style="width:${pct}%"></div></div>
          </div>
        </button>`;
    })() : '';

    const footerHtml = `
      <div class="nav-footer">
        <button class="nav-settings-btn sl" data-open-settings="appearance">
          ${ICONS.settings}
          <span>Настройки</span>
        </button>
        <button class="nav-theme-quick-btn sl" id="quickSbThemeBtn" title="Сменить тему боковой панели (${(SIDEBAR_THEMES.find(s => s.id === cfg.sidebar_theme) || SIDEBAR_THEMES[0]).label})">
          ${ICONS.palette}
        </button>
      </div>`;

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

    const networkSectionHtml = `
      <div>
        <div class="nav-sec-head">
          <button class="nav-sec-head-btn sl" id="toggleNetworkBtn">
            ${ICONS.globe}
            <span>Сеть</span>
          </button>
          <button class="nav-plus-btn sl" id="openConnectModalBtn" title="Подключить сетевой диск или Google Диск">${ICONS.plus}</button>
        </div>
        ${state.sidebarNetworkOpen ? `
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
              <button class="nav-row sl" id="openConnectEmptyBtn" style="opacity:.78;font-size:12px">
                ${ICONS.plus} <span class="nr-label">Подключить диск / Google Диск…</span>
              </button>` : ''}
          </div>` : ''}
      </div>`;

    // CLASSIC RIKA STYLE
    if (cfg.sidebar_style === 'classic') {
      const compactDrives = drives.length >= 4;
      return `
        <aside class="nav-island" aria-label="Навигация">
          ${sbBgHtml}
          <div class="nav-scroll">
            <div id="favGridDrop">
              <div class="nav-sec-head">
                <span class="nav-sec-title">Закреплённые</span>
                <span class="nav-sec-badge num">${cfg.pinned_paths.length}</span>
              </div>
              <div class="nav-list">
                ${cfg.pinned_paths.map((pp, idx) => `
                  <div class="nav-row sl ${pathEq(pp, cur) ? 'active' : ''}" data-goto="${escapeHtml(pp)}" role="button" tabindex="0" title="${escapeHtml(pp)}">
                    ${ICONS.pinFill}
                    <span class="nr-label">${escapeHtml(baseNameOf(pp))}</span>
                    <button class="unpin-btn" data-unpin-idx="${idx}" title="Открепить">${ICONS.close}</button>
                  </div>`).join('')}
              </div>
            </div>

            <div>
              <div class="nav-sec-head"><span class="nav-sec-title">Системные папки</span></div>
              <div class="nav-list">
                ${state.systemFolders.map(sf => `
                  <button class="nav-row sl ${pathEq(sf.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(sf.path)}">
                    ${iconForSysKey(sf.key).svg}
                    <span class="nr-label">${escapeHtml(sf.label)}</span>
                  </button>`).join('')}
                ${cfg.show_recycle_bin ? `<button class="nav-row sl" id="openRecycleBtn">${ICONS.trash}<span class="nr-label">Корзина</span></button>` : ''}
              </div>
            </div>

            ${(clouds.length || gd?.connected) ? `
              <div>
                <div class="nav-sec-head">
                  <span class="nav-sec-title">Облако</span>
                  <button class="nav-plus-btn sl" data-open-connect="gdrive" title="Подключить Google Диск">${ICONS.plus}</button>
                </div>
                <div class="nav-list">
                  ${cloudGdriveRowHtml}
                  ${clouds.map(c => `
                    <div class="nav-row sl ${pathEq(c.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(c.path)}" role="button" tabindex="0" title="${escapeHtml(c.path)}">
                      ${cloudIcon(c.provider)}
                      <span class="nr-label">${escapeHtml(c.name)}</span>
                      <button class="unpin-btn" data-hide-cloud="${escapeHtml(c.id)}" data-cloud-prov="${escapeHtml(c.provider)}" title="Убрать с боковой панели">${ICONS.close}</button>
                    </div>`).join('')}
                </div>
              </div>` : ''}

            ${shelfHtml}
            ${networkSectionHtml}

            <div style="margin-top:auto">
              <div class="nav-sec-head">
                <span class="nav-sec-title">Диски · ${drives.length}</span>
                <button class="nav-sec-badge sl" data-goto="__PC__">Все</button>
              </div>
              ${compactDrives ? `
                <div class="drive-mini-grid">
                  ${drives.map(d => {
                    const act = cur !== '__PC__' && !isGDrivePath(cur) && cur.toUpperCase().startsWith(d.letter);
                    const warn = d.used_pct >= 88;
                    return `
                      <button class="drive-mini sl ${act ? 'active' : ''}" data-goto="${escapeHtml(d.path)}">
                        <div class="drive-mini-top"><span class="drive-mini-letter">${d.letter}</span><span class="drive-mini-pct num">${d.used_pct}%</span></div>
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
                        <div class="drive-top"><span>${d.letter} ${escapeHtml(d.label)}</span><span class="num">${d.used_pct}%</span></div>
                        <div class="drive-bar"><div class="drive-fill ${warn ? 'warn' : ''}" style="width:${d.used_pct}%"></div></div>
                        <div class="drive-meta num">${formatSize(d.free_bytes)} свободно</div>
                      </button>`;
                  }).join('')}
                </div>`}
            </div>
          </div>
          ${footerHtml}
          ${resizerHtml}
        </aside>`;
    }

    // MODERN ARKE-STYLE GRID SIDEBAR (Clean, NO unused chevrons!)
    const favPaths = cfg.pinned_paths.length ? cfg.pinned_paths : state.systemFolders.slice(0, 3).map(s => s.path);

    return `
      <aside class="nav-island" aria-label="Навигация">
        ${sbBgHtml}
        <div class="nav-scroll">
          <!-- Favorites 3-Column Icon Grid -->
          <div id="favGridDrop">
            <div class="nav-sec-head">
              <span style="display:inline-flex;align-items:center;gap:7px;font-size:12.5px;font-weight:600;color:var(--on-surface)">
                ${ICONS.pin} Избранное
              </span>
              ${cur !== '__PC__' && !isGDrivePath(cur) && !isPinned(cur) ? `<button class="nav-plus-btn sl" data-act="pin-cur" title="Закрепить текущую папку">${ICONS.plus}</button>` : ''}
            </div>
            <div class="fav-grid">
              ${favPaths.map((pp, idx) => {
                const m = favTileMeta(pp);
                return `
                  <div class="fav-tile sl ${pathEq(pp, cur) ? 'active' : ''}" data-goto="${escapeHtml(pp)}" role="button" tabindex="0" title="${escapeHtml(pp)}">
                    <div class="fav-tile-ico ${m.cls}">${m.svg}</div>
                    <span class="fav-tile-label">${escapeHtml(m.label)}</span>
                    ${cfg.pinned_paths.length ? `<button class="fav-tile-unpin" data-unpin-idx="${idx}" title="Открепить">${ICONS.close}</button>` : ''}
                  </div>`;
              }).join('')}
            </div>
          </div>

          ${cfg.show_recycle_bin ? `
            <button class="nav-row sl" id="openRecycleBtn">
              ${ICONS.trash}
              <span class="nr-label">Корзина</span>
            </button>` : ''}

          <div class="nav-sep"></div>

          <!-- This PC Section (No unused dropdown chevrons!) -->
          <div>
            <div class="nav-sec-head">
              <button class="nav-sec-head-btn sl ${cur === '__PC__' ? 'active' : ''}" data-goto="__PC__">
                ${ICONS.pc}
                <span>Этот компьютер</span>
              </button>
            </div>

            <div class="nav-list">
              ${state.userHome ? `
                <button class="nav-row sl ${pathEq(state.userHome.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(state.userHome.path)}" title="${escapeHtml(state.userHome.path)}">
                  <span style="color:#c084fc;display:grid;place-items:center">${ICONS.user}</span>
                  <span class="nr-label">${escapeHtml(state.userHome.name)}</span>
                </button>` : ''}

              ${cloudGdriveRowHtml}

              ${clouds.map(c => `
                <div class="nav-row sl ${pathEq(c.path, cur) ? 'active' : ''}" data-goto="${escapeHtml(c.path)}" role="button" tabindex="0" title="${escapeHtml(c.path)}">
                  ${cloudIcon(c.provider)}
                  <span class="nr-label">${escapeHtml(c.name)}</span>
                  <button class="unpin-btn" data-hide-cloud="${escapeHtml(c.id)}" data-cloud-prov="${escapeHtml(c.provider)}" title="Убрать с боковой панели">${ICONS.close}</button>
                </div>`).join('')}

              ${drives.map(d => {
                const act = cur !== '__PC__' && !isGDrivePath(cur) && cur.toUpperCase().startsWith(d.letter);
                const warn = d.used_pct >= 88;
                return `
                  <button class="sb-drive-row sl ${act ? 'active' : ''}" data-goto="${escapeHtml(d.path)}" title="${escapeHtml(d.label)} (${d.letter}) · ${formatSize(d.free_bytes)} свободно из ${formatSize(d.total_bytes)}">
                    <div class="sb-drive-top">
                      ${d.is_network ? ICONS.globe : ICONS.drive}
                      <span class="sb-drive-name">${escapeHtml(d.label)} (${d.letter})</span>
                      <span class="sb-drive-free num">${formatSizeCompactGb(d.free_bytes)}</span>
                    </div>
                    <div class="sb-drive-bar-wrap">
                      <div class="sb-drive-bar"><div class="sb-drive-fill ${warn ? 'warn' : ''}" style="width:${d.used_pct}%"></div></div>
                    </div>
                  </button>`;
              }).join('')}
            </div>
          </div>

          <div class="nav-sep"></div>

          <!-- Network + -->
          ${networkSectionHtml}

          ${shelfHtml}
        </div>
        ${footerHtml}
        ${resizerHtml}
      </aside>
    `;
  }

  /* =====================================================================
     FILE VIEWPORT (DYNAMIC COLUMNS + THIS PC WITH CLOUDS & NETWORK)
     ===================================================================== */
  function getDetailsColumnsSpec() {
    const vis = state.config.visible_columns || ['modified', 'type', 'size'];
    const cols = [];
    if (vis.includes('modified')) cols.push({ key: 'modified', label: 'Изменён', width: '124px', right: true, sort: 'modified' });
    if (vis.includes('created'))  cols.push({ key: 'created',  label: 'Создан',  width: '124px', right: true, sort: null });
    if (vis.includes('type'))     cols.push({ key: 'type',     label: 'Тип',     width: '104px', right: false, sort: 'type' });
    if (vis.includes('size'))     cols.push({ key: 'size',     label: 'Размер',  width: '90px',  right: true, sort: 'size' });
    if (vis.includes('ext'))      cols.push({ key: 'ext',      label: 'Расш.',   width: '72px',  right: false, sort: null });
    if (vis.includes('attrs'))    cols.push({ key: 'attrs',    label: 'Атриб.',  width: '66px',  right: true, sort: null });
    const template = `28px minmax(180px, 1.8fr) ${cols.map(c => c.width).join(' ')}`;
    return { cols, template };
  }

  function renderFileViewportHtml() {
    const cur = currentPath();
    if (cur === '__PC__') {
      const clouds = allCloudDrives();
      return `
        <div class="group-header-btn" style="cursor:default">
          <span>Диски и накопители</span>
          <span class="gh-count num">${state.drives.length}</span>
          <span class="gh-line"></span>
          <button class="pill-btn sm tonal sl" data-open-connect="network" style="height:26px;font-size:11.5px">${ICONS.plus} Сетевой / Google Диск</button>
        </div>
        <div class="pc-drives-grid">
          ${state.drives.map(d => {
            const warn = d.used_pct >= 88;
            return `
              <div class="pc-drive-tile sl" data-drive-open="${escapeHtml(d.path)}">
                <div class="pc-drive-head">
                  <div class="pc-drive-ico ${warn ? 'warn' : d.is_network ? 'net' : d.is_removable ? 'usb' : ''}">${d.letter}</div>
                  <div style="min-width:0;flex:1">
                    <div class="pc-drive-title">${escapeHtml(d.label)} (${d.letter})</div>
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

        ${(clouds.length || state.config.gdrive_auth?.connected) ? `
          <div class="group-header-btn" style="cursor:default;margin-top:14px">
            <span>Облачные хранилища</span>
            <span class="gh-count num">${clouds.length + (state.config.gdrive_auth?.connected ? 1 : 0)}</span>
            <span class="gh-line"></span>
          </div>
          <div class="pc-drives-grid">
            ${state.config.gdrive_auth?.connected ? `
              <div class="pc-drive-tile sl" data-drive-open="__GDRIVE__/root">
                <div class="pc-drive-head">
                  <div class="pc-drive-ico cloud">${ICONS.gdrive}</div>
                  <div style="min-width:0;flex:1">
                    <div class="pc-drive-title">Google Диск (Облако)</div>
                    <div class="pc-drive-kind">${escapeHtml(state.config.gdrive_auth.email)} · без синхронизации</div>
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
      return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">
        <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--error);margin-bottom:6px">Не удалось открыть папку</div>
        <div style="font-size:12.5px">${escapeHtml(state.dirError)}</div>
      </div>`;
    }

    if (state.loadingDir && !state.listing) {
      return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">Загрузка…</div>`;
    }

    if (state.subSearchLoading) {
      return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">Поиск во вложенных папках…</div>`;
    }

    const items = getVisibleEntries();
    if (!items.length) {
      return `<div style="padding:64px 20px;text-align:center;color:var(--on-surface-variant)">
        <div style="font-family:var(--font-display);font-size:15px;font-weight:700;color:var(--on-surface);margin-bottom:5px">${state.search ? 'Совпадений нет' : 'Папка пуста'}</div>
        <div style="font-size:12.5px">${state.search ? 'Попробуйте изменить запрос или включить поиск во вложенных папках.' : 'Нажми «+ Новая папка» снизу или вставь файлы (Ctrl+V).'}</div>
      </div>`;
    }

    const cfg = state.config;
    const { cols, template } = getDetailsColumnsSpec();

    const renderBlock = (list) => {
      if (cfg.view_mode === 'grid') {
        return `<div class="file-grid">${list.map(item => {
          const ic = iconForEntry(item);
          const sel = state.selected.has(item.path);
          const isCut = state.cutPaths.has(item.path);
          const visual = cfg.show_thumbnails && item.kind === 'image' && item.size < 12 * 1024 * 1024
            ? `<img src="${localFileUrl(item.path)}" loading="lazy" alt="">`
            : ic.svg;
          return `
            <div class="file-tile sl ${sel ? 'selected' : ''} ${isCut ? 'cut' : ''}" data-entry-path="${escapeHtml(item.path)}">
              <div class="tile-visual ${ic.cls}">${visual}</div>
              ${state.renamingPath === item.path
                ? `<input class="rename-input" data-rename-path="${escapeHtml(item.path)}" value="${escapeHtml(item.name)}" />`
                : `<div class="tile-name" title="${escapeHtml(item.name)}">${escapeHtml(displayNameOf(item))}</div>`}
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
                : `<span class="c-name" title="${escapeHtml(item.name)}">${escapeHtml(displayNameOf(item))}</span>`}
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
          <div class="file-row sl ${sel ? 'selected ' + selPos : ''} ${state.cutPaths.has(item.path) ? 'cut' : ''} ${item.is_hidden ? 'hidden-file' : ''}" style="grid-template-columns:${template}" data-entry-path="${escapeHtml(item.path)}">
            <div class="f-icon-box ${ic.cls}">${ic.svg}</div>
            <div class="f-name ${item.is_dir ? 'is-folder' : ''}">
              ${state.renamingPath === item.path
                ? `<input class="rename-input" data-rename-path="${escapeHtml(item.path)}" value="${escapeHtml(item.name)}" />`
                : `<span title="${escapeHtml(item.name)}">${escapeHtml(displayNameOf(item))}</span>${!item.is_dir && item.ext ? `<span class="f-badge">${escapeHtml(item.ext)}</span>` : ''}`}
            </div>
            ${cols.map(c => {
              if (c.key === 'modified') return `<div class="f-col right num">${escapeHtml(formatDateMs(item.modified_ms, item.modified_str))}</div>`;
              if (c.key === 'created')  return `<div class="f-col right num">${escapeHtml(formatDateMs(item.created_ms, item.created_str))}</div>`;
              if (c.key === 'type')     return `<div class="f-col">${item.is_dir ? 'Папка' : ic.label + '-файл'}</div>`;
              if (c.key === 'size')     return `<div class="f-col right num">${item.is_dir ? '—' : formatSize(item.size)}</div>`;
              if (c.key === 'ext')      return `<div class="f-col">${item.ext ? '.' + escapeHtml(item.ext) : '—'}</div>`;
              if (c.key === 'attrs')    return `<div class="f-col right num">${escapeHtml(item.attributes_str || '—')}</div>`;
              return '';
            }).join('')}
          </div>`;
      }).join('')}</div>`;
    };

    const colsHead = cfg.view_mode === 'list' ? `
      <div class="list-cols-head" style="grid-template-columns:${template}">
        <span></span>
        <button data-sort="name">Имя ${cfg.sort_by === 'name' ? (cfg.sort_asc ? '↑' : '↓') : ''}</button>
        ${cols.map(c => c.sort
          ? `<button class="${c.right ? 'right' : ''}" data-sort="${c.sort}">${c.label} ${cfg.sort_by === c.sort ? (cfg.sort_asc ? '↑' : '↓') : ''}</button>`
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
    if (currentPath() === '__PC__' || isInSettings()) return '';
    const entries = getVisibleEntries();
    const selEntries = entries.filter(e => state.selected.has(e.path));

    if (isInGDrive()) {
      if (selEntries.length > 0) {
        return `
          <div class="floating-dock-wrap">
            <div class="floating-dock selection-mode">
              <div class="dock-sel-meta num"><span>Выбрано в облаке: ${selEntries.length}</span></div>
              <div class="dock-sep"></div>
              ${selEntries.some(e => !e.is_dir) ? `<button class="pill-btn sm sl" data-act="gd-download-sel">${ICONS.download} Скачать</button>` : ''}
              <button class="pill-btn sm danger sl" data-act="delete" title="Удалить в корзину Google Диска">${ICONS.trash}</button>
              <button class="pill-btn icon sm sl" data-act="clear-sel" title="Снять выделение">${ICONS.close}</button>
            </div>
          </div>`;
      }
      return `
        <div class="floating-dock-wrap">
          <div class="floating-dock">
            <button class="pill-btn primary sl" data-act="gd-upload">${ICONS.upload} Загрузить на Диск</button>
            <button class="pill-btn tonal sl" data-act="new-folder">${ICONS.newFolder} Новая папка</button>
          </div>
        </div>`;
    }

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
            <button class="pill-btn sm sl" data-act="arc-7z" title="Сжать в 7Z">${ICONS.fileArchive} 7Z</button>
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
    const sc = captureScrollState();
    const ws = document.getElementById('workspace');

    if (isInSettings()) {
      ws.className = 'workspace settings-grid';
      ws.innerHTML = `
        <aside class="settings-nav">
          ${renderSidebarBgHostHtml()}
          <div class="settings-nav-list">
            ${SETTINGS_SECTIONS.map(s => `
              <button class="st-nav-item sl ${!state.settingsSearch.trim() && state.settingsSection === s.id ? 'active' : ''}" data-st-sec="${s.id}">
                ${s.icon}
                <span>${s.label}</span>
              </button>`).join('')}
          </div>
          <div class="nav-footer">
            <button class="nav-settings-btn sl" id="stBackToFilesBtn">${ICONS.back} <span>Назад к файлам</span></button>
          </div>
          <div class="sidebar-resizer" id="sidebarResizer" title="Потяните для изменения ширины (двойной клик — сброс)"></div>
        </aside>
        <section class="settings-main" id="settingsMain">${renderSettingsMainHtml()}</section>
      `;
      restoreScrollState(sc);
      return;
    }

    const noSb = state.config.sidebar_collapsed;
    const noRight = state.config.right_mode === 'hidden';
    ws.className = `workspace${noSb ? ' no-sidebar' : ''}${noRight ? ' no-right' : ''}`;
    ws.innerHTML = `
      ${renderSidebarHtml()}
      <section class="center-canvas">
        <div class="file-viewport" id="fileViewport">${renderFileViewportHtml()}</div>
        ${renderFloatingDockHtml()}
      </section>
      ${renderRightPaneHtml()}
    `;
    restoreScrollState(sc);
  }

  function renderStatusbar() {
    const cur = currentPath();
    if (cur === '__SETTINGS__') {
      const sbLabel = (SIDEBAR_THEMES.find(s => s.id === state.config.sidebar_theme) || SIDEBAR_THEMES[0]).label;
      document.getElementById('winStatusbar').innerHTML = `
        <div class="status-left">
          <span>Настройки Rika</span>
          <span>Тема панели: <strong>${sbLabel}</strong></span>
        </div>
        <div class="status-right num">
          <span>7-Zip: ${state.has7zipCli ? 'CLI + Rust' : 'Встроен (Rust)'}</span>
        </div>
      `;
      return;
    }

    const entries = getVisibleEntries();
    const total = cur === '__PC__' ? state.drives.length : entries.length;
    const sel = entries.filter(e => state.selected.has(e.path));
    const selBytes = sel.reduce((s, x) => s + (x.is_dir ? 0 : x.size), 0);

    const rightText = cur === '__PC__'
      ? `${state.drives.length} дисков · ${allCloudDrives().length} облаков`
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
     EVENT BINDINGS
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
      state.config.sidebar_width = 252;
      document.documentElement.style.setProperty('--sidebar-w', '252px');
      persistConfig();
      showToast('Ширина боковой панели сброшена');
    };
    handle.onmousedown = e => {
      e.preventDefault();
      e.stopPropagation();
      const startX = e.clientX;
      const startW = state.config.sidebar_width || 252;
      const zoom = (state.config.ui_scale || 100) / 100;
      handle.classList.add('dragging');
      document.body.style.cursor = 'col-resize';
      const onMove = mv => {
        const dx = (mv.clientX - startX) / zoom;
        const nextW = Math.round(Math.max(185, Math.min(440, startW + dx)));
        state.config.sidebar_width = nextW;
        document.documentElement.style.setProperty('--sidebar-w', `${nextW}px`);
      };
      const onUp = () => {
        window.removeEventListener('mousemove', onMove);
        window.removeEventListener('mouseup', onUp);
        handle.classList.remove('dragging');
        document.body.style.cursor = '';
        persistConfig();
      };
      window.addEventListener('mousemove', onMove);
      window.addEventListener('mouseup', onUp);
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
    if (backBtn) backBtn.onclick = () => {
      const other = state.tabs.find(t => t.path !== '__SETTINGS__');
      if (other) { state.activeTabId = other.id; refreshCurrentDir(false); }
      else navigateTo('__PC__');
    };
    const aboutLogo = document.getElementById('aboutRikaLogo');
    if (aboutLogo) aboutLogo.onclick = () => registerRicoLogoTap();

    ws.querySelectorAll('[data-st-exp]').forEach(row => {
      row.onclick = () => {
        const k = row.dataset.stExp;
        state.settingsExpanded[k] = !state.settingsExpanded[k];
        renderWorkspace();
        bindSettingsEvents();
      };
    });

    ws.querySelectorAll('[data-st-theme]').forEach(b => {
      b.onclick = () => {
        state.config.theme = b.dataset.stTheme;
        applyThemeAndBackdrop();
        persistConfig();
        render();
      };
    });

    ws.querySelectorAll('[data-st-accent]').forEach(b => {
      b.onclick = () => {
        const id = b.dataset.stAccent;
        const p = ACCENT_PRESETS.find(x => x.id === id);
        state.config.accent_preset = id;
        if (p) {
          state.config.hue = id === 'windows' && state.winAccentHue != null ? state.winAccentHue : p.hue;
          state.config.custom_hex = p.hex;
        }
        applyThemeAndBackdrop();
        persistConfig();
        render();
      };
    });

    ws.querySelectorAll('[data-st-sbtheme]').forEach(b => {
      b.onclick = () => {
        state.config.sidebar_theme = b.dataset.stSbtheme;
        applyThemeAndBackdrop();
        persistConfig();
        render();
      };
    });

    const hueSl = document.getElementById('stHueSlider');
    if (hueSl) hueSl.oninput = e => {
      state.config.accent_preset = 'custom';
      state.config.hue = Number(e.target.value);
      state.config.custom_hex = hueToApproxHex(state.config.hue);
      const hi = document.getElementById('stHexInput');
      if (hi) hi.value = state.config.custom_hex;
      applyThemeAndBackdrop();
      persistConfig();
    };

    const hexInp = document.getElementById('stHexInput');
    if (hexInp) hexInp.onchange = e => {
      const h = hexToHue(e.target.value);
      if (h != null) {
        state.config.accent_preset = 'custom';
        state.config.hue = h;
        state.config.custom_hex = e.target.value.startsWith('#') ? e.target.value.toUpperCase() : '#' + e.target.value.toUpperCase();
        applyThemeAndBackdrop();
        persistConfig();
        render();
      }
    };

    const bindSlider = (id, key, labelId, suffix) => {
      const el = document.getElementById(id);
      if (!el) return;
      el.oninput = e => {
        state.config[key] = Number(e.target.value);
        const lb = document.getElementById(labelId);
        if (lb) lb.textContent = `${state.config[key]}${suffix}`;
        applyThemeAndBackdrop();
        persistConfig();
      };
    };
    bindSlider('stBlurSlider', 'bg_blur', 'stBlurVal', ' px');
    bindSlider('stDimSlider', 'bg_dim', 'stDimVal', '%');
    bindSlider('stAlphaSlider', 'surface_opacity', 'stAlphaVal', '%');
    bindSlider('stSbBlurSlider', 'sidebar_bg_blur', 'stSbBlurVal', ' px');
    bindSlider('stSbDimSlider', 'sidebar_bg_dim', 'stSbDimVal', '%');
    bindSlider('stSbAlphaSlider', 'sidebar_opacity', 'stSbAlphaVal', '%');

    const sbHueSl = document.getElementById('stSbHueSlider');
    if (sbHueSl) sbHueSl.oninput = e => {
      state.config.sidebar_theme = 'custom';
      state.config.sidebar_hue = Number(e.target.value);
      const lb = document.getElementById('stSbHueVal');
      if (lb) lb.textContent = `${state.config.sidebar_hue}°`;
      applyThemeAndBackdrop();
      persistConfig();
    };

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
        if (k === 'accent_preset') {
          const p = ACCENT_PRESETS.find(x => x.id === v);
          if (p) { state.config.hue = p.hue; state.config.custom_hex = p.hex; }
        }
        state.config[k] = v;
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
        renderWorkspace();
        bindSettingsEvents();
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
        const cid = b.dataset.stToggleCloud;
        const prov = b.dataset.cloudProv;
        if (prov === 'onedrive' && state.config.show_onedrive === false) {
          state.config.show_onedrive = true;
        }
        const set = new Set(state.config.hidden_clouds || []);
        if (set.has(cid)) set.delete(cid); else set.add(cid);
        state.config.hidden_clouds = [...set];
        persistConfig();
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
              showToast('Фоновое изображение установлено');
            }
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'clear-bg') {
          state.config.bg_photo_path = null;
          applyThemeAndBackdrop();
          persistConfig();
          render();
          showToast('Фоновое изображение убрано');
        }
        else if (a === 'pick-sb-bg') {
          try {
            const res = await rika('pick_bg_photo');
            if (res.path) {
              state.config.sidebar_bg_photo_path = res.path;
              state.bgCacheBust++;
              applyThemeAndBackdrop();
              persistConfig();
              render();
              showToast('Фото для боковой панели установлено');
            }
          } catch (e) { showToast(e.message); }
        }
        else if (a === 'clear-sb-bg') {
          state.config.sidebar_bg_photo_path = null;
          applyThemeAndBackdrop();
          persistConfig();
          render();
          showToast('Фото боковой панели убрано');
        }
        else if (a === 'disconn-gdrive-api') {
          await rika('gdrive_disconnect');
          state.config.gdrive_auth = { connected: false, email: '', client_id: '', client_secret: '', access_token: '', refresh_token: '', expires_at: 0, used_bytes: 0, limit_bytes: 0 };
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
              state.config = { ...state.config, ...cfg };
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
              state.config = { ...state.config, ...def };
              applyThemeAndBackdrop();
              render();
              showToast('Настройки сброшены');
            } catch (e) { showToast(e.message); }
          };
        }
      };
    });
  }

  function bindEvents() {
    const app = document.getElementById('rikaApp');
    const entries = getVisibleEntries();
    bindSidebarResizer();

    // Tabs
    app.querySelectorAll('.win-tab').forEach(b => {
      b.onclick = e => {
        const cid = e.target.closest('[data-close-tab]')?.dataset.closeTab;
        if (cid) { closeTab(cid); return; }
        if (state.activeTabId !== b.dataset.tabId) {
          state.activeTabId = b.dataset.tabId;
          state.selected.clear();
          refreshCurrentDir(false);
        }
      };
    });
    const addTab = document.getElementById('addTabBtn');
    if (addTab) addTab.onclick = () => openInNewTab();

    const exitSet = document.getElementById('exitSettingsBtn');
    if (exitSet) exitSet.onclick = () => {
      const other = state.tabs.find(t => t.path !== '__SETTINGS__');
      if (other) { state.activeTabId = other.id; refreshCurrentDir(false); }
      else navigateTo('__PC__');
    };

    // Ribbon & Dock actions
    app.querySelectorAll('[data-act]').forEach(el => {
      if (el.closest('#rightPane')) return;
      el.onclick = async e => {
        e.stopPropagation();
        const a = el.dataset.act;
        if (a === 'back') goBack();
        else if (a === 'forward') goForward();
        else if (a === 'up') goUp();
        else if (a === 'refresh') refreshCurrentDir(false);
        else if (a === 'toggle-sidebar') {
          state.config.sidebar_collapsed = !state.config.sidebar_collapsed;
          persistConfig();
          render();
        }
        else if (a === 'pin-cur') togglePin(currentPath());
        else if (a === 'new-folder') openNewFolderModal(currentPath());
        else if (a === 'gd-upload') doGDrivePickAndUpload();
        else if (a === 'gd-download-sel') {
          const selFiles = entries.filter(x => state.selected.has(x.path) && !x.is_dir);
          for (const f of selFiles) await downloadGDriveEntry(f, null);
        }
        else if (a === 'cut') doClipboardCopy(true);
        else if (a === 'copy') doClipboardCopy(false);
        else if (a === 'paste') doClipboardPaste();
        else if (a === 'delete') doDelete();
        else if (a === 'arc-zip') doCompress('zip');
        else if (a === 'arc-7z') doCompress('7z');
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
          if (dst === '__PC__' || dst === '__SETTINGS__') { showToast('Откройте папку для переноса с полки'); return; }
          try {
            const isMove = a === 'shelf-move';
            const res = await rika('copy_or_move', { sources: state.shelf.map(s => s.path), target_dir: dst, is_move: isMove });
            state.shelf = [];
            showToast(`${isMove ? 'Перенесено' : 'Скопировано'} с полки: ${res.created.length}`);
            await refreshCurrentDir(true);
          } catch (err) { showToast(err.message); }
        }
      };
    });

    // Breadcrumbs & inline path editor
    app.querySelectorAll('[data-crumb-path]').forEach(el => {
      el.onclick = e => {
        e.stopPropagation();
        if (el.dataset.crumbPath === '__SETTINGS__') { state.settingsSearch = ''; render(); }
        else navigateTo(el.dataset.crumbPath);
      };
    });
    const bw = document.getElementById('breadcrumbsWrap');
    if (bw && !state.editingPath && !isInSettings()) {
      bw.onclick = e => {
        if (e.target.closest('button')) return;
        state.editingPath = true;
        renderTitlebar();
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
      pi.onblur = () => { state.editingPath = false; renderTitlebar(); bindEvents(); };
    }

    // Unified Top Search (Files OR Settings!)
    const si = document.getElementById('rikaSearchInput');
    if (si) {
      si.oninput = e => {
        const val = e.target.value;
        const pos = e.target.selectionStart;
        if (isInSettings()) {
          state.settingsSearch = val;
          renderWorkspace();
          bindSettingsEvents();
          const clr = document.getElementById('searchClearBtn');
          if (Boolean(val) !== Boolean(clr)) {
            renderTitlebar();
            bindEvents();
            const next = document.getElementById('rikaSearchInput');
            if (next) { next.focus(); next.setSelectionRange(pos, pos); }
          }
          return;
        }
        state.search = val;
        if (state.config.search_live) {
          if (state.config.search_subfolders) {
            triggerRecursiveSearch();
          }
          renderWorkspace();
          renderStatusbar();
          bindEvents();
          const next = document.getElementById('rikaSearchInput');
          if (next) { next.focus(); next.setSelectionRange(pos, pos); }
        }
      };
      si.onkeydown = e => {
        if (e.key === 'Enter') {
          const low = si.value.trim().toLowerCase();
          if (['кабум', 'kaboom', 'рико', 'riko', 'rico'].includes(low)) {
            e.preventDefault();
            openRicoEasterEgg();
            return;
          }
          if (!isInSettings()) {
            if (state.config.search_subfolders) triggerRecursiveSearch();
            renderWorkspace(); renderStatusbar(); bindEvents();
          }
        } else if (e.key === 'Escape') {
          if (isInSettings()) state.settingsSearch = '';
          else { state.search = ''; state.subSearchResults = null; }
          render();
        }
      };
    }
    const sclear = document.getElementById('searchClearBtn');
    if (sclear) sclear.onclick = e => {
      e.preventDefault(); e.stopPropagation();
      if (isInSettings()) state.settingsSearch = '';
      else { state.search = ''; state.subSearchResults = null; }
      render();
      document.getElementById('rikaSearchInput')?.focus();
    };
    const sscope = document.getElementById('searchScopeBtn');
    if (sscope) sscope.onclick = e => {
      e.preventDefault(); e.stopPropagation();
      if (isInSettings()) return;
      state.config.search_subfolders = !state.config.search_subfolders;
      persistConfig();
      showToast(state.config.search_subfolders ? 'Поиск: текущая папка + подпапки' : 'Поиск: только текущая папка');
      if (state.search.trim()) triggerRecursiveSearch();
      render();
    };

    // View & Right mode
    app.querySelectorAll('[data-view]').forEach(el => {
      el.onclick = () => {
        state.config.view_mode = el.dataset.view;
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
    app.querySelectorAll('[data-toggle-group]').forEach(el => {
      el.onclick = () => {
        const k = el.dataset.toggleGroup;
        state.collapsedGroups.has(k) ? state.collapsedGroups.delete(k) : state.collapsedGroups.add(k);
        render();
      };
    });

    // Sidebar controls
    app.querySelectorAll('[data-open-settings]').forEach(el => {
      el.onclick = () => openSettingsTab(el.dataset.openSettings || 'appearance');
    });
    const quickSb = document.getElementById('quickSbThemeBtn');
    if (quickSb) quickSb.onclick = () => {
      const idx = SIDEBAR_THEMES.findIndex(s => s.id === (state.config.sidebar_theme || 'default'));
      const next = SIDEBAR_THEMES[(idx + 1) % SIDEBAR_THEMES.length];
      state.config.sidebar_theme = next.id;
      applyThemeAndBackdrop();
      persistConfig();
      render();
      showToast(`Тема боковой панели: ${next.label}`);
    };
    const recBtn = document.getElementById('openRecycleBtn');
    if (recBtn) recBtn.onclick = () => rika('open_recycle_bin').catch(e => showToast(e.message));

    const togPc = document.getElementById('toggleThisPcBtn');
    if (togPc) togPc.onclick = () => { state.sidebarThisPcOpen = !state.sidebarThisPcOpen; render(); };

    const togNet = document.getElementById('toggleNetworkBtn');
    if (togNet) togNet.onclick = () => { state.sidebarNetworkOpen = !state.sidebarNetworkOpen; render(); };

    const connBtn = document.getElementById('openConnectModalBtn');
    if (connBtn) connBtn.onclick = () => openConnectModal('network');
    const connEmpty = document.getElementById('openConnectEmptyBtn');
    if (connEmpty) connEmpty.onclick = () => openConnectModal('network');

    app.querySelectorAll('[data-open-connect]').forEach(el => {
      el.onclick = () => openConnectModal(el.dataset.openConnect || 'network');
    });

    // Sidebar navigation & unpin / disconnect
    app.querySelectorAll('[data-goto]').forEach(el => {
      el.onclick = async e => {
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
          const cid = hideC.dataset.hideCloud;
          const prov = hideC.dataset.cloudProv;
          if (prov === 'onedrive') {
            state.config.show_onedrive = false;
          } else {
            const set = new Set(state.config.hidden_clouds || []);
            set.add(cid);
            state.config.hidden_clouds = [...set];
          }
          persistConfig();
          showToast('Скрыто из боковой панели (можно вернуть в Настройки → Сеть и облако)');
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

    // Settings events if active
    if (isInSettings()) {
      bindSettingsEvents();
      return;
    }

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

    // File Entries + Internal Pointer Drag & Drop
    let suppressNextClick = false;
    app.querySelectorAll('[data-entry-path]').forEach(el => {
      const p = el.dataset.entryPath;
      const entry = entries.find(x => x.path === p);
      el.onmousedown = e => {
        if (e.button !== 0 || e.target.closest('input') || state.renamingPath) return;
        const sx = e.clientX, sy = e.clientY;
        const dragPaths = state.selected.has(p) ? [...state.selected] : [p];
        const dragEntries = entries.filter(x => dragPaths.includes(x.path));
        let dragging = false;
        let lastTargetEl = null;
        const ghost = document.getElementById('dragGhost');

        const clearHighlight = () => {
          if (lastTargetEl) { lastTargetEl.classList.remove('drop-target'); lastTargetEl = null; }
        };

        const resolveDropTarget = (x, y) => {
          const hit = document.elementFromPoint(x, y);
          if (!hit) return null;
          const entryEl = hit.closest('[data-entry-path]');
          if (entryEl) {
            const tp = entryEl.dataset.entryPath;
            const te = entries.find(q => q.path === tp);
            if (te && te.is_dir && !dragPaths.includes(tp)) {
              return { el: entryEl, kind: 'folder', path: tp, label: te.name };
            }
          }
          const gotoEl = hit.closest('[data-goto]');
          if (gotoEl && gotoEl.dataset.goto !== '__PC__' && gotoEl.dataset.goto !== '__SETTINGS__') {
            return { el: gotoEl, kind: 'folder', path: gotoEl.dataset.goto, label: baseNameOf(gotoEl.dataset.goto) };
          }
          const favZone = hit.closest('#favGridDrop');
          if (favZone && dragEntries.some(x => x.is_dir && !isGDrivePath(x.path))) {
            return { el: favZone, kind: 'pin', label: 'Избранное' };
          }
          const crumbEl = hit.closest('[data-crumb-path]');
          if (crumbEl && crumbEl.dataset.crumbPath !== '__PC__' && crumbEl.dataset.crumbPath !== '__SETTINGS__' && !pathEq(crumbEl.dataset.crumbPath, currentPath())) {
            return { el: crumbEl, kind: 'folder', path: crumbEl.dataset.crumbPath, label: baseNameOf(crumbEl.dataset.crumbPath) };
          }
          const shelfEl = hit.closest('#shelfDrop');
          if (shelfEl && !isInGDrive()) {
            return { el: shelfEl, kind: 'shelf', label: 'Полку' };
          }
          const rpEl = hit.closest('#rightPane');
          if (rpEl && state.config.right_mode === 'dual' && state.dualPath !== '__PC__') {
            return { el: rpEl, kind: 'dual', path: state.dualPath, label: baseNameOf(state.dualPath) };
          }
          return null;
        };

        const onMove = mv => {
          const dist = Math.hypot(mv.clientX - sx, mv.clientY - sy);
          if (!dragging && dist < 8) return;
          dragging = true;
          suppressNextClick = true;
          clearHighlight();
          const tgt = resolveDropTarget(mv.clientX, mv.clientY);
          if (tgt) {
            tgt.el.classList.add('drop-target');
            lastTargetEl = tgt.el;
          }
          const isCopy = mv.ctrlKey || mv.metaKey;
          const cntLabel = dragPaths.length === 1 ? baseNameOf(dragPaths[0]) : `${dragPaths.length} эл.`;
          let actionTxt = isCopy ? 'Копировать' : 'Переместить';
          if (tgt?.kind === 'pin') actionTxt = 'Закрепить в Избранном:';
          else if (tgt?.kind === 'shelf') actionTxt = 'На полку:';
          else if (tgt && isGDrivePath(tgt.path)) actionTxt = 'Загрузить в Google Диск:';
          else if (tgt && isInGDrive() && !isGDrivePath(tgt.path)) actionTxt = 'Скачать в папку:';
          ghost.innerHTML = `${ICONS.moveFolder} <span>${actionTxt} ${escapeHtml(cntLabel)}${tgt ? ' → ' + escapeHtml(tgt.label) : ''}</span>`;
          ghost.style.left = (mv.clientX + 14) + 'px';
          ghost.style.top  = (mv.clientY + 14) + 'px';
          ghost.classList.add('show');
        };

        const onUp = async up => {
          window.removeEventListener('mousemove', onMove);
          window.removeEventListener('mouseup', onUp);
          clearHighlight();
          ghost.classList.remove('show');
          if (!dragging) return;
          setTimeout(() => { suppressNextClick = false; }, 50);

          const tgt = resolveDropTarget(up.clientX, up.clientY);
          if (!tgt) return;

          if (tgt.kind === 'pin') {
            let added = 0;
            for (const de of dragEntries) {
              if (de.is_dir && !isGDrivePath(de.path) && !isPinned(de.path)) {
                state.config.pinned_paths.push(normPath(de.path));
                added++;
              }
            }
            if (added) { persistConfig(); render(); showToast(`Закреплено в Избранном: ${added}`); }
            return;
          }
          if (tgt.kind === 'shelf') {
            addToShelf(dragEntries);
            return;
          }
          // Upload local files to Google Drive cloud
          if (isGDrivePath(tgt.path) && !isInGDrive()) {
            const fid = gdriveFolderIdOf(tgt.path);
            showToast(`Загружаем в Google Диск (${dragPaths.length})…`);
            try {
              const res = await rika('gdrive_upload', { paths: dragPaths, folder_id: fid });
              showToast(`Загружено на Google Диск: ${res.count}`);
            } catch (err) { showToast(err.message); }
            return;
          }
          // Download Google Drive cloud files to local folder
          if (isInGDrive() && !isGDrivePath(tgt.path)) {
            const filesOnly = dragEntries.filter(x => !x.is_dir);
            if (!filesOnly.length) { showToast('Выберите файлы для скачивания с Google Диска'); return; }
            for (const f of filesOnly) {
              await downloadGDriveEntry(f, tgt.path);
            }
            if (tgt.kind === 'dual') await loadDualDir(state.dualPath);
            return;
          }
          // Standard local move / copy (Ctrl = copy)
          if (!isInGDrive() && !isGDrivePath(tgt.path)) {
            const isCopy = up.ctrlKey || up.metaKey;
            try {
              const res = await rika('copy_or_move', { sources: dragPaths, target_dir: tgt.path, is_move: !isCopy });
              showToast(`${isCopy ? 'Скопировано' : 'Перемещено'} в «${tgt.label}»: ${(res.created || []).length}`);
              if (!isCopy) await refreshCurrentDir(true);
              if (tgt.kind === 'dual') await loadDualDir(state.dualPath);
            } catch (err) { showToast(err.message); }
          }
        };

        window.addEventListener('mousemove', onMove);
        window.addEventListener('mouseup', onUp);
      };

      el.onclick = e => {
        if (suppressNextClick) return;
        e.stopPropagation();
        hideContextMenu();
        if (state.config.single_click_open && !e.ctrlKey && !e.shiftKey && !e.metaKey) {
          openEntry(entry);
          return;
        }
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

    const k = e.key.toLowerCase();
    if ((e.ctrlKey || e.metaKey) && k === 'f') {
      e.preventDefault();
      const si = document.getElementById('rikaSearchInput');
      if (si) { si.focus(); si.select(); }
      return;
    }
    if ((e.ctrlKey || e.metaKey) && e.key === ',') {
      e.preventDefault();
      openSettingsTab('appearance');
      return;
    }
    if (e.key === 'F5') {
      e.preventDefault();
      refreshCurrentDir(false);
      return;
    }

    if (e.target.tagName === 'INPUT' || e.target.tagName === 'SELECT') return;

    if (e.altKey && e.key === 'ArrowLeft') { e.preventDefault(); goBack(); }
    else if (e.altKey && e.key === 'ArrowRight') { e.preventDefault(); goForward(); }
    else if (e.altKey && e.key === 'Enter' && !isInSettings()) {
      e.preventDefault();
      const sel = [...state.selected];
      openPropertiesDialog(sel.length === 1 ? sel[0] : currentPath());
    }
    else if ((e.ctrlKey || e.metaKey) && k === 'l' && !isInSettings()) {
      e.preventDefault();
      state.editingPath = true;
      renderTitlebar(); bindEvents();
      const pi = document.getElementById('pathEditInput');
      if (pi) { pi.focus(); pi.select(); }
    }
    else if ((e.ctrlKey || e.metaKey) && k === 't') {
      e.preventDefault();
      openInNewTab();
    }
    else if ((e.ctrlKey || e.metaKey) && k === 'w') {
      e.preventDefault();
      if (state.activeTabId) closeTab(state.activeTabId);
    }
    else if (!isInSettings() && (e.ctrlKey || e.metaKey) && k === 'a') {
      e.preventDefault();
      state.selected = new Set(getVisibleEntries().map(x => x.path));
      render();
    }
    else if (!isInSettings() && (e.ctrlKey || e.metaKey) && e.shiftKey && k === 'n') {
      e.preventDefault(); openNewFolderModal(currentPath());
    }
    else if (!isInSettings() && (e.ctrlKey || e.metaKey) && k === 'c') { e.preventDefault(); doClipboardCopy(false); }
    else if (!isInSettings() && (e.ctrlKey || e.metaKey) && k === 'x') { e.preventDefault(); doClipboardCopy(true); }
    else if (!isInSettings() && (e.ctrlKey || e.metaKey) && k === 'v') { e.preventDefault(); doClipboardPaste(); }
    else if (!isInSettings() && e.key === 'Delete') { e.preventDefault(); doDelete(); }
    else if (!isInSettings() && e.key === 'F2') { e.preventDefault(); startRename(); }
    else if (!isInSettings() && e.key === 'Backspace') { e.preventDefault(); goBack(); }
    else if (!isInSettings() && e.key === 'Enter' && state.selected.size === 1) {
      e.preventDefault();
      const p = [...state.selected][0];
      const entry = getVisibleEntries().find(x => x.path === p);
      openEntry(entry);
    }
    else if (!isInSettings() && e.key === ' ') {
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
      state.configPath = data.config_path || '';
      state.drives = data.drives || [];
      state.systemFolders = data.system_folders || [];
      state.userHome = data.user_home || null;
      state.installedApps = data.installed_apps || [];
      state.hasWinrar = Boolean(data.has_winrar);
      state.has7zipCli = Boolean(data.has_7zip_cli);
      state.networkDrives = data.network_drives || [];
      state.availableLetters = data.available_letters || [];
      state.cloudEnv = data.cloud_env || state.cloudEnv;
      state.winLightTheme = Boolean(data.win_light_theme);
      if (data.win_accent_hue != null) state.winAccentHue = data.win_accent_hue;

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
