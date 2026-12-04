import '@xterm/xterm/css/xterm.css';
import { Terminal } from '@xterm/xterm';
import { WebglAddon } from '@xterm/addon-webgl';
import { WebglAddon as UpstreamWebglAddon } from '../../node_modules/@xterm/addon-webgl/lib/addon-webgl.mjs';

const terminal = new Terminal({
  cols: 24,
  rows: 8,
  cursorBlink: false,
  fontFamily: 'monospace',
  fontSize: Number(new URLSearchParams(location.search).get('font') || 20),
  lineHeight: 1.22,
  theme: { background: '#000000', foreground: '#ffffff' },
});
terminal.open(document.querySelector('#terminal')!);
let renderer: WebglAddon | undefined;

Object.assign(window, {
  rendererFixture: {
    write(data: string): Promise<void> {
      return new Promise((resolve) => terminal.write(data, resolve));
    },
    useGpu(enabled: boolean, upstream = false): void {
      renderer?.dispose();
      renderer = undefined;
      if (enabled) {
        renderer = upstream ? new UpstreamWebglAddon() : new WebglAddon();
        terminal.loadAddon(renderer);
      }
    },
  },
});
