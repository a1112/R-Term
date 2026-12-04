export type ShellTokenKind =
  | 'command'
  | 'word'
  | 'option'
  | 'operator'
  | 'string'
  | 'variable'
  | 'comment'
  | 'number'
  | 'whitespace';

export type ShellToken = {
  kind: ShellTokenKind;
  start: number;
  end: number;
};

const OPERATORS = ['&&', '||', '>>', '<<', ';;', '|&', '>&', '<&', ';', '|', '&', '>', '<', '(', ')'];
const COMMAND_SEPARATORS = new Set(['&&', '||', ';;', '|&', ';', '|', '&', '(', ')']);

function variableEnd(source: string, start: number): number | null {
  const next = source[start + 1];
  if (!next) {
    return null;
  }
  if (next === '{') {
    const close = source.indexOf('}', start + 2);
    return close === -1 ? source.length : close + 1;
  }
  if (/[a-zA-Z_]/.test(next)) {
    let end = start + 2;
    while (end < source.length && /[a-zA-Z0-9_]/.test(source[end])) {
      end += 1;
    }
    return end;
  }
  return /[0-9?$@*#!-]/.test(next) ? start + 2 : null;
}

function shellOperatorAt(source: string, index: number): string | undefined {
  return OPERATORS.find((operator) => source.startsWith(operator, index));
}

export function tokenizeShellCommand(source: string): ShellToken[] {
  const tokens: ShellToken[] = [];
  let index = 0;
  let wordStarted = false;
  let expectCommand = true;
  let expectRedirectTarget = false;

  function add(kind: ShellTokenKind, start: number, end: number): void {
    if (end > start) {
      tokens.push({ kind, start, end });
    }
  }

  function startWord(assignment = false): boolean {
    if (wordStarted) {
      return false;
    }
    wordStarted = true;
    if (expectRedirectTarget) {
      expectRedirectTarget = false;
      return false;
    }
    if (expectCommand && !assignment) {
      expectCommand = false;
      return true;
    }
    return false;
  }

  while (index < source.length) {
    const start = index;
    const character = source[index];
    if (/\s/.test(character)) {
      while (index < source.length && /\s/.test(source[index])) {
        index += 1;
      }
      add('whitespace', start, index);
      wordStarted = false;
      if (source.slice(start, index).includes('\n')) {
        expectCommand = true;
        expectRedirectTarget = false;
      }
      continue;
    }

    const operator = shellOperatorAt(source, index);
    if (operator) {
      index += operator.length;
      add('operator', start, index);
      wordStarted = false;
      if (COMMAND_SEPARATORS.has(operator)) {
        expectCommand = true;
        expectRedirectTarget = false;
      } else {
        expectRedirectTarget = true;
      }
      continue;
    }

    if (character === '#' && !wordStarted) {
      add('comment', start, source.length);
      break;
    }

    if (character === "'" || character === '"') {
      startWord();
      const quote = character;
      let chunkStart = index;
      index += 1;
      while (index < source.length) {
        if (quote === '"' && source[index] === '\\' && index + 1 < source.length) {
          index += 2;
          continue;
        }
        if (source[index] === quote) {
          index += 1;
          break;
        }
        if (quote === '"' && source[index] === '$') {
          const end = variableEnd(source, index);
          if (end !== null) {
            add('string', chunkStart, index);
            add('variable', index, end);
            index = end;
            chunkStart = index;
            continue;
          }
        }
        index += 1;
      }
      add('string', chunkStart, index);
      continue;
    }

    if (character === '$') {
      const end = variableEnd(source, index);
      if (end !== null) {
        startWord();
        add('variable', start, end);
        index = end;
        continue;
      }
    }

    while (index < source.length) {
      const current = source[index];
      if (current === '\\' && index + 1 < source.length) {
        index += 2;
      } else if (/\s/.test(current) || shellOperatorAt(source, index) || current === "'" || current === '"' || (current === '$' && variableEnd(source, index) !== null)) {
        break;
      } else {
        index += 1;
      }
    }
    const text = source.slice(start, index);
    const assignment = /^[a-zA-Z_][a-zA-Z0-9_]*=/.test(text);
    const ioNumber = /^\d+$/.test(text) && /[<>]/.test(source[index] ?? '');
    const isCommand = startWord(assignment || ioNumber);
    const kind = /^-\S+/.test(text) && !isCommand
      ? 'option'
      : /^\d+(?:\.\d+)?$/.test(text)
        ? 'number'
        : isCommand
          ? 'command'
          : 'word';
    add(kind, start, index);
  }

  return tokens;
}
