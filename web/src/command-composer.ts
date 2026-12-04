import { tokenizeShellCommand } from './command-syntax';

const COMMANDS = [
  'git', 'cargo', 'npm', 'cd', 'ls', 'pwd', 'cat', 'echo', 'grep', 'rg',
  'find', 'mkdir', 'cp', 'mv', 'rm', 'ssh', 'python3', 'node', 'clear', 'exit',
];
const SUBCOMMANDS: Record<string, string[]> = {
  git: ['status', 'add', 'commit', 'diff', 'log', 'branch', 'switch', 'checkout', 'pull', 'push', 'fetch', 'restore', 'stash', 'clone', 'remote', 'show', 'tag', 'init'],
  cargo: ['build', 'test', 'run', 'check', 'clippy', 'fmt', 'doc', 'tree', 'update', 'install', 'clean'],
  npm: ['run', 'test', 'install', 'ci', 'start', 'exec', 'audit', 'outdated', 'uninstall', 'init'],
};
const OPTIONS: Record<string, string[]> = {
  git: ['--help', '--version', '-C', '-c'],
  'git status': ['--short', '--branch', '--porcelain', '--untracked-files'],
  'git add': ['--all', '--patch', '--dry-run', '--verbose'],
  'git commit': ['--message', '--amend', '--all', '--verbose', '--no-edit'],
  'git diff': ['--stat', '--staged', '--cached', '--name-only', '--check'],
  'git log': ['--oneline', '--all', '--graph', '--decorate', '--stat', '--max-count'],
  'git branch': ['--all', '--verbose', '--list', '--show-current'],
  'git switch': ['--create', '--detach'],
  'git checkout': ['--branch', '--detach'],
  'git pull': ['--ff-only', '--rebase', '--no-rebase'],
  'git push': ['--set-upstream', '--dry-run', '--tags'],
  cargo: ['--help', '--version', '--list'],
  'cargo build': ['--release', '--locked', '--offline', '--workspace', '--all-targets', '--features', '--package'],
  'cargo test': ['--release', '--locked', '--offline', '--workspace', '--all-targets', '--features', '--package'],
  'cargo run': ['--release', '--locked', '--offline', '--features', '--package', '--bin'],
  'cargo check': ['--release', '--locked', '--offline', '--workspace', '--all-targets', '--features', '--package'],
  'cargo clippy': ['--release', '--locked', '--offline', '--workspace', '--all-targets', '--features', '--package'],
  'cargo fmt': ['--all', '--check'],
  npm: ['--help', '--version', '--prefix'],
  'npm install': ['--save-dev', '--global', '--ignore-scripts'],
  'npm run': ['--if-present', '--silent'],
  ls: ['-a', '-l', '-h', '-la', '--all'],
  grep: ['-i', '-n', '-r', '-v', '-E'],
  rg: ['--hidden', '--files', '--glob', '--ignore-case', '--line-number'],
};
const NPM_SCRIPTS = ['dev', 'build', 'test', 'lint', 'start', 'preview'];
const COMMAND_SEPARATORS = new Set(['&&', '||', ';;', '|&', ';', '|', '&', '(', ')']);

export type ShellSuggestions = {
  start: number;
  end: number;
  values: string[];
};

type Word = { start: number; end: number; plain: boolean };

