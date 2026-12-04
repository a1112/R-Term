import type { Terminal } from '@xterm/xterm';

// This observer is included only in benchmark builds. A marker follows a
// complete frame in the output stream, and its response is emitted after the
// next xterm render. The benchmark driver measures the round trip using one
// clock, including the transport back to the PTY.
export function installBenchmarkObserver(terminal: Terminal): void {
  const pending: string[] = [];
  let sampling: { start: number | undefined; renders: number[] } | undefined;
  terminal.parser.registerOscHandler(9999, (data) => {
    const animationRequest = /^rterm-raf;(\d{1,12});(\d{1,3})$/.exec(data);
    if (animationRequest) {
      const count = Number(animationRequest[2]);
      if (count < 2 || count > 600) {
        return false;
      }
      if (!sampling) {
        const measurement = { start: undefined as number | undefined, renders: [] as number[] };
        sampling = measurement;
        const samples: number[] = [];
        let previous: number | undefined;
        const sample = (timestamp: number): void => {
          if (measurement.start === undefined) {
            measurement.start = performance.now();
          }
          if (previous !== undefined) {
            samples.push(Math.round(Math.max(0, timestamp - previous) * 1000));
          }
          previous = timestamp;
          if (samples.length < count) {
            window.requestAnimationFrame(sample);
          } else {
            const start = measurement.start;
            const duration = Math.round((performance.now() - start) * 1000);
            const renderOffsets = measurement.renders.map((time) => Math.round((time - start) * 1000));
            sampling = undefined;
            terminal.input(`\x1b]9999;rterm-raf;${animationRequest[1]};${samples.join(',')}\x07`, false);
            terminal.input(`\x1b]9999;rterm-render;${animationRequest[1]};${duration};${renderOffsets.join(',') || '-'}\x07`, false);
          }
        };
        window.requestAnimationFrame(sample);
      }
      return true;
    }
    const marker = /^rterm-perf;(\d{1,12})$/.exec(data);
    if (!marker) {
      return false;
    }
    pending.push(marker[1]);
    return true;
  });
  terminal.onRender(() => {
    if (sampling?.start !== undefined) {
      sampling.renders.push(performance.now());
    }
    if (!pending.length) {
      return;
    }
    const responses = pending.splice(0).map((id) => `\x1b]9999;rterm-perf;${id}\x07`).join('');
    terminal.input(responses, false);
  });
}
