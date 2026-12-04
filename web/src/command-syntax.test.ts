import { describe, expect, test } from 'vitest';

import { suggestShellCommands } from './command-composer';
import { tokenizeShellCommand } from './command-syntax';

function pieces(source: string): Array<[string, string]> {
  return tokenizeShellCommand(source).map((token) => [
    token.kind,
    source.slice(token.start, token.end),
  ]);
}

describe('shell command highlighting', () => {
  test('recognizes commands, operators, quotes, variables, options, numbers and comments', () => {
    const source = 'echo "Hi $USER" | grep -n 42 # note';
    expect(pieces(source)).toEqual([
      ['command', 'echo'],
      ['whitespace', ' '],
      ['string', '"Hi '],
      ['variable', '$USER'],
      ['string', '"'],
      ['whitespace', ' '],
      ['operator', '|'],
      ['whitespace', ' '],
      ['command', 'grep'],
      ['whitespace', ' '],
      ['option', '-n'],
      ['whitespace', ' '],
      ['number', '42'],
      ['whitespace', ' '],
      ['comment', '# note'],
    ]);
  });

  test('keeps assignments, redirections, escaped spaces and quoted literals intact', () => {
    expect(pieces('NAME="a $HOME" 2>out git status && echo foo\\ bar#literal')).toEqual([
      ['word', 'NAME='],
      ['string', '"a '],
      ['variable', '$HOME'],
      ['string', '"'],
      ['whitespace', ' '],
      ['number', '2'],
      ['operator', '>'],
      ['word', 'out'],
      ['whitespace', ' '],
      ['command', 'git'],
      ['whitespace', ' '],
      ['word', 'status'],
      ['whitespace', ' '],
      ['operator', '&&'],
      ['whitespace', ' '],
      ['command', 'echo'],
      ['whitespace', ' '],
      ['word', 'foo\\ bar#literal'],
    ]);
    expect(pieces("echo '$HOME'\nprintf 2")).toEqual([
      ['command', 'echo'], ['whitespace', ' '], ['string', "'$HOME'"],
      ['whitespace', '\n'], ['command', 'printf'], ['whitespace', ' '], ['number', '2'],
    ]);
  });

  test('covers every UTF-16 position for partial input and Unicode', () => {
    for (const source of ['', 'echo 前🙂"$HOME', 'git status && ', '$', 'echo \\', '  # 注释']) {
      const tokens = tokenizeShellCommand(source);
      let next = 0;
      for (const token of tokens) {
        expect(token.start).toBe(next);
        expect(token.end).toBeGreaterThan(token.start);
        next = token.end;
      }
      expect(next).toBe(source.length);
      expect(tokens.map((token) => source.slice(token.start, token.end)).join('')).toBe(source);
    }
  });
});

describe('shell command suggestions', () => {
  test('offers deterministic commands, subcommands, options and scripts in context', () => {
    expect(suggestShellCommands('g', 1)?.values).toEqual(['git', 'grep']);
    expect(suggestShellCommands('git ', 4)?.values[0]).toBe('status');
    expect(suggestShellCommands('git st', 6)?.values).toEqual(['status', 'stash']);
    expect(suggestShellCommands('git status --s', 14)?.values).toEqual(['--short']);
    expect(suggestShellCommands('cargo test --l', 14)?.values).toEqual(['--locked']);
    expect(suggestShellCommands('npm run b', 9)?.values).toEqual(['build']);
    expect(suggestShellCommands('echo hi | ca', 12)?.values).toEqual(['cargo', 'cat']);
  });

  test('avoids changing completed words, quoted values, comments and redirection targets', () => {
    expect(suggestShellCommands('git', 3)).toBeNull();
    expect(suggestShellCommands('git status', 10)).toBeNull();
    expect(suggestShellCommands('echo "git st', 12)).toBeNull();
    expect(suggestShellCommands('echo hi # gi', 12)).toBeNull();
    expect(suggestShellCommands('git status > ou', 15)).toBeNull();
    expect(suggestShellCommands('echo $HOME', 10)).toBeNull();
  });

  test('replaces the whole word at the caret while retaining surrounding text', () => {
    expect(suggestShellCommands('git staXYZ now', 7)).toEqual({
      start: 4,
      end: 10,
      values: ['status', 'stash'],
    });
  });
});
