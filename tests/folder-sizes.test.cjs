const { test } = require('node:test');
const assert = require('node:assert/strict');
const { openFiles, selected } = require('./rika-fixture.cjs');

const folders = (count, remote = false) => ({
  bootstrap: { drives: [{ letter: 'C:', path: 'C:\\', label: 'Test', is_network: remote }] },
  entries: Array.from({ length: count }, (_, n) => ({
    name: 'Dir' + n, path: 'C:\\Images\\Dir' + n, size: 0, is_dir: true, kind: 'folder', ext: ''
  })),
  pending: ['folder_size', 'cancel_folder_size']
});

async function request(page, i) {
  await page.waitForFunction(i => window.pendingIpc.length > i, i);
  return page.evaluate(i => window.pendingIpc[i], i);
}

async function reply(page, req, data, ok = true) {
  await page.evaluate(msg => window.__rikaResolve(msg), { id: req.id, data, ok });
}

test('folder sizes: opt-in, sequential loading, view changes and empty / unreadable folders', async t => {
  const page = await openFiles(t, [], {}, folders(3));
  assert.equal(await page.locator('[data-folder-size]').count(), 0);
  await page.click('[data-open-settings="appearance"]');
  await page.click('[data-st-sec="files"]');
  await page.click('[data-st-toggle="show_folder_sizes"]');
  await page.click('#stBackToFilesBtn');

  const first = await request(page, 0);
  assert.equal(first.params.path, 'C:\\Images\\Dir0');
  await page.locator('[data-entry-path]').first().click();
  assert.deepEqual(await selected(page), ['Dir0']);
  assert.equal(await page.evaluate(() => window.pendingIpc.length), 1);
  await reply(page, first, 2048);
  await reply(page, await request(page, 1), 0);
  await reply(page, await request(page, 2), 'Access denied', false);
  await page.waitForFunction(() => document.querySelectorAll('[data-folder-size][title^="Не удалось"]').length === 1);

  for (const [mode, selector] of [['list', '.f-col.right.num:last-child'], ['grid', '.tile-sub > span:last-child'], ['compact', '.c-size']]) {
    if (mode !== 'list') await page.click('[data-view="' + mode + '"]');
    assert.deepEqual(await page.locator('#fileViewport ' + selector).allTextContents(), ['2.0 КБ', '0 Б', '—']);
    assert.deepEqual(await selected(page), ['Dir0']);
  }
  assert.equal(await page.evaluate(() => window.pendingIpc.length), 3);
});

test('folder sizes: scrolling skips offscreen work and F5 rejects stale replies', async t => {
  const page = await openFiles(t, [], { show_folder_sizes: true }, folders(100));
  const top = await request(page, 0);
  await page.locator('#fileViewport').evaluate(vp => { vp.scrollTop = vp.scrollHeight; });
  assert.equal((await request(page, 1)).method, 'cancel_folder_size');
  await reply(page, top, 'cancelled', false);
  const bottom = await request(page, 2);
  assert.ok(Number(bottom.params.path.split('Dir').pop()) > 60);
  await page.keyboard.press('F5');
  assert.equal((await request(page, 3)).method, 'cancel_folder_size');
  await reply(page, bottom, 987);
  const current = await request(page, 4);
  await reply(page, current, 123);
  await page.getByText('123 Б', { exact: true }).waitFor();
  assert.equal(await page.getByText('987 Б', { exact: true }).count(), 0);
});

test('folder sizes: mapped network drives do not start scans', async t => {
  const page = await openFiles(t, [], { show_folder_sizes: true }, folders(2, true));
  assert.equal(await page.locator('[data-folder-size]').count(), 0);
});
