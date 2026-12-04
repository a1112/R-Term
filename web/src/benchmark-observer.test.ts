import type { Terminal } from '@xterm/xterm';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { installBenchmarkObserver } from './benchmark-observer';

describe('benchmark render observer', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });
  test('acknowledges parsed frame markers only after a render', () => {
    let handleMarker: ((data: string) => boolean) | undefined;
    let handleRender: (() => void) | undefined;
    const input = vi.fn();
    const terminal = {
      parser: {
        registerOscHandler: (code: number, callback: (data: string) => boolean) => {
          expect(code).toBe(9999);
          handleMarker = callback;
        },
      },
      onRender: (callback: () => void) => { handleRender = callback; },
      input,
    } as unknown as Terminal;

    installBenchmarkObserver(terminal);
    expect(handleMarker?.('other;12')).toBe(false);
    expect(handleMarker?.('rterm-perf;bad')).toBe(false);
    expect(handleMarker?.('rterm-perf;12')).toBe(true);
    expect(handleMarker?.('rterm-perf;13')).toBe(true);
    expect(input).not.toHaveBeenCalled();

    handleRender?.();
    expect(input).toHaveBeenCalledOnce();
    expect(input).toHaveBeenCalledWith('\x1b]9999;rterm-perf;12\x07\x1b]9999;rterm-perf;13\x07', false);
    handleRender?.();
    expect(input).toHaveBeenCalledOnce();
  });

  test('reports bounded animation-frame intervals using the browser frame timestamps', () => {
    let handleMarker: ((data: string) => boolean) | undefined;
    let handleRender: (() => void) | undefined;
    const callbacks: FrameRequestCallback[] = [];
    const input = vi.fn();
    const now = vi.spyOn(performance, 'now');
    vi.stubGlobal('window', {
      requestAnimationFrame: (callback: FrameRequestCallback) => { callbacks.push(callback); return callbacks.length; },
    });
    const terminal = {
      parser: { registerOscHandler: (_code: number, callback: (data: string) => boolean) => { handleMarker = callback; } },
      onRender: (callback: () => void) => { handleRender = callback; },
      input,
    } as unknown as Terminal;
    installBenchmarkObserver(terminal);

    expect(handleMarker?.('rterm-raf;1;1')).toBe(false);
    expect(handleMarker?.('rterm-raf;1;601')).toBe(false);
    expect(handleMarker?.('rterm-raf;42;2')).toBe(true);
    expect(handleMarker?.('rterm-raf;43;2')).toBe(true);
    expect(callbacks).toHaveLength(1);
    now.mockReturnValue(100);
    callbacks.shift()?.(100);
    now.mockReturnValue(101);
    handleRender?.();
    callbacks.shift()?.(108.333);
    now.mockReturnValue(109);
    handleRender?.();
    expect(input).not.toHaveBeenCalled();
    now.mockReturnValue(125);
    callbacks.shift()?.(125);
    expect(input).toHaveBeenNthCalledWith(1, '\x1b]9999;rterm-raf;42;8333,16667\x07', false);
    expect(input).toHaveBeenNthCalledWith(2, '\x1b]9999;rterm-render;42;25000;1000,9000\x07', false);
    expect(handleMarker?.('rterm-raf;43;2')).toBe(true);
    expect(callbacks).toHaveLength(1);
  });
});
