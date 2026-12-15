// Run UI tests with Node 18+ and playwright installed: node --test tests/*.test.cjs
// Set CHROMIUM_PATH to use a system Chromium instead of Playwright's browser.
const { before, after } = require('node:test');
const path = require('node:path');
const { chromium } = require('playwright');

let browser;
before(async () => { browser = await chromium.launch({ executablePath: process.env.CHROMIUM_PATH }); });
after(async () => { await browser?.close(); });

async function openFiles(t, names, config = {}, { beforeLoad, ...fixture } = {}) {
  const page = await browser.newPage({ viewport: { width: 1200, height: 720 } });
  t.after(() => page.close());
  page.setDefaultTimeout(8000);
  // Load the shipped UI. Only the Rust IPC and native asset handlers are mocked.
  await page.route('**/*', route => {
    const { pathname } = new URL(route.request().url());
    const file = pathname === '/' ? 'index.html' : pathname.slice(1);
    if (/^[\w.-]+\.(js|css|html)$/.test(file)) {
      return route.fulfill({ path: path.join(__dirname, '../ui', file) });
    }
    if (pathname === '/local-file') {
      return route.fulfill({ path: path.join(__dirname, '../assets/rika.png'), contentType: 'image/png' });
    }
    return route.fulfill({ status: 204 });
  });
  await page.addInitScript(({ names, config, fixture }) => {
    const root = 'C:\\Images';
    const today = new Date().setHours(12, 0, 0, 0);
    const entries = fixture.entries || names.map((name, i) => ({
      name, path: root + '\\' + name, size: 128, modified_ms: today - i * 86400000,
      kind: name.endsWith('.mp4') ? 'video' : name.endsWith('.exe') ? 'bin' : 'image',
      ext: name.split('.').pop(), is_dir: false
    }));
    window.opened = [];
    window.pendingIpc = [];
    window.ipc = {
      postMessage(raw) {
        const { id, method, params } = JSON.parse(raw);
        if (fixture.pending?.includes(method)) {
          window.pendingIpc.push({ id, method, params });
          return;
        }
        let data = {};
        if (method === 'bootstrap') {
          data = { initial_path: root, ...fixture.bootstrap, config: { right_mode: 'hidden', show_thumbnails: false, ...config } };
        }
        if (method === 'read_dir') data = { path: params.path, entries: structuredClone(entries) };
        if (method === 'read_preview') data = { ...entries.find(e => e.path === params.path), mode: 'image' };
        if (method === 'open_item') window.opened.push(params.path);
        window.__rikaResolve({ id, ok: true, data });
      }
    };
  }, { names, config, fixture });
  if (beforeLoad) await beforeLoad(page);
  await page.goto('http://rika.test/');
  await page.locator('#fileViewport [data-entry-path]').first().waitFor();
  return page;
}

const selected = page => page.locator('#fileViewport [data-entry-path].selected')
  .evaluateAll(rows => rows.map(row => row.dataset.entryPath.split('\\').pop()));

module.exports = { openFiles, selected };
