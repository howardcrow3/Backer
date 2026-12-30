// Settings, About: which Backer this is, which background agent it talks to, the license, and the links people need
// when something goes wrong. Used by renderSettings() in app.js: await aboutUi.load() then aboutUi.html(info).
// "Copy details" puts the same facts on the clipboard as plain text for a support email.
const aboutUi = (() => {
  let last = null;
  const date = s => s ? new Date(s * 1000).toLocaleDateString([], { year: 'numeric', month: 'long', day: 'numeric' }) : '';
  const dayDate = d => d ? date(d * 86400) : '';
  const build = i => [i.build && (i.build === 'dev' ? 'development build' : `build ${i.build}`), i.commit].filter(Boolean).join(', ');
  const ver = i => `${i.version}${build(i) ? ` (${build(i)})` : ''}`;
  const editionName = (app, win) => app.edition === 'store' ? 'Mac App Store edition' : win ? 'for Windows' : 'direct download for Mac';

  // Gathers everything About shows. Each part is optional: an agent from before 0.9.3 does not know `agent_info`.
  async function load(invoke, call) {
    const [app, agent, lic] = await Promise.all([
      invoke('app_info').catch(() => null),
      call('agent_info').catch(e => ({ error: String((e && e.message) || e) })),
      call('license_status').catch(() => null),
    ]);
    last = { app, agent, lic };
    return last;
  }

  // 'same', 'different', 'old' (does not report its version) or 'none' (not answering).
  function agentMatch(app, agent) {
    if (!agent || agent.error) return agent && /unknown method/i.test(agent.error) ? 'old' : 'none';
    if (!app) return 'same';
    if (agent.version !== app.version) return 'different';
    if (app.build !== 'dev' && agent.build !== 'dev' && agent.build !== app.build) return 'different';
    return 'same';
  }

  function agentLine({ app, agent }) {
    if (app && app.edition === 'store') return { text: 'Built into the app', ok: true };
    const m = agentMatch(app, agent);
    if (m === 'same') return { text: ver(agent), ok: true };
    if (m === 'old') return { text: 'Older than this app (it does not report its version). Quit Backer from the menu bar and open it again; if this stays, install Backer again.', ok: false };
    if (m === 'none') return { text: 'Not running. Quit Backer from the menu bar and open it again.', ok: false };
    return { text: `${ver(agent)}, which does not match this app. Quit Backer from the menu bar and open it again; if this stays, install Backer again.`, ok: false };
  }

  // Label and value pairs for the license, shared by the card and the copied text.
  function licenseRows(l) {
    if (!l) return [['License', 'Unknown (the background agent did not answer)']];
    if (l.store) return [['License', 'Purchased in the Mac App Store']];
    const left = n => `${n} day${n === 1 ? '' : 's'} left`;
    const rows = [['License', {
      licensed: `Licensed to ${l.email}`,
      grace: `Licensed to ${l.email}, not yet confirmed online (${left(l.days_left)} to confirm)`,
      trial: `Free trial, ${left(l.days_left)}${l.trial_ends ? `, ends ${date(l.trial_ends)}` : ''}`,
      expired: `Free trial ended${l.trial_ends ? ` ${date(l.trial_ends)}` : ''}`,
    }[l.state] || l.state]];
    if (l.key_hint) rows.push(['License key', l.key_hint + (l.issued_day ? `, issued ${dayDate(l.issued_day)}` : '')]);
    if (l.seats && (l.state === 'licensed' || l.state === 'grace')) rows.push(['Computers', `This key works on ${l.seats} computers${l.confirmed_until ? `. This one is confirmed until ${date(l.confirmed_until)} and renews by itself.` : '.'}`]);
    if (l.problem) rows.push(['Key problem', l.problem]);
    return rows;
  }

  function rows(info, win) {
    const { app, agent, lic } = info;
    const a = agentLine(info);
    const ok = agent && !agent.error;
    return [
      ['Backer', app ? `${ver(app)}, ${editionName(app, win)}` : 'Unknown'],
      ['Background agent', a.text, !a.ok],
      ...licenseRows(lic),
      ['System', ok ? `${agent.os}${agent.arch ? ` (${agent.arch})` : ''}` : app ? app.arch : 'Unknown'],
      ['Data folder', ok ? agent.data_dir : 'Unknown'],
    ];
  }

  function html(info, win) {
    const r = rows(info, win).map(([k, v, bad]) => `<tr><th scope="row">${esc(k)}</th><td${k === 'Data folder' ? ' class="mono"' : ''}>${bad ? '<span class="pill warn">Check</span> ' : ''}${esc(v)}${k === 'Data folder' && info.agent && !info.agent.error ? ' <button data-datafolder>Show</button>' : ''}</td></tr>`).join('');
    const store = info.app && info.app.edition === 'store';
    const links = [['notes', 'Release notes'], ['website', 'Backer website'], ['support', 'Contact support'], ['privacy', 'Privacy policy'], ...(store ? [] : [['account', 'Your account']])];
    return `<h2 id="s-about">About</h2>
      <table class="about"><tbody>${r}</tbody></table>
      <div class="row">${links.map(([id, label]) => `<button data-link="${id}">${label}</button>`).join('')}<button data-copyabout>Copy details</button></div>
      <div class="sub">${store ? 'Updates come through the Mac App Store. ' : ''}© ${new Date().getFullYear()} High Turtle LLC. All rights reserved.</div>`;
  }

  // Plain text for a support email. Shows only the start and end of the license key.
  const text = (info, win) => rows(info, win).map(([k, v]) => `${k}: ${v}`).join('\n');

  document.addEventListener('click', async e => {
    const t = e.target.closest('[data-link],[data-datafolder],[data-copyabout]'); if (!t) return;
    try {
      if (t.dataset.link) await T.core.invoke('open_link', { which: t.dataset.link });
      else if (t.hasAttribute('data-datafolder')) await T.core.invoke('open_data_folder');
      else if (last) {
        try { await navigator.clipboard.writeText(text(last, isWin)); toast('Copied. Paste it into your email to support.'); }
        catch { toast('Copying did not work. Select the details and copy them.', true); }
      }
    } catch (err) { toast(String((err && err.message) || err), true); }
  });

  return { load, html, text, rows, agentMatch };
})();
