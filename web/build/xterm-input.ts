import type { Plugin } from 'vite';

// xterm 6.0.0's WriteBuffer schedules two distinct timers. Start an idle
// parser at the end of the incoming message task; retain the macrotask yield
// for backlogs, promise continuations, and the immediate keyboard-echo path.
export function xtermInput(): Plugin {
  return {
    name: 'rterm-xterm-input',
    enforce: 'pre',
    transform(code, id) {
      if (!id.endsWith('/@xterm/xterm/lib/xterm.mjs')) return;
      const idle = 'setTimeout(()=>this._innerWrite())}this._pendingData';
      const start = code.indexOf(idle);
      if (start < 0 || code.lastIndexOf(idle) !== start) {
        throw new Error('Review the xterm WriteBuffer change against the installed version');
      }
      // The desktop server emits a fresh style nonce per document. Apply it
      // before attaching xterm's styles. Use CSSOM for its trusted cell rules.
      const style = /(?:\w+\.mainDocument|this\._document)\.createElement\("style"\)/g;
      const cell = 't.setAttribute("style",`${t.getAttribute("style")||""}${e};`)';
      if (code.match(style)?.length !== 3 || !code.includes(cell)) {
        throw new Error('Review the xterm styles against the installed version');
      }
      const nonce = 'document.querySelector(\'meta[name="rterm-style"]\')?.nonce';
      // WebGL rounds down to device pixels. Use the same cell width for the
      // Windows DOM fallback so changing renderer does not resize the PTY.
      const width = 'this._charSizeService.width*e';
      if (code.indexOf(width) < 0 || code.indexOf(width) !== code.lastIndexOf(width)) {
        throw new Error('Review the xterm DOM cell width against the installed version');
      }
      return code
        .replace(width, '(this._document.documentElement.hasAttribute("data-windows-frame")?Math.floor(' + width + '):' + width + ')')
        .replace(idle, 'queueMicrotask(()=>this._innerWrite())}this._pendingData')
        .replace(style, (create) => 'Object.assign(' + create + ',{nonce:' + nonce + '||""})')
        .replace(cell, 't.style.cssText+=e+";"');
    },
  };
}
