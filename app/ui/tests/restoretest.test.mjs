// Unit tests for the restore test card in restoretest.js. Run with: node --test app/ui/tests/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const load = name => readFileSync(new URL(`../${name}`, import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const stubs = `
  const esc = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const fmtN = n => Number(n || 0).toLocaleString('en-US');
  const fmtBytes = n => n + ' B';
  const fmtTime = s => 'T' + s;
  const document = { addEventListener() {}, querySelector() { return null; } };
  const setInterval = () => 0;
  const call = async () => ({}), render = () => {}, toast = () => {}, $ = () => null;`;
const ui = new Function(`${stubs}\n${load('restoretest.js')}\nreturn restoreTestUi;`)();
// The Backup health panel, with the restore test loaded beside it as in the app.
const integrity = new Function(`${stubs}\n${load('restoretest.js')}\n${load('integrity.js')}\nreturn integrityUi;`)();

const NOW = 1_800_000_000;
const report = o => ({ sampled: 50, restored: 50, passed: 50, bytes: 1000, failed: [], failed_total: 0, replaced_meanwhile: 0, cancelled: false, duration_ms: 900, ...o });
const test_ = (status, o = {}, started = NOW - 3 * 86400) => ({ id: 1, job_id: 1, started, finished: started + 5, status, trigger: 'schedule', report: report(o), message: null });
const rt = o => ({ schedule: { kind: 'monthly', day: 1, hour: 4, minute: 0 }, next: NOW + 86400, last: null, running: false, ...o });

test('schedule choices map to what the agent stores and back', () => {
  assert.equal(ui.choiceOf(ui.SCHEDULES.monthly), 'monthly');
  assert.equal(ui.choiceOf(ui.SCHEDULES.weekly), 'weekly');
  assert.equal(ui.choiceOf({ kind: 'manual' }), 'off');
  assert.equal(ui.choiceOf({ kind: 'daily', hour: 1, minute: 0 }), 'other');
  assert.deepEqual(ui.SCHEDULES.monthly, { kind: 'monthly', day: 1, hour: 4, minute: 0 }, 'same as the agent default');
});

test('a passed test reads "Restore test passed: 50 of 50 files"', () => {
  assert.equal(ui.headline(test_('ok')), 'Restore test passed: 50 of 50 files');
  const h = ui.card(rt({ last: test_('ok') }), 3);
  assert.match(h, /Restore test passed: 50 of 50 files/);
  assert.match(h, /scheduled/);
  assert.match(h, /data-rtest="3"/);
  assert.doesNotMatch(h, /data-rtdetail/);
});

test('a failed test says how many and offers the list', () => {
  const v = test_('problems', { passed: 48, failed_total: 2, failed: [['mac/a.jpg', 'Came back different'], ['mac/b.jpg', 'Could not be restored: gone']] });
  assert.equal(ui.headline(v), 'Restore test failed: 2 of 50 files did not come back intact');
  assert.match(ui.card(rt({ last: v }), 3), /data-rtdetail="3"/);
  const d = ui.detailHtml(v);
  assert.match(d, /mac\/a\.jpg/);
  assert.match(d, /has not changed them/);
});

test('never tested, off, running and nothing backed up', () => {
  assert.match(ui.card(rt(), 1), /The first test runs on T/);
  assert.match(ui.card(rt({ schedule: { kind: 'manual' } }), 1), /Turn on the restore test/);
  const run = ui.card(rt({ running: true }), 1);
  assert.match(run, /data-rtprog/);
  assert.match(run, /data-rtcancel/);
  assert.match(run, /data-rtschedule="1" disabled/);
  assert.match(ui.card(rt(), 1, false), /data-rtest="1" disabled/);
  assert.equal(ui.card(null, 1), '');
});

test('names are escaped', () => {
  const jobs = [{ job: { id: 1, name: '<b>x</b>' }, restore_test: rt({ last: test_('problems', { failed_total: 1, passed: 49 }) }) }];
  assert.doesNotMatch(ui.healthLine(jobs, NOW), /<b><b>x/);
});

test('the Backup health panel carries the restore test result', () => {
  const integ = { schedule: { kind: 'weekly', days: [7], hour: 3, minute: 0 }, next: null, files: 10, running: false,
    last: { id: 1, started: NOW - 86400, status: 'ok', trigger: 'schedule', report: { total: 10, checked: 10, ok: 10, bytes: 10, damaged: [], damaged_total: 0, missing: [], missing_total: 0, unreadable: [], unreadable_total: 0, cancelled: false, duration_ms: 1 } } };
  const ok = [{ job: { id: 1, name: 'Docs' }, integrity: integ, restore_test: rt({ last: test_('ok') }) }, { job: { id: 2, name: 'Pics' }, integrity: integ, restore_test: rt({ last: test_('ok', { passed: 20, restored: 20 }) }) }];
  assert.match(integrity.health(ok, NOW), /Restore test passed: 70 of 70 files restored and checked · 3 days ago/);
  const bad = [ok[0], { ...ok[1], restore_test: rt({ last: test_('problems', { passed: 19, failed_total: 1, restored: 20 }) }) }];
  assert.match(integrity.health(bad, NOW), /Restore test failed for <b>Pics<\/b>: 1 file did not come back intact/);
  assert.doesNotMatch(integrity.health([{ ...ok[0], restore_test: rt() }], NOW), /Restore test/, 'nothing until a test has run');
});
