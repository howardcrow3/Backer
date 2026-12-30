// Unit tests for the usage statistics UI (usage.js). Run with: node --test app/ui/tests/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const src = readFileSync(new URL('../usage.js', import.meta.url), 'utf8');
function load() {
  const calls = [];
  const T = { core: { invoke: async (cmd, args) => { calls.push([cmd, args]); return cmd === 'usage_status' ? { enabled: true, notice_seen: false } : null; } } };
  const document = { getElementById: () => null, querySelector: () => null };
  const ui = new Function('T', 'document', 'toast', `${src}\nreturn usageUi;`)(T, document, () => {});
  return { ui, calls };
}

test('a screen is counted once per visit, not on every refresh', () => {
  const { ui, calls } = load();
  ui.view('backer.jobs.view'); ui.view('backer.jobs.view'); ui.view('backer.settings.view'); ui.view(null); ui.view('backer.jobs.view');
  assert.deepEqual(calls.map(c => c[1].feature), ['backer.jobs.view', 'backer.settings.view', 'backer.jobs.view']);
  assert.ok(calls.every(c => c[0] === 'usage_mark' && c[1].signal === 'opened'));
});

test('the Settings text says what is and is not sent, with no off switch', () => {
  const { ui } = load();
  const h = ui.html();
  assert.match(h, /Anonymous usage statistics/);
  assert.doesNotMatch(h, /type="checkbox"/);
  assert.match(h, /Never your name, email, license key, files, folder names/);
});
