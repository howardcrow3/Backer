// Unit tests for the account menu header in acctmenu.js. Run with: node --test app/ui/tests/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const src = readFileSync(new URL('../acctmenu.js', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const s = src.indexOf('const menuLicTag =');
const menuLicTag = new Function(src.slice(s, src.indexOf(';\n', s) + 1) + '\nreturn menuLicTag;')();
const html = readFileSync(new URL('../index.html', import.meta.url), 'utf8');

test('licensed and store copies show Licensed and no Buy', () => {
  assert.deepEqual(menuLicTag({ state: 'licensed' }), { text: 'Licensed', short: 'Licensed', tone: 'ok', buy: false });
  assert.deepEqual(menuLicTag({ store: true, state: 'trial', days_left: 3 }), { text: 'Licensed', short: 'Licensed', tone: 'ok', buy: false });
});

test('Buy shows only near the end of the trial or after it', () => {
  assert.equal(menuLicTag({ state: 'trial', days_left: 12 }).buy, false);
  assert.deepEqual(menuLicTag({ state: 'trial', days_left: 1 }), { text: 'Trial · 1 day left', short: '1 day left', tone: 'soon', buy: true });
  assert.deepEqual(menuLicTag({ state: 'expired' }), { text: 'Trial ended · paused', short: 'Trial ended', tone: 'ended', buy: true });
});

test('grace and unknown', () => {
  assert.equal(menuLicTag({ state: 'grace', days_left: 4 }).text, 'Confirming license');
  assert.equal(menuLicTag(null), null);
});

test('menu is one column: header, settings rows, feedback and three icon theme buttons', () => {
  assert.match(html, /class="mhead"/);
  assert.doesNotMatch(html, /class="lic"/);
  assert.doesNotMatch(html, />Settings</);
  for (const name of ['Match system', 'Light', 'Dark']) assert.match(html, new RegExp(`data-theme-set="[a-z]+"[^>]*aria-label="${name}"`));
  assert.ok(html.indexOf('acctmenu.js') < html.indexOf('app.js'));
});
