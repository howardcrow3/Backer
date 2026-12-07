// Settings, Database backups: copies of Backer's own state (jobs, run history, the deleted-files list) on a schedule.
// Weekly on Sunday at 2 AM by default, keeping 10. The agent does the work (crates/backer-agent/src/db_backup.rs).
const dbBackupUi = (() => {
  const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
  const e = s => String(s ?? '').replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  const pad = n => String(n).padStart(2, '0');

  // Times from the agent are local wall-clock times, "YYYY-MM-DDTHH:MM:SS".
  function when(local) {
    if (!local) return '';
    const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})/.exec(local);
    if (!m) return local;
    return new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5]).toLocaleString('en-US', { weekday: 'short', month: 'short', day: 'numeric', year: 'numeric', hour: 'numeric', minute: '2-digit' });
  }
  function size(n) {
    if (n == null) return '';
    return n >= 1048576 ? (n / 1048576).toFixed(1) + ' MB' : n >= 1024 ? Math.round(n / 1024) + ' KB' : n + ' bytes';
  }
  function schedule(s) {
    const t = new Date(2000, 0, 1, s.hour, s.minute).toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' });
    if (s.frequency === 'off') return 'Off. Backer copies its database only when you press Back up now.';
    if (s.frequency === 'daily') return `Every day at ${t}`;
    if (s.frequency === 'monthly') return `On day ${s.dayOfMonth} of every month at ${t}`;
    return `Every ${WEEKDAYS[s.weekday] || 'Sunday'} at ${t}`;
  }

  function html(v) {
    if (!v || !v.settings) return '';
    const s = v.settings, st = v.status || {};
    const opt = (val, label, cur) => `<option value="${val}"${String(cur) === String(val) ? ' selected' : ''}>${label}</option>`;
    const last = st.lastSuccess ? `${e(when(st.lastSuccess))}${st.lastBytes != null ? ` (${size(st.lastBytes)})` : ''}` : 'Not backed up yet';
    const health = st.lastError
      ? `<div class="banner" data-dbbfail>The copy on ${e(when(st.lastAttempt))} didn't work: ${e(st.lastError)}${s.frequency !== 'off' ? ' Backer will try again within the hour.' : ''}</div>`
      : st.lastSuccess ? '<span class="pill ok" data-dbbok>Worked</span>' : '';
    return `<h2 id="s-dbbackup">Database backups</h2>
    <div class="sub">A copy of Backer's own database: your jobs, their history and the deleted-files list, so you can get them back if this computer's disk fails. Your files are backed up by your jobs, not here.</div>
    <div class="card">
      <div>Last copy: <b data-dbblast>${last}</b> ${health}</div>
      <div>Next copy: <b data-dbbnext>${v.nextRun ? e(when(v.nextRun)) : 'Not scheduled'}</b> <span class="sub">${e(schedule(s))}</span></div>
      <div class="row"><button class="pri" data-dbbnow>Back up now</button></div>
    </div>
    <div class="card">
      <label>How often <select data-dbbfreq>${opt('daily', 'Every day', s.frequency)}${opt('weekly', 'Every week', s.frequency)}${opt('monthly', 'Every month', s.frequency)}${opt('off', 'Off (only when I press Back up now)', s.frequency)}</select></label>
      ${s.frequency === 'weekly' ? `<label>Day <select data-dbbday>${WEEKDAYS.map((d, i) => opt(i, d, s.weekday)).join('')}</select></label>` : ''}
      ${s.frequency === 'monthly' ? `<label>Day of the month <select data-dbbmday>${Array.from({ length: 28 }, (_, i) => opt(i + 1, i + 1, s.dayOfMonth)).join('')}</select></label>` : ''}
      ${s.frequency !== 'off' ? `<label>Time <input type="time" data-dbbtime value="${pad(s.hour)}:${pad(s.minute)}" style="width:auto"></label>` : ''}
      <label>Copies to keep <input type="number" min="1" max="100" data-dbbkeep value="${s.keep}" style="width:72px"></label>
      <div class="sub">If the computer is off or asleep at that time, Backer makes the copy as soon as it is back. The oldest copies are deleted once there are more than you keep.</div>
    </div>
    <div class="card">
      <div>Folder: <span class="mono" data-dbbfolder>${e(v.folder)}</span></div>
      ${v.cloudService ? `<div class="sub" data-dbbcloud>This folder is synced by ${e(v.cloudService)}, so the copies also go to ${e(v.cloudService)}.</div>` : ''}
      <div class="row"><button data-dbbpick>Choose folder…</button>${s.folder ? ' <button data-dbbdefault>Use Backer\'s folder</button>' : ''}</div>
      ${(v.backups || []).length ? `<div class="sub">${v.backups.length} cop${v.backups.length === 1 ? 'y' : 'ies'} in the folder, newest ${e(when(v.backups[0].taken))}.</div>` : ''}
    </div>`;
  }

  // `call` talks to the agent, `pickFolder` returns a chosen folder or null, `rerender` redraws Settings, `toast` reports.
  function wire({ call, pickFolder, rerender, toast, root = document }) {
    const q = s => root.querySelector(s);
    let current = null;
    const load = async () => (current = await call('db_backup_status'));
    const save = async change => {
      try {
        const v = current || await load();
        current = await call('set_db_backup_settings', { settings: { ...v.settings, ...change } });
        toast('Saved.');
      } catch (err) { toast(String((err && err.message) || err), true); }
      await rerender();
    };
    const on = (sel, ev, fn) => { const el = q(sel); if (el) el[ev] = fn; };
    on('[data-dbbnow]', 'onclick', async ev => {
      ev.target.disabled = true; ev.target.textContent = 'Backing up…';
      try { await call('db_back_up_now'); toast('Backer\'s database was copied.'); } catch (err) { toast(String((err && err.message) || err), true); }
      await rerender();
    });
    on('[data-dbbfreq]', 'onchange', ev => save({ frequency: ev.target.value }));
    on('[data-dbbday]', 'onchange', ev => save({ weekday: +ev.target.value }));
    on('[data-dbbmday]', 'onchange', ev => save({ dayOfMonth: +ev.target.value }));
    on('[data-dbbtime]', 'onchange', ev => { const [h, m] = String(ev.target.value).split(':').map(Number); return Number.isInteger(h) && Number.isInteger(m) ? save({ hour: h, minute: m }) : undefined; });
    on('[data-dbbkeep]', 'onchange', ev => { const n = Number(ev.target.value); return Number.isInteger(n) ? save({ keep: n }) : undefined; });
    on('[data-dbbpick]', 'onclick', async () => { const p = await pickFolder(); if (p) await save({ folder: p }); });
    on('[data-dbbdefault]', 'onclick', () => save({ folder: null }));
  }

  return { html, wire, when, size, schedule };
})();
