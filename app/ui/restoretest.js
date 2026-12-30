// Restore test (issue 63): once a month Backer restores a random sample of files from the NAS into a temporary folder,
// compares each with the checksum saved when it was backed up, and deletes the sample. Proves the way back works.
// Used by app.js: restoreTestUi.card() on the job page; integrity.js shows healthLine() in the Backup health panel.
const restoreTestUi = (() => {
  const SCHEDULES = {
    off: { kind: 'manual' },
    monthly: { kind: 'monthly', day: 1, hour: 4, minute: 0 },
    weekly: { kind: 'weekly', days: [7], hour: 4, minute: 0 },
  };
  const choiceOf = s => !s || s.kind === 'manual' ? 'off' : s.kind === 'monthly' && s.day === 1 ? 'monthly' : s.kind === 'weekly' && s.days.length === 1 && s.days[0] === 7 ? 'weekly' : 'other';
  const files = n => `${fmtN(n)} file${n === 1 ? '' : 's'}`;
  const DAY = 86400;
  const ago = (s, now = Date.now() / 1000) => {
    const d = Math.floor((now - s) / DAY);
    return d <= 0 ? 'today' : d === 1 ? 'yesterday' : d < 14 ? `${d} days ago` : d < 60 ? `${Math.floor(d / 7)} weeks ago` : `${Math.floor(d / 30)} months ago`;
  };

  // ok · problems · failed · cancelled · running · never · off
  const stateOf = g => {
    if (!g) return 'never';
    if (g.running || (g.last && g.last.status === 'running')) return 'running';
    if (g.last) return g.last.status;
    return choiceOf(g.schedule) === 'off' ? 'off' : 'never';
  };

  // The one line that says how the last test went: "Restore test passed: 50 of 50 files".
  const headline = v => {
    const r = v.report;
    if (v.status === 'ok') return `Restore test passed: ${fmtN(r.passed)} of ${files(r.restored)}`;
    if (v.status === 'problems') return `Restore test failed: ${fmtN(r.failed_total)} of ${files(r.restored)} did not come back intact`;
    if (v.status === 'cancelled') return `Restore test stopped after ${fmtN(r.restored)} of ${files(r.sampled)}`;
    if (v.status === 'failed') return 'Restore test could not finish';
    return 'Testing a restore…';
  };

  const pill = st => ({
    ok: '<span class="pill ok">Passed</span>', problems: '<span class="pill bad-p">Failed</span>', failed: '<span class="pill warn">Could not finish</span>',
    cancelled: '<span class="pill warn">Stopped</span>', running: '<span class="pill run">Testing</span>', never: '<span class="pill idle">Not tested yet</span>', off: '<span class="pill idle">Off</span>',
  }[st] || '');

  const card = (g, id, hasFiles = true) => {
    if (!g) return '';
    const st = stateOf(g), last = g.last, running = st === 'running', choice = choiceOf(g.schedule);
    const opt = (v, t) => `<option value="${v}" ${choice === v ? 'selected' : ''}>${t}</option>`;
    const line = running ? '<span class="note" data-rtprog>Starting…</span>'
      : last ? `<b>${esc(headline(last))}</b><div class="note">${last.status === 'failed' ? esc(last.message || 'The NAS could not be read.') + ' · ' : ''}${esc(fmtTime(last.started))} · ${ago(last.started)}${last.trigger === 'schedule' ? ' · scheduled' : ''}</div>`
        : `<span class="dim">${choice === 'off' ? 'Not tested yet. Turn on the restore test below, or test now.' : `Not tested yet. ${g.next ? `The first test runs on ${esc(fmtTime(g.next))}.` : ''}`}</span>`;
    return `<section class="card rtest st-${st}" data-rtest-card="${id}">
      <div class="row"><div style="flex:1"><div class="lbl">Restore test ${pill(st)}</div><div>${line}</div></div>
        ${running ? '<button data-rtcancel>Stop</button>' : `${st === 'problems' ? `<button class="bad" data-rtdetail="${id}">See which files</button>` : ''}<button data-rtest="${id}" ${hasFiles ? '' : 'disabled'}>Test now</button>`}
      </div>
      <div class="row" style="margin-top:8px"><label for="rtsched" style="margin:0">Test automatically</label>
        <select id="rtsched" data-rtschedule="${id}" ${running ? 'disabled' : ''}>${opt('off', 'Never')}${opt('monthly', 'Every month')}${opt('weekly', 'Every week')}${choice === 'other' ? opt('other', 'Custom') : ''}</select>
        ${choice !== 'off' && g.next ? `<span class="note">Next: ${esc(fmtTime(g.next))}</span>` : ''}</div>
      <div class="sub" style="margin-top:6px">Restores a random sample of up to 50 files from the NAS into a temporary folder, checks each against the checksum saved when it was backed up, then deletes the sample. Nothing on the NAS or in your folders is changed.</div></section>`;
  };

  // For the Backup health panel: one line across all jobs, or '' when nothing has been tested yet.
  const healthLine = (jobs, now = Date.now() / 1000) => {
    const tested = jobs.filter(j => j.restore_test && j.restore_test.last && j.restore_test.last.status !== 'running');
    if (!tested.length) return '';
    const bad = tested.filter(j => j.restore_test.last.status === 'problems');
    const when = ago(Math.max(...tested.map(j => j.restore_test.last.started)), now);
    if (bad.length) {
      const n = bad.reduce((n, j) => n + j.restore_test.last.report.failed_total, 0);
      return `<div class="ih-line rt-line er">Restore test failed for ${bad.map(j => `<b>${esc(j.job.name)}</b>`).join(', ')}: ${files(n)} did not come back intact.</div>`;
    }
    const ok = tested.filter(j => j.restore_test.last.status === 'ok');
    if (!ok.length) return `<div class="ih-line rt-line">The last restore test could not finish (${when}).</div>`;
    const passed = ok.reduce((n, j) => n + j.restore_test.last.report.passed, 0), of = ok.reduce((n, j) => n + j.restore_test.last.report.restored, 0);
    return `<div class="ih-line rt-line">Restore test passed: ${fmtN(passed)} of ${files(of)} restored and checked${ok.length < jobs.length ? ` in ${ok.length} of ${jobs.length} jobs` : ''} · ${when}.</div>`;
  };

  const detailHtml = v => {
    const r = v.report;
    const rows = r.failed.map(([p, why]) => `<div><span class="mono">${esc(p)}</span><br><span class="note">${esc(why)}</span></div>`).join('');
    return `<h1 style="font-size:18px">${esc(headline(v))}</h1>
      <p>These copies on your NAS could not be restored intact. Backer has not changed them. If the files on this computer are fine, delete the NAS copies yourself and run the backup again so they are copied afresh.</p>
      <div class="card" style="max-height:200px;overflow:auto">${rows}${r.failed_total > r.failed.length ? `<div>and ${fmtN(r.failed_total - r.failed.length)} more</div>` : ''}</div>
      <div class="row" style="justify-content:flex-end;margin-top:12px"><button id="rtc">Close</button></div>`;
  };

  const fail = e => toast('Could not do that: ' + (e && e.message || e), true);
  document.addEventListener('click', async e => {
    const b = e.target.closest('[data-rtest],[data-rtcancel],[data-rtdetail]'); if (!b) return;
    try {
      if (b.dataset.rtest) {
        const r = await call('start_restore_test', { job_id: +b.dataset.rtest });
        if (!r.started) toast('Another restore test is running. Try again when it has finished.', true);
        render();
      } else if (b.hasAttribute('data-rtcancel')) {
        await call('cancel_restore_test'); toast('Stopping the restore test…'); render();
      } else {
        const v = (await call('list_restore_tests', { job_id: +b.dataset.rtdetail, limit: 1 }))[0]; if (!v) return;
        const d = $('#dlg'); d.innerHTML = detailHtml(v); d.showModal(); $('#rtc', d).onclick = () => d.close();
      }
    } catch (err) { fail(err); }
  });
  document.addEventListener('change', async e => {
    const s = e.target.closest('[data-rtschedule]'); if (!s || !SCHEDULES[s.value]) return;
    try { await call('set_restore_test_schedule', { job_id: +s.dataset.rtschedule, schedule: SCHEDULES[s.value] }); toast(s.value === 'off' ? 'The restore test is off.' : 'Backer will test a restore ' + (s.value === 'weekly' ? 'every Sunday at 4 AM.' : 'on the 1st of each month at 4 AM.')); render(); }
    catch (err) { fail(err); }
  });
  setInterval(async () => {
    const el = document.querySelector('[data-rtprog]'); if (!el) return;
    try {
      const st = await call('restore_test_status');
      if (!st.running) return render();
      el.textContent = `Restoring ${fmtN(st.done)} of ${files(st.total)}…`;
    } catch { /* the next tick tries again */ }
  }, 1000);

  return { card, healthLine, headline, stateOf, choiceOf, detailHtml, SCHEDULES };
})();
