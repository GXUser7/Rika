/**
 * Rika Spring-Loaded Drag & Drop + Edge Auto-Scroll Controller
 * Exposes `window.RikaSpringDnd` (and CommonJS export for Node tests).
 *
 * Features:
 * 1. Deliberate spring-loaded hover-to-open (default 2800ms) during active file drags:
 *    - Tabs (`.win-tab[data-tab-id]`, `.tab-pill[data-tab-id]`) — switches tab, keeps drag active.
 *    - Sidebar folders / favorites / system folders / drives / cloud (`[data-goto]`, excluding `__TRASH__` & `__SETTINGS__`).
 *    - Inner folder rows / grid tiles / compact items (`[data-entry-path]`) & This PC drive tiles (`[data-drive-open]`).
 *    - Dual-pane subfolders (`[data-dual-open][data-dual-isdir="1"]`) & dual-pane Up (`[data-dual-up]`).
 * 2. Drag-back / Up-level navigation:
 *    - Up (`#btnUp`, `[data-act="up"]`), Back (`#btnBack`, `[data-act="back"]`), Forward (`#btnForward`, `[data-act="forward"]`).
 *    - Breadcrumbs (`.crumb-btn[data-crumb-path]`, `.crumb[data-crumb-path]`, `[data-crumb-path]`) — dwell to navigate, drop to move/copy straight into ancestor.
 *    - Survives full `render()` / `updateFileListOnly()` DOM rebuilds seamlessly.
 * 3. Smooth progressive edge auto-scroll (60px zone, 4..22px per 60Hz frame, frame-rate normalized):
 *    - `#fileViewport`, `#dualViewport`, `#rightPane .dual-list`, `.nav-scroll` (vertical) + `#breadcrumbsTrack` (horizontal).
 *    - Zoom-compensated hitboxes matching Rika's `.rika-app { zoom: var(--ui-zoom) }`.
 *    - Pauses/resets dwell timer while actively scrolling so flying folders never auto-open; allows dwelling on top/bottom items when scroll limit is reached.
 * 4. M3E visual dwell feedback:
 *    - Applies `.dnd-spring-hover` + live `--spring-progress` (0..1) + `--spring-duration` for GPU-composited tonal fill & bottom bar.
 *    - Updates `#dragGhost` live countdown subtitle (`Откроется через 3 с…` -> `2 с…` -> `1 с…`) even when the pointer is stationary.
 */
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root && typeof root === 'object') {
    root.RikaSpringDnd = api;
  }
})(typeof window !== 'undefined' ? window : globalThis, function () {
  'use strict';

  const DEFAULTS = Object.freeze({
    dwellMs: 2800,
    edgeZonePx: 60,
    minScrollSpeed: 4,
    maxScrollSpeed: 22,
    horizEdgeZonePx: 36,
    horizMinSpeed: 3,
    horizMaxSpeed: 14,
    navButtonCooldownMs: 450,
    viewportMoveThresholdPx: 4,
    navTimeoutMs: 2500,
    scrollSelectors: Object.freeze([
      '#fileViewport',
      '#dualViewport',
      '#rightPane .dual-list',
      '.nav-scroll'
    ]),
    horizScrollSelectors: Object.freeze([
      '#breadcrumbsTrack'
    ])
  });

  /* =====================================================================
     PURE PATH UTILITIES (WIN32 + UNC + GDRIVE + SPECIAL VIRTUAL PATHS)
     ===================================================================== */
  function isGDrivePath(p) {
    return typeof p === 'string' && p.startsWith('__GDRIVE__');
  }

  function isTrashPath(p) {
    return typeof p === 'string' && (p === '__TRASH__' || p.startsWith('__TRASH__::'));
  }

  function isTagPath(p) {
    return typeof p === 'string' && p.startsWith('__TAG__::');
  }

  function isSpecialPath(p) {
    return p === '__PC__' || p === '__TRASH__' || p === '__SETTINGS__' || p === '__RICO_BG__' || isTagPath(p);
  }

  function normPath(p) {
    const raw = String(p || '');
    if (!raw || isSpecialPath(raw) || isGDrivePath(raw) || isTrashPath(raw)) {
      return raw;
    }
    return raw.replace(/\//g, '\\').replace(/\\+$/, (m, off) => (off <= 2 ? '\\' : ''));
  }

  function normKey(p) {
    const n = normPath(p);
    return isGDrivePath(n) ? n : n.toLowerCase();
  }

  function pathEq(a, b) {
    if (!a && !b) return true;
    if (!a || !b) return false;
    const na = normPath(a);
    const nb = normPath(b);
    if (isGDrivePath(na) || isGDrivePath(nb)) return na === nb;
    return na.toLowerCase() === nb.toLowerCase();
  }

  function parentOf(p) {
    if (!p || isSpecialPath(p) || isGDrivePath(p) || isTrashPath(p)) {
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

  function defaultBaseNameOf(p) {
    if (!p || p === '__PC__') return 'Этот компьютер';
    if (p === '__TRASH__') return 'Корзина';
    if (p === '__SETTINGS__') return 'Настройки';
    if (isGDrivePath(p)) return 'Google Диск';
    const trimmed = String(p).replace(/\//g, '\\').replace(/\\+$/, '');
    const idx = trimmed.lastIndexOf('\\');
    return idx >= 0 ? trimmed.slice(idx + 1) : trimmed;
  }

  function isSameOrDescendant(candidatePath, ancestorPath) {
    if (!candidatePath || !ancestorPath) return false;
    if (pathEq(candidatePath, ancestorPath)) return true;
    if (
      isSpecialPath(candidatePath) ||
      isSpecialPath(ancestorPath) ||
      isGDrivePath(candidatePath) ||
      isGDrivePath(ancestorPath) ||
      isTrashPath(candidatePath) ||
      isTrashPath(ancestorPath)
    ) {
      return false;
    }
    const c = normPath(candidatePath).toLowerCase();
    const a = normPath(ancestorPath).toLowerCase();
    const prefix = a.endsWith('\\') ? a : (a + '\\');
    return c.startsWith(prefix);
  }

  function isAnySameOrDescendant(candidatePath, dragPaths) {
    if (!candidatePath || !Array.isArray(dragPaths) || !dragPaths.length) return false;
    for (let i = 0; i < dragPaths.length; i++) {
      if (isSameOrDescendant(candidatePath, dragPaths[i])) return true;
    }
    return false;
  }

  function areAllSourcesDirectlyIn(dragPaths, targetDir, originPath) {
    if (!targetDir || !Array.isArray(dragPaths) || !dragPaths.length) return false;
    for (let i = 0; i < dragPaths.length; i++) {
      const dp = dragPaths[i];
      if (isGDrivePath(dp)) {
        if (!originPath || !pathEq(originPath, targetDir)) return false;
      } else {
        const par = parentOf(dp);
        if (!par || !pathEq(par, targetDir)) return false;
      }
    }
    return true;
  }

  function isElementDisabled(el) {
    if (!el) return true;
    if (el.disabled === true) return true;
    if (el.classList && el.classList.contains('disabled')) return true;
    if (typeof el.getAttribute === 'function' && el.getAttribute('aria-disabled') === 'true') return true;
    return false;
  }

  function formatDwellHint(target, remainingSec) {
    if (!target || !remainingSec || remainingSec <= 0) return '';
    const sec = Math.max(1, Math.round(remainingSec));
    if (target.kind === 'up' || target.kind === 'dual-up') return `Наверх через ${sec} с…`;
    if (target.kind === 'back') return `Назад через ${sec} с…`;
    if (target.kind === 'forward') return `Вперёд через ${sec} с…`;
    return `Откроется через ${sec} с…`;
  }

  /* =====================================================================
     CONTROLLER FACTORY
     ===================================================================== */
  function create(options = {}) {
    const cfg = {
      dwellMs: Number.isFinite(options.dwellMs) ? Math.max(400, options.dwellMs) : DEFAULTS.dwellMs,
      edgeZonePx: Number.isFinite(options.edgeZonePx) ? Math.max(16, options.edgeZonePx) : DEFAULTS.edgeZonePx,
      minScrollSpeed: Number.isFinite(options.minScrollSpeed) ? options.minScrollSpeed : DEFAULTS.minScrollSpeed,
      maxScrollSpeed: Number.isFinite(options.maxScrollSpeed) ? options.maxScrollSpeed : DEFAULTS.maxScrollSpeed,
      horizEdgeZonePx: Number.isFinite(options.horizEdgeZonePx) ? options.horizEdgeZonePx : DEFAULTS.horizEdgeZonePx,
      horizMinSpeed: Number.isFinite(options.horizMinSpeed) ? options.horizMinSpeed : DEFAULTS.horizMinSpeed,
      horizMaxSpeed: Number.isFinite(options.horizMaxSpeed) ? options.horizMaxSpeed : DEFAULTS.horizMaxSpeed,
      navButtonCooldownMs: Number.isFinite(options.navButtonCooldownMs) ? options.navButtonCooldownMs : DEFAULTS.navButtonCooldownMs,
      viewportMoveThresholdPx: Number.isFinite(options.viewportMoveThresholdPx) ? options.viewportMoveThresholdPx : DEFAULTS.viewportMoveThresholdPx,
      navTimeoutMs: Number.isFinite(options.navTimeoutMs) ? options.navTimeoutMs : DEFAULTS.navTimeoutMs,
      scrollSelectors: Array.isArray(options.scrollSelectors) ? options.scrollSelectors : DEFAULTS.scrollSelectors,
      horizScrollSelectors: Array.isArray(options.horizScrollSelectors) ? options.horizScrollSelectors : DEFAULTS.horizScrollSelectors
    };

    const doc = options.document || (typeof document !== 'undefined' ? document : null);
    const win = options.window || (typeof window !== 'undefined' ? window : null);
    const nowFn = typeof options.now === 'function'
      ? options.now
      : () => (typeof performance !== 'undefined' && performance.now ? performance.now() : Date.now());
    const rafFn = typeof options.requestAnimationFrame === 'function'
      ? options.requestAnimationFrame
      : (cb) => (win && typeof win.requestAnimationFrame === 'function'
        ? win.requestAnimationFrame(cb)
        : setTimeout(() => cb(nowFn()), 16));
    const cafFn = typeof options.cancelAnimationFrame === 'function'
      ? options.cancelAnimationFrame
      : (id) => {
        if (win && typeof win.cancelAnimationFrame === 'function') win.cancelAnimationFrame(id);
        else clearTimeout(id);
      };

    const hooks = {
      getCurrentPath: options.getCurrentPath || (() => '__PC__'),
      getActiveTabId: options.getActiveTabId || (() => null),
      getTabs: options.getTabs || (() => []),
      getVisibleEntries: options.getVisibleEntries || (() => []),
      getDualPath: options.getDualPath || (() => null),
      getDualEntries: options.getDualEntries || (() => []),
      getRectScaleFactor: options.getRectScaleFactor || null,
      getGhostEl: options.getGhostEl || (() => (doc ? doc.getElementById('dragGhost') : null)),
      baseNameOf: options.baseNameOf || defaultBaseNameOf,
      onSwitchTab: options.onSwitchTab || null,
      onNavigateTo: options.onNavigateTo || null,
      onGoBack: options.onGoBack || null,
      onGoForward: options.onGoForward || null,
      onGoUp: options.onGoUp || null,
      onDualNavigate: options.onDualNavigate || null,
      onDualGoUp: options.onDualGoUp || null,
      onAutoScroll: options.onAutoScroll || null,
      onSpringTriggered: options.onSpringTriggered || null,
      onStateChange: options.onStateChange || null
    };

    // Session state
    let active = false;
    let session = null; // { dragPaths, dragEntries, originPath, fromGDrive, navigated, navCount }
    let pointerX = 0;
    let pointerY = 0;
    let hasPointer = false;
    let suppressClickUntil = 0;

    // Dwell state
    let dwellTarget = null; // { el, kind, key, path, tabId, label, ghostLabel }
    let dwellStartAt = 0;
    let dwellProgress = 0;
    let dwellLastSec = 0;

    // Post-navigation guards
    let navigating = false;
    let navSeq = 0;
    let navFallbackTimer = null;
    let awaitingMoveForViewport = false;
    let vpNavAnchorX = 0;
    let vpNavAnchorY = 0;
    let awaitingMoveForDual = false;
    let dualNavAnchorX = 0;
    let dualNavAnchorY = 0;
    let navButtonReadyAt = 0;
    let lastNavButtonKey = '';

    // Loop & scroll state
    let rafId = 0;
    let lastFrameAt = 0;
    let autoScrolling = false;
    let scrollContainerEl = null;

    function getScaleFactor() {
      if (typeof hooks.getRectScaleFactor === 'function') {
        const v = Number(hooks.getRectScaleFactor());
        if (Number.isFinite(v) && v > 0) return v;
      }
      if (!doc || !win) return 1;
      const app = doc.getElementById('rikaApp');
      if (!app || typeof app.getBoundingClientRect !== 'function') return 1;
      const r = app.getBoundingClientRect();
      if (!r || !r.width || !win.innerWidth) return 1;
      const ratio = win.innerWidth / r.width;
      return Math.abs(ratio - 1) > 0.03 ? ratio : 1;
    }

    function getScaledRect(el) {
      if (!el || typeof el.getBoundingClientRect !== 'function') return null;
      const raw = el.getBoundingClientRect();
      const s = getScaleFactor();
      if (s === 1) {
        return { left: raw.left, right: raw.right, top: raw.top, bottom: raw.bottom, width: raw.right - raw.left, height: raw.bottom - raw.top };
      }
      const left = raw.left * s;
      const right = raw.right * s;
      const top = raw.top * s;
      const bottom = raw.bottom * s;
      return { left, right, top, bottom, width: right - left, height: bottom - top };
    }

    function clearDwellClasses(el) {
      if (!el) return;
      if (el.classList) el.classList.remove('dnd-spring-hover');
      if (el.style && typeof el.style.removeProperty === 'function') {
        el.style.removeProperty('--spring-progress');
        el.style.removeProperty('--spring-duration');
      }
    }

    function applyDwellClasses(el, progress) {
      if (!el) return;
      if (el.classList) el.classList.add('dnd-spring-hover');
      if (el.style && typeof el.style.setProperty === 'function') {
        el.style.setProperty('--spring-duration', `${cfg.dwellMs}ms`);
        el.style.setProperty('--spring-progress', Math.max(0, Math.min(1, progress)).toFixed(4));
      }
    }

    function syncGhost(ghostOverride) {
      const ghost = ghostOverride || (typeof hooks.getGhostEl === 'function' ? hooks.getGhostEl() : null);
      if (!ghost) return;
      const hint = (active && dwellTarget && dwellLastSec > 0 && !autoScrolling)
        ? formatDwellHint(dwellTarget, dwellLastSec)
        : '';
      if (ghost.classList) {
        ghost.classList.toggle('spring-dwelling', Boolean(hint));
      }
      const existing = typeof ghost.querySelector === 'function' ? ghost.querySelector('.drag-ghost-sub') : null;
      if (hint) {
        if (existing) {
          if (existing.textContent !== hint) existing.textContent = hint;
        } else if (doc && typeof doc.createElement === 'function') {
          const sub = doc.createElement('span');
          sub.className = 'drag-ghost-sub';
          sub.textContent = hint;
          const body = typeof ghost.querySelector === 'function' ? ghost.querySelector('.drag-ghost-body') : null;
          (body || ghost).appendChild(sub);
        }
      } else if (existing && existing.parentNode) {
        existing.parentNode.removeChild(existing);
      }
    }

    function positionGhost(ghostOverride, x = pointerX, y = pointerY) {
      const ghost = ghostOverride || (typeof hooks.getGhostEl === 'function' ? hooks.getGhostEl() : null);
      if (!ghost || !ghost.style) return;
      const offsetX = 14;
      const offsetY = 14;
      let left = x + offsetX;
      let top = y + offsetY;
      if (win && typeof ghost.getBoundingClientRect === 'function') {
        const r = ghost.getBoundingClientRect();
        const gw = r ? (r.width || 0) : 0;
        const gh = r ? (r.height || 0) : 0;
        if (gw > 0 && win.innerWidth && left + gw > win.innerWidth - 8) {
          left = Math.max(8, x - gw - 12);
        }
        if (gh > 0 && win.innerHeight && top + gh > win.innerHeight - 8) {
          top = Math.max(8, y - gh - 12);
        }
      }
      ghost.style.left = `${Math.round(left)}px`;
      ghost.style.top = `${Math.round(top)}px`;
    }

    function cancelDwell() {
      const had = Boolean(dwellTarget);
      if (dwellTarget && dwellTarget.el) {
        clearDwellClasses(dwellTarget.el);
      }
      dwellTarget = null;
      dwellStartAt = 0;
      dwellProgress = 0;
      dwellLastSec = 0;
      if (had) {
        syncGhost();
      }
    }

    function getSnapshot() {
      const hintText = (active && dwellTarget && dwellLastSec > 0 && !autoScrolling)
        ? formatDwellHint(dwellTarget, dwellLastSec)
        : '';
      return {
        active,
        springTarget: dwellTarget,
        dwelling: Boolean(active && dwellTarget && !autoScrolling),
        progress: dwellProgress,
        remainingSec: dwellLastSec,
        hintText,
        isAutoScrolling: autoScrolling,
        scrollContainer: scrollContainerEl,
        navigated: Boolean(session && session.navigated),
        navigating
      };
    }

    function emitStateChange() {
      if (typeof hooks.onStateChange === 'function') {
        try {
          hooks.onStateChange(getSnapshot());
        } catch (_) {}
      }
    }

    function lookupVisibleEntry(path) {
      const list = hooks.getVisibleEntries();
      if (!Array.isArray(list)) return null;
      for (let i = 0; i < list.length; i++) {
        if (list[i] && pathEq(list[i].path, path)) return list[i];
      }
      return null;
    }

    function lookupDualEntry(path) {
      const list = hooks.getDualEntries();
      if (!Array.isArray(list)) return null;
      for (let i = 0; i < list.length; i++) {
        if (list[i] && pathEq(list[i].path, path)) return list[i];
      }
      return null;
    }

    function isEntryElementFolder(el, entry) {
      if (entry && typeof entry.is_dir === 'boolean') return entry.is_dir;
      if (el && el.dataset && el.dataset.entryIsdir === '1') return true;
      if (el && typeof el.querySelector === 'function') {
        if (el.querySelector('.f-name.is-folder, .f-icon-box.folder, .tile-visual.folder')) return true;
      }
      return false;
    }

    function extractLabelFromEl(el, fallbackPath) {
      if (el) {
        if (el.dataset && el.dataset.favLabel) return el.dataset.favLabel;
        if (typeof el.querySelector === 'function') {
          const lbl = el.querySelector('.nr-label, .fav-tile-label, .sb-drive-name, .tab-label, .pc-drive-title, .tile-name, .c-name');
          if (lbl && lbl.textContent && lbl.textContent.trim()) return lbl.textContent.trim();
        }
      }
      return hooks.baseNameOf(fallbackPath);
    }

    /* =====================================================================
       SPRING TARGET RESOLUTION
       ===================================================================== */
    function resolveSpringTarget(x, y, now = nowFn()) {
      if (!active || !session || !doc || typeof doc.elementFromPoint !== 'function') return null;
      const hit = doc.elementFromPoint(x, y);
      if (!hit || typeof hit.closest !== 'function') return null;

      const cur = hooks.getCurrentPath();
      const dragPaths = session.dragPaths;

      // 1. Tab switch (`.win-tab[data-tab-id]` or `.tab-pill[data-tab-id]`)
      const tabEl = hit.closest('.win-tab[data-tab-id], .tab-pill[data-tab-id]');
      if (tabEl) {
        const tabId = tabEl.dataset.tabId;
        const activeTabId = hooks.getActiveTabId();
        if (!tabId || (activeTabId && tabId === activeTabId) || (tabEl.classList && tabEl.classList.contains('active'))) {
          return null;
        }
        if (tabEl.classList && tabEl.classList.contains('settings-tab')) return null;
        const tabs = hooks.getTabs();
        const tabObj = Array.isArray(tabs) ? tabs.find(t => t && t.id === tabId) : null;
        if (tabObj && (tabObj.path === '__SETTINGS__' || tabObj.path === '__TRASH__')) {
          return null;
        }
        const label = tabObj
          ? hooks.baseNameOf(tabObj.path, tabObj)
          : extractLabelFromEl(tabEl, tabId);
        return {
          el: tabEl,
          kind: 'tab',
          key: `tab:${tabId}`,
          tabId,
          path: tabObj ? tabObj.path : '',
          label,
          ghostLabel: `Перейти во вкладку «${label}»`
        };
      }

      // 2. Navigation buttons: Back, Forward, Up, Dual-Up
      const navBtn = hit.closest('#btnBack, [data-act="back"], #btnForward, [data-act="forward"], #btnUp, [data-act="up"], [data-dual-up]');
      if (navBtn) {
        if (isElementDisabled(navBtn)) return null;
        let kind = null;
        let label = '';
        let ghostLabel = '';
        if (navBtn.hasAttribute && navBtn.hasAttribute('data-dual-up')) {
          const dp = hooks.getDualPath();
          if (!dp || dp === '__PC__') return null;
          kind = 'dual-up';
          label = 'На уровень вверх (2-я панель)';
          ghostLabel = 'Подняться выше (2-я панель)';
        } else if (navBtn.id === 'btnBack' || navBtn.dataset?.act === 'back') {
          kind = 'back';
          label = 'Назад';
          ghostLabel = 'Вернуться назад';
        } else if (navBtn.id === 'btnForward' || navBtn.dataset?.act === 'forward') {
          kind = 'forward';
          label = 'Вперёд';
          ghostLabel = 'Перейти вперёд';
        } else if (navBtn.id === 'btnUp' || navBtn.dataset?.act === 'up') {
          if (cur === '__PC__' || cur === '__SETTINGS__') return null;
          kind = 'up';
          label = 'На папку выше';
          ghostLabel = 'Перейти на папку выше';
        }
        if (kind) {
          const key = `act:${kind}`;
          if (key === lastNavButtonKey && now < navButtonReadyAt) {
            return null;
          }
          return { el: navBtn, kind, key, path: '', label, ghostLabel };
        }
      }

      // 3. Breadcrumb segment (`.crumb-btn[data-crumb-path]`, `.crumb[data-crumb-path]`, `[data-crumb-path]`)
      const crumbEl = hit.closest('[data-crumb-path]');
      if (crumbEl) {
        const cp = crumbEl.dataset.crumbPath;
        if (!cp || cp === '__SETTINGS__' || cp === '__TRASH__') return null;
        if ((crumbEl.classList && crumbEl.classList.contains('current')) || pathEq(cp, cur)) return null;
        if (isAnySameOrDescendant(cp, dragPaths)) return null;
        const label = hooks.baseNameOf(cp);
        return {
          el: crumbEl,
          kind: 'crumb',
          key: `crumb:${normKey(cp)}`,
          path: cp,
          label,
          ghostLabel: `Открыть «${label}»`
        };
      }

      // 4. Sidebar navigation target (`[data-goto]`, excluding Trash & Settings)
      const gotoEl = hit.closest('[data-goto]');
      if (gotoEl) {
        const gp = gotoEl.dataset.goto;
        if (!gp || gp === '__TRASH__' || gp === '__SETTINGS__') return null;
        if (pathEq(gp, cur)) return null;
        if (isAnySameOrDescendant(gp, dragPaths)) return null;
        const label = extractLabelFromEl(gotoEl, gp);
        return {
          el: gotoEl,
          kind: 'sidebar',
          key: `goto:${normKey(gp)}`,
          path: gp,
          label,
          ghostLabel: `Открыть «${label}»`
        };
      }

      // 5. Inner folder row / grid tile / compact item inside `#fileViewport`
      const entryEl = hit.closest('[data-entry-path]');
      if (entryEl) {
        if (awaitingMoveForViewport) return null;
        if (cur === '__TRASH__' || cur === '__SETTINGS__') return null;
        const tp = entryEl.dataset.entryPath;
        if (!tp || isTrashPath(tp)) return null;
        const entry = lookupVisibleEntry(tp);
        if (!isEntryElementFolder(entryEl, entry)) return null;
        if (isAnySameOrDescendant(tp, dragPaths)) return null;
        const label = (entry && entry.name) ? entry.name : hooks.baseNameOf(tp);
        return {
          el: entryEl,
          kind: 'folder',
          key: `folder:${normKey(tp)}`,
          path: tp,
          label,
          ghostLabel: `Открыть «${label}»`
        };
      }

      // 6. This PC drive / cloud tiles inside `#fileViewport`
      const driveEl = hit.closest('[data-drive-open]');
      if (driveEl) {
        if (awaitingMoveForViewport) return null;
        const dp = driveEl.dataset.driveOpen;
        if (!dp || dp === '__PC__' || dp === '__TRASH__' || dp === '__SETTINGS__') return null;
        if (isAnySameOrDescendant(dp, dragPaths)) return null;
        const label = extractLabelFromEl(driveEl, dp);
        return {
          el: driveEl,
          kind: 'drive',
          key: `drive:${normKey(dp)}`,
          path: dp,
          label,
          ghostLabel: `Открыть «${label}»`
        };
      }

      // 7. Dual-pane subfolder row (`[data-dual-open]` in `#rightPane` / `#dualViewport`)
      const dualEl = hit.closest('[data-dual-open]');
      if (dualEl) {
        if (awaitingMoveForDual) return null;
        const dp = dualEl.dataset.dualOpen;
        if (!dp || dp === '__TRASH__' || dp === '__SETTINGS__') return null;
        const dualEntry = lookupDualEntry(dp);
        const isDir = dualEl.dataset.dualIsdir === '1' || Boolean(dualEntry && dualEntry.is_dir);
        if (!isDir) return null;
        if (isAnySameOrDescendant(dp, dragPaths)) return null;
        const label = (dualEntry && dualEntry.name) ? dualEntry.name : extractLabelFromEl(dualEl, dp);
        return {
          el: dualEl,
          kind: 'dual-folder',
          key: `dual:${normKey(dp)}`,
          path: dp,
          label,
          ghostLabel: `Открыть во 2-й панели «${label}»`
        };
      }

      return null;
    }

    /* =====================================================================
       LIVE DROP TARGET RESOLUTION (SAFE ACROSS RENDER() + SPRING NAVIGATION)
       ===================================================================== */
    function resolveDropTarget(x, y, dragCtxOverride) {
      if (!doc || typeof doc.elementFromPoint !== 'function') return null;
      const hit = doc.elementFromPoint(x, y);
      if (!hit || typeof hit.closest !== 'function') return null;

      const ctx = dragCtxOverride || session;
      if (!ctx || !Array.isArray(ctx.dragPaths) || !ctx.dragPaths.length) return null;

      const cur = hooks.getCurrentPath();
      const dragPaths = ctx.dragPaths;
      const dragEntries = Array.isArray(ctx.dragEntries) ? ctx.dragEntries : [];
      const originPath = ctx.originPath || cur;
      const fromGDrive = typeof ctx.fromGDrive === 'boolean'
        ? ctx.fromGDrive
        : dragPaths.some(isGDrivePath);
      const navigated = Boolean(ctx.navigated || (originPath && cur && !pathEq(cur, originPath)));

      // 1. Inner folder row / tile / compact item
      const entryEl = hit.closest('[data-entry-path]');
      if (entryEl) {
        const tp = entryEl.dataset.entryPath;
        const entry = lookupVisibleEntry(tp);
        const isDir = isEntryElementFolder(entryEl, entry);
        if (isDir) {
          if (
            tp &&
            !isTrashPath(tp) &&
            cur !== '__TRASH__' &&
            !isAnySameOrDescendant(tp, dragPaths) &&
            !areAllSourcesDirectlyIn(dragPaths, tp, originPath)
          ) {
            return {
              el: entryEl,
              kind: 'folder',
              path: tp,
              label: (entry && entry.name) ? entry.name : hooks.baseNameOf(tp)
            };
          }
          // Hovering an invalid folder (e.g., dragged folder itself or source parent) must NOT fall through to viewport!
          return null;
        }
        // Non-folder file row/tile inside a navigated viewport can fall through to viewport drop below.
      }

      // 2. This PC drive / cloud tile
      const driveEl = hit.closest('[data-drive-open]');
      if (driveEl) {
        const dp = driveEl.dataset.driveOpen;
        if (
          dp &&
          !isSpecialPath(dp) &&
          !isAnySameOrDescendant(dp, dragPaths) &&
          !areAllSourcesDirectlyIn(dragPaths, dp, originPath)
        ) {
          return { el: driveEl, kind: 'folder', path: dp, label: extractLabelFromEl(driveEl, dp) };
        }
        return null;
      }

      // 3. Dual-pane subfolder row
      const dualEl = hit.closest('[data-dual-open]');
      if (dualEl) {
        const dp = dualEl.dataset.dualOpen;
        const dualEntry = lookupDualEntry(dp);
        const isDir = dualEl.dataset.dualIsdir === '1' || Boolean(dualEntry && dualEntry.is_dir);
        if (isDir) {
          if (
            dp &&
            !isSpecialPath(dp) &&
            !isAnySameOrDescendant(dp, dragPaths) &&
            !areAllSourcesDirectlyIn(dragPaths, dp, originPath)
          ) {
            return {
              el: dualEl,
              kind: 'dual',
              path: dp,
              label: (dualEntry && dualEntry.name) ? dualEntry.name : extractLabelFromEl(dualEl, dp)
            };
          }
          return null;
        }
      }

      // 4. Sidebar `[data-goto]` (Trash + Tags + folders + drives + cloud)
      const gotoEl = hit.closest('[data-goto]');
      if (gotoEl && gotoEl.dataset.goto !== '__PC__' && gotoEl.dataset.goto !== '__SETTINGS__') {
        const gp = gotoEl.dataset.goto;
        if (gp === '__TRASH__') {
          if (!fromGDrive && !isTrashPath(originPath)) {
            return { el: gotoEl, kind: 'trash', path: '__TRASH__', label: 'Корзину' };
          }
          return null;
        }
        if (isTagPath(gp)) {
          if (!fromGDrive && !isTrashPath(originPath)) {
            return {
              el: gotoEl,
              kind: 'tag',
              path: gp,
              tagId: gp.slice('__TAG__::'.length),
              label: extractLabelFromEl(gotoEl, gp)
            };
          }
          return null;
        }
        if (
          gp &&
          !isAnySameOrDescendant(gp, dragPaths) &&
          !areAllSourcesDirectlyIn(dragPaths, gp, originPath)
        ) {
          return { el: gotoEl, kind: 'folder', path: gp, label: extractLabelFromEl(gotoEl, gp) };
        }
        // If inside `#favGridDrop` (e.g. dragging a subfolder onto the active favorite tile to pin it),
        // fall through to step 5 (`#favGridDrop`) instead of blocking pin!
      }

      // 5. Favorites pin drop zone (gaps/header of `#favGridDrop`)
      const favZone = hit.closest('#favGridDrop');
      if (favZone && dragEntries.some(x => x && x.is_dir && !isGDrivePath(x.path) && !isTrashPath(x.path))) {
        return { el: favZone, kind: 'pin', path: '', label: 'Избранное' };
      }

      // 6. Breadcrumb segment drop (move/copy directly into ancestor folder!)
      const crumbEl = hit.closest('[data-crumb-path]');
      if (crumbEl) {
        const cp = crumbEl.dataset.crumbPath;
        if (
          cp &&
          !isSpecialPath(cp) &&
          !isAnySameOrDescendant(cp, dragPaths) &&
          !areAllSourcesDirectlyIn(dragPaths, cp, originPath)
        ) {
          return { el: crumbEl, kind: 'folder', path: cp, label: hooks.baseNameOf(cp) };
        }
        return null;
      }

      // 7. Shelf island
      const shelfEl = hit.closest('#shelfDrop');
      if (shelfEl && !fromGDrive) {
        return { el: shelfEl, kind: 'shelf', path: '', label: 'Полку' };
      }

      // 8. Dual pane background (`#rightPane` / `#dualViewport`)
      const rpEl = hit.closest('#rightPane, #dualViewport');
      if (rpEl) {
        const dualPath = hooks.getDualPath();
        if (
          dualPath &&
          !isSpecialPath(dualPath) &&
          !isAnySameOrDescendant(dualPath, dragPaths) &&
          !areAllSourcesDirectlyIn(dragPaths, dualPath, originPath)
        ) {
          return { el: rpEl, kind: 'dual', path: dualPath, label: hooks.baseNameOf(dualPath) };
        }
        return null;
      }

      // 9. Active `#fileViewport` background drop (ONLY when navigated into a valid destination folder!)
      const vpEl = hit.closest('#fileViewport');
      if (
        vpEl &&
        navigated &&
        cur &&
        !isSpecialPath(cur) &&
        !isAnySameOrDescendant(cur, dragPaths) &&
        !areAllSourcesDirectlyIn(dragPaths, cur, originPath)
      ) {
        return { el: vpEl, kind: 'viewport', path: cur, label: hooks.baseNameOf(cur) };
      }

      return null;
    }

    /* =====================================================================
       EDGE AUTO-SCROLL ENGINE (PROGRESSIVE SPEED, FRAME-RATE NORMALIZED)
       ===================================================================== */
    function computeEdgeSpeed(distFromEdge, zonePx, minSpeed, maxSpeed, dtFactor) {
      const clamped = Math.max(0, Math.min(zonePx, distFromEdge));
      const t = 1 - (clamped / zonePx); // 0 at outer edge of zone -> 1 right at border
      const speed = minSpeed + (maxSpeed - minSpeed) * (t * t);
      return speed * dtFactor;
    }

    function isInActiveScrollEdge(x, y) {
      if (!active || !doc || typeof doc.querySelector !== 'function') return false;
      for (let i = 0; i < cfg.scrollSelectors.length; i++) {
        const el = doc.querySelector(cfg.scrollSelectors[i]);
        if (!el) continue;
        const maxScroll = (el.scrollHeight || 0) - (el.clientHeight || 0);
        if (maxScroll <= 1) continue;
        const rect = getScaledRect(el);
        if (!rect || rect.width <= 0 || rect.height <= 0) continue;
        if (x < rect.left || x > rect.right || y < rect.top || y > rect.bottom) continue;
        const zone = Math.min(cfg.edgeZonePx, rect.height * 0.42);
        const distTop = y - rect.top;
        const distBot = rect.bottom - y;
        if ((distTop >= 0 && distTop < zone && el.scrollTop > 0.5) ||
            (distBot >= 0 && distBot < zone && el.scrollTop < maxScroll - 0.5)) {
          return true;
        }
      }
      for (let i = 0; i < cfg.horizScrollSelectors.length; i++) {
        const el = doc.querySelector(cfg.horizScrollSelectors[i]);
        if (!el) continue;
        const maxScrollX = (el.scrollWidth || 0) - (el.clientWidth || 0);
        if (maxScrollX <= 1) continue;
        const rect = getScaledRect(el);
        if (!rect || rect.width <= 0 || rect.height <= 0) continue;
        if (x < rect.left || x > rect.right || y < rect.top || y > rect.bottom) continue;
        const zone = Math.min(cfg.horizEdgeZonePx, rect.width * 0.3);
        const distLeft = x - rect.left;
        const distRight = rect.right - x;
        if ((distLeft >= 0 && distLeft < zone && el.scrollLeft > 0.5) ||
            (distRight >= 0 && distRight < zone && el.scrollLeft < maxScrollX - 0.5)) {
          return true;
        }
      }
      return false;
    }

    function stepAutoScroll(dtMs) {
      if (!active || !hasPointer || !doc || typeof doc.querySelector !== 'function') {
        return { scrolled: false, container: null, vy: 0, vx: 0 };
      }
      const dtFactor = Math.max(0.4, Math.min(2.5, dtMs / 16.667));

      // Vertical scroll containers (`#fileViewport`, `#dualViewport`, `#rightPane .dual-list`, `.nav-scroll`)
      for (let i = 0; i < cfg.scrollSelectors.length; i++) {
        const el = doc.querySelector(cfg.scrollSelectors[i]);
        if (!el) continue;
        const maxScroll = (el.scrollHeight || 0) - (el.clientHeight || 0);
        if (maxScroll <= 1) continue;
        const rect = getScaledRect(el);
        if (!rect || rect.width <= 0 || rect.height <= 0) continue;
        if (pointerX < rect.left || pointerX > rect.right || pointerY < rect.top || pointerY > rect.bottom) {
          continue;
        }

        const zone = Math.min(cfg.edgeZonePx, rect.height * 0.42);
        const distTop = pointerY - rect.top;
        const distBot = rect.bottom - pointerY;
        let vy = 0;

        if (distTop >= 0 && distTop < zone && el.scrollTop > 0.5) {
          vy = -computeEdgeSpeed(distTop, zone, cfg.minScrollSpeed, cfg.maxScrollSpeed, dtFactor);
        } else if (distBot >= 0 && distBot < zone && el.scrollTop < maxScroll - 0.5) {
          vy = computeEdgeSpeed(distBot, zone, cfg.minScrollSpeed, cfg.maxScrollSpeed, dtFactor);
        }

        if (vy !== 0) {
          const prev = el.scrollTop;
          const next = Math.max(0, Math.min(maxScroll, prev + vy));
          el.scrollTop = next;
          if (Math.abs(el.scrollTop - prev) > 0.01) {
            return { scrolled: true, container: el, vy: el.scrollTop - prev, vx: 0 };
          }
        }
      }

      // Horizontal scroll containers (e.g. long `#breadcrumbsTrack`)
      for (let i = 0; i < cfg.horizScrollSelectors.length; i++) {
        const el = doc.querySelector(cfg.horizScrollSelectors[i]);
        if (!el) continue;
        const maxScrollX = (el.scrollWidth || 0) - (el.clientWidth || 0);
        if (maxScrollX <= 1) continue;
        const rect = getScaledRect(el);
        if (!rect || rect.width <= 0 || rect.height <= 0) continue;
        if (pointerX < rect.left || pointerX > rect.right || pointerY < rect.top || pointerY > rect.bottom) {
          continue;
        }

        const zone = Math.min(cfg.horizEdgeZonePx, rect.width * 0.3);
        const distLeft = pointerX - rect.left;
        const distRight = rect.right - pointerX;
        let vx = 0;

        if (distLeft >= 0 && distLeft < zone && el.scrollLeft > 0.5) {
          vx = -computeEdgeSpeed(distLeft, zone, cfg.horizMinSpeed, cfg.horizMaxSpeed, dtFactor);
        } else if (distRight >= 0 && distRight < zone && el.scrollLeft < maxScrollX - 0.5) {
          vx = computeEdgeSpeed(distRight, zone, cfg.horizMinSpeed, cfg.horizMaxSpeed, dtFactor);
        }

        if (vx !== 0) {
          const prev = el.scrollLeft;
          const next = Math.max(0, Math.min(maxScrollX, prev + vx));
          el.scrollLeft = next;
          if (Math.abs(el.scrollLeft - prev) > 0.01) {
            return { scrolled: true, container: el, vy: 0, vx: el.scrollLeft - prev };
          }
        }
      }

      return { scrolled: false, container: null, vy: 0, vx: 0 };
    }

    /* =====================================================================
       DWELL LIFECYCLE & SPRING TRIGGER
       ===================================================================== */
    function triggerSpringTarget(target, now) {
      if (!active || !session || !target) return;

      // Visual pop & clean reset before navigation
      if (target.el) {
        clearDwellClasses(target.el);
        if (target.el.classList) {
          target.el.classList.add('dnd-spring-triggered');
        }
      }
      dwellTarget = null;
      dwellStartAt = 0;
      dwellProgress = 0;
      dwellLastSec = 0;
      syncGhost();

      session.navigated = true;
      session.navCount = (session.navCount || 0) + 1;

      if (target.kind === 'folder' || target.kind === 'drive') {
        awaitingMoveForViewport = true;
        vpNavAnchorX = pointerX;
        vpNavAnchorY = pointerY;
      } else if (target.kind === 'dual-folder') {
        awaitingMoveForDual = true;
        dualNavAnchorX = pointerX;
        dualNavAnchorY = pointerY;
      } else if (target.kind === 'back' || target.kind === 'forward' || target.kind === 'up' || target.kind === 'dual-up') {
        lastNavButtonKey = target.key;
        navButtonReadyAt = now + cfg.navButtonCooldownMs;
      }

      navigating = true;
      const mySeq = ++navSeq;
      if (navFallbackTimer) {
        clearTimeout(navFallbackTimer);
        navFallbackTimer = null;
      }

      const finishNavigation = () => {
        if (navSeq !== mySeq) return;
        navigating = false;
        if (navFallbackTimer) {
          clearTimeout(navFallbackTimer);
          navFallbackTimer = null;
        }
        if (target.kind === 'back' || target.kind === 'forward' || target.kind === 'up' || target.kind === 'dual-up') {
          navButtonReadyAt = nowFn() + cfg.navButtonCooldownMs;
        }
        if (active) {
          evaluateDwell(nowFn());
          emitStateChange();
        }
      };

      navFallbackTimer = setTimeout(finishNavigation, cfg.navTimeoutMs);

      let actionResult;
      try {
        if (target.kind === 'tab' && typeof hooks.onSwitchTab === 'function') {
          actionResult = hooks.onSwitchTab(target.tabId, target);
        } else if ((target.kind === 'sidebar' || target.kind === 'folder' || target.kind === 'drive' || target.kind === 'crumb') && typeof hooks.onNavigateTo === 'function') {
          actionResult = hooks.onNavigateTo(target.path, target.label, target);
        } else if (target.kind === 'back' && typeof hooks.onGoBack === 'function') {
          actionResult = hooks.onGoBack(target);
        } else if (target.kind === 'forward' && typeof hooks.onGoForward === 'function') {
          actionResult = hooks.onGoForward(target);
        } else if (target.kind === 'up' && typeof hooks.onGoUp === 'function') {
          actionResult = hooks.onGoUp(target);
        } else if (target.kind === 'dual-folder' && typeof hooks.onDualNavigate === 'function') {
          actionResult = hooks.onDualNavigate(target.path, target);
        } else if (target.kind === 'dual-up' && typeof hooks.onDualGoUp === 'function') {
          actionResult = hooks.onDualGoUp(target);
        }
      } catch (_) {
        finishNavigation();
        return;
      }

      if (typeof hooks.onSpringTriggered === 'function') {
        try {
          hooks.onSpringTriggered(target, getSnapshot());
        } catch (_) {}
      }

      if (actionResult && typeof actionResult.then === 'function') {
        actionResult.then(finishNavigation, finishNavigation);
      } else {
        finishNavigation();
      }
    }

    function evaluateDwell(now) {
      if (!active || !hasPointer || navigating || autoScrolling) {
        if (dwellTarget) {
          cancelDwell();
          emitStateChange();
        }
        return;
      }

      const nextTarget = resolveSpringTarget(pointerX, pointerY, now);
      const prevKey = dwellTarget ? dwellTarget.key : null;
      const nextKey = nextTarget ? nextTarget.key : null;

      if (!nextTarget) {
        if (dwellTarget) {
          cancelDwell();
          emitStateChange();
        }
        return;
      }

      if (prevKey === nextKey && dwellTarget) {
        // Same logical target — if DOM was re-rendered underneath, seamlessly transfer highlight
        if (dwellTarget.el !== nextTarget.el) {
          clearDwellClasses(dwellTarget.el);
          dwellTarget = nextTarget;
          applyDwellClasses(dwellTarget.el, dwellProgress);
        }
        return;
      }

      // Switched to a new spring target
      if (dwellTarget) {
        clearDwellClasses(dwellTarget.el);
      }
      dwellTarget = nextTarget;
      dwellStartAt = now;
      dwellProgress = 0;
      dwellLastSec = Math.max(1, Math.ceil(cfg.dwellMs / 1000));
      applyDwellClasses(dwellTarget.el, 0);
      syncGhost();
      emitStateChange();
    }

    function tick(now) {
      rafId = 0;
      if (!active) return;

      const t = typeof options.now === 'function'
        ? options.now()
        : (typeof now === 'number' && Number.isFinite(now) ? now : nowFn());
      const dt = lastFrameAt ? Math.max(1, t - lastFrameAt) : 16.667;
      lastFrameAt = t;

      // 1. Edge auto-scroll check
      const sc = stepAutoScroll(dt);
      const wasScrolling = autoScrolling;
      autoScrolling = sc.scrolled;
      scrollContainerEl = sc.container;

      if (sc.scrolled) {
        // Actively scrolling: pause/reset any folder-row dwell timer so flying items never open!
        if (dwellTarget) {
          cancelDwell();
        }
        if (typeof hooks.onAutoScroll === 'function') {
          try {
            hooks.onAutoScroll({ x: pointerX, y: pointerY, container: sc.container, vy: sc.vy, vx: sc.vx });
          } catch (_) {}
        }
        if (!wasScrolling) {
          emitStateChange();
        }
      } else {
        if (wasScrolling) {
          // Scroll just stopped (reached boundary or pointer left edge zone): re-arm immediately!
          evaluateDwell(t);
          emitStateChange();
        } else if (!navigating) {
          // If waiting for button cooldown or fresh DOM, evaluate target
          if (!dwellTarget) {
            evaluateDwell(t);
          } else if (dwellTarget.el && dwellTarget.el.isConnected === false) {
            evaluateDwell(t);
          }
        }

        // 2. Advance active dwell progress + live countdown subtitle
        if (dwellTarget && !navigating) {
          const elapsed = Math.max(0, t - dwellStartAt);
          const progress = Math.min(1, elapsed / cfg.dwellMs);
          dwellProgress = progress;
          applyDwellClasses(dwellTarget.el, progress);

          const remSec = Math.max(1, Math.ceil((cfg.dwellMs - elapsed) / 1000));
          if (remSec !== dwellLastSec) {
            dwellLastSec = remSec;
            syncGhost();
            emitStateChange();
          }

          if (elapsed >= cfg.dwellMs) {
            triggerSpringTarget(dwellTarget, t);
          }
        }
      }

      if (active) {
        rafId = rafFn(tick);
      }
    }

    function ensureLoop() {
      if (!active || rafId) return;
      lastFrameAt = nowFn();
      rafId = rafFn(tick);
    }

    /* =====================================================================
       PUBLIC CONTROLLER METHODS
       ===================================================================== */
    function startSession(opts = {}) {
      if (active) endSession();
      const dragPaths = Array.isArray(opts.dragPaths) ? opts.dragPaths.slice() : [];
      const dragEntries = Array.isArray(opts.dragEntries) ? opts.dragEntries.slice() : [];
      const originPath = opts.originPath != null ? opts.originPath : hooks.getCurrentPath();
      const fromGDrive = typeof opts.fromGDrive === 'boolean'
        ? opts.fromGDrive
        : dragPaths.some(isGDrivePath);

      active = true;
      session = {
        dragPaths,
        dragEntries,
        originPath,
        fromGDrive,
        navigated: false,
        navCount: 0
      };
      hasPointer = false;
      autoScrolling = false;
      scrollContainerEl = null;
      navigating = false;
      awaitingMoveForViewport = false;
      awaitingMoveForDual = false;
      navButtonReadyAt = 0;
      lastNavButtonKey = '';

      if (doc && doc.body && doc.body.classList) {
        doc.body.classList.add('rika-dragging');
      }
      ensureLoop();
      return getSnapshot();
    }

    function updatePointer(clientX, clientY) {
      if (!active) return getSnapshot();
      pointerX = clientX;
      pointerY = clientY;
      hasPointer = true;

      if (awaitingMoveForViewport) {
        if (Math.hypot(pointerX - vpNavAnchorX, pointerY - vpNavAnchorY) >= cfg.viewportMoveThresholdPx) {
          awaitingMoveForViewport = false;
        }
      }
      if (awaitingMoveForDual) {
        if (Math.hypot(pointerX - dualNavAnchorX, pointerY - dualNavAnchorY) >= cfg.viewportMoveThresholdPx) {
          awaitingMoveForDual = false;
        }
      }

      if (isInActiveScrollEdge(pointerX, pointerY)) {
        if (dwellTarget) {
          cancelDwell();
          emitStateChange();
        }
      } else if (!autoScrolling && !navigating) {
        evaluateDwell(nowFn());
      }
      ensureLoop();
      return getSnapshot();
    }

    function onDomUpdated() {
      if (!active) return;
      if (dwellTarget && dwellTarget.el && dwellTarget.el.isConnected === false) {
        // Re-evaluate against the freshly rendered DOM without breaking the drag session!
        evaluateDwell(nowFn());
      }
      syncGhost();
    }

    function endSession() {
      const wasActive = active;
      active = false;
      navigating = false;
      navSeq++;
      if (navFallbackTimer) {
        clearTimeout(navFallbackTimer);
        navFallbackTimer = null;
      }
      if (rafId) {
        cafFn(rafId);
        rafId = 0;
      }
      cancelDwell();
      autoScrolling = false;
      scrollContainerEl = null;
      hasPointer = false;
      awaitingMoveForViewport = false;
      awaitingMoveForDual = false;
      navButtonReadyAt = 0;
      lastNavButtonKey = '';
      session = null;

      if (doc && doc.body && doc.body.classList) {
        doc.body.classList.remove('rika-dragging');
      }
      syncGhost();
      if (wasActive) {
        suppressClickUntil = nowFn() + 120;
        emitStateChange();
      }
    }

    return {
      startSession,
      updatePointer,
      onDomUpdated,
      endSession,
      cancelDwell,
      syncGhost,
      positionGhost,
      resolveSpringTarget: (x, y) => resolveSpringTarget(x, y, nowFn()),
      resolveDropTarget,
      isActive: () => active,
      isAutoScrolling: () => autoScrolling,
      shouldSuppressClick: () => active || nowFn() < suppressClickUntil,
      getSession: () => (session ? { ...session, active } : null),
      getSnapshot,
      // Exposed for deterministic testing
      _tick: tick
    };
  }

  return Object.freeze({
    DEFAULTS,
    create,
    formatDwellHint,
    utils: Object.freeze({
      normPath,
      normKey,
      pathEq,
      parentOf,
      baseNameOf: defaultBaseNameOf,
      isGDrivePath,
      isTrashPath,
      isSpecialPath,
      isSameOrDescendant,
      isAnySameOrDescendant,
      areAllSourcesDirectlyIn
    })
  });
});
