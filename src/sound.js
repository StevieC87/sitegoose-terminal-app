// The pop-up sounds, made in the page (no sound files, nothing to install): a soft two-note
// "message" for needs you, a rising three-note "complete" for done, a low "warning" for
// stopped and stuck.

let ctx = null;

const TUNES = {
  message: [[660, 0], [880, 0.12]],
  complete: [[523, 0], [659, 0.1], [784, 0.2]],
  warning: [[330, 0], [262, 0.18]],
};

export function play(kind) {
  try {
    ctx ||= new AudioContext();
    if (ctx.state === 'suspended') ctx.resume();
    const t0 = ctx.currentTime + 0.02;
    for (const [freq, at] of TUNES[kind] || TUNES.message) {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = kind === 'warning' ? 'triangle' : 'sine';
      osc.frequency.value = freq;
      gain.gain.setValueAtTime(0.0001, t0 + at);
      gain.gain.exponentialRampToValueAtTime(0.18, t0 + at + 0.015);
      gain.gain.exponentialRampToValueAtTime(0.0001, t0 + at + 0.35);
      osc.connect(gain).connect(ctx.destination);
      osc.start(t0 + at);
      osc.stop(t0 + at + 0.4);
    }
  } catch {
    // no audio device: the pop-up still shows
  }
}
