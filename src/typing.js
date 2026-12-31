// Typing that the system handles itself (keyCode 229: autocorrect, input methods, some accents).
//
// xterm keeps what you type in a hidden text box and, for such a key, sends the difference between
// the box before and after it. When macOS had also changed an earlier word there was no simple
// difference, and it sent the whole box: everything typed since Enter came out again. Here such a
// key sends just what it adds, and the box is emptied between keys, so there is nothing to repeat.
// Composing (é, Chinese, Japanese…) stays with xterm.

const DEL = '\x7f';

/** The symbol Option types on many Mac keyboards ({ [ | \\ @ on a German one), or null. Option with
 * anything else stays Alt, for the shortcuts of shells and Claude Code. */
export function optionSymbol(e) {
  return e.altKey && !e.ctrlKey && !e.metaKey && /^[!-/:-@[-`{-~]$/.test(e.key) ? e.key : null;
}

export function freshTextBox(term, mac = false) {
  const box = term.textarea;
  let composing = false;
  let finishing = false; // composed text is about to be read from the box by xterm
  let systemKey = false; // a key the system handles is down

  box.addEventListener('compositionstart', () => (composing = true));
  box.addEventListener('compositionend', () => {
    composing = false;
    finishing = true;
    setTimeout(() => (finishing = false)); // xterm's own timer was set before this one
  });

  // false: xterm leaves the key alone
  term.attachCustomKeyEventHandler((e) => {
    if (e.type === 'keyup') systemKey = false;
    if (e.type !== 'keydown') return true;
    systemKey = false;
    if (composing || finishing) return true;
    box.value = '';
    const symbol = mac && optionSymbol(e);
    if (symbol) {
      e.preventDefault();
      term.input(symbol);
      return false;
    }
    if (e.keyCode !== 229) return true;
    if (e.key === 'Backspace') {
      e.preventDefault(); // the box is empty, so it would report nothing
      term.input(DEL);
    } else systemKey = true;
    return false;
  });

  // with no key down (emoji picker, dictation) xterm sends it
  box.addEventListener('input', (e) => {
    if (!systemKey || composing || finishing || e.isComposing) return;
    if (e.inputType === 'insertText' && e.data) term.input(e.data);
    else if (e.inputType === 'insertLineBreak' || e.inputType === 'insertParagraph') term.input('\r');
    // insertReplacementText is a correction of text the program already has: left out
  });
}
