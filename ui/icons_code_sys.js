/* =========================================================================
   RIKA — MATERIAL 3 EXPRESSIVE FILE ICON PACK (CODE, APPS, SYSTEM, AI/GAME)
   + UNIFIED EXTENSION / FILENAME ICON RESOLVER + OKLCH TONE SPECIFICATION
   =========================================================================
   Shared visual language with `icons_docs_media.js`:
   - Root element: `<svg class="ico-ft" viewBox="0 0 24 24" width="16" height="16" fill="none" aria-hidden="true">`
   - Duotone opacity hierarchy using ONLY `currentColor` (dark Graphite + light safe):
       * Base silhouette:  fill="currentColor" fill-opacity="0.22"
       * Secondary accent: fill="currentColor" fill-opacity="0.38"
       * Foreground glyph: fill="currentColor" / stroke="currentColor" stroke-width="1.8..2.1"
   - Zero hardcoded hex fills, zero `<text>` tags, crisp at 18–20px List & 42–48px Grid.

   Canonical 9 OKLCH Tone Keys (`cls = "t-" + tone`):
     red | orange | amber | green | teal | blue | purple | pink | slate

   Exports on `window`:
     - window.RIKA_FILE_ICONS_CODE_SYS   : { [key]: { svg, tone, label } } (27 icons)
     - window.RIKA_ICON_TONES            : OKLCH metadata table for the 9 tones
     - window.RIKA_ICON_TONE_CSS         : Ready-to-append CSS for `ui/styles.css`
     - window.RIKA_FILE_ICON_EXT_MAP     : Authoritative extension -> { key, label?, tone? }
     - window.RIKA_RESOLVE_FILE_ICON(e)  : Unified resolver merging DOCS_MEDIA + CODE_SYS
   ========================================================================= */

