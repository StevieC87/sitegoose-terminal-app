// Menus, pop-over panels and dialogs, drawn in the page so they look the same on every system.

import { escapeHtml } from './text.js';

export function el(tag, props = {}, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v == null || v === false) continue;
    if (k === 'class') e.className = v;
    else if (k === 'html') e.innerHTML = v;
    else if (k === 'text') e.textContent = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (k === 'style' && typeof v === 'object') Object.assign(e.style, v);
    else e.setAttribute(k, v === true ? '' : v);
  }
  for (const k of kids.flat()) if (k != null && k !== false) e.append(k);
  return e;
}

let openMenu = null;

export function closeMenus() {
  if (openMenu) {
    openMenu.forEach((m) => m.remove());
    openMenu = null;
    document.removeEventListener('pointerdown', outside, true);
    document.removeEventListener('keydown', menuKey, true);
  }
}

function outside(e) {
  if (openMenu && !openMenu.some((m) => m.contains(e.target))) closeMenus();
}

function menuKey(e) {
  if (!openMenu) return;
  const top = openMenu[openMenu.length - 1];
  const items = [...top.querySelectorAll('.mi:not(.off)')];
  const i = items.indexOf(document.activeElement);
  if (e.key === 'Escape') {
    e.preventDefault();
    e.stopPropagation();
    if (openMenu.length > 1) {
      openMenu.pop().remove();
      openMenu[openMenu.length - 1].querySelector('.mi.sub-open')?.focus();
    } else closeMenus();
  } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    e.stopPropagation();
    const n = items.length;
    items[(i + (e.key === 'ArrowDown' ? 1 : n - 1) + (i < 0 && e.key === 'ArrowDown' ? 0 : 0)) % n]?.focus();
  } else if (e.key === 'Enter' || e.key === ' ') {
    if (i >= 0) {
      e.preventDefault();
      e.stopPropagation();
      items[i].click();
    }
  } else if (e.key === 'ArrowRight' && i >= 0 && items[i].classList.contains('has-sub')) {
    e.preventDefault();
    items[i].click();
  } else if (e.key === 'ArrowLeft' && openMenu.length > 1) {
    e.preventDefault();
    openMenu.pop().remove();
  }
}

function place(m, x, y, alignRight = false) {
  document.body.append(m);
  const r = m.getBoundingClientRect();
  const W = window.innerWidth;
  const H = window.innerHeight;
  let left = alignRight ? x - r.width : x;
  left = Math.max(4, Math.min(left, W - r.width - 4));
  const top = y + r.height > H - 4 ? Math.max(4, H - r.height - 4) : y;
  m.style.left = `${left}px`;
  m.style.top = `${top}px`;
}

/**
 * A menu at (x, y). Items: {label | html, action, disabled, check, radio, sub: [...], tip, row}
 * or 'sep'. `row` builds a custom element (favourite folders with tool buttons).
 */
