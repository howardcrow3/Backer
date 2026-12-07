// Unit tests for Settings, Database backups (dbbackup.js). Run with: node --test app/ui/tests/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const src = readFileSync(new URL('../dbbackup.js', import.meta.url), 'utf8');
const ui = new Function(`${src}\nreturn dbBackupUi;`)();

const view = (over = {}) => ({
  settings: { frequency: 'weekly', weekday: 0, dayOfMonth: 1, hour: 2, minute: 0, folder: null, keep: 10 },
  status: { since: '2026-12-01T09:00:00', lastAttempt: null, lastSuccess: null, lastFile: null, lastBytes: null, lastError: null },
  folder: '/Users/h/Library/Application Support/Backer/Backups',
  defaultFolder: '/Users/h/Library/Application Support/Backer/Backups',
  nextRun: '2026-12-13T02:00:00',
  cloudService: null,
  backups: [],
  ...over,
});

test('the default is weekly on Sunday at 2 AM, keeping 10, not backed up yet', () => {
  const h = ui.html(view());
  assert.match(h, /Every Sunday at 2:00\sAM/);
  assert.match(h, /Not backed up yet/);
  assert.match(h, /value="10"/);
  assert.match(h, /value="02:00"/);
  assert.match(h, /<option value="weekly" selected>/);
  assert.match(h, /<option value="0" selected>Sunday/);
  assert.match(h, /Dec 13/);
});

test('shows the last copy, its size and that it worked', () => {
  const h = ui.html(view({ status: { lastSuccess: '2026-12-06T02:00:00', lastAttempt: '2026-12-06T02:00:00', lastBytes: 3 * 1048576, lastError: null }, backups: [{ name: 'x', taken: '2026-12-06T02:00:00', bytes: 1 }] }));
  assert.match(h, /Dec 6/);
  assert.match(h, /3\.0 MB/);
  assert.match(h, /data-dbbok/);
  assert.match(h, /1 copy in the folder/);
});

test('says why a copy failed and that it will retry', () => {
  const h = ui.html(view({ status: { lastAttempt: '2026-12-06T02:00:00', lastError: "Couldn't open the backup folder /Volumes/X" } }));
  assert.match(h, /data-dbbfail/);
  assert.match(h, /\/Volumes\/X/);
  assert.match(h, /try again within the hour/);
});

test('shows the controls for each frequency', () => {
  assert.match(ui.html(view({ settings: { ...view().settings, frequency: 'monthly', dayOfMonth: 15 } })), /data-dbbmday/);
  const off = ui.html(view({ settings: { ...view().settings, frequency: 'off' }, nextRun: null }));
  assert.doesNotMatch(off, /data-dbbtime/);
  assert.match(off, /Not scheduled/);
  assert.match(ui.html(view({ settings: { ...view().settings, folder: '/x' } })), /data-dbbdefault/);
  assert.match(ui.html(view({ cloudService: 'Dropbox' })), /synced by Dropbox/);
  assert.equal(ui.html(null), '');
});

test('escapes folder names', () => {
  assert.match(ui.html(view({ folder: '/a/<b>' })), /\/a\/&lt;b&gt;/);
});

test('changes are saved through the agent and the page redrawn', async () => {
  const handlers = {};
  const root = { querySelector: sel => (handlers[sel] ??= { target: null }) };
  const calls = [];
  let redrawn = 0;
  const call = async (m, p) => { calls.push([m, p]); return view(); };
  ui.wire({ call, pickFolder: async () => '/Volumes/Ext', rerender: async () => { redrawn++; }, toast: () => {}, root });
  await handlers['[data-dbbkeep]'].onchange({ target: { value: '5' } });
  assert.deepEqual(calls.at(-1), ['set_db_backup_settings', { settings: { ...view().settings, keep: 5 } }]);
  await handlers['[data-dbbtime]'].onchange({ target: { value: '23:30' } });
  assert.equal(calls.at(-1)[1].settings.hour, 23);
  assert.equal(calls.at(-1)[1].settings.minute, 30);
  await handlers['[data-dbbpick]'].onclick();
  assert.equal(calls.at(-1)[1].settings.folder, '/Volumes/Ext');
  await handlers['[data-dbbnow]'].onclick({ target: {} });
  assert.equal(calls.at(-1)[0], 'db_back_up_now');
  assert.ok(redrawn >= 4);
});

test('labels', () => {
  assert.equal(ui.size(512), '512 bytes');
  assert.equal(ui.size(2048), '2 KB');
  assert.equal(ui.schedule({ frequency: 'daily', hour: 22, minute: 15 }), 'Every day at 10:15 PM'.replace(' ', ui.schedule({ frequency: 'daily', hour: 22, minute: 15 }).includes(' ') ? ' ' : ' '));
  assert.equal(ui.when(null), '');
});
