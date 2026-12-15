const { test } = require('node:test');
const assert = require('node:assert/strict');
const { openFiles, selected } = require('./rika-fixture.cjs');

async function trackRenames(page) {
  await page.evaluate(() => {
    const post = window.ipc.postMessage;
    window.renames = [];
    window.ipc.postMessage = raw => {
      const { id, method, params } = JSON.parse(raw);
      if (method !== 'rename_batch') return post(raw);
      window.renames.push(params);
      window.__rikaResolve({ id, ok: true, data: { paths: params.paths } });
    };
  });
}

for (const trigger of ['F2', 'context menu']) {
  test(trigger + ': numbering follows the pane, not click order or focused item', async t => {
    const page = await openFiles(t, ['B.jpg', 'C.PNG', 'A.jpg'], {
      view_mode: trigger === 'F2' ? 'list' : 'grid',
      sort_asc: false
    });
    await trackRenames(page);
    const rows = page.locator('#fileViewport [data-entry-path]');
    for (const i of [1, 0, 2]) await rows.nth(i).click({ modifiers: ['Control'] });
    assert.deepEqual(await selected(page), ['C.PNG', 'B.jpg', 'A.jpg']);
    if (trigger === 'F2') {
      await page.keyboard.press('F2');
    } else {
      await rows.last().click({ button: 'right' });
      await page.click('#ctxMenu [data-ctx=rename]');
    }
    const input = page.locator('#batchBase');
    assert.equal(await input.inputValue(), 'C');
    await input.fill('Снимок');
    assert.deepEqual(await page.locator('#batchPreview > div').allTextContents(), [
      'C.PNG → Снимок (1).PNG', 'B.jpg → Снимок (2).jpg', 'A.jpg → Снимок (3).jpg'
    ]);
    if (trigger === 'F2') await input.press('Enter');
    else await page.click('#batchRename [type=submit]');
    assert.deepEqual(await page.evaluate(() => window.renames), [{
      paths: ['C:\\Images\\C.PNG', 'C:\\Images\\B.jpg', 'C:\\Images\\A.jpg'], base: 'Снимок'
    }]);
  });
}

test('date groups: rendered order wins, Escape cancels, single rename is still inline', async t => {
  const page = await openFiles(t, ['Z.png', 'A.png'], { group_by_date: true, view_mode: 'compact' });
  await trackRenames(page);
  await page.keyboard.press('Control+a');
  await page.keyboard.press('F2');
  assert.equal(await page.inputValue('#batchBase'), 'Z');
  await page.keyboard.press('Escape');
  assert.deepEqual(await page.evaluate(() => window.renames), []);
  await page.locator('#fileViewport [data-entry-path]').first().click();
  await page.keyboard.press('F2');
  assert.equal(await page.inputValue('.rename-input'), 'Z.png');
});

test('collapsed selections are not silently renamed', async t => {
  const page = await openFiles(t, ['Z.png', 'A.png'], { group_by_date: true });
  await trackRenames(page);
  await page.keyboard.press('Control+a');
  await page.click('[data-toggle-group="date-yesterday"]');
  await page.keyboard.press('F2');
  assert.match(await page.textContent('#snackbarMsg'), /Раскройте группы/);
  assert.equal(await page.locator('#batchRename').count(), 0);
  assert.deepEqual(await page.evaluate(() => window.renames), []);
});
