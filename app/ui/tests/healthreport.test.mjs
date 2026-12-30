// Unit tests for the weekly report card in healthreport.js. Run with: node --test app/ui/tests/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const src = readFileSync(new URL('../healthreport.js', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const stubs = `
  const esc = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const fmtTime = s => 'T' + s;
  const document = { addEventListener() {} };
  const call = async () => ({}), toast = () => {};`;
const ui = new Function(`${stubs}\n${src}\nreturn healthReportUi;`)();

const NOW = 1_800_000_000;
const rep = o => ({ at: NOW, jobs_total: 4, jobs_protected: 4, files: 182410, last_checked: NOW - 86400, skipped: 0,
  headline: 'All 4 jobs protected. 182,410 files. Last checked Sunday. Nothing skipped.', attention: [], menu_line: 'Protected, checked yesterday', jobs: [], ...o });

test('shows the last weekly report while it is fresh', () => {
  const h = ui.card({ now: rep({ headline: 'now' }), last: rep({ at: NOW - 2 * 86400 }), enabled: true }, NOW);
  assert.match(h, /Weekly report · T1799827200/);
  assert.match(h, /All 4 jobs protected\. 182,410 files\. Last checked Sunday\. Nothing skipped\./);
  assert.match(h, /hreport ok/);
  assert.doesNotMatch(h, /notification is off/);
});

test('an old weekly report gives way to the report as it stands now', () => {
  const h = ui.card({ now: rep({ headline: '3 of 4 jobs protected.', jobs_protected: 3, attention: ['Photos has not backed up in 9 days.'] }), last: rep({ at: NOW - 20 * 86400 }), enabled: false }, NOW);
  assert.match(h, /right now/);
  assert.match(h, /hreport wn/);
  assert.match(h, /<li>Photos has not backed up in 9 days\.<\/li>/);
  assert.match(h, /notification is off/);
});

test('nothing to show without jobs, and text is escaped', () => {
  assert.equal(ui.card({ now: rep({ jobs_total: 0 }), last: null, enabled: true }, NOW), '');
  assert.equal(ui.card(null), '');
  const h = ui.card({ now: rep({ jobs_protected: 0, attention: ['<img> is paused.'] }), last: null, enabled: true }, NOW);
  assert.doesNotMatch(h, /<img>/);
});

test('the Settings switch reflects the saved choice', () => {
  assert.match(ui.settingsHtml({ enabled: true, now: rep() }), /data-hreport checked/);
  assert.doesNotMatch(ui.settingsHtml({ enabled: false, now: rep() }), /data-hreport checked/);
  assert.match(ui.settingsHtml({ enabled: true, now: rep() }), /Right now: All 4 jobs protected/);
  assert.equal(ui.settingsHtml(null), '');
});