(function (root) {
  'use strict';

  const SVG_OPEN = '<svg class="ico-ft" viewBox="0 0 24 24" width="16" height="16" fill="none" aria-hidden="true">';
  const SVG_CLOSE = '</svg>';
  const svg = (body) => SVG_OPEN + body + SVG_CLOSE;

  // Shared folded-page base matching `ui/icons_docs_media.js` pixel-for-pixel
  const SHEET_BASE =
    '<path d="M6.5 2H14L20 8V19.5A2.5 2.5 0 0 1 17.5 22H6.5A2.5 2.5 0 0 1 4 19.5V4.5A2.5 2.5 0 0 1 6.5 2Z" fill="currentColor" fill-opacity="0.22"/>' +
    '<path d="M14 2V6A2 2 0 0 0 16 8H20L14 2Z" fill="currentColor" fill-opacity="0.38"/>';

  /* -----------------------------------------------------------------------
     1. FOLDER ICON (M3E Duotone fallback for `entry.is_dir === true`)
     ----------------------------------------------------------------------- */
  const FOLDER_ICON = {
    svg: svg(
      '<path d="M2.5 6.8A2.3 2.3 0 0 1 4.8 4.5h4.3c.65 0 1.27.27 1.72.74L12.1 6.5h7.1a2.3 2.3 0 0 1 2.3 2.3v8.5a2.7 2.7 0 0 1-2.7 2.7H5.2a2.7 2.7 0 0 1-2.7-2.7V6.8Z" fill="currentColor" fill-opacity="0.34"/>' +
      '<path d="M2.5 10.2a1.8 1.8 0 0 1 1.8-1.8h15.4a1.8 1.8 0 0 1 1.8 1.8v7.1a2.7 2.7 0 0 1-2.7 2.7H5.2a2.7 2.7 0 0 1-2.7-2.7v-7.1Z" fill="currentColor"/>'
    ),
    tone: 'folder',
    label: 'Папка'
  };

  /* -----------------------------------------------------------------------
     2. CODE, APPS, SYSTEM, CONFIG, DATABASE, GAME & AI ICON PACK (27 ICONS)
     ----------------------------------------------------------------------- */
  const ICONS_CODE_SYS = {
    /* --- Apps & System --- */
    exe: {
      tone: 'amber',
      label: 'Приложение',
      svg: svg(
        '<rect x="2.5" y="3.5" width="19" height="17" rx="3.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M2.5 7A3.5 3.5 0 0 1 6 3.5h12A3.5 3.5 0 0 1 21.5 7v1.6h-19V7Z" fill="currentColor" fill-opacity="0.38"/>' +
        '<circle cx="6.2" cy="6.1" r="1" fill="currentColor"/>' +
        '<circle cx="9.3" cy="6.1" r="1" fill="currentColor"/>' +
        '<circle cx="12" cy="14.6" r="2.3" stroke="currentColor" stroke-width="1.8"/>' +
        '<path d="M12 10.7v1.4M12 17.1v1.4M8.6 12.6l1.2.7M14.2 15.9l1.2.7M15.4 12.6l-1.2.7M9.8 15.9l-1.2.7" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>'
      )
    },

    msi: {
      tone: 'blue',
      label: 'Установщик MSI',
      svg: svg(
        '<path d="M5.6 10.2 7.2 7.5h9.6l1.6 2.7H5.6Z" fill="currentColor" fill-opacity="0.38"/>' +
        '<rect x="3.5" y="10.2" width="17" height="10.3" rx="3" fill="currentColor" fill-opacity="0.22"/>' +
        '<rect x="8.5" y="16.8" width="7" height="1.7" rx="0.85" fill="currentColor"/>' +
        '<path d="M12 3.4v10.2m0 0-3.3-3.2M12 13.6l3.3-3.2" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>'
      )
    },

    dll: {
      tone: 'slate',
      label: 'Библиотека DLL',
      svg: svg(
        '<path d="M6.5 7.5h2.2a2.3 2.3 0 1 1 4.6 0h1.2a2 2 0 0 1 2 2v1.2a2.3 2.3 0 1 1 0 4.6v2.2a2 2 0 0 1-2 2h-8a2 2 0 0 1-2-2v-2.4a1.9 1.9 0 1 0 0-3.8V9.5a2 2 0 0 1 2-2Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/>' +
        '<circle cx="11.5" cy="13.5" r="2.1" fill="currentColor"/>'
      )
    },

    apk: {
      tone: 'green',
      label: 'Пакет Android',
      svg: svg(
        '<rect x="3" y="3" width="18" height="18" rx="4.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M9.1 10.8 7.3 7.4M14.9 10.8l1.8-3.4" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>' +
        '<path fill-rule="evenodd" clip-rule="evenodd" d="M6.4 16.4v-1a5.6 5.6 0 0 1 11.2 0v1a1.4 1.4 0 0 1-1.4 1.4H7.8a1.4 1.4 0 0 1-1.4-1.4Zm3.3-2.5a1 1 0 1 0 0-2 1 1 0 0 0 0 2Zm4.6 0a1 1 0 1 0 0-2 1 1 0 0 0 0 2Z" fill="currentColor"/>'
      )
    },

    lnk: {
      tone: 'blue',
      label: 'Ярлык',
      svg: svg(
        '<rect x="3" y="3" width="18" height="18" rx="4.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<rect x="5" y="13" width="6" height="6" rx="2" fill="currentColor" fill-opacity="0.38"/>' +
        '<path d="M7.5 16.5c0-4.4 2.6-7 7.1-7h2.6m-3.2-3.2 3.4 3.2-3.4 3.2" stroke="currentColor" stroke-width="2.05" stroke-linecap="round" stroke-linejoin="round"/>'
      )
    },

    terminal: {
      tone: 'teal',
      label: 'Скрипт',
      svg: svg(
        '<rect x="2.5" y="4" width="19" height="16" rx="3.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M2.5 7.5A3.5 3.5 0 0 1 6 4h12a3.5 3.5 0 0 1 3.5 3.5v1.3h-19V7.5Z" fill="currentColor" fill-opacity="0.38"/>' +
        '<path d="m6.8 11.4 3.2 2.8-3.2 2.8M12 17h5.2" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>'
      )
    },

    registry: {
      tone: 'purple',
      label: 'Файл реестра',
      svg: svg(
        '<rect x="3.5" y="5.5" width="6.5" height="6.5" rx="1.8" fill="currentColor" fill-opacity="0.24"/>' +
        '<rect x="11.5" y="13.5" width="6.5" height="6.5" rx="1.8" fill="currentColor" fill-opacity="0.42"/>' +
        '<rect x="3.5" y="13.5" width="6.5" height="6.5" rx="1.8" fill="currentColor"/>' +
        '<rect x="13.5" y="3.5" width="7" height="7" rx="2" fill="currentColor"/>'
      )
    },

    cert: {
      tone: 'green',
      label: 'Сертификат',
      svg: svg(
        '<path d="M12 2.8 4.5 5.8v5.5c0 4.9 3.2 8.7 7.5 10 4.3-1.3 7.5-5.1 7.5-10V5.8L12 2.8Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/>' +
        '<circle cx="12" cy="10.2" r="2.2" fill="currentColor"/>' +
        '<path d="M12 12v4.6m0-1.7h2.1" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>'
      )
    },

    /* --- Code Languages --- */
    rust: {
      tone: 'orange',
      label: 'Rust',
      svg: svg(
        '<circle cx="12" cy="12" r="7.4" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.75"/>' +
        '<path d="M12 2.6v1.8M12 19.6v1.8M2.6 12h1.8M19.6 12h1.8M5.35 5.35l1.28 1.28M17.37 17.37l1.28 1.28M18.65 5.35l-1.28 1.28M6.63 17.37l-1.28 1.28" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/>' +
        '<path d="M9.6 15.6V8.6h3a2.1 2.1 0 0 1 0 4.2h-3m3 0 2.2 2.8" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>'
      )
    },

    python: {
      tone: 'blue',
      label: 'Python',
      svg: svg(
        '<path fill-rule="evenodd" clip-rule="evenodd" d="M12 3c-2.9 0-4.2 1.1-4.2 3v2.2h4.4v1.1H6.5C4.5 9.3 3.2 10.6 3.2 12.6s1.2 3.3 3.1 3.3h.6v-1.7c0-1.9 1.5-3.1 3.5-3.1h3.5c1.3 0 2.3-1 2.3-2.3V6c0-1.9-1.3-3-4.2-3Zm-2.1 3.5a.95.95 0 1 1 0-1.9.95.95 0 0 1 0 1.9Z" fill="currentColor"/>' +
        '<path fill-rule="evenodd" clip-rule="evenodd" d="M12 21c2.9 0 4.2-1.1 4.2-3v-2.2h-4.4v-1.1h5.7c2 0 3.3-1.3 3.3-3.3s-1.2-3.3-3.1-3.3h-.6v1.7c0 1.9-1.5 3.1-3.5 3.1h-3.5c-1.3 0-2.3 1-2.3 2.3V18c0 1.9 1.3 3 4.2 3Zm2.1-3.5a.95.95 0 1 1 0 1.9.95.95 0 0 1 0-1.9Z" fill="currentColor" fill-opacity="0.42"/>'
      )
    },

    js: {
      tone: 'amber',
      label: 'JavaScript',
      svg: svg(
        '<rect x="3" y="3" width="18" height="18" rx="4.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M10.4 9.5v5.7a2.2 2.2 0 0 1-2.2 2.2c-.9 0-1.6-.4-2-1.1M17.8 11.2c-.3-.9-1.1-1.6-2.3-1.6-1.4 0-2.3.7-2.3 1.8 0 1.1.9 1.6 2.4 2 1.6.4 2.4 1 2.4 2.1 0 1.2-1 2-2.6 2-1.4 0-2.3-.6-2.7-1.6" stroke="currentColor" stroke-width="2.05" stroke-linecap="round" stroke-linejoin="round"/>'
      )
    },

    ts: {
      tone: 'blue',
      label: 'TypeScript',
      svg: svg(
        '<rect x="3" y="3" width="18" height="18" rx="4.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M5.8 9.8h5.6M8.6 9.8v7.6M18 11.3c-.3-.9-1.1-1.5-2.2-1.5-1.3 0-2.2.7-2.2 1.7 0 1.1.8 1.6 2.3 2 1.5.4 2.3 1 2.3 2.1 0 1.2-1 1.9-2.5 1.9-1.3 0-2.2-.6-2.6-1.5" stroke="currentColor" stroke-width="2.05" stroke-linecap="round" stroke-linejoin="round"/>'
      )
    },

    html: {
      tone: 'orange',
      label: 'HTML-документ',
      svg: svg(
        '<path d="M5.2 3.5h13.6a1.2 1.2 0 0 1 1.2 1.32l-1.25 12.4a2 2 0 0 1-1.18 1.62l-4.76 2.1a2 2 0 0 1-1.62 0l-4.76-2.1a2 2 0 0 1-1.18-1.62L4 4.82A1.2 1.2 0 0 1 5.2 3.5Z" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M9.3 9.2 6.8 12l2.5 2.8M14.7 9.2 17.2 12l-2.5 2.8M12.9 8.3l-1.8 7.4" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>'
      )
    },

    css: {
      tone: 'blue',
      label: 'Стили CSS',
      svg: svg(
        '<path d="M5.2 3.5h13.6a1.2 1.2 0 0 1 1.2 1.32l-1.25 12.4a2 2 0 0 1-1.18 1.62l-4.76 2.1a2 2 0 0 1-1.62 0l-4.76-2.1a2 2 0 0 1-1.18-1.62L4 4.82A1.2 1.2 0 0 1 5.2 3.5Z" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M8.3 8.2h7.4l-.45 3.6H9.2m6 0-.55 4.1L12 16.8l-2.65-.9-.2-1.4" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>'
      )
    },

    csharp: {
      tone: 'purple',
      label: 'C#',
      svg: svg(
        '<path d="M10.9 2.9a2.2 2.2 0 0 1 2.2 0l6.4 3.7a2.2 2.2 0 0 1 1.1 1.9v7a2.2 2.2 0 0 1-1.1 1.9l-6.4 3.7a2.2 2.2 0 0 1-2.2 0l-6.4-3.7a2.2 2.2 0 0 1-1.1-1.9v-7a2.2 2.2 0 0 1 1.1-1.9l6.4-3.7Z" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M12.2 9.4a3.2 3.2 0 1 0 0 5.2" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/>' +
        '<path d="M14.8 9.6v4.8M17.2 9.6v4.8M13.8 11h4.4M13.8 13h4.4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>'
      )
    },

    cpp: {
      tone: 'blue',
      label: 'C / C++',
      svg: svg(
        '<path d="M10.9 2.9a2.2 2.2 0 0 1 2.2 0l6.4 3.7a2.2 2.2 0 0 1 1.1 1.9v7a2.2 2.2 0 0 1-1.1 1.9l-6.4 3.7a2.2 2.2 0 0 1-2.2 0l-6.4-3.7a2.2 2.2 0 0 1-1.1-1.9v-7a2.2 2.2 0 0 1 1.1-1.9l6.4-3.7Z" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M10.4 9.5a2.9 2.9 0 1 0 0 5" stroke="currentColor" stroke-width="2.05" stroke-linecap="round"/>' +
        '<path d="M12.3 12h2.7M13.65 10.65v2.7M15.9 12h2.7M17.25 10.65v2.7" stroke="currentColor" stroke-width="1.65" stroke-linecap="round"/>'
      )
    },

    java: {
      tone: 'red',
      label: 'Java',
      svg: svg(
        '<path d="M5 10.4h11v4.4a4.6 4.6 0 0 1-4.6 4.6H9.6A4.6 4.6 0 0 1 5 14.8v-4.4Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/>' +
        '<path d="M16 11.4h1.6a2.3 2.3 0 0 1 0 4.6H16M4.5 21h12" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>' +
        '<path d="M8.8 7.5c-.7-1.1.8-2.1 0-3.3M12.4 7.5c-.7-1.1.8-2.1 0-3.3" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>'
      )
    },

    go: {
      tone: 'teal',
      label: 'Go',
      svg: svg(
        '<rect x="2.5" y="5" width="19" height="14" rx="5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M4.3 9.7h2.1M3.6 12h2.2M4.8 14.3h1.6" stroke="currentColor" stroke-opacity="0.52" stroke-width="1.5" stroke-linecap="round"/>' +
        '<path d="M13 10.1a2.6 2.6 0 1 0 .2 3.8v-1.7h-2.1" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>' +
        '<circle cx="17.3" cy="12" r="2.35" stroke="currentColor" stroke-width="1.95"/>'
      )
    },

    code: {
      tone: 'blue',
      label: 'Исходный код',
      svg: svg(
        SHEET_BASE +
        '<path d="M9.4 11.8 7 14.3l2.4 2.5M14.6 11.8 17 14.3l-2.4 2.5M12.8 11l-1.6 6.6" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>'
      )
    },

    /* --- Data & Config --- */
    json: {
      tone: 'amber',
      label: 'JSON',
      svg: svg(
        '<rect x="3" y="3.5" width="18" height="17" rx="4.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M9.2 7.2c-1.4 0-2 .8-2 2.1v1.4c0 .8-.5 1.3-1.4 1.3.9 0 1.4.5 1.4 1.3v1.4c0 1.3.6 2.1 2 2.1M14.8 7.2c1.4 0 2 .8 2 2.1v1.4c0 .8.5 1.3 1.4 1.3-.9 0-1.4.5-1.4 1.3v1.4c0 1.3-.6 2.1-2 2.1" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>' +
        '<circle cx="12" cy="10.2" r="1.15" fill="currentColor"/>' +
        '<circle cx="12" cy="13.8" r="1.15" fill="currentColor"/>'
      )
    },

    config: {
      tone: 'teal',
      label: 'Конфигурация',
      svg: svg(
        '<rect x="3" y="3" width="18" height="18" rx="4.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M6.5 9.2h11M6.5 14.8h11" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>' +
        '<circle cx="14.6" cy="9.2" r="2.3" fill="currentColor"/>' +
        '<circle cx="9.4" cy="14.8" r="2.3" fill="currentColor"/>'
      )
    },

    database: {
      tone: 'purple',
      label: 'База данных',
      svg: svg(
        '<path d="M4.5 6.6c0-1.7 3.4-3.1 7.5-3.1s7.5 1.4 7.5 3.1v10.8c0 1.7-3.4 3.1-7.5 3.1s-7.5-1.4-7.5-3.1V6.6Z" fill="currentColor" fill-opacity="0.22"/>' +
        '<ellipse cx="12" cy="6.6" rx="7.5" ry="3.1" fill="currentColor" fill-opacity="0.38" stroke="currentColor" stroke-width="1.8"/>' +
        '<path d="M4.5 6.6v10.8c0 1.7 3.4 3.1 7.5 3.1s7.5-1.4 7.5-3.1V6.6M4.5 12c0 1.7 3.4 3.1 7.5 3.1s7.5-1.4 7.5-3.1" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>'
      )
    },

    git: {
      tone: 'red',
      label: 'Файл Git',
      svg: svg(
        '<rect x="3" y="3" width="18" height="18" rx="4.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M8.5 8.8v6.4M15.5 12.2c0 2.1-1.3 3.3-5.2 3.7" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>' +
        '<circle cx="8.5" cy="7.4" r="2.1" fill="currentColor"/>' +
        '<circle cx="8.5" cy="16.6" r="2.1" fill="currentColor"/>' +
        '<circle cx="15.5" cy="10.4" r="2.1" fill="currentColor"/>'
      )
    },

    docker: {
      tone: 'blue',
      label: 'Docker',
      svg: svg(
        '<rect x="5.8" y="9.3" width="2.5" height="2.4" rx="0.6" fill="currentColor"/>' +
        '<rect x="9.1" y="9.3" width="2.5" height="2.4" rx="0.6" fill="currentColor"/>' +
        '<rect x="12.4" y="9.3" width="2.5" height="2.4" rx="0.6" fill="currentColor"/>' +
        '<rect x="9.1" y="6.1" width="2.5" height="2.4" rx="0.6" fill="currentColor"/>' +
        '<rect x="12.4" y="6.1" width="2.5" height="2.4" rx="0.6" fill="currentColor"/>' +
        '<path d="M3 13.5h14.4c1.2-.2 2.2-1 2.7-2.1.8.6 1.2 1.6.9 2.7-.3 1.1-1.3 1.7-2.3 1.8-1.4 2.8-4.5 4.6-8.4 4.6-4.7 0-7.5-2.6-7.3-7Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/>' +
        '<circle cx="14.9" cy="16.2" r="0.95" fill="currentColor"/>'
      )
    },

    /* --- Game & AI / Binary Assets + Generic Fallback --- */
    gamepak: {
      tone: 'orange',
      label: 'Игровой пакет',
      svg: svg(
        '<path d="M6.6 7.5h10.8a3.8 3.8 0 0 1 3.7 3l.8 4.4a2.9 2.9 0 0 1-4.8 2.6l-1.9-1.6H8.8l-1.9 1.6a2.9 2.9 0 0 1-4.8-2.6l.8-4.4a3.8 3.8 0 0 1 3.7-3Z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/>' +
        '<path d="M8.1 10.6v3.6M6.3 12.4h3.6" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>' +
        '<circle cx="15.1" cy="11.3" r="1.05" fill="currentColor"/>' +
        '<circle cx="17.3" cy="13.4" r="1.05" fill="currentColor"/>'
      )
    },

    aimodel: {
      tone: 'purple',
      label: 'ИИ-модель',
      svg: svg(
        '<rect x="3" y="3" width="18" height="18" rx="5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="m10.8 6.4 1.35 4.25L16.4 12l-4.25 1.35-1.35 4.25-1.35-4.25L5.2 12l4.25-1.35L10.8 6.4Z" fill="currentColor"/>' +
        '<path d="m16.9 5.3.55 1.65 1.65.55-1.65.55-.55 1.65-.55-1.65-1.65-.55 1.65-.55.55-1.65Z" fill="currentColor" fill-opacity="0.82"/>' +
        '<circle cx="16.6" cy="16.4" r="1.25" fill="currentColor" fill-opacity="0.62"/>'
      )
    },

    generic: {
      tone: 'slate',
      label: 'Файл',
      svg: svg(
        SHEET_BASE +
        '<path d="M8.5 13h7M8.5 16.5h4.5" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>'
      )
    }
  };

  /* -----------------------------------------------------------------------
     3. OKLCH TONE PALETTE SPECIFICATION (DARK + LIGHT CALIBRATED, ZERO 1px BORDERS)
     ----------------------------------------------------------------------- */
  const ICON_TONES = {
    red:    { cls: 't-red',    varName: '--ft-red',    oklch: 'oklch(calc(0.49 + 0.25 * var(--d)) 0.175 24)' },
    orange: { cls: 't-orange', varName: '--ft-orange', oklch: 'oklch(calc(0.52 + 0.24 * var(--d)) 0.160 46)' },
    amber:  { cls: 't-amber',  varName: '--ft-amber',  oklch: 'oklch(calc(0.51 + 0.27 * var(--d)) 0.145 78)' },
    green:  { cls: 't-green',  varName: '--ft-green',  oklch: 'oklch(calc(0.46 + 0.29 * var(--d)) 0.145 148)' },
    teal:   { cls: 't-teal',   varName: '--ft-teal',   oklch: 'oklch(calc(0.46 + 0.29 * var(--d)) 0.125 192)' },
    blue:   { cls: 't-blue',   varName: '--ft-blue',   oklch: 'oklch(calc(0.47 + 0.28 * var(--d)) 0.155 248)' },
    purple: { cls: 't-purple', varName: '--ft-purple', oklch: 'oklch(calc(0.47 + 0.28 * var(--d)) 0.160 296)' },
    pink:   { cls: 't-pink',   varName: '--ft-pink',   oklch: 'oklch(calc(0.49 + 0.26 * var(--d)) 0.165 348)' },
    slate:  { cls: 't-slate',  varName: '--ft-slate',  oklch: 'oklch(calc(0.46 + 0.28 * var(--d)) 0.024 258)' }
  };

  const ICON_TONE_CSS = `/* M3E File-Type OKLCH Tone Tokens (Crisp in Dark Graphite & Light Themes, Zero 1px Borders) */
:root {
  --ft-red:    oklch(calc(0.49 + 0.25 * var(--d)) 0.175 24);
  --ft-orange: oklch(calc(0.52 + 0.24 * var(--d)) 0.160 46);
  --ft-amber:  oklch(calc(0.51 + 0.27 * var(--d)) 0.145 78);
  --ft-green:  oklch(calc(0.46 + 0.29 * var(--d)) 0.145 148);
  --ft-teal:   oklch(calc(0.46 + 0.29 * var(--d)) 0.125 192);
  --ft-blue:   oklch(calc(0.47 + 0.28 * var(--d)) 0.155 248);
  --ft-purple: oklch(calc(0.47 + 0.28 * var(--d)) 0.160 296);
  --ft-pink:   oklch(calc(0.49 + 0.26 * var(--d)) 0.165 348);
  --ft-slate:  oklch(calc(0.46 + 0.28 * var(--d)) 0.024 258);
}

svg.ico-ft {
  width: 18px;
  height: 18px;
  display: block;
  flex-shrink: 0;
  fill: none;
  stroke: none;
}
.f-icon-box svg.ico-ft {
  width: 19px;
  height: 19px;
  max-width: 78%;
  max-height: 78%;
}
.tile-visual svg.ico-ft {
  width: 44px;
  height: 44px;
}
.ctx-target-head svg.ico-ft {
  width: 18px;
  height: 18px;
}

.f-icon-box.t-red,    .tile-visual.t-red    { --ft-tint: var(--ft-red); }
.f-icon-box.t-orange, .tile-visual.t-orange { --ft-tint: var(--ft-orange); }
.f-icon-box.t-amber,  .tile-visual.t-amber  { --ft-tint: var(--ft-amber); }
.f-icon-box.t-green,  .tile-visual.t-green  { --ft-tint: var(--ft-green); }
.f-icon-box.t-teal,   .tile-visual.t-teal   { --ft-tint: var(--ft-teal); }
.f-icon-box.t-blue,   .tile-visual.t-blue   { --ft-tint: var(--ft-blue); }
.f-icon-box.t-purple, .tile-visual.t-purple { --ft-tint: var(--ft-purple); }
.f-icon-box.t-pink,   .tile-visual.t-pink   { --ft-tint: var(--ft-pink); }
.f-icon-box.t-slate,  .tile-visual.t-slate  { --ft-tint: var(--ft-slate); }

.f-icon-box.t-red, .f-icon-box.t-orange, .f-icon-box.t-amber,
.f-icon-box.t-green, .f-icon-box.t-teal, .f-icon-box.t-blue,
.f-icon-box.t-purple, .f-icon-box.t-pink, .f-icon-box.t-slate {
  color: var(--ft-tint);
  background: color-mix(in oklab, var(--ft-tint) 18%, var(--surface-high-solid));
}

.tile-visual.t-red, .tile-visual.t-orange, .tile-visual.t-amber,
.tile-visual.t-green, .tile-visual.t-teal, .tile-visual.t-blue,
.tile-visual.t-purple, .tile-visual.t-pink, .tile-visual.t-slate {
  color: var(--ft-tint);
  background: color-mix(in oklab, var(--ft-tint) 16%, var(--surface-cont-solid));
}

.file-row.selected .f-icon-box,
.compact-item.selected .f-icon-box {
  background: color-mix(in oklab, var(--on-primary-container) 14%, transparent);
  color: var(--on-primary-container);
}
.file-tile.selected .tile-visual:not(:has(img)) {
  background: color-mix(in oklab, var(--on-primary-container) 14%, transparent);
  color: var(--on-primary-container);
}`;

  /* Default fallback tones for keys owned by `icons_docs_media.js` in case
     `RIKA_RESOLVE_FILE_ICON` is invoked before/without the docs-media pack. */
  const DOCS_MEDIA_FALLBACK_TONE = {
    pdf: 'red',
    word: 'blue',
    excel: 'green',
    powerpoint: 'orange',
    txt: 'slate',
    markdown: 'teal',
    ebook: 'amber',
    log: 'slate',
    zip: 'amber',
    rar: 'purple',
    sevenz: 'orange',
    tar: 'amber',
    iso: 'blue',
    torrent: 'green',
    image: 'pink',
    svg: 'orange',
    video: 'purple',
    audio: 'teal',
    design: 'pink',
    model3d: 'purple',
    font: 'purple'
  };

  /* -----------------------------------------------------------------------
     4. SPECIAL FILENAMES & COMPOUND EXTENSIONS
     ----------------------------------------------------------------------- */
  const SPECIAL_NAMES = {
    // Docker
    'dockerfile':        { key: 'docker', label: 'Docker' },
    'containerfile':     { key: 'docker', label: 'Containerfile' },
    '.dockerignore':     { key: 'docker', label: 'Docker Ignore' },
    'docker-compose.yml':  { key: 'docker', label: 'Docker Compose' },
    'docker-compose.yaml': { key: 'docker', label: 'Docker Compose' },
    'compose.yml':       { key: 'docker', label: 'Docker Compose' },
    'compose.yaml':      { key: 'docker', label: 'Docker Compose' },

    // Git
    '.gitignore':        { key: 'git', label: 'Файл Git' },
    '.gitattributes':    { key: 'git', label: 'Файл Git' },
    '.gitmodules':       { key: 'git', label: 'Модули Git' },
    '.gitkeep':          { key: 'git', label: 'Файл Git' },
    '.gitconfig':        { key: 'git', label: 'Конфиг Git' },
    '.gitmessage':       { key: 'git', label: 'Файл Git' },

    // Lockfiles
    'cargo.lock':        { key: 'git', label: 'Lock-файл Cargo' },
    'package-lock.json': { key: 'git', label: 'Lock-файл npm' },
    'yarn.lock':         { key: 'git', label: 'Lock-файл Yarn' },
    'pnpm-lock.yaml':    { key: 'git', label: 'Lock-файл pnpm' },
    'bun.lock':          { key: 'git', label: 'Lock-файл Bun' },
    'bun.lockb':         { key: 'git', label: 'Lock-файл Bun' },
    'poetry.lock':       { key: 'git', label: 'Lock-файл Poetry' },
    'pipfile.lock':      { key: 'git', label: 'Lock-файл Pipenv' },
    'composer.lock':     { key: 'git', label: 'Lock-файл Composer' },
    'gemfile.lock':      { key: 'git', label: 'Lock-файл Ruby' },
    'flake.lock':        { key: 'git', label: 'Lock-файл Nix' },
    'uv.lock':           { key: 'git', label: 'Lock-файл uv' },

    // Build / Make / Go / Project files
    'makefile':          { key: 'terminal', label: 'Makefile' },
    'gnumakefile':       { key: 'terminal', label: 'Makefile' },
    'bsdmakefile':       { key: 'terminal', label: 'Makefile' },
    'justfile':          { key: 'terminal', label: 'Justfile' },
    'procfile':          { key: 'terminal', label: 'Procfile' },
    'cmakelists.txt':    { key: 'config',   label: 'CMake' },
    'meson.build':       { key: 'config',   label: 'Meson' },
    'build.ninja':       { key: 'config',   label: 'Ninja' },
    'go.mod':            { key: 'go',       label: 'Модуль Go' },
    'go.sum':            { key: 'go',       label: 'Хеши Go' },
    'cargo.toml':        { key: 'rust',     label: 'Манифест Cargo' },
    'package.json':      { key: 'json',     label: 'Пакет Node.js' },
    'tsconfig.json':     { key: 'ts',       label: 'Конфиг TypeScript' },
    'jsconfig.json':     { key: 'js',       label: 'Конфиг JavaScript' },

    // Env & Dot-configs
    '.env':              { key: 'config',   label: 'Переменные среды' },
    '.editorconfig':     { key: 'config',   label: 'Конфиг редактора' },
    '.prettierrc':       { key: 'config',   label: 'Конфиг Prettier' },
    '.eslintrc':         { key: 'config',   label: 'Конфиг ESLint' },
    '.babelrc':          { key: 'config',   label: 'Конфиг Babel' },
    '.npmrc':            { key: 'config',   label: 'Конфиг npm' },
    '.yarnrc':           { key: 'config',   label: 'Конфиг Yarn' },
    '.nvmrc':            { key: 'config',   label: 'Конфиг nvm' },
    '.htaccess':         { key: 'config',   label: 'Конфиг Apache' },
    '.bashrc':           { key: 'terminal', label: 'Скрипт Bash' },
    '.bash_profile':     { key: 'terminal', label: 'Профиль Bash' },
    '.zshrc':            { key: 'terminal', label: 'Скрипт Zsh' },
    '.zprofile':         { key: 'terminal', label: 'Профиль Zsh' },
    '.profile':          { key: 'terminal', label: 'Профиль Shell' },

    // Extensionless standard docs
    'license':           { key: 'txt',      label: 'Лицензия' },
    'licence':           { key: 'txt',      label: 'Лицензия' },
    'copying':           { key: 'txt',      label: 'Лицензия' },
    'authors':           { key: 'txt',      label: 'Текстовый файл' },
    'notice':            { key: 'txt',      label: 'Текстовый файл' },
    'readme':            { key: 'markdown', label: 'Документация' },
    'changelog':         { key: 'markdown', label: 'Список изменений' }
  };

  /* -----------------------------------------------------------------------
     5. AUTHORITATIVE EXTENSION -> ICON KEY & RUSSIAN LABEL TABLE
     ----------------------------------------------------------------------- */
  const EXT_MAP = Object.create(null);

  function registerExts(list, key, labelOrFn) {
    for (let i = 0; i < list.length; i++) {
      const ext = list[i];
      const lbl = typeof labelOrFn === 'function' ? labelOrFn(ext) : labelOrFn;
      EXT_MAP[ext] = { key, label: lbl };
    }
  }

  /* --- Documents & Office (icons_docs_media) --- */
  registerExts(['pdf'], 'pdf', 'PDF-документ');
  registerExts(['doc', 'docx', 'docm', 'dotx'], 'word', 'Документ Word');
  registerExts(['odt'], 'word', 'Документ ODT');
  registerExts(['rtf'], 'word', 'Документ RTF');
  registerExts(['xls', 'xlsx', 'xlsm', 'xlsb'], 'excel', 'Таблица Excel');
  registerExts(['ods'], 'excel', 'Таблица ODS');
  registerExts(['csv'], 'excel', 'Таблица CSV');
  registerExts(['tsv'], 'excel', 'Таблица TSV');
  registerExts(['ppt', 'pptx', 'pptm', 'ppsx'], 'powerpoint', 'Презентация');
  registerExts(['odp'], 'powerpoint', 'Презентация ODP');
  registerExts(['txt', 'text', 'nfo'], 'txt', 'Текстовый файл');
  registerExts(['srt', 'ass', 'ssa', 'vtt', 'sub'], 'txt', (e) => 'Субтитры ' + e.toUpperCase());
  registerExts(['md', 'mdx', 'markdown', 'rst'], 'markdown', 'Markdown');
  registerExts(['epub'], 'ebook', 'Книга EPUB');
  registerExts(['fb2'], 'ebook', 'Книга FB2');
  registerExts(['mobi', 'azw', 'azw3', 'djvu', 'cbz', 'cbr'], 'ebook', (e) => 'Книга ' + e.toUpperCase());
  registerExts(['log', 'out', 'dmp', 'crash'], 'log', 'Журнал логов');

  /* --- Archives & Disk Images (icons_docs_media) --- */
  registerExts(['zip', 'zipx'], 'zip', 'Архив ZIP');
  registerExts(['rar', 'rev'], 'rar', 'Архив RAR');
  registerExts(['7z'], 'sevenz', 'Архив 7-Zip');
  registerExts(['tar'], 'tar', 'Архив TAR');
  registerExts(['gz', 'gzip'], 'tar', 'Архив GZ');
  registerExts(['tgz'], 'tar', 'Архив TGZ');
  registerExts(['bz2', 'tbz2'], 'tar', 'Архив BZ2');
  registerExts(['xz', 'txz'], 'tar', 'Архив XZ');
  registerExts(['zst', 'lz4', 'lzma', 'cab', 'deb', 'rpm'], 'tar', (e) => 'Архив ' + e.toUpperCase());
  registerExts(['iso', 'img', 'vhd', 'vhdx', 'vmdk', 'dmg', 'mdf', 'mds', 'nrg', 'cue', 'wim', 'esd'], 'iso', (e) => 'Образ ' + e.toUpperCase());
  registerExts(['torrent', 'magnet'], 'torrent', 'Торрент-файл');

  /* --- Media: Images, Vector, Video, Audio (icons_docs_media) --- */
  registerExts(['png', 'jpg', 'jpeg', 'webp', 'bmp', 'avif', 'heic', 'heif', 'tif', 'tiff', 'tga', 'exr', 'hdr', 'jxl'], 'image', (e) => 'Изображение ' + e.toUpperCase());
  registerExts(['gif'], 'image', 'Анимация GIF');
  registerExts(['ico', 'cur'], 'image', 'Значок ICO');
  registerExts(['dds'], 'image', 'Текстура DDS');
  registerExts(['raw', 'cr2', 'nef', 'arw', 'dng'], 'image', (e) => 'Фото RAW (' + e.toUpperCase() + ')');
  registerExts(['svg', 'svgz'], 'svg', 'Вектор SVG');
  registerExts(['ai', 'eps', 'cdr'], 'svg', (e) => 'Вектор ' + e.toUpperCase());
  registerExts(['mp4', 'mkv', 'avi', 'mov', 'webm', 'wmv', 'flv', 'm4v', 'mpg', 'mpeg', 'm2ts', '3gp', 'ogv', 'vob'], 'video', (e) => 'Видео ' + e.toUpperCase());
  registerExts(['mp3', 'flac', 'wav', 'ogg', 'oga', 'm4a', 'aac', 'opus', 'wma', 'aiff', 'alac', 'mid', 'midi'], 'audio', (e) => 'Аудио ' + e.toUpperCase());

  /* --- Design, 3D & Fonts (icons_docs_media) --- */
  registerExts(['psd', 'psb'], 'design', 'Проект Photoshop');
  registerExts(['fig'], 'design', 'Проект Figma');
  registerExts(['xd'], 'design', 'Проект Adobe XD');
  registerExts(['sketch'], 'design', 'Проект Sketch');
  registerExts(['xcf', 'kra', 'clip', 'afdesign', 'afphoto'], 'design', (e) => 'Макет ' + e.toUpperCase());
  registerExts(['blend', 'blend1'], 'model3d', 'Проект Blender');
  registerExts(['fbx', 'glb', 'gltf', 'obj', 'stl', 'dae', '3ds', 'usdz', 'usd', 'usda', 'usdc', 'ply', 'step', 'stp', 'iges', 'igs', 'max', 'ma', 'mb', 'c4d'], 'model3d', (e) => '3D-модель ' + e.toUpperCase());
  registerExts(['ttf', 'otf', 'woff', 'woff2', 'eot', 'fon', 'fnt', 'ttc'], 'font', (e) => 'Шрифт ' + e.toUpperCase());

  /* --- Apps & System (icons_code_sys) --- */
  registerExts(['exe', 'com', 'scr', 'appimage'], 'exe', 'Приложение');
  registerExts(['msi', 'msix', 'msixbundle', 'appx', 'msp', 'msu'], 'msi', (e) => 'Установщик ' + e.toUpperCase());
  registerExts(['dll'], 'dll', 'Библиотека DLL');
  registerExts(['sys', 'drv'], 'dll', 'Системный драйвер');
  registerExts(['ocx', 'cpl', 'so', 'dylib', 'a', 'lib', 'pdb'], 'dll', (e) => 'Библиотека ' + e.toUpperCase());
  registerExts(['apk', 'aab', 'xapk', 'apkm'], 'apk', 'Пакет Android');
  registerExts(['lnk'], 'lnk', 'Ярлык');
  registerExts(['url', 'webloc', 'desktop'], 'lnk', 'Интернет-ярлык');
  registerExts(['bat', 'cmd'], 'terminal', 'Пакетный скрипт');
  registerExts(['ps1', 'psm1', 'psd1'], 'terminal', 'Скрипт PowerShell');
  registerExts(['sh', 'bash', 'zsh', 'fish', 'ksh', 'csh'], 'terminal', 'Скрипт Shell');
  registerExts(['vbs', 'wsf', 'ahk', 'awk', 'sed'], 'terminal', (e) => 'Скрипт ' + e.toUpperCase());
  registerExts(['reg'], 'registry', 'Файл реестра');
  registerExts(['cer', 'crt', 'der', 'pem', 'pfx', 'p12', 'p7b', 'csr', 'jks'], 'cert', 'Сертификат');
  registerExts(['key', 'pub', 'gpg', 'asc'], 'cert', 'Криптоключ');

  /* --- Code Languages (icons_code_sys) --- */
  registerExts(['rs', 'rlib'], 'rust', 'Rust');
  registerExts(['py', 'pyw', 'pyi', 'pyd', 'pyx'], 'python', 'Python');
  registerExts(['ipynb'], 'python', 'Jupyter Notebook');
  registerExts(['js', 'mjs', 'cjs'], 'js', 'JavaScript');
  registerExts(['jsx'], 'js', 'React JSX');
  registerExts(['ts', 'mts', 'cts'], 'ts', 'TypeScript');
  registerExts(['tsx'], 'ts', 'React TSX');
  registerExts(['html', 'htm', 'xhtml', 'mhtml'], 'html', 'HTML-документ');
  registerExts(['css'], 'css', 'Стили CSS');
  registerExts(['scss'], 'css', 'Стили SCSS');
  registerExts(['sass'], 'css', 'Стили SASS');
  registerExts(['less', 'styl'], 'css', (e) => 'Стили ' + e.toUpperCase());
  registerExts(['cs', 'csx'], 'csharp', 'C#');
  registerExts(['xaml'], 'csharp', 'XAML-разметка');
  registerExts(['sln', 'slnx'], 'csharp', 'Решение VS');
  registerExts(['csproj', 'fsproj', 'vbproj', 'props', 'targets'], 'csharp', 'Проект .NET');
  registerExts(['c'], 'cpp', 'Код C');
  registerExts(['cpp', 'cc', 'cxx', 'c++', 'cp'], 'cpp', 'Код C++');
  registerExts(['h', 'hh', 'hpp', 'hxx', 'inl'], 'cpp', 'Заголовок C/C++');
  registerExts(['java', 'class'], 'java', 'Java');
  registerExts(['jar', 'war'], 'java', (e) => 'Пакет ' + e.toUpperCase());
  registerExts(['kt', 'kts'], 'java', 'Kotlin');
  registerExts(['gradle'], 'java', 'Gradle');
  registerExts(['go'], 'go', 'Go');
  registerExts(['php', 'phtml'], 'code', 'PHP');
  registerExts(['rb', 'erb', 'rake'], 'code', 'Ruby');
  registerExts(['lua', 'luau'], 'code', 'Lua');
  registerExts(['swift'], 'code', 'Swift');
  registerExts(['dart'], 'code', 'Dart');
  registerExts(['vue'], 'code', 'Vue');
  registerExts(['svelte'], 'code', 'Svelte');
  registerExts(['astro'], 'code', 'Astro');
  registerExts(['zig'], 'code', 'Zig');
  registerExts(['gd', 'gdshader', 'tscn', 'tres'], 'code', 'Godot');
  registerExts(['glsl', 'hlsl', 'wgsl', 'vert', 'frag', 'comp', 'shader', 'vfx'], 'code', (e) => 'Шейдер ' + e.toUpperCase());
  registerExts(['r', 'jl', 'scala', 'ex', 'exs', 'erl', 'hs', 'ml', 'fs', 'clj', 'nim', 'v', 'asm', 's', 'wasm', 'wat', 'proto', 'graphql', 'gql', 'prisma', 'tf', 'hcl', 'nix'], 'code', (e) => 'Код ' + e.toUpperCase());

  /* --- Data & Config (icons_code_sys) --- */
  registerExts(['json', 'jsonc', 'json5', 'geojson', 'webmanifest'], 'json', 'JSON');
  registerExts(['jsonl', 'ndjson'], 'json', 'JSON Lines');
  registerExts(['toml'], 'config', 'Конфиг TOML');
  registerExts(['yaml', 'yml'], 'config', 'Конфиг YAML');
  registerExts(['ini', 'cfg', 'conf', 'config', 'inf'], 'config', 'Конфигурация');
  registerExts(['env'], 'config', 'Переменные среды');
  registerExts(['xml', 'plist', 'manifest', 'xsd', 'xsl', 'rss', 'atom'], 'config', 'XML-документ');
  registerExts(['properties', 'editorconfig', 'rc'], 'config', 'Параметры');
  registerExts(['sql'], 'database', 'Скрипт SQL');
  registerExts(['db', 'sqlite', 'sqlite3', 'db3', 's3db', 'mdb', 'accdb', 'fdb', 'duckdb', 'parquet', 'bson'], 'database', 'База данных');
  registerExts(['gitignore', 'gitattributes', 'gitmodules'], 'git', 'Файл Git');
  registerExts(['patch', 'diff'], 'git', 'Патч Diff');
  registerExts(['lock'], 'git', 'Lock-файл');
  registerExts(['dockerfile', 'dockerignore'], 'docker', 'Docker');

  /* --- Game & AI / Binary Assets (icons_code_sys) --- */
  registerExts(['vpk'], 'gamepak', 'Пакет Source VPK');
  registerExts(['pak'], 'gamepak', 'Игровой пакет PAK');
  registerExts(['ucas', 'utoc'], 'gamepak', 'Пакет Unreal');
  registerExts(['wad', 'rpf', 'forge', 'minizip', 'bsa', 'ba2', 'esp', 'esm', 'esl', 'bsp', 'vmdl_c', 'vmesh_c', 'vtex_c', 'vmat_c', 'vmat', 'vpcf_c', 'vsnd_c', 'upk', 'uasset', 'umap', 'unitypackage', 'pck', 'mpq', 'cas', 'rom', 'nsp', 'xci'], 'gamepak', (e) => 'Игровой пакет ' + e.toUpperCase());
  registerExts(['gguf'], 'aimodel', 'ИИ-модель GGUF');
  registerExts(['safetensors'], 'aimodel', 'Веса Safetensors');
  registerExts(['onnx'], 'aimodel', 'Модель ONNX');
  registerExts(['pt', 'pth'], 'aimodel', 'Модель PyTorch');
  registerExts(['ckpt'], 'aimodel', 'Чекпоинт ИИ');
  registerExts(['tflite', 'mlmodel', 'pb', 'h5', 'hdf5', 'keras', 'lora'], 'aimodel', 'ИИ-модель');
  registerExts(['bin'], 'aimodel', 'Бинарный файл');

  /* -----------------------------------------------------------------------
     6. UNIFIED RESOLVER: window.RIKA_RESOLVE_FILE_ICON(entry)
     ----------------------------------------------------------------------- */
  function lookupIconDef(key) {
    const docsPack = root.RIKA_FILE_ICONS_DOCS_MEDIA;
    if (docsPack && typeof docsPack === 'object') {
      const hit = docsPack[key];
      if (hit && typeof hit.svg === 'string') return hit;
    }
    const sysHit = ICONS_CODE_SYS[key];
    if (sysHit && typeof sysHit.svg === 'string') return sysHit;
    return null;
  }

  function normalizeExt(rawExt, nameLower) {
    if (typeof rawExt === 'string' && rawExt.trim()) {
      return rawExt.trim().replace(/^\.+/, '').toLowerCase();
    }
    if (nameLower) {
      const dot = nameLower.lastIndexOf('.');
      if (dot > 0 && dot < nameLower.length - 1) {
        return nameLower.slice(dot + 1);
      }
    }
    return '';
  }

  function buildResult(key, labelOverride, toneOverride) {
    const def = lookupIconDef(key);
    const fallbackDef = ICONS_CODE_SYS.generic;
    const tone = toneOverride || (def && def.tone) || DOCS_MEDIA_FALLBACK_TONE[key] || fallbackDef.tone;
    const cls = tone === 'folder' ? 'folder' : ('t-' + (ICON_TONES[tone] ? tone : 'slate'));
    const label = labelOverride || (def && def.label) || fallbackDef.label;
    return {
      svg: (def && def.svg) || fallbackDef.svg,
      cls,
      tone,
      key: def ? key : 'generic',
      label
    };
  }

  function resolveFileIcon(entry) {
    // Allow string shorthand (e.g. RIKA_RESOLVE_FILE_ICON('main.rs') or '.pdf')
    if (typeof entry === 'string') {
      const s = entry.trim();
      entry = s.startsWith('.') && s.indexOf('.', 1) === -1 && s.length <= 16
        ? { is_dir: false, name: s, ext: s.slice(1) }
        : { is_dir: false, name: s };
    }
    if (!entry || typeof entry !== 'object') {
      return buildResult('generic', 'Файл');
    }
    if (entry.is_dir || entry.kind === 'folder') {
      return {
        svg: FOLDER_ICON.svg,
        cls: 'folder',
        tone: 'folder',
        key: 'folder',
        label: 'Папка'
      };
    }

    const rawName = typeof entry.name === 'string' ? entry.name.trim() : '';
    const baseName = rawName ? rawName.split(/[\\/]/).pop() : '';
    const nameLower = baseName.toLowerCase();
    const ext = normalizeExt(entry.ext, nameLower);
    const extUpper = ext ? ext.toUpperCase() : '';

    // 1. Exact special filename match (Dockerfile, Makefile, .gitignore, .env, Cargo.lock, package-lock.json, ...)
    if (nameLower) {
      const exact = SPECIAL_NAMES[nameLower];
      if (exact) {
        return buildResult(exact.key, exact.label);
      }

      // Prefix / compound special filename rules
      if (nameLower.startsWith('dockerfile.') || nameLower.startsWith('containerfile.')) {
        return buildResult('docker', 'Docker');
      }
      if (nameLower.startsWith('docker-compose.') && (ext === 'yml' || ext === 'yaml')) {
        return buildResult('docker', 'Docker Compose');
      }
      if (nameLower.startsWith('.env.')) {
        return buildResult('config', 'Переменные среды');
      }
      if (nameLower.endsWith('.d.ts') || nameLower.endsWith('.d.mts') || nameLower.endsWith('.d.cts')) {
        return buildResult('ts', 'Типы TypeScript');
      }
      if (nameLower.endsWith('.tar.gz') || nameLower.endsWith('.tar.bz2') || nameLower.endsWith('.tar.xz') || nameLower.endsWith('.tar.zst') || nameLower.endsWith('.tar.lz4')) {
        return buildResult('tar', 'Архив TAR.' + extUpper);
      }
    }

    // 2. Authoritative extension match
    if (ext && EXT_MAP[ext]) {
      const spec = EXT_MAP[ext];
      return buildResult(spec.key, spec.label);
    }

    // 3. Fallback by Rika Rust `entry.kind`
    const kind = typeof entry.kind === 'string' ? entry.kind.toLowerCase() : '';
    switch (kind) {
      case 'code':    return buildResult('code',     extUpper ? 'Код ' + extUpper : 'Исходный код');
      case 'config':  return buildResult('config',   extUpper ? 'Конфиг ' + extUpper : 'Конфигурация');
      case 'script':  return buildResult('terminal', extUpper ? 'Скрипт ' + extUpper : 'Скрипт');
      case 'archive': return buildResult('zip',      extUpper ? 'Архив ' + extUpper : 'Архив');
      case 'image':   return buildResult('image',    extUpper ? 'Изображение ' + extUpper : 'Изображение');
      case 'media':   return buildResult('video',    extUpper ? 'Медиа ' + extUpper : 'Медиа');
      case 'bin':     return buildResult('exe',      extUpper ? 'Бинарный ' + extUpper : 'Бинарный файл');
      default:        return buildResult('generic',  extUpper ? 'Файл ' + extUpper : 'Файл');
    }
  }

  /* -----------------------------------------------------------------------
     7. EXPORTS (Browser `window` + CommonJS optional support for Node tests)
     ----------------------------------------------------------------------- */
  root.RIKA_FILE_ICONS_CODE_SYS = ICONS_CODE_SYS;
  root.RIKA_ICON_TONES = ICON_TONES;
  root.RIKA_ICON_TONE_CSS = ICON_TONE_CSS;
  root.RIKA_FILE_ICON_EXT_MAP = EXT_MAP;
  root.RIKA_RESOLVE_FILE_ICON = resolveFileIcon;

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = {
      RIKA_FILE_ICONS_CODE_SYS: ICONS_CODE_SYS,
      RIKA_ICON_TONES: ICON_TONES,
      RIKA_ICON_TONE_CSS: ICON_TONE_CSS,
      RIKA_FILE_ICON_EXT_MAP: EXT_MAP,
      RIKA_RESOLVE_FILE_ICON: resolveFileIcon
    };
  }
})(typeof window !== 'undefined' ? window : globalThis);
