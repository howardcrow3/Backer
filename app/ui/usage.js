// Anonymous usage statistics: the Settings switch, the one-time notice, and counting which screens people open.
// What is sent, and why nothing in it identifies anyone, is in crates/backer-license/src/usage.rs.
const usageUi = (() => {
  let lastView = null;
  const invoke = (cmd, args) => T.core.invoke(cmd, args);
  const mark = (feature, signal = 'opened') => invoke('usage_mark', { feature, signal }).catch(() => {});

  // Counts a screen once each time the user moves to it, not on every 3-second refresh.
  function view(id) {
    if (!id || id === lastView) return;
    lastView = id;
    mark(id, 'opened');
  }

  const html = () => `<h2 id="s-usage">Anonymous usage statistics</h2><div class="card"><label><input type="checkbox" id="usageon"> Share anonymous usage statistics</label></div>
    <div class="sub">Once a day Backer sends which of its features were used, the app version, your system type and license type. Never your name, email, license key, files, folder names or anything that identifies this computer. It helps us improve the features people use and fix the ones they don't. <a href="#" data-usagewhat>What is sent</a></div>`;

  async function wire() {
    const cb = document.getElementById('usageon'); if (!cb) return;
    try { cb.checked = (await invoke('usage_status')).enabled; } catch { cb.disabled = true; }
    cb.onchange = async () => { try { cb.checked = await invoke('set_usage_enabled', { on: cb.checked }); } catch (e) { cb.checked = !cb.checked; toast(String((e && e.message) || e), true); } };
    const what = document.querySelector('[data-usagewhat]');
    if (what) what.onclick = e => { e.preventDefault(); invoke('open_link', { which: 'usage' }).catch(() => {}); };
  }

  // First run: one short notice with a way to turn it off right there.
  async function notice() {
    let st; try { st = await invoke('usage_status'); } catch { return; }
    if (st.notice_seen || document.getElementById('usagenote')) return;
    const el = document.createElement('div');
    el.id = 'usagenote'; el.className = 'card'; el.setAttribute('role', 'status');
    el.style.cssText = 'position:fixed;right:16px;bottom:16px;max-width:380px;z-index:50;box-shadow:0 4px 18px rgba(0,0,0,.18)';
    el.innerHTML = `<div>Backer shares anonymous usage statistics (which features are used, never your files or anything that identifies you) so we can improve it.</div>
      <div class="row" style="justify-content:flex-end;margin-top:8px"><button data-usageoff>Turn off</button><button class="pri" data-usageok>OK</button></div>`;
    document.body.appendChild(el);
    el.querySelector('[data-usageok]').onclick = () => { invoke('usage_notice_seen').catch(() => {}); el.remove(); };
    el.querySelector('[data-usageoff]').onclick = () => { invoke('set_usage_enabled', { on: false }).catch(() => {}); el.remove(); toast('Usage statistics are off. You can turn them on in Settings.'); };
  }

  return { mark, view, html, wire, notice };
})();
