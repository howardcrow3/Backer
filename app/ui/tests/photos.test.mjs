// Unit tests for the iCloud Photos originals warning in photos.js. Run with: node --test app/ui/tests/*.test.mjs
// photos.js is a browser script, so it is evaluated here with the few globals it uses stubbed.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const src = readFileSync(new URL('../photos.js', import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const load = (callImpl = async () => []) => new Function('call', `
  const esc = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const fmtN = n => Number(n || 0).toLocaleString('en-US');
  ${src}\nreturn photosUi;`)(callImpl);

const lib = (icloud_only, name = 'Photos Library.photoslibrary') => ({ library: `/Users/h/Pictures/${name}`, icloud_only, in_icloud: icloud_only + 10 });

test('the banner names the count, the library and how to fix it', () => {
  const ui = load();
  const html = ui.banner([lib(2140)]);
  assert.match(html, /Photos is set to Optimize Mac Storage\./);
  assert.match(html, /2,140 originals are only in iCloud and won’t be backed up/);
  assert.match(html, /Photos Library\.photoslibrary/);
  assert.match(html, /Download Originals to this Mac/);
  assert.match(ui.banner([lib(1)]), /1 original is only in iCloud/);
});

test('no banner when every original is downloaded or nothing was found', () => {
  const ui = load();
  assert.equal(ui.banner([lib(0)]), '');
  assert.equal(ui.banner([]), '');
  assert.equal(ui.banner(undefined), '');
});

test('run warnings from the agent are recognised and get the advice', () => {
  const ui = load();
  const cause = 'Photos is set to Optimize Mac Storage: 2,140 originals are only in iCloud and weren’t backed up';
  assert.ok(ui.isWarning(cause));
  assert.ok(!ui.isWarning('Permission denied'));
  const p = ui.issue({ kind: 'warning', cause, count: 1, sample: ['/Users/h/Pictures/Photos Library.photoslibrary'] });
  assert.match(p.title, /^2,140 originals are only in iCloud and weren’t backed up · /);
  assert.match(p.title, /Photos Library\.photoslibrary/);
  assert.match(p.hint, /smaller versions were backed up/);
  assert.match(p.hint, /Download Originals to this Mac/);
});

test('the phrase matches the one the engine writes', () => {
  const rust = readFileSync(new URL('../../../crates/backer-engine/src/photos.rs', import.meta.url), 'utf8');
  assert.match(rust, new RegExp(`pub const WARNING_MARK: &str = "${load().MARK}";`));
});

test('the job page checks once and redraws only when something is found', async () => {
  let calls = 0, redraws = 0;
  const ui = load(async (m, p) => { calls++; assert.equal(m, 'check_photos'); assert.equal(p.job_id, 7); return [lib(3)]; });
  assert.equal(ui.forJob(7, () => redraws++), '', 'nothing shown until the check returns');
  await new Promise(r => setTimeout(r, 0));
  assert.equal(redraws, 1);
  assert.match(ui.forJob(7, () => redraws++), /3 originals are only in iCloud/);
  assert.equal(calls, 1, 'the cached result is used on the next redraw');
});
