import { beforeEach, expect, it, vi } from 'vitest';
import { moveByDrag } from '../src/drag.js';

let bar, start, pressed;
beforeEach(() => {
  document.body.innerHTML = '<div id="bar"><img id="logo"><div class="tab"><span id="tab"></span></div><button id="b"><svg id="icon"></svg></button></div>';
  bar = document.getElementById('bar');
  start = vi.fn();
  pressed = vi.fn();
  document.getElementById('b').onclick = pressed;
  moveByDrag(bar, start);
});
const at = (id) => document.getElementById(id);
const fire = (el, type, x, buttons = 1, button = 0) => el.dispatchEvent(new MouseEvent(type, { clientX: x, clientY: 0, buttons, button, bubbles: true, cancelable: true }));
const drag = (id, to, button = 0) => {
  fire(at(id), 'pointerdown', 0, 1, button);
  fire(window, 'pointermove', to);
  fire(window, 'pointerup', to, 0);
  fire(at(id), 'click', to, 0);
};

it('moves the window by the logo, the icons and the empty space', () => {
  for (const id of ['logo', 'icon', 'bar']) drag(id, 30);
  expect(start).toHaveBeenCalledTimes(3);
  expect(pressed).not.toHaveBeenCalled();
});
it('still presses a button on a click, also right after a move', () => {
  drag('icon', 30);
  drag('icon', 2);
  expect(start).toHaveBeenCalledTimes(1);
  expect(pressed).toHaveBeenCalledTimes(1);
});
it('leaves tabs and the right button alone, and stops when the button was let go elsewhere', () => {
  drag('tab', 30);
  drag('icon', 30, 2);
  fire(at('logo'), 'pointerdown', 0);
  fire(window, 'pointermove', 30, 0);
  expect(start).not.toHaveBeenCalled();
});
