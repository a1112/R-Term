import { Terminal } from '@xterm/xterm';
import { expect, test, vi } from 'vitest';
import { SearchRetry, TerminalSearch } from './terminal-search';

test('retries a miss once after output settles and cancels on a new search or close', () => {
  vi.useFakeTimers();
  try {
    const refresh = vi.fn();
    const retry = new SearchRetry(refresh);
    for (let i = 0; i < 100; i++) {
      retry.noteOutput();
      vi.advanceTimersByTime(10);
    }
    expect(vi.getTimerCount()).toBe(1);
    expect(refresh).not.toHaveBeenCalled();
    vi.advanceTimersByTime(120);
    expect(refresh).toHaveBeenCalledOnce();
    retry.noteOutput();
    retry.cancel();
    vi.runAllTimers();
    expect(refresh).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

async function bufferFor(text: string, cols = 32) {
  const terminal = new Terminal({ cols, rows: 3, allowProposedApi: true });
  await new Promise<void>((resolve) => terminal.write(text, resolve));
  return terminal;
}

test('indexes each row once for repeated queries, including misses and overlapping text', async () => {
  const terminal = await bufferFor('aaaaa\r\nnone\r\nAaAa');
  const buffer = terminal.buffer.active;
  const read = vi.spyOn(buffer, 'getLine');
  const search = new TerminalSearch(buffer, true);
  expect(search.find('absent')).toBe(0);
  expect(search.at(0)).toBeUndefined();
  expect(search.find('aa')).toBe(2);
  expect(search.at(1)).toEqual({ row: 0, column: 2, length: 2 });
  expect(search.find('Aa')).toBe(2);
  expect(search.at(0)).toEqual({ row: 2, column: 0, length: 2 });
  expect(search.at(1)).toEqual({ row: 2, column: 2, length: 2 });
  expect(search.at(2)).toBeUndefined();
  expect(search.at(-1)).toBeUndefined();
  expect(search.find('')).toBe(0);
  expect(read).toHaveBeenCalledTimes(3);
  terminal.dispose();
});

test('selects whole cells across wide, surrogate, combining and case-expanded characters', async () => {
  const terminal = await bufferFor('前🙂web-marker\r\ne\u0301界tail\r\nİxΣ');
  const search = new TerminalSearch(terminal.buffer.active, false);
  expect(search.find('WEB-MARKER')).toBe(1);
  expect(search.at(0)).toEqual({ row: 0, column: 3, length: 10 });
  expect(search.find('前🙂')).toBe(1);
  expect(search.at(0)).toEqual({ row: 0, column: 0, length: 3 });
  expect(search.find('\u0301界')).toBe(1);
  expect(search.at(0)).toEqual({ row: 1, column: 0, length: 3 });
  expect(search.find('x')).toBe(1);
  expect(search.at(0)).toEqual({ row: 2, column: 1, length: 1 });
  expect(search.find('Σ')).toBe(1);
  expect(search.at(0)).toEqual({ row: 2, column: 2, length: 1 });
  terminal.dispose();
});

test('visits only the requested viewport, with absolute indices and untrimmed cells', async () => {
  const terminal = await bufferFor('a\r\nb\r\nc\r\nd', 10);
  const search = new TerminalSearch(terminal.buffer.active, true);
  expect(search.find('  ')).toBe(16);
  expect(search.at(15)).toEqual({ row: 3, column: 7, length: 2 });
  const visit = vi.fn();
  search.visitRows(2, 3, visit);
  expect(visit.mock.calls).toEqual([1, 3, 5, 7].map((column, i) => [8 + i, { row: 2, column, length: 2 }]));
  expect(search.find('d ')).toBe(1);
  expect(search.at(0)).toEqual({ row: 3, column: 0, length: 2 });
  terminal.dispose();
});

test('matches the cell-by-cell reference across wrapped multilingual rows and empty margins', async () => {
  const text = ['ab中C🙂 DE', 'あア e\u0301Î', '界\u0301\u0300F', 'ΣaAΣ\u200d', 'a'.repeat(160), '   ', '🙂😀語！'].join('\r\n');
  const terminal = await bufferFor(text, 12);
  const buffer = terminal.buffer.active;
  for (const matchCase of [true, false]) {
    const search = new TerminalSearch(buffer, matchCase);
    const fold = (text: string) => matchCase ? text : text.toLocaleLowerCase();
    for (const query of ['a', 'aa', '🙂', '😀語', '中C', ' a', '  ', 'あア', 'e', '\u0301', '界', 'F', 'Σ', '！  ', ' no match']) {
      const expected = [];
      const needle = fold(query);
      for (let row = 0; row < buffer.length; row++) {
        const line = buffer.getLine(row)!;
        let haystack = '';
        const columns: number[] = [];
        for (let x = 0; x < line.length; x++) {
          const cell = line.getCell(x)!;
          const value = fold(cell.getChars() || (cell.getWidth() === 0 ? '' : ' '));
          haystack += value;
          for (let i = 0; i < value.length; i++) columns.push(x);
        }
        for (let start = 0; start < haystack.length;) {
          const index = haystack.indexOf(needle, start);
          if (index < 0) break;
          const column = columns[index];
          start = index + needle.length;
          const end = columns[start - 1];
          expected.push({ row, column, length: end - column + Math.max(1, line.getCell(end)!.getWidth()) });
        }
      }
      expect(search.find(query), query).toBe(expected.length);
      expect(expected.map((_, i) => search.at(i)), query).toEqual(expected);
    }
  }
  terminal.dispose();
});
