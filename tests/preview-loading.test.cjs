const { test } = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { openFiles } = require('./rika-fixture.cjs');

test('tiles stay interactive during slow media loads; failed and stale previews keep the right fallback', async t => {
  const gates = {};
  const errors = [];
  for (const route of ['/local-file', '/file-icon', '/video-thumb', '/app-icon']) {
    let release;
    const wait = new Promise(resolve => { release = resolve; });
    gates[route] = { wait, release };
  }

  const page = await openFiles(t, ['a.png', 'b.exe', 'broken.png', 'd.mp4'], {
    view_mode: 'grid', show_thumbnails: true, right_mode: 'preview'
  }, {
    pending: ['read_preview', 'list_open_with'],
    beforeLoad: async page => {
      page.on('pageerror', err => errors.push(err.message));
      await page.route(/\/(?:local-file|file-icon|video-thumb|app-icon)\?/, async route => {
        const url = new URL(route.request().url());
        await gates[url.pathname].wait;
        if (url.searchParams.get('path')?.includes('broken')) return route.fulfill({ status: 404, body: '' });
        return route.fulfill({ path: path.join(__dirname, '../assets/rika.png'), contentType: 'image/png' });
      });
    }
  });

  // Fulfil preview IPC newest-first to simulate file A returning after file D.
  const finishPreview = () => page.evaluate(() => {
    const { id, params } = window.pendingIpc.pop();
    const name = params.path.split('\\').pop();
    const mode = name.endsWith('.mp4') ? 'video' : 'image';
    window.__rikaResolve({ id, ok: true, data: { name, path: params.path, mode, size: 128, encoding: mode } });
  });
  const tile = name => page.locator('.file-tile').filter({ hasText: name });
  const placeholder = name => tile(name).locator('.tile-visual > svg').evaluate(el => getComputedStyle(el).opacity);
  for (const name of ['a.png', 'b.exe', 'd.mp4']) {
    assert.equal(await placeholder(name), '1');
    assert.equal(await tile(name).locator('img').getAttribute('decoding'), 'async');
  }

  await tile('a.png').click();
  await tile('d.mp4').click();
  await finishPreview();
  await page.locator('.preview-placeholder').waitFor();
  await finishPreview();
  assert.equal(await page.locator('.preview-title').textContent(), 'd.mp4');

  gates['/file-icon'].release();
  await tile('b.exe').locator('.has-real-ico').waitFor();
  assert.equal(await placeholder('d.mp4'), '1');
  gates['/video-thumb'].release();
  await tile('d.mp4').locator('.has-thumb').waitFor();
  await page.locator('.preview-media.ready').waitFor();
  assert.equal(await page.locator('.preview-placeholder').isVisible(), false);

  await tile('broken.png').click();
  await finishPreview();
  gates['/local-file'].release();
  await tile('a.png').locator('.has-thumb').waitFor();
  await page.getByText('Предпросмотр недоступен').waitFor();
  assert.equal(await placeholder('broken.png'), '1');

  await tile('a.png').click();
  await page.keyboard.press('Escape');
  await finishPreview();
  assert.equal(await page.locator('.preview-media').count(), 0);
  assert.doesNotMatch(await page.locator('#rightPane').innerText(), /Чтение предпросмотра/);

  await tile('d.mp4').click({ button: 'right' });
  await page.evaluate(() => {
    const { id } = window.pendingIpc.find(req => req.method === 'list_open_with');
    window.__rikaResolve({ id, ok: true, data: [{ name: 'TestApp', icon_key: 'C:\\test.exe' }] });
  });
  const appFallback = () => page.locator('.ctx-app-ico + svg').evaluate(el => getComputedStyle(el).display);
  assert.notEqual(await appFallback(), 'none');
  gates['/app-icon'].release();
  await page.locator('.ctx-app-ico.ready').waitFor({ state: 'attached' });
  assert.equal(await appFallback(), 'none');
  assert.deepEqual(errors, []);
});
