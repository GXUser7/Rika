const { test } = require('node:test');
const assert = require('node:assert/strict');
const { openFiles, selected } = require('./rika-fixture.cjs');

for (const mode of ['grid', 'compact']) {
  test(mode + ': navigate the current CSS rows, preserve Shift, and adapt to resize', async t => {
    const names = Array.from({ length: 19 }, (_, i) => i + '.png');
    const page = await openFiles(t, names, { view_mode: mode });
    const columns = () => page.locator('#fileViewport [data-entry-path]').first()
      .evaluate(row => getComputedStyle(row.parentElement).gridTemplateColumns.split(' ').length);
    const cols = await columns();
    assert.ok(cols > 1);
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    assert.deepEqual(await selected(page), [names[1]]);
    await page.keyboard.press('ArrowDown');
    assert.deepEqual(await selected(page), [names[1 + cols]]);
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('Shift+ArrowLeft');
    assert.deepEqual(await selected(page), names.slice(0, 2));
    await page.keyboard.press('Home');
    await page.setViewportSize({ width: 900, height: 640 });
    const resized = await columns();
    assert.ok(resized > 1 && resized < cols);
    await page.keyboard.press('Shift+ArrowDown');
    assert.deepEqual(await selected(page), names.slice(0, resized + 1));
    // Step down from the rightmost full column into an incomplete final row.
    const lastFull = Math.floor(names.length / resized) * resized - 1;
    await page.locator('#fileViewport [data-entry-path]').nth(lastFull).click();
    await page.keyboard.press('ArrowDown');
    assert.deepEqual(await selected(page), names.slice(-1));
    await page.keyboard.press('End');
    await page.keyboard.press('ArrowDown');
    assert.deepEqual(await selected(page), names.slice(-1));
    await page.keyboard.press('Control+ArrowLeft');
    assert.deepEqual(await selected(page), names.slice(-1));
    await page.keyboard.press('F2');
    await page.locator('.rename-input').waitFor();
    await page.locator('.rename-input').press('ArrowLeft');
    assert.deepEqual(await selected(page), names.slice(-1));
  });
}

test('list: changing sort keeps the selected photo and previews its new neighbors', async t => {
  const page = await openFiles(t, ['A.png', 'B.png', 'C.png'], { right_mode: 'preview' });
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowRight');
  assert.deepEqual(await selected(page), ['B.png']);
  await page.click('[data-sort="modified"]'); // C B A
  await page.keyboard.press('ArrowUp');
  assert.deepEqual(await selected(page), ['C.png']);
  assert.equal(await page.textContent('.preview-title'), 'C.png');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  assert.equal(await page.textContent('.preview-title'), 'A.png');
  const imagePath = await page.locator('.preview-img-box img').evaluate(img => new URL(img.src).searchParams.get('path'));
  assert.equal(imagePath, 'C:\\Images\\A.png');
  await page.keyboard.press('Enter');
  await page.locator('#fileViewport [data-entry-path]').first().dblclick();
  assert.deepEqual(await page.evaluate(() => window.opened), ['C:\\Images\\A.png', 'C:\\Images\\C.png']);
});

test('date groups: keyboard and preview follow displayed order and skip collapsed pictures', async t => {
  const page = await openFiles(t, ['C.png', 'B.png', 'A.png'], { group_by_date: true, right_mode: 'preview' });
  await page.click('[data-toggle-group="date-yesterday"]');
  await page.keyboard.press('Home');
  assert.deepEqual(await selected(page), ['C.png']);
  await page.keyboard.press('ArrowDown');
  assert.deepEqual(await selected(page), ['A.png']);
  assert.equal(await page.textContent('.preview-title'), 'A.png');
  await page.keyboard.press('Shift+ArrowUp');
  assert.deepEqual(await selected(page), ['C.png', 'A.png']);
  assert.match(await page.textContent('#winStatusbar'), /Выбрано:\s*2/);
});

test('Alt+Left/Right keep navigating folder history, not tiles', async t => {
  const page = await openFiles(t, [], { view_mode: 'grid' }, {
    entries: [{ path: 'C:\\Images\\Album', name: 'Album', is_dir: true, kind: 'folder' }]
  });
  const current = page.locator('.crumb-btn.current');
  await page.keyboard.press('Home');
  await page.keyboard.press('Enter');
  assert.equal(await current.getAttribute('data-crumb-path'), 'C:\\Images\\Album');
  await page.keyboard.press('Alt+ArrowLeft');
  assert.equal(await current.getAttribute('data-crumb-path'), 'C:\\Images');
  await page.keyboard.press('Alt+ArrowRight');
  assert.equal(await current.getAttribute('data-crumb-path'), 'C:\\Images\\Album');
});
