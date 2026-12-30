// Weekly backup health report (issue 64): once a week Backer posts "All 4 jobs protected. 182,410 files. Last checked
// Sunday. Nothing skipped." This draws the same report as a card on the Jobs page and the on/off switch in Settings.
// Used by app.js: healthReportUi.card() and settingsHtml(); wires its own switch.
const healthReportUi = (() => {
  const WEEK = 7 * 86400;
  // The last weekly report while it is fresh (8 days), otherwise the report as things stand now.
  const card = (h, now = Date.now() / 1000) => {
    if (!h || !h.now || !h.now.jobs_total) return '';
    const weekly = h.last && now - h.last.at < WEEK + 86400 ? h.last : null;
    const r = weekly || h.now;
    const good = r.jobs_total > 0 && r.jobs_protected === r.jobs_total;
    const when = weekly ? `Weekly report · ${esc(fmtTime(weekly.at))}` : 'Backup report · right now';
    const att = r.attention.length ? `<ul class="hr-att">${r.attention.map(a => `<li>${esc(a)}</li>`).join('')}</ul>` : '';
    return `<section class="card hreport ${good ? 'ok' : 'wn'}" aria-label="Backup report">
      <div class="lbl">${when}</div><div class="hr-head">${esc(r.headline)}</div>${att}
      ${h.enabled ? '' : '<div class="note">The weekly notification is off. Turn it on in Settings.</div>'}</section>`;
  };

  const settingsHtml = h => h ? `<h2 id="s-report">Weekly report</h2><div class="card"><label><input type="checkbox" data-hreport ${h.enabled ? 'checked' : ''}> Send me a weekly backup report</label>
      <div class="sub" style="margin-top:6px">Every Sunday at 10 AM: whether every job is protected, how many files are backed up, when they were last checked, and anything skipped. Problems are still reported straight away.${h.now && h.now.jobs_total ? ` Right now: ${esc(h.now.headline)}` : ''}</div></div>` : '';

  document.addEventListener('change', async e => {
    const cb = e.target.closest('[data-hreport]'); if (!cb) return;
    try { await call('set_health_report', { enabled: cb.checked }); toast(cb.checked ? 'Backer will send a report every Sunday.' : 'The weekly report is off.'); }
    catch (err) { cb.checked = !cb.checked; toast('Could not do that: ' + (err && err.message || err), true); }
  });

  return { card, settingsHtml };
})();
