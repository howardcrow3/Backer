/* Turtlebox list: the logic behind every list and table in every app (docs/LIST.md).
 * Dependency-free ES module. No DOM. The Svelte component (svelte/TbList.svelte) and the
 * plain-DOM view (js/tb-list-dom.js) both draw from it, so sorting, search, selection,
 * keys and scrolling behave the same in CeeVee, Golden and Backer. */

/** Lists longer than this draw only the rows in view. */
export const VIRTUAL_THRESHOLD = 200;

/** Row heights in px for each density. Keep in step with css/list.css. */
export const ROW_HEIGHT = { compact: 30, comfortable: 38 };

/* ---------- Columns and values ---------- */

/** The raw value of a column for a row: `column.value(row)` or `row[column.id]`. */
export function columnValue(column, row) {
  return typeof column.value === 'function' ? column.value(row) : row?.[column.id];
}

/** What a cell shows as text: `column.format(value, row)`, else the value, else ''. */
export function cellText(column, row) {
  const v = columnValue(column, row);
  if (typeof column.format === 'function') return String(column.format(v, row) ?? '');
  if (v == null) return '';
  if (v instanceof Date) return v.toISOString().slice(0, 10);
  return String(v);
}

/** Text used to search a column. Defaults to the shown text. */
function searchText(column, row) {
  if (typeof column.search === 'function') return String(column.search(row) ?? '');
  return cellText(column, row);
}

const isBlank = (v) => v == null || v === '' || (typeof v === 'number' && Number.isNaN(v));
const collator = typeof Intl !== 'undefined' ? new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' }) : null;

/** Compares two cell values: numbers as numbers, dates as dates, text naturally ("a2" before "a10"). Blanks compare equal to each other. */
export function compareValues(a, b) {
  if (a instanceof Date) a = a.getTime();
  if (b instanceof Date) b = b.getTime();
  if (typeof a === 'boolean') a = a ? 1 : 0;
  if (typeof b === 'boolean') b = b ? 1 : 0;
  if (typeof a === 'number' && typeof b === 'number') return a - b;
  const sa = String(a), sb = String(b);
  return collator ? collator.compare(sa, sb) : sa < sb ? -1 : sa > sb ? 1 : 0;
}

/* ---------- Sort ---------- */

/** Sorts a copy of rows by `sort` ({ by: columnId, dir: 'asc' | 'desc' }) or returns them as they are when sort is empty.
 * Stable, and blanks always go last whichever way the sort runs. */
export function sortRows(rows, columns, sort) {
  if (!sort || !sort.by) return rows.slice();
  const col = columns.find((c) => c.id === sort.by);
  if (!col) return rows.slice();
  const sign = sort.dir === 'desc' ? -1 : 1;
  const cmp = typeof col.compare === 'function' ? col.compare : compareValues;
  return rows
    .map((row, i) => ({ row, i, v: columnValue(col, row) }))
    .sort((x, y) => {
      const bx = isBlank(x.v), by = isBlank(y.v);
      if (bx || by) return bx === by ? x.i - y.i : bx ? 1 : -1;
      return sign * cmp(x.v, y.v) || x.i - y.i;
    })
    .map((x) => x.row);
}

/** The sort after a header click: first direction, then the other, then back to the list's own order.
 * A column's first direction is `column.sortFirst`, or 'desc' for numbers and dates, else 'asc'. */
export function nextSort(sort, column) {
  const first = column.sortFirst ?? (column.align === 'right' || column.kind === 'number' || column.kind === 'date' ? 'desc' : 'asc');
  if (!sort || sort.by !== column.id) return { by: column.id, dir: first };
  if (sort.dir === first) return { by: column.id, dir: first === 'asc' ? 'desc' : 'asc' };
  return null;
}

/** The aria-sort value for a header. */
export function ariaSort(sort, column) {
  if (!sort || sort.by !== column.id) return 'none';
  return sort.dir === 'desc' ? 'descending' : 'ascending';
}

/* ---------- Search ---------- */

/** Splits a search into terms. "quoted words" stay together, -word leaves out rows that match,
 * and column:word looks only in that column (by id or label, any case). */
