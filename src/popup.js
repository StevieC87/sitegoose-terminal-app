// The corner pop-up: which tab needs you and why, with "Show tab" and, for a permission prompt,
// "Approve". It never takes focus from what you're typing in; it goes after 10 s unless the
// pointer is on it.

import './styles.css';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

const $ = (s) => document.querySelector(s);
let data = null;
let timer = null;

function hideSoon() {
  clearTimeout(timer);
  timer = setTimeout(() => !document.querySelector('.pop:hover') && invoke('popup_hide'), 10000);
}

function act(action) {
  clearTimeout(timer);
  if (data) invoke('popup_action', { action: { action, id: data.id, wait: data.wait } });
}

function show(d) {
  if (!d) return;
  data = d;
  $('.ptitle').textContent = data.title;
  $('.pbody').textContent = data.text;
  $('.papprove').hidden = !data.approve;
  $('.pop').className = `pop s-${data.status}`;
  hideSoon();
}

listen('popup-data', (e) => show(e.payload));
invoke('popup_current').then(show); // this page may have loaded after the first pop-up was sent
$('.pop').addEventListener('click', (e) => !e.target.closest('button') && act('show'));
$('.pop').addEventListener('pointerleave', hideSoon);
$('.pshow').addEventListener('click', () => act('show'));
$('.papprove').addEventListener('click', () => act('approve'));
$('.px').addEventListener('click', () => (clearTimeout(timer), invoke('popup_hide')));
