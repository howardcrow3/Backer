// Unit tests for Settings, About (about.js). Run with: node --test app/ui/tests/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const src = readFileSync(new URL('../about.js', import.meta.url), 'utf8');
const stubs = `
  const esc = s => String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  const document = { addEventListener() {} };
  const T = {}, toast = () => {}, isWin = false;`;
const ui = new Function(`${stubs}\n${src}\nreturn aboutUi;`)();

const app = o => ({ version: '0.9.3', build: '142', commit: 'a1b2c3d', edition: 'direct', arch: 'aarch64', ...o });
const agent = o => ({ version: '0.9.3', build: '142', commit: 'a1b2c3d', os: 'macOS 15.1', arch: 'aarch64', data_dir: '/Users/h/Library/Application Support/Backer', ...o });
const licensed = { state: 'licensed', email: 'h@example.com', key_hint: 'BACKER-ABCDE-…-VWXYZ', seats: 2, issued_day: 20400, confirmed_until: 1800000000 };

test('an agent from the same build matches', () => {
  assert.equal(ui.agentMatch(app(), agent()), 'same');
  assert.equal(ui.agentMatch(app({ build: 'dev' }), agent({ build: '7' })), 'same');
});

test('a different version or build, an old agent and a missing one are told apart', () => {
  assert.equal(ui.agentMatch(app(), agent({ version: '0.9.1' })), 'different');
  assert.equal(ui.agentMatch(app(), agent({ build: '120' })), 'different');
  assert.equal(ui.agentMatch(app(), { error: 'unknown method agent_info' }), 'old');
  assert.equal(ui.agentMatch(app(), { error: 'The background agent is not running' }), 'none');
});

test('a mismatched agent is flagged in the About card with what to do', () => {
  const h = ui.html({ app: app(), agent: agent({ version: '0.9.1', build: '120' }), lic: licensed }, false);
  assert.match(h, /pill warn/);
  assert.match(h, /0\.9\.1 \(build 120, a1b2c3d\), which does not match/);
  assert.doesNotMatch(ui.html({ app: app(), agent: agent(), lic: licensed }, false), /pill warn/);
});

test('About shows version, build, license, system, data folder, links and copyright', () => {
  const h = ui.html({ app: app(), agent: agent(), lic: licensed }, false);
  for (const s of ['0.9.3 (build 142, a1b2c3d), direct download for Mac', 'Licensed to h@example.com', 'BACKER-ABCDE-…-VWXYZ', '2 computers', 'macOS 15.1 (aarch64)', 'Application Support/Backer', 'data-link="notes"', 'data-link="support"', 'data-link="account"', 'High Turtle LLC'])
    assert.ok(h.includes(s), s);
});

test('the Mac App Store edition shows the purchase, no key and no account link', () => {
  const info = { app: app({ edition: 'store' }), agent: agent(), lic: { state: 'licensed', email: 'the Mac App Store', store: true } };
  const h = ui.html(info, false);
  assert.match(h, /Purchased in the Mac App Store/);
  assert.match(h, /Built into the app/);
  assert.match(h, /Mac App Store edition/);
  assert.doesNotMatch(h, /License key|data-link="account"/);
});

test('trial and Windows wording', () => {
  const h = ui.html({ app: app(), agent: agent({ os: 'Windows 10.0.26100' }), lic: { state: 'trial', days_left: 1, trial_ends: 1800000000, seats: 2 } }, true);
  assert.match(h, /Free trial, 1 day left, ends /);
  assert.match(h, /for Windows/);
  assert.doesNotMatch(h, /This key works on/);
});

test('copied details are plain text and never hold the whole key', () => {
  const t = ui.text({ app: app(), agent: agent(), lic: licensed }, false);
  assert.match(t, /^Backer: 0\.9\.3/);
  assert.match(t, /\nLicense key: BACKER-ABCDE-…-VWXYZ/);
  assert.doesNotMatch(t, /</);
});
