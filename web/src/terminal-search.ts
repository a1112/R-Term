import type { IBuffer, IBufferCell, IBufferLine } from '@xterm/xterm';

export type SearchMatch = { row: number; column: number; length: number };

// A query can arrive before a command has printed its first result. Retry a
// miss once after the burst, without starting a timer for every parsed write.
export class SearchRetry {
  private timer?: ReturnType<typeof setTimeout>;
  private deadline = 0;

  constructor(private readonly refresh: () => void) {}

  noteOutput(): void {
    const delay = 120;
    this.deadline = performance.now() + delay;
    this.timer ??= setTimeout(this.check, delay);
  }

  cancel(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
  }

  private check = (): void => {
    const remaining = this.deadline - performance.now();
    if (remaining > 0) {
      this.timer = setTimeout(this.check, Math.ceil(remaining));
      return;
    }
    this.timer = undefined;
    this.refresh();
  };
}

// Keep one snapshot while Find is open. A cumulative count per row avoids
// allocating a match object for every space or letter in a large history.
export class TerminalSearch {
  private readonly lines: string[] = [];
  private readonly complex: Uint8Array;
  private readonly cell: IBufferCell;
  private readonly columns: number[] = [];
  private mappedRow = -1;
  private readonly counts: Uint32Array;
  private query = '';

  constructor(private readonly buffer: IBuffer, readonly matchCase: boolean) {
    const rows = buffer.length;
    this.counts = new Uint32Array(rows + 1);
    this.complex = new Uint8Array(rows);
    this.cell = buffer.getNullCell();
    for (let row = 0; row < rows; row++) {
      const line = buffer.getLine(row);
      if (!line) {
        this.lines.push('');
        continue;
      }
      // Include the empty margin so even searches for spaces are exact.
      const text = line.translateToString(false);
      const complex = text.length !== line.length || /[^\x20-\x7e]/.test(text);
      this.complex[row] = Number(complex);
      const folded = matchCase ? text : text.toLocaleLowerCase();
      // Folding by cell preserves context-sensitive cases such as Greek Σ.
      this.lines.push(complex && folded !== text ? this.foldCells(line) : folded);
    }
  }

  private cellText(line: IBufferLine, x: number): string {
    const cell = line.getCell(x, this.cell);
    if (!cell) return '';
    const text = cell.getChars() || (cell.getWidth() === 0 ? '' : ' ');
    return this.matchCase ? text : text.toLocaleLowerCase();
  }

  private foldCells(line: IBufferLine): string {
    let text = '';
    for (let x = 0; x < line.length; x++) text += this.cellText(line, x);
    return text;
  }

  get length(): number {
    return this.counts[this.lines.length];
  }

  find(input: string): number {
    const query = this.matchCase ? input : input.toLocaleLowerCase();
    if (this.query === query) return this.length;
    this.query = query;
    if (!query) {
      this.counts.fill(0);
      return 0;
    }
    let total = 0;
    for (let row = 0; row < this.lines.length; row++) {
      const line = this.lines[row];
      let index = line.indexOf(query);
      while (index >= 0) {
        total++;
        index = line.indexOf(query, index + query.length);
      }
      this.counts[row + 1] = total;
    }
    return total;
  }

  at(index: number): SearchMatch | undefined {
    if (index < 0 || index >= this.length) return;
    let low = 0;
    let high = this.lines.length;
    while (low < high) {
      const mid = (low + high) >>> 1;
      if (this.counts[mid + 1] <= index) low = mid + 1;
      else high = mid;
    }
    const line = this.lines[low];
    let offset = line.indexOf(this.query);
    for (let i = this.counts[low]; i < index; i++) {
      offset = line.indexOf(this.query, offset + this.query.length);
    }
    return this.match(low, offset);
  }

  visitRows(first: number, end: number, visit: (index: number, match: SearchMatch) => void): void {
    for (let row = Math.max(0, first); row < Math.min(this.lines.length, end); row++) {
      const line = this.lines[row];
      let offset = 0;
      for (let i = this.counts[row]; i < this.counts[row + 1]; i++) {
        offset = line.indexOf(this.query, offset);
        visit(i, this.match(row, offset));
        offset += this.query.length;
      }
    }
  }

  private match(row: number, offset: number): SearchMatch {
    if (!this.complex[row]) return { row, column: offset, length: this.query.length };
    // Only locate cells for a selected/visible row. Reuse one map even if
    // the entire history is CJK. The caller invalidates the index on writes.
    const columns = this.columns;
    if (this.mappedRow !== row) {
      columns.length = 0;
      const line = this.buffer.getLine(row);
      if (line) {
        for (let x = 0; x < line.length; x++) {
          const size = this.cellText(line, x).length;
          for (let i = 0; i < size; i++) columns.push(x);
        }
        columns.push(line.length);
      }
      this.mappedRow = row;
    }
    const column = columns[offset];
    let end = offset + this.query.length;
    if (end >= columns.length) return { row, column: offset, length: this.query.length };
    // A partial match in a combined glyph still selects the whole cell.
    while (end < columns.length - 1 && columns[end] === columns[end - 1]) end++;
    return { row, column, length: columns[end] - column };
  }
}
