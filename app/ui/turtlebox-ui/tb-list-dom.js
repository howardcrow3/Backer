/* Turtlebox list, plain-DOM view (docs/LIST.md). For apps without a framework (Backer).
 * Same markup, classes, keys and states as svelte/TbList.svelte, drawn from js/tb-list.js.
 *
 *   const list = mountList(el, { rows, columns, label: 'Backup runs', noun: 'run', onopen });
 *   list.update({ rows: newRows });   // any option can change later
 *   list.destroy();
 *
 * Cells: column.render(td, row) draws a cell; otherwise its text. Snippet-like options take
 * a function that fills an element: tools(el), bulk(el, keys, clear), empty(el),
 * detail(el, row, close), actions(td, row). */

import {
  ROW_HEIGHT, VIRTUAL_THRESHOLD, ariaSort, cellText, columnValue, countText, keyAction, listState, moveIndex, nextSort,
  plural, pruneSelection, scrollToIndex, selectRange, sortRows, selectedText, selectionState, toggleAll, toggleKey, viewRows, windowRange,
} from './tb-list.js';

let uid = 0;

function h(tag, attrs = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null || v === false) continue;
    if (k === 'class') el.className = v;
    else if (k === 'text') el.textContent = v;
    else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'style') Object.assign(el.style, v);
    else el.setAttribute(k, v === true ? '' : String(v));
  }
  for (const c of kids) if (c != null && c !== false) el.append(c);
  return el;
}

const many = (n) => (typeof n === 'string' ? `${n}s` : n.many);
const DEFAULTS = {
  rows: [], columns: [], key: (r) => r.id, label: 'List', noun: 'row', sort: null, query: '', search: true, filter: null, match: null,
  selectable: false, selected: new Set(), open: null, onopen: null, onedit: null, onclearfilters: null, onretry: null,
  loading: false, error: '', emptyTitle: null, emptyBody: '', density: 'compact', virtual: 'auto', maxHeight: null,
  rowClass: null, rowLabel: null, detailTitle: null, tools: null, bulk: null, empty: null, detail: null, actions: null,
  onchange: null,
};