export function suggestShellCommands(source: string, caret: number): ShellSuggestions | null {
  const position = Math.max(0, Math.min(source.length, caret));
  const tokens = tokenizeShellCommand(source.slice(0, position));
  const words: Word[] = [];
  let current: Word | null = null;
  let hasRedirect = false;

  function finishWord(): void {
    if (current) {
      words.push(current);
      current = null;
    }
  }

  for (const token of tokens) {
    const text = source.slice(token.start, token.end);
    if (token.kind === 'comment') {
      return null;
    }
    if (token.kind === 'whitespace') {
      finishWord();
      if (text.includes('\n')) {
        words.length = 0;
        hasRedirect = false;
      }
    } else if (token.kind === 'operator') {
      finishWord();
      if (COMMAND_SEPARATORS.has(text)) {
        words.length = 0;
        hasRedirect = false;
      } else {
        hasRedirect = true;
      }
    } else {
      if (!current) {
        current = { start: token.start, end: token.end, plain: true };
      }
      current.end = token.end;
      current.plain &&= token.kind !== 'string' && token.kind !== 'variable';
    }
  }

  if (hasRedirect) {
    return null;
  }
  const active: Word = current ?? { start: position, end: position, plain: true };
  if (!active.plain || words.some((word) => !word.plain)) {
    return null;
  }
  const prefix = source.slice(active.start, position);
  if (prefix.includes('\\')) {
    return null;
  }
  let end = position;
  while (end < source.length && !/[\s|;&()<>"'`$]/.test(source[end])) {
    if (source[end] === '\\') {
      return null;
    }
    end += 1;
  }
  const previous = words.map((word) => source.slice(word.start, word.end));
  let candidates: string[] = [];
  if (previous.length === 0 && prefix) {
    candidates = COMMANDS;
  } else if (previous.length === 1 && !prefix.startsWith('-')) {
    candidates = SUBCOMMANDS[previous[0]] ?? [];
  } else if (previous[0] === 'npm' && previous[1] === 'run' && previous.length === 2 && !prefix.startsWith('-')) {
    candidates = NPM_SCRIPTS;
  }
  if (prefix.startsWith('-') && previous.length > 0) {
    const key = previous.length > 1 ? `${previous[0]} ${previous[1]}` : previous[0];
    candidates = OPTIONS[key] ?? OPTIONS[previous[0]] ?? [];
  }
  const values = candidates.filter((candidate) => candidate.startsWith(prefix)).slice(0, 8);
  if (values.length === 0 || (values.length === 1 && values[0] === prefix)) {
    return null;
  }
  return { start: active.start, end, values };
}

function composerElement<T extends Element>(selector: string): T {
  const element = document.querySelector<T>(selector);
  if (!element) {
    throw new Error(`R-Term command composer is missing ${selector}`);
  }
  return element;
}

export function installCommandComposer(run: (command: string) => boolean): void {
  const form = composerElement<HTMLFormElement>('#command-form');
  const input = composerElement<HTMLInputElement>('#command-input');
  const highlight = composerElement<HTMLElement>('#command-highlight');
  const list = composerElement<HTMLUListElement>('#command-suggestions');
  composerElement<HTMLButtonElement>('#command-run');

  let suggestions: ShellSuggestions | null = null;
  let selected = 0;
  let composing = false;
  let suppressSuggestions = false;

  input.setAttribute('role', 'combobox');
  input.setAttribute('aria-autocomplete', 'list');
  input.setAttribute('aria-controls', list.id);
  list.setAttribute('role', 'listbox');
  highlight.setAttribute('aria-hidden', 'true');

  function syncScroll(): void {
    highlight.scrollLeft = input.scrollLeft;
  }

  function renderHighlight(): void {
    const fragment = document.createDocumentFragment();
    for (const token of tokenizeShellCommand(input.value)) {
      const span = document.createElement('span');
      span.className = `syntax-${token.kind}`;
      span.textContent = input.value.slice(token.start, token.end);
      fragment.append(span);
    }
    highlight.replaceChildren(fragment);
    syncScroll();
  }

  function closeSuggestions(): void {
    suggestions = null;
    selected = 0;
    list.hidden = true;
    list.replaceChildren();
    input.setAttribute('aria-expanded', 'false');
    input.removeAttribute('aria-activedescendant');
  }

  function renderSuggestions(): void {
    if (!suggestions) {
      closeSuggestions();
      return;
    }
    const fragment = document.createDocumentFragment();
    suggestions.values.forEach((value, index) => {
      const option = document.createElement('li');
      option.id = `${list.id}-option-${index}`;
      option.dataset.index = String(index);
      option.setAttribute('role', 'option');
      option.setAttribute('aria-selected', String(index === selected));
      option.textContent = value;
      fragment.append(option);
    });
    list.replaceChildren(fragment);
    list.hidden = false;
    input.setAttribute('aria-expanded', 'true');
    input.setAttribute('aria-activedescendant', `${list.id}-option-${selected}`);
    const option = list.children.item(selected);
    if (option instanceof HTMLElement) {
      const listBounds = list.getBoundingClientRect();
      const optionBounds = option.getBoundingClientRect();
      const visibleTop = listBounds.top + list.clientTop;
      const visibleBottom = visibleTop + list.clientHeight;
      if (optionBounds.top < visibleTop) {
        list.scrollTop += optionBounds.top - visibleTop;
      } else if (optionBounds.bottom > visibleBottom) {
        list.scrollTop += optionBounds.bottom - visibleBottom;
      }
    }
  }

  function refreshSuggestions(): void {
    if (composing || document.activeElement !== input || input.selectionStart !== input.selectionEnd) {
      closeSuggestions();
      return;
    }
    suggestions = suggestShellCommands(input.value, input.selectionStart ?? input.value.length);
    selected = 0;
    renderSuggestions();
  }

  function notifyInput(): void {
    suppressSuggestions = true;
    input.dispatchEvent(new Event('input', { bubbles: true }));
  }

  function acceptSuggestion(index: number): void {
    if (!suggestions || !suggestions.values[index]) {
      return;
    }
    const { start, end, values } = suggestions;
    const inserted = values[index] + (end === input.value.length ? ' ' : '');
    input.value = input.value.slice(0, start) + inserted + input.value.slice(end);
    input.focus();
    input.setSelectionRange(start + inserted.length, start + inserted.length);
    closeSuggestions();
    notifyInput();
  }

  input.addEventListener('input', (event) => {
    renderHighlight();
    if (suppressSuggestions) {
      suppressSuggestions = false;
      closeSuggestions();
    } else if (event instanceof InputEvent && event.isComposing) {
      closeSuggestions();
    } else {
      refreshSuggestions();
    }
  });
  input.addEventListener('scroll', syncScroll);
  input.addEventListener('focus', refreshSuggestions);
  input.addEventListener('click', refreshSuggestions);
  input.addEventListener('blur', closeSuggestions);
  input.addEventListener('compositionstart', () => {
    composing = true;
    closeSuggestions();
  });
  input.addEventListener('compositionend', () => {
    composing = false;
    renderHighlight();
    refreshSuggestions();
  });
  input.addEventListener('keyup', (event) => {
    if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) {
      refreshSuggestions();
    }
  });
  input.addEventListener('keydown', (event) => {
    if (composing || event.isComposing || event.ctrlKey || event.altKey || event.metaKey || !suggestions) {
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      closeSuggestions();
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const offset = event.key === 'ArrowDown' ? 1 : -1;
      selected = (selected + offset + suggestions.values.length) % suggestions.values.length;
      renderSuggestions();
    } else if (event.key === 'Enter' || (event.key === 'Tab' && !event.shiftKey)) {
      event.preventDefault();
      acceptSuggestion(selected);
    }
  });
  list.addEventListener('pointerdown', (event) => {
    if (event.target instanceof Element && event.target.closest('[role="option"]')) {
      event.preventDefault();
    }
  });
  list.addEventListener('click', (event) => {
    if (!(event.target instanceof Element)) {
      return;
    }
    const option = event.target.closest<HTMLElement>('[role="option"]');
    if (option && list.contains(option)) {
      acceptSuggestion(Number(option.dataset.index));
    }
  });
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    if (composing || !input.value.trim()) {
      return;
    }
    const command = input.value;
    closeSuggestions();
    if (run(command)) {
      input.value = '';
      notifyInput();
    }
  });

  renderHighlight();
  closeSuggestions();
}