export function parseQuery(query) {
  const out = [];
  const re = /(-?)(?:([\p{L}\p{N}_]+):)?(?:"([^"]*)"|(\S+))/gu;
  for (const m of String(query ?? '').matchAll(re)) {
    const text = (m[3] ?? m[4] ?? '').toLowerCase();
    if (!text) continue;
    out.push({ text, exclude: m[1] === '-', field: m[2] ? m[2].toLowerCase() : null });
  }
  return out;
}

/** True when a row matches every term of a parsed search. */
export function matchRow(row, columns, terms) {
  if (terms.length === 0) return true;
  const searchable = columns.filter((c) => c.searchable !== false);
  for (const t of terms) {
    const cols = t.field
      ? columns.filter((c) => c.id.toLowerCase() === t.field || String(c.label ?? '').toLowerCase() === t.field)
      : searchable;
    // An unknown column: treat the whole thing as one word, so "re:invent" still finds "re:Invent".
    const pool = t.field && cols.length === 0 ? searchable : cols;
    const word = t.field && cols.length === 0 ? `${t.field}:${t.text}` : t.text;
    const hit = pool.some((c) => searchText(c, row).toLowerCase().includes(word));
    if (hit === t.exclude) return false;
  }
  return true;
}

/** The rows that match a search string. */
export function filterRows(rows, columns, query) {
  const terms = parseQuery(query);
  return terms.length === 0 ? rows.slice() : rows.filter((r) => matchRow(r, columns, terms));
}

/** Search, then sort. The one call a view needs. */
export function viewRows(rows, columns, { query = '', sort = null } = {}) {
  return sortRows(filterRows(rows, columns, query), columns, sort);
}

/* ---------- Selection (a Set of row keys) ---------- */

/** Adds or removes one key. */
export function toggleKey(selected, key, on = !selected.has(key)) {
  const next = new Set(selected);
  if (on) next.add(key); else next.delete(key);
  return next;
}

/** Selects every key between the anchor and key, in the order shown. Keeps what was already selected. */
export function selectRange(selected, keys, anchor, key) {
  const a = keys.indexOf(anchor), b = keys.indexOf(key);
  if (a < 0 || b < 0) return toggleKey(selected, key, true);
  const next = new Set(selected);
  for (let i = Math.min(a, b); i <= Math.max(a, b); i++) next.add(keys[i]);
  return next;
}

/** Selects or clears every shown key, leaving selected keys that are not shown alone. */
export function toggleAll(selected, keys, on) {
  const next = new Set(selected);
  for (const k of keys) if (on) next.add(k); else next.delete(k);
  return next;
}

/** 'none', 'some' or 'all' of the shown keys are selected. Drives the header checkbox. */
export function selectionState(selected, keys) {
  let n = 0;
  for (const k of keys) if (selected.has(k)) n++;
  return n === 0 ? 'none' : n === keys.length ? 'all' : 'some';
}

/** Drops keys whose rows are gone (deleted or reloaded). Returns the same Set when nothing changed. */
export function pruneSelection(selected, keys) {
  const live = new Set(keys);
  let changed = false;
  const next = new Set();
  for (const k of selected) if (live.has(k)) next.add(k); else changed = true;
  return changed ? next : selected;
}

/* ---------- Keyboard ---------- */

/** True when a key press belongs to a text box, menu or button inside the list, not to the list. */
export function isEditable(target) {
  if (!target || typeof target !== 'object') return false;
  const tag = String(target.tagName ?? '').toLowerCase();
  if (tag === 'textarea' || tag === 'select') return true;
  if (tag === 'input') return !['checkbox', 'radio', 'button', 'submit'].includes(String(target.type ?? '').toLowerCase());
  return target.isContentEditable === true;
}

/** Turns a key press into a list action, or null when the list should leave it alone.
 * Keys: ArrowDown/j next, ArrowUp/k previous, Home and End, PageDown and PageUp, Shift with any of
 * those extends the selection, Space or x selects, Enter opens, Cmd/Ctrl+A selects all shown,
 * Escape clears the selection (or closes the detail panel), F2 edits the first editable cell. */
