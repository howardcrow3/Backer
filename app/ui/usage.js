// Anonymous usage statistics: the Settings section, the first-run accept-the-terms step, and counting which screens people open.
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

  // Settings: what is shared. There is no off switch: the statistics are anonymous and Backer needs them to run and improve.
  const html = () => `<h2 id="s-usage">Anonymous usage statistics</h2>
    <div class="sub">Once a day Backer sends which of its features were used, the app version, your system type and license type. Never your name, email, license key, files, folder names or anything that identifies you or this computer. We use it to keep Backer working well and to improve the features people use. <a href="#" data-usagewhat>What is sent</a></div>`;

  function wire() {
    const what = document.querySelector('[data-usagewhat]');
    if (what) what.onclick = e => { e.preventDefault(); invoke('open_link', { which: 'usage' }).catch(() => {}); };
  }

  // First run: accept the terms (which include these statistics) before using Backer. Nothing is sent until then.
  async function notice() {
    let st; try { st = await invoke('usage_status'); } catch { return; }
    if (st.notice_seen || document.getElementById('usagenote')) return;
    const el = document.createElement('div');
    el.id = 'usagenote';
    el.style.cssText = 'position:fixed;inset:0;z-index:100;background:rgba(0,0,0,.35);display:grid;place-items:center';
    el.innerHTML = `<div class="card" role="dialog" aria-modal="true" aria-labelledby="usagetitle" style="max-width:520px;padding:20px 24px">
      <h2 id="usagetitle" style="margin-top:0">Before you start</h2>
      <p>By using Backer you agree to the Turtlebox terms of use.</p>
      <p>Once a day Backer sends anonymous usage statistics: which features were used, the app version, your system type and license type. Never your name, email, license key, files, folder names or anything that identifies you or this computer. They help us keep Backer working well and improve it, and they are part of how Backer works.</p>
      <div class="row" style="justify-content:flex-end;gap:8px;flex-wrap:wrap"><button data-usageterms>Read the terms</button><button data-usagewhat2>Privacy notice</button><button class="pri" data-usageok>Accept and continue</button></div></div>`;
    document.body.appendChild(el);
    el.querySelector('[data-usageterms]').onclick = () => invoke('open_link', { which: 'terms' }).catch(() => {});
    el.querySelector('[data-usagewhat2]').onclick = () => invoke('open_link', { which: 'usage' }).catch(() => {});
    const ok = el.querySelector('[data-usageok]');
    ok.onclick = () => { invoke('usage_notice_seen').catch(() => {}); el.remove(); };
    ok.focus();
  }

  return { mark, view, html, wire, notice };
})();
