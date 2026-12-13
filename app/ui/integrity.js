// Integrity check: re-reads the copies on the NAS and compares them with the checksums saved when each file was
// backed up. Nothing on the NAS is ever changed by it. Draws the card on the job page and the result dialog.
// Used by app.js: integrityUi.card() on the job page, health() and cell() on the Jobs page. Wires its own buttons.
const integrityUi = (() => {
  const SCHEDULES = {
    off: { kind: 'manual' },
    weekly: { kind: 'weekly', days: [7], hour: 3, minute: 0 },
    monthly: { kind: 'monthly', day: 1, hour: 3, minute: 0 },
  };
  // Which option the saved schedule is. Anything set by other means (an assistant, an older build) shows as "other".
  const choiceOf = s => !s || s.kind === 'manual' ? 'off' : s.kind === 'weekly' && s.days.length === 1 && s.days[0] === 7 ? 'weekly' : s.kind === 'monthly' && s.day === 1 ? 'monthly' : 'other';
  const files = n => `${fmtN(n)} file${n === 1 ? '' : 's'}`;

  const pill = v => ({
    ok: '<span class="pill ok">All intact</span>',
    problems: '<span class="pill bad-p">Problems found</span>',
    failed: '<span class="pill bad-p">Could not finish</span>',
    cancelled: '<span class="pill warn">Stopped</span>',
    running: '<span class="pill run">Checking</span>',
  }[v.status] || '');

  const summaryLine = v => {
    const r = v.report;
    if (v.status === 'failed') return esc(v.message || 'The NAS could not be reached.');
    if (v.status === 'ok') return `${files(r.ok)} read back from the NAS and every one matches its checksum (${fmtBytes(r.bytes)}).`;
    if (v.status === 'cancelled') return `Stopped after ${fmtN(r.checked)} of ${fmtN(r.total)} files.`;
    const bits = [r.damaged_total && `${fmtN(r.damaged_total)} damaged`, r.missing_total && `${fmtN(r.missing_total)} missing`, r.unreadable_total && `${fmtN(r.unreadable_total)} could not be read`].filter(Boolean);
    return `${bits.join(', ')} of ${files(r.checked)} checked.`;
  };

  // ---- How a job's NAS copies stand, in one word the pages share.
  // ok · problems · failed (could not finish) · cancelled · running · never (not checked yet) · off (never checked, checks turned off)
  const stateOf = g => {
    if (!g) return 'never';
    if (g.running || (g.last && g.last.status === 'running')) return 'running';
    if (g.last) return g.last.status;
    return choiceOf(g.schedule) === 'off' ? 'off' : 'never';
  };
  const DAY = 86400;
  const probs = r => (r.damaged_total || 0) + (r.missing_total || 0) + (r.unreadable_total || 0);
  // "today", "yesterday", "3 days ago", "2 weeks ago": how fresh a result is matters more than its exact time.
  const ago = (s, now = Date.now() / 1000) => {
    const d = Math.floor((now - s) / DAY);
    if (d <= 0) return 'today';
    if (d === 1) return 'yesterday';
    if (d < 14) return `${d} days ago`;
    if (d < 60) return `${Math.floor(d / 7)} weeks ago`;
    return `${Math.floor(d / 30)} months ago`;
  };

  // The seal: a round badge that carries the result at a glance. Green disc and check = intact, danger disc = problems,
  // hollow ring = stopped or could not finish, dashed ring = not checked yet, a filling ring while a check runs.
  const GLYPH = {
    ok: '<path d="M-7 0.5 L-2.2 5.2 L7.5 -5" class="g"/>',
    problems: '<path d="M0 -7 V2" class="g"/><circle cx="0" cy="6.6" r="1.6" class="gd"/>',
    failed: '<path d="M-6 0 H6" class="g"/>',
    cancelled: '<path d="M-6 0 H6" class="g"/>',
    never: '<path d="M0 -5.5 V0 L4 3" class="g"/>',
    off: '<path d="M-6 0 H6" class="g"/>',
  };
  const R = 24, C = 2 * Math.PI * R;
  const seal = (st, size = 56, pct = 0) => {
    const ring = st === 'running'
      ? `<circle r="${R}" class="track"/><circle r="${R}" class="arc" data-iring stroke-dasharray="${C.toFixed(2)}" stroke-dashoffset="${(C * (1 - pct)).toFixed(2)}" transform="rotate(-90)"/>`
      : `<circle r="${R}" class="ring"/><circle r="18" class="disc"/>${GLYPH[st] || ''}`;
    return `<svg class="seal s-${st}" width="${size}" height="${size}" viewBox="-28 -28 56 56" aria-hidden="true">${ring}${st === 'running' ? `<text y="4" class="pct" data-ipct>${Math.round(pct * 100)}%</text>` : ''}</svg>`;
  };

  // The few words for each state, used in the home table and as the job page's headline.
  const HEAD = {
    ok: 'All intact: every file on the NAS matches',
    problems: 'Problems found in the copies on the NAS',
    failed: 'Could not finish the last check',
    cancelled: 'The last check was stopped',
    running: 'Checking the copies on your NAS',
    never: 'Not checked yet',
    off: 'Automatic checks are off',
  };
  // Last progress seen for the running check, so the page's 3-second redraw does not empty the ring.
  const live = { job: null, pct: 0 };
  const progress = id => live.job === id ? live.pct : 0;
  const dot = v => `<i class="d-${v.status}" title="${esc(fmtTime(v.started))}: ${esc(pill(v).replace(/<[^>]+>/g, '') || v.status)}"></i>`;

  // The job page's integrity panel: seal and headline, the figures of the last check, the history of checks, and the controls.
  const card = (g, id, history = []) => {
    if (!g) return '';
    const last = g.last, st = stateOf(g), running = st === 'running';
    const choice = choiceOf(g.schedule);
    const opt = (v, t) => `<option value="${v}" ${choice === v ? 'selected' : ''}>${t}</option>`;
    const r = last && last.report;
    const lede = running
      ? `<span class="pill run">Checking</span> <span class="note" data-iprog>Starting…</span>`
      : last ? `<div class="ih-line">${summaryLine(last)}</div><div class="note ih-when">Checked ${esc(fmtTime(last.started))} · ${ago(last.started)}${last.trigger === 'schedule' ? ' · scheduled' : ''}</div>`
        : `<span class="dim">${choice === 'off' ? 'Not checked yet. Turn on automatic checks below, or check now.' : `Not checked yet. ${g.files ? 'The first check runs on its own' : 'The first check runs after the first backup, on schedule'}${g.next && g.files ? ` on ${esc(fmtTime(g.next))}` : ''}.`}</span>`;
    const figs = r && !running && last.status !== 'failed' ? `<div class="ih-figs">
        <div><span class="lbl">Files intact</span><span class="fig">${fmtN(r.ok)}</span></div>
        <div><span class="lbl">Read back</span><span class="fig">${fmtBytes(r.bytes)}</span></div>
        <div><span class="lbl">Problems</span><span class="fig ${probs(r) ? 'er' : ''}">${fmtN(probs(r))}</span></div>
      </div>` : '';
    const past = history.filter(v => v.status !== 'running').slice(0, 12).reverse();
    const hist = past.length > 1 ? `<div class="ih-hist"><span class="lbl">Last ${past.length} checks</span><span class="dots" role="img" aria-label="Results of the last ${past.length} checks, oldest first">${past.map(dot).join('')}</span></div>` : '';
    return `<section class="card ihero st-${st}" data-integrity="${id}">
      <div class="ih-top">${seal(st, 64, progress(id))}
        <div class="ih-main"><div class="lbl">Backup integrity</div><div class="ih-head">${HEAD[st]}</div><div>${lede}</div></div>
        ${figs}
      </div>
      <div class="ih-foot">
        ${hist}
        <div class="row ih-ctl"><label for="isched" style="margin:0">Check automatically</label>
          <select id="isched" data-ischedule="${id}" ${running ? 'disabled' : ''}>${opt('off', 'Never')}${opt('weekly', 'Every week')}${opt('monthly', 'Every month')}${choice === 'other' ? opt('other', 'Custom') : ''}</select>
          ${choice !== 'off' && g.next ? `<span class="note">Next: ${esc(fmtTime(g.next))}</span>` : ''}
          <span class="grow"></span>
          ${running ? `<button data-icancel>Stop</button>` : `${last && last.status !== 'running' ? `<button class="${st === 'problems' ? 'bad' : 'link'}" data-idetail="${id}">${st === 'problems' ? 'See which files' : 'Details'}</button>` : ''}<button class="${st === 'problems' || st === 'failed' ? '' : 'pri'}" data-icheck="${id}" ${g.files ? '' : 'disabled'}>Check now</button>`}
        </div>
      </div>
      <div class="sub ih-about">Reads every file on the NAS and compares it with the checksum saved at backup time, to catch damage the NAS did not report. It only reads: nothing on the NAS is changed or deleted. It can take a while for a large backup.</div></section>`;
  };

  // ---- Jobs page: one cell per job, and the Backup health panel above the table.
  const cell = j => {
    const g = j.integrity, st = stateOf(g), last = g && g.last;
    const when = last && st !== 'running' ? ` <span class="note">${ago(last.started)}</span>` : '';
    const p = { ok: '<span class="pill ok">Intact</span>', problems: '<span class="pill bad-p">Problems</span>', failed: '<span class="pill warn">Could not finish</span>',
      cancelled: '<span class="pill warn">Stopped</span>', running: '<span class="pill run">Checking</span>', never: '<span class="pill idle">Not checked yet</span>', off: '<span class="pill idle">Off</span>' }[st] || '';
    return p + when;
  };

  const health = (jobs, now = Date.now() / 1000) => {
    if (!jobs.length) return '';
    const by = s => jobs.filter(j => stateOf(j.integrity) === s);
    const bad = by('problems'), failed = by('failed'), ok = by('ok'), running = by('running');
    const checked = jobs.filter(j => j.integrity && j.integrity.last && j.integrity.last.status !== 'running');
    const files = ok.reduce((n, j) => n + j.integrity.last.report.ok, 0);
    const bytes = ok.reduce((n, j) => n + j.integrity.last.report.bytes, 0);
    const lastAt = Math.max(0, ...checked.map(j => j.integrity.last.started));
    const nexts = jobs.map(j => j.integrity && choiceOf(j.integrity.schedule) !== 'off' && j.integrity.files ? j.integrity.next : null).filter(Boolean);
    const next = nexts.length ? Math.min(...nexts) : null;
    const names = l => l.map(j => `<b>${esc(j.job.name)}</b>`).join(', ');
    let st, head, line, act = '';
    if (bad.length) {
      st = 'problems';
      const n = bad.reduce((n, j) => n + probs(j.integrity.last.report), 0);
      head = `${fmtN(n)} cop${n === 1 ? 'y' : 'ies'} on your NAS ${n === 1 ? 'has' : 'have'} a problem`;
      line = `Found in ${names(bad)}. Backer has not changed anything; open the job to see which files.`;
      act = `<button class="bad" data-open="${bad[0].job.id}">Review ${bad.length === 1 ? esc(bad[0].job.name) : 'first job'}</button>`;
    } else if (running.length) {
      st = 'running'; head = `Checking ${esc(running[0].job.name)}…`; line = 'Reading every file back from the NAS and comparing it with its checksum.';
    } else if (ok.length && ok.length === checked.length) {
      st = 'ok';
      head = ok.length === jobs.length ? (jobs.length === 1 ? 'Your backup is intact' : `All ${jobs.length} backups are intact`) : `${ok.length} of ${jobs.length} backups checked and intact`;
      line = `${fmtN(files)} file${files === 1 ? '' : 's'} read back from your NAS matched the checksums saved when they were copied.`;
    } else if (failed.length || checked.length) {
      st = 'failed'; head = `${failed.length === 1 ? 'A check' : `${fmtN(failed.length)} checks`} could not finish`;
      line = `${names(failed)}: the NAS could not be read. Backer tries again at the next check.`;
      if (failed[0]) act = `<button data-open="${failed[0].job.id}">Open ${esc(failed[0].job.name)}</button>`;
    } else {
      st = 'never'; head = 'Your backups have not been checked yet';
      line = next ? 'Backer reads every file back from your NAS once a week to make sure nothing was damaged.' : 'Turn on automatic checks on a job page so Backer can make sure nothing on your NAS was damaged.';
    }
    const stat = (l, v, cls = '') => `<div><span class="lbl">${l}</span><span class="fig ${cls}">${v}</span></div>`;
    return `<section class="card health st-${st}" aria-label="Backup health">${seal(st, 56)}
      <div class="ih-main"><div class="lbl">Backup health</div><div class="ih-head">${head}</div><div class="ih-line">${line}</div>${typeof restoreTestUi !== 'undefined' ? restoreTestUi.healthLine(jobs, now) : ''}</div>
      <div class="ih-figs">
        ${stat('Checked', `${fmtN(checked.length)}<small>/${fmtN(jobs.length)}</small>`)}
        ${stat('Files intact', files ? fmtN(files) : '—')}
        ${lastAt ? stat('Last check', ago(lastAt, now)) : stat('First check', next ? esc(fmtTime(next)) : '—', 'sm')}
      </div>${act ? `<div class="h-act">${act}</div>` : ''}</section>`;
  };

  const list = (items, total) => `<div class="card mono" style="max-height:140px;overflow:auto">${items.map(esc).join('<br>')}${total > items.length ? `<br>and ${fmtN(total - items.length)} more` : ''}</div>`;
  const detailHtml = v => {
    const r = v.report;
    const sec = (title, note, items, total) => total ? `<h2 style="font-size:14px;margin:14px 0 4px">${fmtN(total)} ${title}</h2><div class="sub">${note}</div>${list(items, total)}` : '';
    const head = { ok: 'Every file on the NAS is intact', problems: 'Some copies on the NAS have a problem', failed: 'The check could not finish', cancelled: 'The check was stopped' }[v.status] || 'Integrity check';
    return `<h1 style="font-size:18px">${head}</h1><p>${summaryLine(v)}</p>
      ${sec(`damaged cop${r.damaged_total === 1 ? 'y' : 'ies'}`, 'The file on the NAS is not the same as when it was backed up. Backer has not changed it. If the file on this computer is fine, delete the NAS copy yourself and run the backup again; the next backup copies it afresh.', r.damaged, r.damaged_total)}
      ${sec(`file${r.missing_total === 1 ? '' : 's'} missing from the NAS`, 'Backer copied these before, but they are no longer there. They are not copied again unless they change here, so restore them or copy them back if you still need them.', r.missing, r.missing_total)}
      ${sec('could not be read', 'The NAS did not answer for these. Run the check again later.', r.unreadable, r.unreadable_total)}
      <div class="sub" style="margin-top:8px">Checked ${fmtN(r.checked)} of ${fmtN(r.total)} files in ${(r.duration_ms / 1000).toFixed(1)} s. Nothing on the NAS was changed.</div>
      <div class="row" style="justify-content:flex-end;margin-top:12px"><button id="ic">Close</button></div>`;
  };

  const fail = e => toast('Could not do that: ' + (e && e.message || e), true);

  document.addEventListener('click', async e => {
    const b = e.target.closest('[data-icheck],[data-icancel],[data-idetail]'); if (!b) return;
    try {
      if (b.dataset.icheck) {
        const r = await call('start_verification', { job_id: +b.dataset.icheck });
        if (!r.started) toast('Another check is already running. Try again when it has finished.', true);
        render();
      } else if (b.dataset.icancel) {
        await call('cancel_verification'); toast('Stopping the check…'); render();
      } else {
        const v = (await call('list_verifications', { job_id: +b.dataset.idetail, limit: 1 }))[0]; if (!v) return;
        const d = $('#dlg'); d.innerHTML = detailHtml(v); d.showModal(); $('#ic', d).onclick = () => d.close();
      }
    } catch (err) { fail(err); }
  });
  document.addEventListener('change', async e => {
    const s = e.target.closest('[data-ischedule]'); if (!s || !SCHEDULES[s.value]) return;
    try { await call('set_verify_schedule', { job_id: +s.dataset.ischedule, schedule: SCHEDULES[s.value] }); toast(s.value === 'off' ? 'Automatic checks are off.' : 'Backer will check your backup ' + (s.value === 'weekly' ? 'every Sunday at 3 AM.' : 'on the 1st of each month at 3 AM.')); render(); }
    catch (err) { fail(err); }
  });
  // Live progress while a check runs; when it ends, redraw so the result shows.
  setInterval(async () => {
    const el = document.querySelector('[data-iprog]'); if (!el) return;
    try {
      const st = await call('verification_status');
      if (!st.running) return render();
      el.textContent = st.total ? `${fmtN(st.checked)} of ${fmtN(st.total)} files` : 'Starting…';
      const pct = st.total ? st.checked / st.total : 0; live.job = st.job_id; live.pct = pct;
      const ring = document.querySelector('[data-iring]'), t = document.querySelector('[data-ipct]');
      if (ring) ring.setAttribute('stroke-dashoffset', (C * (1 - pct)).toFixed(2));
      if (t) t.textContent = Math.round(pct * 100) + '%';
    } catch { /* the next tick tries again */ }
  }, 1000);

  return { card, cell, health, seal, stateOf, ago, detailHtml, summaryLine, choiceOf, SCHEDULES };
})();