export function keyAction(e, { selectable = true, editable = false } = {}) {
  if (!e || isEditable(e.target)) return null;
  const mod = e.metaKey || e.ctrlKey;
  if (e.altKey) return null;
  const extend = !!e.shiftKey && selectable;
  switch (e.key) {
    case 'ArrowDown': case 'j': return mod ? null : { type: 'move', to: 'next', extend };
    case 'ArrowUp': case 'k': return mod ? null : { type: 'move', to: 'prev', extend };
    case 'J': return { type: 'move', to: 'next', extend };
    case 'K': return { type: 'move', to: 'prev', extend };
    case 'Home': return { type: 'move', to: 'first', extend };
    case 'End': return { type: 'move', to: 'last', extend };
    case 'PageDown': return { type: 'move', to: 'pagedown', extend };
    case 'PageUp': return { type: 'move', to: 'pageup', extend };
    case ' ': case 'x': return selectable && !mod ? { type: 'toggle' } : null;
    case 'Enter': return mod ? null : { type: 'open' };
    case 'a': case 'A': return mod && selectable ? { type: 'all' } : null;
    case 'Escape': return { type: 'clear' };
    case 'F2': return editable ? { type: 'edit' } : null;
    default: return null;
  }
}

/** The row index after a move. -1 (nothing active yet) goes to the first row. */
export function moveIndex(index, count, to, page = 10) {
  if (count <= 0) return -1;
  if (index < 0 && to !== 'last') return 0;
  const step = { next: 1, prev: -1, pagedown: page, pageup: -page }[to];
  if (to === 'first') return 0;
  if (to === 'last') return count - 1;
  return Math.max(0, Math.min(count - 1, index + (step ?? 0)));
}

/* ---------- Virtual scrolling ---------- */

/** Which rows to draw for a scroll position: rows start..end-1, with spacer heights above and below. */
export function windowRange({ count, rowHeight, scrollTop = 0, viewport = 0, overscan = 8 }) {
  if (count <= 0 || rowHeight <= 0) return { start: 0, end: 0, top: 0, bottom: 0 };
  const first = Math.floor(Math.max(0, scrollTop) / rowHeight);
  const visible = Math.ceil(Math.max(viewport, rowHeight) / rowHeight) + 1;
  const start = Math.max(0, Math.min(count - 1, first - overscan));
  const end = Math.min(count, first + visible + overscan);
  return { start, end, top: start * rowHeight, bottom: (count - end) * rowHeight };
}

/** The scrollTop that brings row `index` into view, or null when it already is. `offset` is the header height. */
export function scrollToIndex({ index, rowHeight, scrollTop, viewport, offset = 0 }) {
  const top = index * rowHeight;
  const room = viewport - offset;
  if (top < scrollTop) return top;
  if (top + rowHeight > scrollTop + room) return top + rowHeight - room;
  return null;
}

/* ---------- States and words ---------- */

/** What the list body shows: 'loading' (first load), 'error', 'empty' (no rows at all),
 * 'nomatch' (rows, but the search or filters hide all of them) or 'ready'. */
export function listState({ loading = false, error = '', total = 0, shown = 0 }) {
  if (error) return 'error';
  if (loading && total === 0) return 'loading';
  if (total === 0) return 'empty';
  if (shown === 0) return 'nomatch';
  return 'ready';
}

/** The word for n things. `noun` is 'transaction' or { one: 'person', many: 'people' }. */
export function plural(n, noun = 'row') {
  const one = typeof noun === 'string' ? noun : noun.one;
  const many = typeof noun === 'string' ? `${noun}s` : noun.many;
  return `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`;
}

/** "340 transactions" or "12 of 340 transactions". */
export function countText(shown, total, noun = 'row') {
  return shown === total ? plural(total, noun) : `${shown.toLocaleString('en-US')} of ${plural(total, noun)}`;
}

/** "3 selected", with how many of them the search hides. */
export function selectedText(selected, shownKeys) {
  const shown = new Set(shownKeys);
  let hidden = 0;
  for (const k of selected) if (!shown.has(k)) hidden++;
  return hidden > 0 ? `${selected.size.toLocaleString('en-US')} selected (${hidden.toLocaleString('en-US')} hidden by the search)` : `${selected.size.toLocaleString('en-US')} selected`;
}
