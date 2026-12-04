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
      return code.replace(idle, 'queueMicrotask(()=>this._innerWrite())}this._pendingData');
    },
  };
}