export function menu(items, x, y, { level = 0 } = {}) {
  if (level === 0) closeMenus();
  else while (openMenu && openMenu.length > level) openMenu.pop().remove();
  const m = el('div', { class: 'menu', role: 'menu' });
  for (const it of items) {
    if (it === 'sep') {
      m.append(el('div', { class: 'msep' }));
      continue;
    }
    if (it.row) {
      m.append(it.row(() => closeMenus()));
      continue;
    }
    const mark = it.check !== undefined ? (it.check ? '✓' : '') : it.radio !== undefined ? (it.radio ? '●' : '') : null;
    const row = el('div', {
      class: `mi${it.disabled ? ' off' : ''}${it.sub ? ' has-sub' : ''}`,
      role: 'menuitem',
      tabindex: '-1',
      title: it.tip,
      'data-testid': it.testid,
    });
    if (mark !== null) row.append(el('span', { class: 'mark', text: mark }));
    row.append(el('span', { class: 'ml', ...(it.html ? { html: it.html } : { text: it.label }) }));
    if (it.keys) row.append(el('span', { class: 'mk', text: it.keys }));
    if (it.sub) row.append(el('span', { class: 'mk', text: '›' }));
    if (!it.disabled) {
      if (it.sub) {
        const openSub = () => {
          m.querySelectorAll('.sub-open').forEach((s) => s.classList.remove('sub-open'));
          row.classList.add('sub-open');
          const r = row.getBoundingClientRect();
          const sub = menu(it.sub, r.right - 2, r.top - 4, { level: level + 1 });
          if (sub.getBoundingClientRect().left < r.right - 10) sub.style.left = `${Math.max(4, r.left - sub.getBoundingClientRect().width + 2)}px`;
          sub.querySelector('.mi:not(.off)')?.focus();
        };
        row.addEventListener('click', openSub);
        row.addEventListener('pointerenter', () => setTimeout(() => row.matches(':hover') && !row.classList.contains('sub-open') && openSub(), 150));
      } else {
        row.addEventListener('click', () => {
          closeMenus();
          it.action?.();
        });
        row.addEventListener('pointerenter', () => {
          while (openMenu && openMenu.length > level + 1) openMenu.pop().remove();
          m.querySelectorAll('.sub-open').forEach((s) => s.classList.remove('sub-open'));
          row.focus();
        });
      }
    }
    m.append(row);
  }
  place(m, x, y);
  if (level === 0) {
    openMenu = [m];
    setTimeout(() => {
      document.addEventListener('pointerdown', outside, true);
      document.addEventListener('keydown', menuKey, true);
    });
  } else openMenu.push(m);
  return m;
}

/** A menu under a button. */
export function menuAt(btn, items) {
  const r = btn.getBoundingClientRect();
  return menu(items, r.left, r.bottom + 2);
}

/** A panel under a button that stays open while you use it (snippets). Returns it and a close(). */
export function popover(btn, build) {
  closeMenus();
  const p = el('div', { class: 'menu popover' });
  const close = () => closeMenus();
  build(p, close);
  const r = btn.getBoundingClientRect();
  place(p, r.left, r.bottom + 2);
  openMenu = [p];
  setTimeout(() => {
    document.addEventListener('pointerdown', outside, true);
    document.addEventListener('keydown', menuKey, true);
  });
  return { p, close, refill: () => { p.replaceChildren(); build(p, close); } };
}

/**
 * A modal dialog. Buttons: [{label, value, primary, danger}]. Enter picks the primary one, Esc
 * cancels (resolves null). `body` is an element or HTML. `onButton(value, dialog)` may return
 * false to keep it open (e.g. a field is empty).
 */
export function dialog({ title, body, buttons, wide = false, onButton }) {
  closeMenus();
  return new Promise((resolve) => {
    const back = el('div', { class: 'backdrop' });
    const box = el('div', { class: `dialog${wide ? ' wide' : ''}`, role: 'dialog', 'aria-modal': 'true' });
    if (title) box.append(el('h2', { text: title }));
    const content = el('div', { class: 'dbody' });
    if (typeof body === 'string') content.innerHTML = body;
    else if (body) content.append(body);
    box.append(content);
    const row = el('div', { class: 'dbuttons' });
    const done = (v) => {
      back.remove();
      document.removeEventListener('keydown', key, true);
      resolve(v);
    };
    const pick = async (v) => {
      if (onButton && (await onButton(v, box)) === false) return;
      done(v);
    };
    let primary = null;
    for (const b of buttons) {
      const btn = el('button', { class: `btn${b.primary ? ' primary' : ''}${b.danger ? ' danger' : ''}`, text: b.label, onclick: () => pick(b.value) });
      if (b.primary) primary = btn;
      row.append(btn);
    }
    box.append(row);
    back.append(box);
    document.body.append(back);
    const key = (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        done(null);
      } else if (e.key === 'Enter' && primary && !(e.target instanceof HTMLTextAreaElement)) {
        e.preventDefault();
        e.stopPropagation();
        primary.click();
      }
    };
    document.addEventListener('keydown', key, true);
    (box.querySelector('input, textarea') || primary)?.focus();
  });
}

/** "Close anyway?" style question; true if you said yes. Enter says yes, Esc says no. */
export async function confirm(title, detail, action) {
  const v = await dialog({ title, body: `<p>${escapeHtml(detail)}</p>`, buttons: [{ label: 'Cancel', value: false }, { label: action, value: true, primary: true, danger: true }] });
  return v === true;
}
