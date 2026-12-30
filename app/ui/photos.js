// Photos libraries whose full-size originals are only in iCloud (iCloud Photos set to Optimize Mac Storage).
// The agent counts them (check_photos, and a warning in each run's report); this file words what the person sees:
// a banner in the new-job wizard and on the job page, and the advice under the warning in a run's "Needs attention".
const photosUi = (() => {
  // Must match backer_engine::photos::WARNING_MARK, which every run warning contains.
  const MARK = 'only in iCloud';
  const HOW = 'To back up the full-size photos, open Photos, choose Photos > Settings, click iCloud, and select “Download Originals to this Mac”. Make sure the Mac has room for them. Once they have downloaded, the next backup copies them.';
  const isWarning = cause => String(cause || '').includes(MARK);
  const libName = p => String(p || '').split(/[\\/]/).filter(Boolean).pop() || 'Photos library';
  const originals = n => `${fmtN(n)} original${n === 1 ? ' is' : 's are'}`;

  // Libraries with at least one original only in iCloud, from check_photos.
  const affected = list => (list || []).filter(c => c.icloud_only > 0);

  // Banner for the wizard and the job page; empty when nothing is affected.
  const banner = list => affected(list).map(c => `<div class="banner" data-photos-warning><span><b>Photos is set to Optimize Mac Storage.</b> ${originals(c.icloud_only)} only in iCloud and won’t be backed up from <span class="mono">${esc(libName(c.library))}</span>. ${esc(HOW)}</span></div>`).join('');

  // Title and advice for the warning group in a run's report.
  const issue = g => ({ title: esc(g.cause.replace(/^Photos is set to Optimize Mac Storage: /, '')) + (g.sample[0] ? ` · <span class="mono">${esc(libName(g.sample[0]))}</span>` : ''), hint: `Photos is set to Optimize Mac Storage, so this Mac keeps smaller versions and the originals stay in iCloud. The smaller versions were backed up. ${HOW}` });

  // The job page redraws every few seconds, so the check runs at most every ten minutes per job.
  const cache = new Map();
  const TTL = 10 * 60 * 1000;
  const forJob = (id, redraw) => {
    const c = cache.get(id), now = Date.now();
    if (!c || (now - c.at > TTL && !c.loading)) {
      cache.set(id, { at: now, list: c ? c.list : [], loading: true });
      call('check_photos', { job_id: id }).then(list => { cache.set(id, { at: Date.now(), list, loading: false }); if (affected(list).length) redraw(); })
        .catch(() => cache.set(id, { at: Date.now(), list: [], loading: false }));
    }
    return banner((cache.get(id) || {}).list);
  };

  return { MARK, HOW, isWarning, affected, banner, issue, forJob };
})();
