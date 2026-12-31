// Moving the window by its title bar: drag the logo, a button or the empty space. A button still
// works on a plain click. Tabs have their own drag (main.js tabPointerDown).

const FAR = 5; // px; less is a click with an unsteady hand

export function moveByDrag(bar, startMoving) {
  let moved = false;
  bar.addEventListener('pointerdown', (e) => {
    moved = false;
    if (e.button !== 0 || e.target.closest('.tab, input')) return;
    const move = (ev) => {
      if (!(ev.buttons & 1)) return stop();
      if (Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) < FAR) return;
      stop();
      moved = true;
      startMoving();
    };
    const stop = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', stop);
      window.removeEventListener('pointercancel', stop);
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', stop);
    window.addEventListener('pointercancel', stop);
  });
  // letting go over the button you dragged by must not press it
  bar.addEventListener('click', (e) => {
    if (!moved) return;
    moved = false;
    e.preventDefault();
    e.stopPropagation();
  }, true);
}