/** Draws a list into `root` and returns { update, destroy, state }. `onchange(state)` hears sort, query, selected and open. */
export function mountList(root, options) {
  const o = { ...DEFAULTS, ...options };
  const id = `tb-list-dom-${++uid}`;
  let active = null, anchor = null, scrollTop = 0;
  let shown = [], keys = [];

  const count = h('span', { class: 'tb-list-count', role: 'status', 'aria-live': 'polite' });
  const searchBox = h('input', { type: 'search', 'aria-controls': id });
  const clearSearch = h('button', { type: 'button', 'aria-label': 'Clear the search box', text: '×', onclick: () => set({ query: '' }) });
  const searchWrap = h('div', { class: 'tb-list-search' }, searchBox, clearSearch);
  const toolsEl = h('div', { class: 'tb-list-tools' });
  const bar = h('div', { class: 'tb-list-bar' }, toolsEl, searchWrap, count);
  const bulkEl = h('div', { class: 'tb-list-bulk', role: 'region' });
  const head = h('thead');
  const body = h('tbody');
  const table = h('table', { id, class: 'tb-list-table', role: 'grid' }, head, body);
  const scroller = h('div', { class: 'tb-list-scroll' }, table);
  const aside = h('aside', { class: 'tb-list-detail' });
  const split = h('div', { class: 'tb-list-split' }, scroller, aside);
  const wrap = h('div', { class: 'tb-list' }, bar, bulkEl, split);
  root.replaceChildren(wrap);

  searchBox.addEventListener('input', () => set({ query: searchBox.value }));
  searchBox.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && o.query) { set({ query: '' }); e.preventDefault(); }
    else if (e.key === 'ArrowDown' && keys.length) { e.preventDefault(); focusRow(Math.max(0, keys.indexOf(active))); }
  });
  scroller.addEventListener('scroll', () => { scrollTop = scroller.scrollTop; if (virtualOn()) drawBody(); });
  body.addEventListener('keydown', onKey);
  body.addEventListener('click', onClick);
  body.addEventListener('focusin', (e) => { const tr = e.target.closest?.('tr[data-key]'); if (tr) active = keyOf(tr); });

  const rowH = () => ROW_HEIGHT[o.density] ?? ROW_HEIGHT.compact;
  const cols = () => o.columns.filter((c) => !c.hidden);
  const virtualOn = () => o.virtual === true || (o.virtual === 'auto' && shown.length > VIRTUAL_THRESHOLD);
  const editable = () => !!o.onedit && cols().some((c) => c.edit);
  const openable = () => !!o.detail || !!o.onopen;
  const span = () => cols().length + (o.selectable ? 1 : 0) + (o.actions ? 1 : 0);
  const keyOf = (tr) => { const k = tr.dataset.key; return keys.find((x) => String(x) === k) ?? k; };
  const rowEl = (k) => [...body.querySelectorAll('tr[data-key]')].find((tr) => tr.dataset.key === String(k)) ?? null;
  const nameOf = (row) => (o.rowLabel ? o.rowLabel(row) : cellText(cols()[0], row));
  const changed = () => o.onchange?.({ sort: o.sort, query: o.query, selected: o.selected, open: o.open });

  function set(patch) {
    Object.assign(o, patch);
    if ('sort' in patch || 'query' in patch || 'selected' in patch || 'open' in patch) changed();
    draw();
  }

  function compute() {
    const filtered = o.filter ? o.rows.filter(o.filter) : o.rows;
    shown = o.match && o.query.trim()
      ? sortRows(filtered.filter((r) => o.match(r, o.query)), o.columns, o.sort)
      : viewRows(filtered, o.columns, { query: o.match ? '' : o.query, sort: o.sort });
    keys = shown.map(o.key);
    const all = o.rows.map(o.key);
    const kept = pruneSelection(o.selected, all);
    if (kept !== o.selected) o.selected = kept;
    if (o.open != null && !all.includes(o.open)) o.open = null;
    return filtered;
  }

  function draw() {
    const filtered = compute();
    const phase = listState({ loading: o.loading, error: o.error, total: o.rows.length, shown: shown.length });
    wrap.dataset.density = o.density;
    wrap.setAttribute('aria-busy', String(!!o.loading));

    // Toolbar
    bar.hidden = !o.tools && o.search === false;
    toolsEl.hidden = !o.tools;
    if (o.tools && !toolsEl.dataset.drawn) { o.tools(toolsEl); toolsEl.dataset.drawn = '1'; }
    searchWrap.hidden = o.search === false;
    searchBox.placeholder = typeof o.search === 'string' ? o.search : 'Search';
    searchBox.setAttribute('aria-label', `Search ${o.label}`);
    if (searchBox.value !== o.query) searchBox.value = o.query;
    clearSearch.hidden = !o.query;
    count.textContent = phase === 'loading' ? 'Loading…' : countText(shown.length, o.rows.length, o.noun);

    // Bulk bar
    bulkEl.hidden = !(o.selectable && o.selected.size > 0);
    bulkEl.setAttribute('aria-label', `Selected ${many(o.noun)}`);
    bulkEl.replaceChildren();
    if (!bulkEl.hidden) {
      bulkEl.append(h('b', { text: selectedText(o.selected, keys) }));
      const clear = () => { anchor = null; set({ selected: new Set() }); };
      if (o.bulk) { const slot = h('span', { style: { display: 'contents' } }); bulkEl.append(slot); o.bulk(slot, [...o.selected], clear); }
      bulkEl.append(h('button', { type: 'button', class: 'tb-list-clear', text: 'Clear selection', onclick: clear }));
    }

    // Table
    table.setAttribute('aria-label', o.label);
    table.setAttribute('aria-rowcount', String(shown.length + 1));
    table.toggleAttribute('aria-multiselectable', !!o.selectable);
    if (o.selectable) table.setAttribute('aria-multiselectable', 'true');
    if (!editable()) table.setAttribute('aria-readonly', 'true'); else table.removeAttribute('aria-readonly');
    table.dataset.openable = String(openable());
    const max = o.maxHeight ?? (virtualOn() ? 'calc(100vh - 220px)' : null);
    if (max) scroller.style.setProperty('--tb-list-max', max); else scroller.style.removeProperty('--tb-list-max');
    drawHead();
    drawBody(phase, filtered);
    drawDetail();
  }

  function drawHead() {
    const tr = h('tr', { 'aria-rowindex': 1 });
    if (o.selectable) {
      const st = selectionState(o.selected, keys);
      const box = h('input', { type: 'checkbox', 'aria-label': `Select all shown ${many(o.noun)}` });
      box.checked = st === 'all';
      box.indeterminate = st === 'some';
      box.disabled = keys.length === 0;
      if (box.disabled) box.title = `No ${many(o.noun)} to select`;
      box.addEventListener('change', () => set({ selected: toggleAll(o.selected, keys, box.checked) }));
      tr.append(h('th', { class: 'tb-list-pick', scope: 'col' }, box));
    }
    for (const c of cols()) {
      const th = h('th', { scope: 'col', class: c.align === 'right' ? 'tb-list-r' : c.align === 'center' ? 'tb-list-c' : null });
      if (c.width) th.style.width = c.width;
      if (c.sortable === false) th.textContent = c.label;
      else {
        th.setAttribute('aria-sort', ariaSort(o.sort, c));
        th.append(h('button', { type: 'button', class: 'tb-list-sort', text: c.label, onclick: () => set({ sort: nextSort(o.sort, c) }) }));
      }
      tr.append(th);
    }
    if (o.actions) tr.append(h('th', { class: 'tb-list-acts', scope: 'col' }, h('span', { class: 'tb-list-sr', text: 'Actions' })));
    head.replaceChildren(tr);
  }

  function message(phase, filtered) {
    const msg = h('div', { class: 'tb-list-msg', role: phase === 'error' ? 'alert' : null });
    const acts = h('div', { class: 'tb-list-msg-acts' });
    if (phase === 'error') {
      msg.append(h('b', { text: `Could not load ${many(o.noun)}` }), h('p', { text: o.error }));
      if (o.onretry) acts.append(h('button', { type: 'button', text: 'Try again', onclick: o.onretry }));
    } else if (phase === 'empty') {
      if (o.empty) o.empty(msg);
      else {
        msg.append(h('b', { text: o.emptyTitle ?? `No ${many(o.noun)} yet` }));
        if (o.emptyBody) msg.append(h('p', { text: o.emptyBody }));
      }
    } else {
      const filtersOn = !!o.filter && filtered.length < o.rows.length;
      const text = o.query && filtersOn ? `No ${many(o.noun)} match the search and filters.`
        : o.query ? `No ${many(o.noun)} match “${o.query}”.` : `The filters hide all ${plural(o.rows.length, o.noun)}.`;
      msg.append(h('b', { text: 'Nothing matches' }), h('p', { text }));
      if (o.query) acts.append(h('button', { type: 'button', text: 'Clear search', onclick: () => set({ query: '' }) }));
      if (filtersOn && o.onclearfilters) acts.append(h('button', { type: 'button', text: 'Clear filters', onclick: o.onclearfilters }));
    }
    if (acts.childElementCount) msg.append(acts);
    return h('tr', { class: 'tb-list-state', 'data-state': phase }, h('td', { colspan: span() }, msg));
  }

  function drawBody(phase, filtered) {
    phase ??= listState({ loading: o.loading, error: o.error, total: o.rows.length, shown: shown.length });
    const hadFocus = body.contains(document.activeElement) && document.activeElement?.matches?.('tr[data-key]');
    if (phase === 'loading') {
      body.replaceChildren(...Array.from({ length: 6 }, () => h('tr', { class: 'tb-list-skel', 'aria-hidden': 'true' }, ...Array.from({ length: span() }, () => h('td', {}, h('i'))))));
      return;
    }
    if (phase !== 'ready') { body.replaceChildren(message(phase, filtered ?? o.rows)); return; }
    const r = virtualOn()
      ? windowRange({ count: shown.length, rowHeight: rowH(), scrollTop: Math.max(0, scrollTop - 28), viewport: scroller.clientHeight })
      : { start: 0, end: shown.length, top: 0, bottom: 0 };
    const tabKey = keys.includes(active) ? active : keys[r.start];
    const out = [];
    if (r.top > 0) out.push(h('tr', { class: 'tb-list-spacer', 'aria-hidden': 'true' }, h('td', { colspan: span(), style: { height: `${r.top}px` } })));
    for (let i = r.start; i < r.end; i++) out.push(drawRow(shown[i], i, tabKey));
    if (r.bottom > 0) out.push(h('tr', { class: 'tb-list-spacer', 'aria-hidden': 'true' }, h('td', { colspan: span(), style: { height: `${r.bottom}px` } })));
    body.replaceChildren(...out);
    if (hadFocus && active != null) rowEl(active)?.focus({ preventScroll: true });
  }

  function drawRow(row, i, tabKey) {
    const k = o.key(row);
    const tr = h('tr', {
      class: ['tb-list-row', o.rowClass?.(row)].filter(Boolean).join(' '),
      'data-key': String(k), 'aria-rowindex': i + 2, tabindex: tabKey === k ? 0 : -1,
      'aria-selected': o.selectable ? String(o.selected.has(k)) : null,
      'data-active': String(active === k), 'data-open': String(o.open === k),
    });
    if (o.selectable) {
      const box = h('input', { type: 'checkbox', tabindex: -1, 'aria-label': `Select ${nameOf(row)}` });
      box.checked = o.selected.has(k);
      box.addEventListener('click', (e) => {
        const next = e.shiftKey && anchor != null ? selectRange(o.selected, keys, anchor, k) : toggleKey(o.selected, k);
        anchor = k; active = k;
        set({ selected: next });
      });
      tr.append(h('td', { class: 'tb-list-pick' }, box));
    }
    for (const c of cols()) {
      const plain = c.nowrap !== false && !c.edit && !c.render;
      const td = h('td', { class: [c.align === 'right' ? 'tb-list-r' : c.align === 'center' ? 'tb-list-c' : '', plain ? 'tb-list-nowrap' : ''].filter(Boolean).join(' ') || null });
      if (c.render) c.render(td, row);
      else if (c.edit && o.onedit) td.append(editor(c, row));
      else { td.textContent = cellText(c, row); if (plain) td.title = td.textContent; }
      tr.append(td);
    }
    if (o.actions) { const td = h('td', { class: 'tb-list-acts' }); o.actions(td, row); tr.append(td); }
    return tr;
  }

  function editor(c, row) {
    const val = () => { const v = columnValue(c, row); return v == null ? '' : String(v); };
    const label = `${c.label} for ${nameOf(row)}`;
    const opt = (x) => (typeof x === 'string' ? { value: x, label: x } : x);
    let el;
    if (c.edit.kind === 'select') {
      el = h('select', { class: 'tb-list-edit', 'aria-label': label }, ...(c.edit.options ?? []).map((x) => h('option', { value: opt(x).value, text: opt(x).label })));
    } else {
      el = h('input', { class: 'tb-list-edit', 'aria-label': label, placeholder: c.edit.placeholder ?? '' });
      if (c.edit.kind === 'combo') {
        const listId = `${id}-${c.id}`;
        el.setAttribute('list', listId);
        if (!document.getElementById(listId)) scroller.append(h('datalist', { id: listId }, ...(c.edit.options ?? []).map((x) => h('option', { value: opt(x).value, text: opt(x).label }))));
      }
    }
    el.value = val();
    el.addEventListener('change', () => { if (el.value !== val()) o.onedit(row, c, el.value); });
    el.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') { el.value = val(); e.preventDefault(); e.stopPropagation(); rowEl(o.key(row))?.focus(); }
      else if (e.key === 'Enter' && el.tagName === 'INPUT') { e.preventDefault(); e.stopPropagation(); el.blur(); rowEl(o.key(row))?.focus(); }
    });
    return el;
  }

  function drawDetail() {
    const row = o.open == null ? null : o.rows.find((r) => o.key(r) === o.open);
    const on = !!(o.detail && row);
    split.dataset.detail = String(on);
    aside.hidden = !on;
    aside.replaceChildren();
    if (!on) return;
    const title = o.detailTitle ? o.detailTitle(row) : '';
    aside.setAttribute('aria-label', title || 'Details');
    const close = () => set({ open: null });
    aside.append(h('div', { class: 'tb-list-detail-head' }, h('span', { text: title }), h('button', { type: 'button', class: 'tb-list-iconbtn', 'aria-label': 'Close details', text: '×', onclick: close })));
    const slot = h('div');
    aside.append(slot);
    o.detail(slot, row, close);
  }

  function openRow(row) {
    if (!openable()) return;
    o.onopen?.(row);
    set({ open: o.key(row) });
  }

  function onClick(e) {
    const tr = e.target.closest?.('tr[data-key]');
    if (!tr) return;
    const k = keyOf(tr);
    active = k;
    if (e.target.closest('input,button,select,textarea,a,label,summary,details,[data-no-open]')) return;
    if (o.selectable && e.shiftKey) { set({ selected: selectRange(o.selected, keys, anchor ?? k, k) }); return; }
    if (o.selectable && (e.metaKey || e.ctrlKey)) { anchor = k; set({ selected: toggleKey(o.selected, k) }); return; }
    const row = shown[keys.indexOf(k)];
    if (row) openRow(row);
  }

  function focusRow(index) {
    const k = keys[index];
    if (k == null) return;
    active = k;
    if (virtualOn()) {
      const to = scrollToIndex({ index, rowHeight: rowH(), scrollTop: scroller.scrollTop, viewport: scroller.clientHeight, offset: 28 });
      if (to != null) { scroller.scrollTop = to; scrollTop = to; }
    }
    drawBody();
    const el = rowEl(k);
    el?.focus({ preventScroll: virtualOn() });
    if (!virtualOn()) el?.scrollIntoView?.({ block: 'nearest' });
  }

  function onKey(e) {
    const a = keyAction(e, { selectable: o.selectable, editable: editable() });
    if (!a || keys.length === 0) return;
    const here = keys.indexOf(active);
    switch (a.type) {
      case 'move': {
        const page = Math.max(1, Math.floor((scroller.clientHeight || 300) / rowH()) - 1);
        const next = moveIndex(here, keys.length, a.to, page);
        if (a.extend) {
          if (anchor == null) anchor = keys[Math.max(0, here)];
          o.selected = selectRange(o.selected, keys, anchor, keys[next]);
          changed();
          active = keys[next];
          draw();
        } else anchor = keys[next];
        if (o.open != null && !a.extend && shown[next]) { active = keys[next]; openRow(shown[next]); }
        focusRow(next);
        break;
      }
      case 'toggle':
        if (here < 0) return;
        anchor = keys[here];
        set({ selected: toggleKey(o.selected, keys[here]) });
        rowEl(keys[here])?.focus();
        break;
      case 'open':
        if (here < 0 || !openable()) return;
        openRow(shown[here]);
        rowEl(keys[here])?.focus();
        break;
      case 'all':
        set({ selected: toggleAll(o.selected, keys, selectionState(o.selected, keys) !== 'all') });
        if (active != null) rowEl(active)?.focus();
        break;
      case 'clear':
        if (o.selected.size > 0) { anchor = null; set({ selected: new Set() }); }
        else if (o.open != null) set({ open: null });
        else return;
        if (active != null) rowEl(active)?.focus();
        break;
      case 'edit':
        if (here < 0) return;
        rowEl(keys[here])?.querySelector('.tb-list-edit')?.focus();
        break;
    }
    e.preventDefault();
  }

  draw();
  return {
    update(patch) {
      if ('tools' in patch) {
        delete toolsEl.dataset.drawn;
        toolsEl.replaceChildren();
      }
      Object.assign(o, patch);
      draw();
    },
    destroy() { root.replaceChildren(); },
    get state() { return { sort: o.sort, query: o.query, selected: o.selected, open: o.open, shown: shown.slice() }; },
  };
}
