(function (root) {
  'use strict';

  /* =====================================================================
     RIKA MATERIAL 3 EXPRESSIVE FILE ICONS — DOCUMENTS, ARCHIVES & MEDIA
     Shared visual grammar with ui/icons_code_sys.js:
       - File icons: <svg class="ico-ft" viewBox="0 0 24 24" width="16" height="16" fill="none" aria-hidden="true">
         (avoids styles.css `svg.ico` forced stroke; CSS .f-icon-box svg / .tile-visual svg override size cleanly)
       - Pure vector paths/shapes only (zero <text>, zero DOM id/mask collisions)
       - Duotone currentColor tiers (dark Graphite & light M3E safe):
         base silhouette fill-opacity="0.22", fold/accent fill-opacity="0.38..0.45", foreground solid currentColor
       - Canonical 9 OKLCH tones: red, orange, amber, green, teal, blue, purple, pink, slate
       - Extra UI Action Icons use <svg class="ico" viewBox="0 0 24 24" aria-hidden="true"> matching app.js ICONS
     ===================================================================== */

  const FT_OPEN = '<svg class="ico-ft" viewBox="0 0 24 24" width="16" height="16" fill="none" aria-hidden="true">';
  const UI_OPEN = '<svg class="ico" viewBox="0 0 24 24" aria-hidden="true">';
  const CLOSE = '</svg>';

  const SHEET_BASE =
    '<path d="M6.5 2H14L20 8V19.5A2.5 2.5 0 0 1 17.5 22H6.5A2.5 2.5 0 0 1 4 19.5V4.5A2.5 2.5 0 0 1 6.5 2Z" fill="currentColor" fill-opacity="0.22"/>' +
    '<path d="M14 2V6A2 2 0 0 0 16 8H20L14 2Z" fill="currentColor" fill-opacity="0.38"/>';

  const ft = (body) => FT_OPEN + body + CLOSE;
  const ui = (body) => UI_OPEN + body + CLOSE;

  /* ---------------------------------------------------------------------
     Extra UI Action Icons (stroke style matching app.js ICONS)
     --------------------------------------------------------------------- */
  const UI_ACTION_ICONS = {
    shieldAdmin: ui(
      '<path d="M12 3 5 6v5.8c0 4.6 3 8.1 7 9.2 4-1.1 7-4.6 7-9.2V6z"/>' +
      '<path d="M12 3v18M5.2 11.5h13.6"/>' +
      '<path d="M12 3 5 6v5.5h7zM12 11.5h6.8c-.2 4.1-2.8 7.4-6.8 9.4z" fill="currentColor" fill-opacity="0.25" stroke="none"/>'
    ),
    eject: ui(
      '<path d="M5.5 14.5 12 6.5l6.5 8z"/>' +
      '<path d="M5.5 18.5h13"/>'
    ),
    formatDrive: ui(
      '<rect x="3.5" y="14" width="17" height="6.5" rx="2.2"/>' +
      '<path d="M7.5 17.25h.01M11.5 17.25h5"/>' +
      '<path d="M15.2 9.6A3.9 3.9 0 1 1 15.1 5.3"/>' +
      '<path d="M15.6 2.8v3h-3"/>'
    ),
    newWindow: ui(
      '<path d="M15 4h5v5M20 4l-7 7"/>' +
      '<path d="M19 13v5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h5"/>' +
      '<path d="M4 9.5h6.5"/>'
    ),
    openWith: ui(
      '<path d="M4 10.2V6.5A2.5 2.5 0 0 1 6.5 4h11A2.5 2.5 0 0 1 20 6.5v11a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 17.5"/>' +
      '<path d="M4 8.5h16"/>' +
      '<path d="M3 14.2h9.8m-2.6-2.6 2.6 2.6-2.6 2.6"/>'
    ),
    trashForever: ui(
      '<path d="M4 6.5h16M6 6.5l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 6.5V4.5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"/>' +
      '<path d="m9.8 11.3 4.4 4.4m0-4.4-4.4 4.4"/>'
    )
  };

  /* ---------------------------------------------------------------------
     Main Docs, Office, Archives, Disks, Media, Design, 3D & Fonts Pack
     --------------------------------------------------------------------- */
  const RIKA_FILE_ICONS_DOCS_MEDIA = {
    /* 1. Documents & Office */
    pdf: {
      svg: ft(
        SHEET_BASE +
        '<path d="M7 2H10.2V7.2L8.6 6.1L7 7.2V2Z" fill="currentColor"/>' +
        '<path d="M12.2 10C11.9 12.9 10.2 16.3 8 18C7.1 18.6 6.4 17.5 7.4 16.7C9.4 15.1 13.7 14.2 16.5 14.8C17.6 15 17.3 16.4 16.1 16.1C13.8 15.5 11.7 13.2 11.6 10.1C11.6 9.1 12.3 9.1 12.2 10Z" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>'
      ),
      tone: 'red',
      label: 'PDF-документ'
    },

    word: {
      svg: ft(
        SHEET_BASE +
        '<path d="M7.4 6.8H11.2" stroke="currentColor" stroke-opacity="0.55" stroke-width="1.8" stroke-linecap="round"/>' +
        '<path d="M7.1 10.6L8.9 17.4L12 12.1L15.1 17.4L16.9 10.6" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>'
      ),
      tone: 'blue',
      label: 'Документ Word'
    },

    excel: {
      svg: ft(
        '<rect x="3" y="3.5" width="18" height="17" rx="3.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M6.5 3.5H17.5A3.5 3.5 0 0 1 21 7V8.8H3V7A3.5 3.5 0 0 1 6.5 3.5Z" fill="currentColor" fill-opacity="0.42"/>' +
        '<circle cx="6.2" cy="6.2" r="0.95" fill="currentColor"/>' +
        '<path d="M9 6.2H17.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-opacity="0.75"/>' +
        '<rect x="5" y="10.8" width="6.2" height="3.2" rx="1.1" fill="currentColor"/>' +
        '<rect x="12.8" y="10.8" width="6.2" height="3.2" rx="1.1" fill="currentColor" fill-opacity="0.58"/>' +
        '<rect x="5" y="15.4" width="6.2" height="3.2" rx="1.1" fill="currentColor" fill-opacity="0.58"/>' +
        '<rect x="12.8" y="15.4" width="6.2" height="3.2" rx="1.1" fill="currentColor" fill-opacity="0.38"/>'
      ),
      tone: 'green',
      label: 'Таблица'
    },

    powerpoint: {
      svg: ft(
        '<rect x="2.5" y="3.2" width="19" height="2.4" rx="1.2" fill="currentColor"/>' +
        '<path d="M3.8 5.6H20.2V15.5A2.5 2.5 0 0 1 17.7 18H6.3A2.5 2.5 0 0 1 3.8 15.5V5.6Z" fill="currentColor" fill-opacity="0.22"/>' +
        '<circle cx="9.2" cy="11.8" r="3.1" fill="currentColor" fill-opacity="0.38"/>' +
        '<path d="M9.2 11.8V8.7A3.1 3.1 0 0 1 12.3 11.8H9.2Z" fill="currentColor"/>' +
        '<path d="M14.2 10.2H17.8M14.2 13.4H16.8" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>' +
        '<path d="M12 18V21M8.6 21H15.4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>'
      ),
      tone: 'orange',
      label: 'Презентация'
    },

    txt: {
      svg: ft(
        SHEET_BASE +
        '<path d="M7.4 7H11.2" stroke="currentColor" stroke-opacity="0.55" stroke-width="1.8" stroke-linecap="round"/>' +
        '<path d="M7.4 10.8H16.6M7.4 14.3H16.6M7.4 17.8H12.8" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>'
      ),
      tone: 'slate',
      label: 'Текстовый файл'
    },

    markdown: {
      svg: ft(
        '<rect x="2.5" y="4.5" width="19" height="15" rx="3.8" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M5.6 15.6V8.6L8.9 12.5L12.2 8.6V15.6" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>' +
        '<path d="M16.9 8.5V15.5M14.7 13.3L16.9 15.6L19.1 13.3" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>'
      ),
      tone: 'teal',
      label: 'Документ Markdown'
    },

    ebook: {
      svg: ft(
        '<rect x="4.5" y="2.5" width="15" height="19" rx="2.8" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M7.3 2.5H8.8V21.5H7.3A2.8 2.8 0 0 1 4.5 18.7V5.3A2.8 2.8 0 0 1 7.3 2.5Z" fill="currentColor" fill-opacity="0.42"/>' +
        '<path d="M13.6 2.5H17V9.4L15.3 8L13.6 9.4V2.5Z" fill="currentColor"/>' +
        '<path d="M11 13.6H16.6M11 16.9H14.8" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>'
      ),
      tone: 'amber',
      label: 'Электронная книга'
    },

    log: {
      svg: ft(
        SHEET_BASE +
        '<circle cx="7.7" cy="10.4" r="1.15" fill="currentColor"/>' +
        '<circle cx="7.7" cy="14" r="1.15" fill="currentColor" fill-opacity="0.65"/>' +
        '<circle cx="7.7" cy="17.6" r="1.15" fill="currentColor"/>' +
        '<path d="M10.8 10.4H16.6M10.8 14H15M10.8 17.6H16.6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>'
      ),
      tone: 'slate',
      label: 'Журнал событий'
    },

    /* 2. Archives & Disks */
    zip: {
      svg: ft(
        '<rect x="3" y="3" width="18" height="18" rx="4" fill="currentColor" fill-opacity="0.22"/>' +
        '<rect x="10.3" y="3" width="3.4" height="18" fill="currentColor" fill-opacity="0.20"/>' +
        '<rect x="9.4" y="4.7" width="2.7" height="1.8" rx="0.8" fill="currentColor"/>' +
        '<rect x="11.9" y="7.3" width="2.7" height="1.8" rx="0.8" fill="currentColor"/>' +
        '<rect x="9.4" y="9.9" width="2.7" height="1.8" rx="0.8" fill="currentColor"/>' +
        '<rect x="9.5" y="13" width="5" height="2.4" rx="1" fill="currentColor"/>' +
        '<rect x="10.1" y="15.8" width="3.8" height="3.4" rx="1.3" stroke="currentColor" stroke-width="1.65"/>'
      ),
      tone: 'amber',
      label: 'Архив ZIP'
    },

    rar: {
      svg: ft(
        '<rect x="3.5" y="3.5" width="17" height="4.6" rx="2" fill="currentColor" fill-opacity="0.32"/>' +
        '<rect x="3.5" y="9.7" width="17" height="4.6" rx="2" fill="currentColor" fill-opacity="0.44"/>' +
        '<rect x="3.5" y="15.9" width="17" height="4.6" rx="2" fill="currentColor" fill-opacity="0.24"/>' +
        '<rect x="10.6" y="2.8" width="2.8" height="6.6" rx="1" fill="currentColor"/>' +
        '<rect x="8.8" y="9.2" width="6.4" height="5.6" rx="1.8" stroke="currentColor" stroke-width="1.9"/>' +
        '<circle cx="12" cy="12" r="1" fill="currentColor"/>' +
        '<rect x="10.6" y="14.8" width="2.8" height="6.4" rx="1" fill="currentColor"/>'
      ),
      tone: 'purple',
      label: 'Архив RAR'
    },

    sevenz: {
      svg: ft(
        '<rect x="3" y="3" width="18" height="18" rx="4" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M7 3H17A4 4 0 0 1 21 7V8.6H3V7A4 4 0 0 1 7 3Z" fill="currentColor" fill-opacity="0.38"/>' +
        '<rect x="10" y="4.8" width="4" height="2" rx="1" fill="currentColor"/>' +
        '<path d="M6.4 11.4H11.2L8.2 17.8" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>' +
        '<path d="M13.3 11.4H17.7L13.3 17.8H17.7" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>'
      ),
      tone: 'orange',
      label: 'Архив 7-Zip'
    },

    tar: {
      svg: ft(
        '<rect x="2.5" y="3.5" width="19" height="4.8" rx="2" fill="currentColor" fill-opacity="0.45"/>' +
        '<path d="M4 8.3H20V17.5A3 3 0 0 1 17 20.5H7A3 3 0 0 1 4 17.5V8.3Z" fill="currentColor" fill-opacity="0.22"/>' +
        '<rect x="8.6" y="11" width="6.8" height="2.4" rx="1.2" fill="currentColor"/>' +
        '<path d="M8.5 16.6H15.5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-opacity="0.65"/>'
      ),
      tone: 'amber',
      label: 'Архив TAR'
    },

    iso: {
      svg: ft(
        '<circle cx="12" cy="12" r="9.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M14.1 8.36L16.65 3.95A9.3 9.3 0 0 1 20.98 9.59L16.06 10.91A4.2 4.2 0 0 0 14.1 8.36Z" fill="currentColor" fill-opacity="0.38"/>' +
        '<path d="M9.9 15.64L7.35 20.05A9.3 9.3 0 0 1 3.02 14.41L7.94 13.09A4.2 4.2 0 0 0 9.9 15.64Z" fill="currentColor" fill-opacity="0.38"/>' +
        '<circle cx="12" cy="12" r="3.6" fill="currentColor" fill-opacity="0.20" stroke="currentColor" stroke-width="1.8"/>' +
        '<circle cx="12" cy="12" r="1.25" fill="currentColor"/>'
      ),
      tone: 'blue',
      label: 'Образ диска'
    },

    torrent: {
      svg: ft(
        '<circle cx="12" cy="12" r="9.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M6.6 13.2V14.4A5.4 5.4 0 0 0 17.4 14.4V13.2" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/>' +
        '<circle cx="6.6" cy="10" r="1.35" fill="currentColor"/>' +
        '<circle cx="17.4" cy="10" r="1.35" fill="currentColor"/>' +
        '<path d="M12 5.8V14M9.3 11.4L12 14.2L14.7 11.4" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>'
      ),
      tone: 'green',
      label: 'Торрент'
    },

    /* 3. Media */
    image: {
      svg: ft(
        '<rect x="2.5" y="4" width="19" height="16" rx="3.8" fill="currentColor" fill-opacity="0.22"/>' +
        '<circle cx="8.4" cy="8.6" r="2" fill="currentColor"/>' +
        '<path d="M12.2 18.2H18.8A1 1 0 0 0 19.6 16.6L16.4 12.4A1.1 1.1 0 0 0 14.65 12.4L12.2 15.8V18.2Z" fill="currentColor" fill-opacity="0.45"/>' +
        '<path d="M5 18.2H14.8A0.95 0.95 0 0 0 15.56 16.7L10.95 10.6A1.15 1.15 0 0 0 9.1 10.6L4.24 16.7A0.95 0.95 0 0 0 5 18.2Z" fill="currentColor"/>'
      ),
      tone: 'pink',
      label: 'Изображение'
    },

    svg: {
      svg: ft(
        '<rect x="3" y="3" width="18" height="18" rx="4" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M6.4 7.3H17.6" stroke="currentColor" stroke-opacity="0.55" stroke-width="1.5" stroke-linecap="round"/>' +
        '<circle cx="6.2" cy="7.3" r="1.45" fill="currentColor" fill-opacity="0.65"/>' +
        '<circle cx="17.8" cy="7.3" r="1.45" fill="currentColor" fill-opacity="0.65"/>' +
        '<path d="M6.4 17.1C6.4 11.1 9.1 7.3 12 7.3S17.6 11.1 17.6 17.1" stroke="currentColor" stroke-width="1.95" stroke-linecap="round"/>' +
        '<rect x="10.4" y="5.7" width="3.2" height="3.2" rx="0.9" fill="currentColor"/>' +
        '<rect x="4.9" y="15.7" width="3" height="3" rx="0.85" fill="currentColor"/>' +
        '<rect x="16.1" y="15.7" width="3" height="3" rx="0.85" fill="currentColor"/>'
      ),
      tone: 'orange',
      label: 'Векторная графика'
    },

    video: {
      svg: ft(
        '<rect x="2.5" y="4" width="19" height="16" rx="4" fill="currentColor" fill-opacity="0.22"/>' +
        '<rect x="4.5" y="6.6" width="1.9" height="2.4" rx="0.7" fill="currentColor" fill-opacity="0.45"/>' +
        '<rect x="4.5" y="10.8" width="1.9" height="2.4" rx="0.7" fill="currentColor" fill-opacity="0.45"/>' +
        '<rect x="4.5" y="15" width="1.9" height="2.4" rx="0.7" fill="currentColor" fill-opacity="0.45"/>' +
        '<rect x="17.6" y="6.6" width="1.9" height="2.4" rx="0.7" fill="currentColor" fill-opacity="0.45"/>' +
        '<rect x="17.6" y="10.8" width="1.9" height="2.4" rx="0.7" fill="currentColor" fill-opacity="0.45"/>' +
        '<rect x="17.6" y="15" width="1.9" height="2.4" rx="0.7" fill="currentColor" fill-opacity="0.45"/>' +
        '<path d="M9.9 9.05C9.9 8.1 10.95 7.54 11.76 8.04L15.65 10.98C16.36 11.45 16.36 12.55 15.65 13.02L11.76 15.96C10.95 16.46 9.9 15.9 9.9 14.95V9.05Z" fill="currentColor"/>'
      ),
      tone: 'purple',
      label: 'Видео'
    },

    audio: {
      svg: ft(
        '<rect x="3" y="3" width="18" height="18" rx="5" fill="currentColor" fill-opacity="0.22"/>' +
        '<circle cx="8.3" cy="16.3" r="2.3" fill="currentColor"/>' +
        '<circle cx="15.7" cy="14.7" r="2.3" fill="currentColor"/>' +
        '<path d="M10 16.1V8.3L17.4 6.7V14.5" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>' +
        '<path d="M10 8.2L17.4 6.6V9L10 10.6V8.2Z" fill="currentColor"/>'
      ),
      tone: 'teal',
      label: 'Аудио'
    },

    /* 4. Design, 3D & Fonts */
    design: {
      svg: ft(
        '<rect x="3" y="4" width="14.5" height="16.5" rx="3.5" fill="currentColor" fill-opacity="0.22"/>' +
        '<rect x="5.4" y="6.8" width="4.4" height="4.4" rx="1.3" fill="currentColor" fill-opacity="0.52"/>' +
        '<circle cx="7.6" cy="15.2" r="2.1" fill="currentColor" fill-opacity="0.72"/>' +
        '<path d="M19.8 4.4C20.6 5.2 20.6 6.4 19.8 7.2L13.1 13.9L9.8 14.6L10.5 11.3L17.2 4.4C18 3.6 19 3.6 19.8 4.4Z" fill="currentColor"/>' +
        '<path d="M11.6 17.4H15.2" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-opacity="0.55"/>'
      ),
      tone: 'pink',
      label: 'Файл дизайна'
    },

    model3d: {
      svg: ft(
        '<path d="M12 2.8L20 7.4L12 12L4 7.4Z" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M4 7.4L12 12V21.2L4 16.6Z" fill="currentColor" fill-opacity="0.42"/>' +
        '<path d="M20 7.4L12 12V21.2L20 16.6Z" fill="currentColor" fill-opacity="0.68"/>' +
        '<path d="M12 2.8L20 7.4V16.6L12 21.2L4 16.6V7.4ZM4 7.4L12 12L20 7.4M12 12V21.2" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/>'
      ),
      tone: 'purple',
      label: '3D-модель'
    },

    font: {
      svg: ft(
        '<rect x="3" y="3" width="18" height="18" rx="4" fill="currentColor" fill-opacity="0.22"/>' +
        '<path d="M5.5 18H18.5" stroke="currentColor" stroke-opacity="0.38" stroke-width="1.3" stroke-linecap="round"/>' +
        '<path d="M6 16.1L9.1 7.4L12.2 16.1M7.1 13.4H11.1" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>' +
        '<path d="M14.2 11.4C14.8 10.6 15.8 10.4 16.7 10.6C17.6 10.8 18.2 11.5 18.2 12.6V16.1M18.2 13.3C17.5 12.9 16.6 12.8 15.8 13C14.8 13.2 14.1 13.8 14.1 14.6C14.1 15.5 14.8 16.1 15.9 16.1C16.9 16.1 17.7 15.7 18.2 15" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>'
      ),
      tone: 'purple',
      label: 'Шрифт'
    },

    /* 5. Extra UI Action Icons (also exposed flat via window.RIKA_UI_ACTION_ICONS) */
    shieldAdmin: {
      svg: UI_ACTION_ICONS.shieldAdmin,
      tone: 'amber',
      label: 'Запуск от имени администратора'
    },

    eject: {
      svg: UI_ACTION_ICONS.eject,
      tone: 'slate',
      label: 'Безопасное извлечение'
    },

    formatDrive: {
      svg: UI_ACTION_ICONS.formatDrive,
      tone: 'red',
      label: 'Форматировать диск'
    },

    newWindow: {
      svg: UI_ACTION_ICONS.newWindow,
      tone: 'blue',
      label: 'Открыть в новом окне'
    },

    openWith: {
      svg: UI_ACTION_ICONS.openWith,
      tone: 'purple',
      label: 'Открыть с помощью'
    },

    trashForever: {
      svg: UI_ACTION_ICONS.trashForever,
      tone: 'red',
      label: 'Удалить навсегда'
    }
  };

  root.RIKA_FILE_ICONS_DOCS_MEDIA = RIKA_FILE_ICONS_DOCS_MEDIA;
  root.RIKA_UI_ACTION_ICONS = UI_ACTION_ICONS;
  root.RIKA_UI_ICONS = UI_ACTION_ICONS;

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = {
      RIKA_FILE_ICONS_DOCS_MEDIA,
      RIKA_UI_ACTION_ICONS: UI_ACTION_ICONS,
      RIKA_UI_ICONS: UI_ACTION_ICONS
    };
  }
})(typeof window !== 'undefined' ? window : globalThis);
