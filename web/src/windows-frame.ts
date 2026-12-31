// Windows-only title strip for the Tauri WebView. Keep tab elements, PTYs,
// command history and settings owned by the shared workspace.
import type { Terminal } from '@xterm/xterm';
import type { WindowsProfile } from './workspace-layout';
import './windows-frame.css';

const windowsTheme = {
  background: '#0c0c0c', foreground: '#cccccc', cursor: '#ffffff',
  selectionBackground: '#cccccc', selectionInactiveBackground: '#cccccc', selectionForeground: '#0c0c0c',
  black: '#0c0c0c', red: '#c50f1f', green: '#13a10e', yellow: '#c19c00',
  blue: '#0037da', magenta: '#881798', cyan: '#3a96dd', white: '#cccccc',
  brightBlack: '#767676', brightRed: '#e74856', brightGreen: '#16c60c', brightYellow: '#f9f1a5',
  brightBlue: '#3b78ff', brightMagenta: '#b4009e', brightCyan: '#61d6d6', brightWhite: '#f2f2f2',
  scrollbarSliderBackground: '#66666699', scrollbarSliderHoverBackground: '#9b9b9b',
};

type TabAction = 'close' | 'duplicate' | 'reopen' | 'rename' | 'activate';
type Split = 'right' | 'down' | 'three';
type FrameHandlers = {
  activeTerminal: () => Terminal | undefined;
  spawn: (profile?: WindowsProfile) => void;
  split: (action: Split) => void;
  focusPane: (direction: string) => boolean;
  zoomPane: () => void;
  closePane: () => void;
  changeFont: (step: number) => void;
  tab: (id: string, action: TabAction, title?: string) => void;
  moveTab: (source: string, destination: string) => void;
  find: () => void;
  matchCase: () => boolean;
  settings: () => void;
  dismissPanels: () => void;
};
type Item = [icon: string, title: string, shortcut: string, action: () => void, separate?: boolean];
const element = <T extends HTMLElement = HTMLElement>(selector: string) => document.querySelector<T>(selector)!;

// xterm extends a linear selection through the empty right margin. Paint
// only the unused cells on visible rows, preserving selection data, wide
// glyphs, explicit spaces, styled cells and the cursor in both renderers.
function trackSelection(terminal: Terminal) {
  const screen = terminal.element?.querySelector<HTMLElement>('.xterm-screen');
  if (!screen) return;
  const tails = document.createElement('div');
  tails.className = 'win-selection-tails';
  tails.setAttribute('aria-hidden', 'true');
  let rectangular = false;
  let pending = false;
  screen.addEventListener('pointerdown', (event) => { rectangular = event.altKey; }, true);
  function sync() {
    if (pending || (!terminal.hasSelection() && !tails.isConnected)) return;
    pending = true;
    requestAnimationFrame(() => {
      pending = false;
      if (!screen?.isConnected) return;
      const range = terminal.getSelectionPosition();
      if (!range || rectangular || range.start.y === range.end.y) {
        tails.remove();
        return;
      }
      const { cols, rows } = terminal;
      const buffer = terminal.buffer.active;
      const cell = buffer.getNullCell();
      const fragment = document.createDocumentFragment();
      const last = Math.min(buffer.viewportY + rows - 1, range.end.y);
      for (let y = Math.max(buffer.viewportY, range.start.y); y <= last; y++) {
        const line = buffer.getLine(y);
        if (!line) continue;
        const limit = y === range.start.y ? range.start.x : 0;
        const end = y === range.end.y ? Math.min(range.end.x, cols) : cols;
        let col = cols;
        while (col > limit) {
          const c = line.getCell(col - 1, cell);
          if (!c || c.getWidth() === 0 || c.getChars() || !c.isAttributeDefault()) break;
          if (y === buffer.baseY + buffer.cursorY && col - 1 === buffer.cursorX) break;
          col--;
        }
        if (col >= end) continue;
        const tail = document.createElement('span');
        Object.assign(tail.style, {
          left: 100 * col / cols + '%', width: 100 * (end - col) / cols + '%',
          top: 100 * (y - buffer.viewportY) / rows + '%', height: 100 / rows + '%',
        });
        fragment.append(tail);
      }
      tails.replaceChildren(fragment);
      if (!tails.isConnected) screen.append(tails);
    });
  }
  terminal.onSelectionChange(sync);
  terminal.onRender(sync);
  terminal.onScroll(sync);
}

function button(label: string, css: string): HTMLButtonElement {
  const node = document.createElement('button');
  node.type = 'button';
  node.className = css;
  node.title = label;
  node.setAttribute('aria-label', label);
  return node;
}

export function installWindowsFrame(handlers: FrameHandlers) {
  const root = document.documentElement;
  root.dataset.windowsFrame = '';
  const header = element('.terminal-header');
  const context = element('.workspace-context');
  const tabs = element('#session-tabs');
  const plus = element<HTMLButtonElement>('#new-session');
  const previous = button('Previous tabs', 'win-arrow win-prev');
  const next = button('Next tabs', 'win-arrow win-next');
  const dropdown = button('Terminal menu', 'win-dropdown');
  const popup = document.createElement('div');
  const command = element<HTMLFormElement>('#command-form');
  const input = element<HTMLInputElement>('#command-input');
  const search = element('#search-popover');
  const settings = element('#settings-popover');
  const mode = button('Match case', 'popover-icon win-match');
  const cancel = button('Close search', 'popover-icon win-cross');
  popup.id = 'win-menu';
  popup.setAttribute('role', 'menu');
  popup.hidden = command.hidden = true;
  dropdown.setAttribute('aria-haspopup', 'menu');
  dropdown.setAttribute('aria-controls', popup.id);
  dropdown.setAttribute('aria-expanded', 'false');
  previous.hidden = next.hidden = true;
  tabs.setAttribute('aria-orientation', 'horizontal');
  header.prepend(previous, tabs, next, plus, dropdown);
  header.after(popup, settings);
  mode.textContent = 'Aa';
  mode.setAttribute('aria-pressed', 'true');
  element('#search-previous').before(mode);
  search.append(cancel);
  element<HTMLInputElement>('#search-input').placeholder = 'Find';
  mode.onclick = () => {
    mode.setAttribute('aria-pressed', String(handlers.matchCase()));
    element('#search-input').focus();
  };
  cancel.onclick = () => { handlers.dismissPanels(); focusTerminal(); };
  const run = element<HTMLButtonElement>('#command-run');
  run.textContent = 'Enter run';
  const discard = button('Cancel command', 'win-cancel');
  discard.textContent = 'Esc cancel';
  run.after(discard);
  element('.command-mark').textContent = 'Command  ›';

  const focusTerminal = () => handlers.activeTerminal()?.focus();
  const newWindow = () => element('#new-window').click();
  const fullscreen = () => element('#window-fullscreen').click();
  const activeTab = () => tabs.querySelector<HTMLElement>('[aria-selected=true]');
  const activeId = () => activeTab()?.dataset.workspaceId ?? '';
  const tabNodes = () => Array.from(tabs.querySelectorAll<HTMLElement>('[role=tab]'));
  const switchTab = (step: number) => {
    const all = tabNodes();
    if (!all.length) return;
    const index = all.indexOf(activeTab()!);
    const target = all[(index + step + all.length) % all.length];
    handlers.tab(target.dataset.workspaceId!, 'activate');
  };

  // Reserve a drag region and the caption controls even at the minimum width.
  function layoutTabs(): void {
    if (root.hasAttribute('data-window-fullscreen')) return;
    const all = tabNodes();
    const available = Math.max(0, header.clientWidth - 218);
    const overflow = all.length > 1 && available < all.length * 104;
    previous.hidden = next.hidden = !overflow;
    const space = Math.max(1, available - (overflow ? 48 : 0));
    const count = Math.min(all.length, Math.max(1, Math.floor(space / 104)));
    const width = Math.min(240, Math.floor(space / Math.max(count, 1)));
    const active = Math.max(0, all.indexOf(activeTab()!));
    const first = Math.min(Math.max(0, all.length - count), active,
      Math.max(Number(tabs.dataset.first ?? 0), active + 1 - count));
    tabs.dataset.first = String(first);
    tabs.style.setProperty('--win-tab-width', width + 'px');
    all.forEach((tab, i) => { tab.hidden = i < first || i >= first + count; });
    previous.disabled = first === 0;
    next.disabled = first + count >= all.length;
    previous.onclick = () => all[first - 1]?.click();
    next.onclick = () => all[first + count]?.click();
  }
  // Labels have a fixed width. Shell title/OSC updates inside a tab don't
  // change the strip and should never force a synchronous header layout.
  const tabObserver = new MutationObserver((records) => {
    if (records.some(({ target, type }) => target === tabs || (type === 'attributes' && !previous.hidden))) {
      layoutTabs();
    }
  });
  tabObserver.observe(tabs, { childList: true, subtree: true, attributes: true, attributeFilter: ['aria-selected'] });
  new ResizeObserver(layoutTabs).observe(header);
  layoutTabs();

  function dismissMenu(): void {
    if (popup.hidden) return;
    popup.hidden = true;
    popup.replaceChildren();
    dropdown.setAttribute('aria-expanded', 'false');
  }
  function closeEditor(): void {
    if (command.hidden) return;
    command.hidden = true;
    input.value = '';
    input.dispatchEvent(new Event('input'));
  }
  function openEditor(): void {
    handlers.dismissPanels();
    command.hidden = false;
    input.focus();
  }
  discard.onclick = () => { closeEditor(); focusTerminal(); };
  function openMenu(items: Item[], x: number, y: number, keyboard: boolean, label: string): void {
    handlers.dismissPanels();
    closeEditor();
    popup.replaceChildren();
    popup.setAttribute('aria-label', label);
    for (const [icon, title, shortcut, action, separate] of items) {
      const entry = button(title, 'win-menu-item');
      entry.setAttribute('role', 'menuitem');
      entry.dataset.icon = icon;
      entry.toggleAttribute('data-separate', !!separate);
      entry.append(title);
      const keys = document.createElement('span');
      keys.textContent = shortcut;
      entry.append(keys);
      entry.onclick = () => {
        dismissMenu();
        focusTerminal();
        action();
      };
      popup.append(entry);
    }
    popup.hidden = false;
    popup.style.left = Math.max(0, Math.min(x, innerWidth - popup.offsetWidth)) + 'px';
    popup.style.top = Math.max(0, Math.min(y, innerHeight - popup.offsetHeight)) + 'px';
    popup.scrollTop = 0;
    if (keyboard) popup.querySelector('button')?.focus();
  }

  const splits = (): Item[] => [
    ['\ue89f', 'Split right', 'Alt+Shift++', () => handlers.split('right'), true],
    ['\ue8a0', 'Split down', 'Alt+Shift+-', () => handlers.split('down')],
    ['\ue739', 'Toggle pane zoom', 'Ctrl+Shift+Z', handlers.zoomPane],
    ['\ue711', 'Close pane', 'Ctrl+Shift+W', handlers.closePane],
  ];
  function launch(keyboard = true, palette = false): void {
    const items: Item[] = [
      ['\ue710', 'New tab', 'Ctrl+Shift+T', () => handlers.spawn()],
      ['\ue756', 'Command Prompt', '', () => handlers.spawn('windows-cmd')],
      ['\ue756', 'Windows PowerShell', '', () => handlers.spawn('windows-powershell')],
      ['\ue8a7', 'New window', 'Ctrl+Shift+N', newWindow],
      ...splits(),
      ['\ue721', 'Find', 'Ctrl+Shift+F', handlers.find, true],
      ['\ue70f', 'Edit command', 'Ctrl+Shift+J', openEditor],
    ];
    if (palette) {
      items.push(
        ['\ue8a1', 'Three-pane layout', '', () => handlers.split('three')],
        ['\ue8c8', 'Duplicate tab', '', () => handlers.tab(activeId(), 'duplicate')],
        ['\ue7a7', 'Reopen closed tab', '', () => handlers.tab('', 'reopen')],
        ['\ue777', 'Reset font size', 'Ctrl+0', () => handlers.changeFont(0)],
      );
    } else {
      items.push(['\ue8fd', 'Command palette', 'Ctrl+Shift+P', () => launch(true, true)]);
    }
    items.push(
      ['\ue713', 'Settings', 'Ctrl+,', handlers.settings, true],
      ['\ue740', root.hasAttribute('data-window-fullscreen') ? 'Exit full screen' : 'Full screen', 'Alt+Enter', fullscreen],
    );
    openMenu(items, palette ? (innerWidth - 296) / 2 : tabs.getBoundingClientRect().right + next.offsetWidth,
      header.offsetHeight, keyboard, palette ? 'Command palette' : 'Terminal menu');
    dropdown.setAttribute('aria-expanded', 'true');
  }
  dropdown.onclick = (event) => {
    if (popup.hidden) launch(event.detail === 0);
    else { dismissMenu(); focusTerminal(); }
  };
  header.addEventListener('wheel', (event) => {
    if (!event.deltaY || event.ctrlKey) return;
    event.preventDefault();
    switchTab(Math.sign(event.deltaY));
  }, { passive: false });
  header.addEventListener('contextmenu', (event) => {
    event.preventDefault();
    const tab = (event.target as Element).closest<HTMLElement>('.session-tab');
    if (!tab) { launch(false); return; }
    const id = tab.dataset.workspaceId!;
    handlers.tab(id, 'activate');
    openMenu([
      ['\ue8c8', 'Duplicate tab', '', () => handlers.tab(id, 'duplicate')],
      ['\ue70f', 'Rename tab', '', () => rename(tab, id)],
      ...splits().slice(0, 2),
      ['\ue7a7', 'Reopen closed tab', '', () => handlers.tab('', 'reopen'), true],
      ['\ue711', 'Close tab', '', () => handlers.tab(id, 'close')],
    ], event.clientX, event.clientY, false, 'Tab actions');
  });
  function rename(tab: HTMLElement, id: string): void {
    const field = document.createElement('input');
    field.value = tab.querySelector('.session-tab-label')!.textContent ?? '';
    field.setAttribute('aria-label', 'Tab title');
    field.maxLength = 120;
    field.className = 'win-rename';
    tab.append(field);
    field.onclick = (event) => event.stopPropagation();
    field.onblur = () => field.remove();
    field.onkeydown = (event) => {
      event.stopPropagation();
      if (event.isComposing || !['Escape', 'Enter'].includes(event.key)) return;
      event.preventDefault();
      if (event.key === 'Enter') handlers.tab(id, 'rename', field.value.trim());
      field.remove();
      focusTerminal();
    };
    field.focus();
    field.select();
  }
  tabs.addEventListener('auxclick', (event) => {
    const tab = (event.target as Element).closest<HTMLElement>('.session-tab');
    if (event.button === 1 && tab) handlers.tab(tab.dataset.workspaceId!, 'close');
  });
  let dragging: { tab: HTMLElement; start: number; target?: HTMLElement } | undefined;
  tabs.addEventListener('pointerdown', (event) => {
    const source = event.target as Element;
    const tab = source.closest<HTMLElement>('.session-tab');
    if (tab && !event.button && !source.closest('button, input')) dragging = { tab, start: event.clientX };
  });
  window.addEventListener('pointermove', (event) => {
    if (!dragging || !(event.buttons & 1)) return;
    dragging.target?.removeAttribute('data-drop');
    const target = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>('.session-tab');
    dragging.target = target !== dragging.tab && Math.abs(event.clientX - dragging.start) > 5 ? target ?? undefined : undefined;
    if (dragging.target) dragging.target.dataset.drop = event.clientX > dragging.start ? 'after' : 'before';
  });
  function cancelDrag() {
    dragging?.target?.removeAttribute('data-drop');
    dragging = undefined;
  }
  window.addEventListener('pointercancel', cancelDrag);
  window.addEventListener('pointerup', () => {
    if (dragging?.target) handlers.moveTab(dragging.tab.dataset.workspaceId!, dragging.target.dataset.workspaceId!);
    cancelDrag();
  });
  window.addEventListener('blur', () => {
    cancelDrag();
    dismissMenu();
    root.toggleAttribute('data-win-blurred', true);
  });
  window.addEventListener('focus', () => root.removeAttribute('data-win-blurred'));
  window.addEventListener('resize', dismissMenu);
  window.addEventListener('pointerdown', (event) => {
    const target = event.target as Element;
    if (!target.closest('#win-menu,.win-dropdown') && !popup.hidden) {
      dismissMenu();
      focusTerminal();
    }
    if (!target.closest('#command-form')) closeEditor();
  }, true);
  window.addEventListener('wheel', (event) => {
    if (!event.ctrlKey || !event.deltaY || !(event.target as Element).closest('#terminal')) return;
    event.preventDefault();
    handlers.changeFont(-Math.sign(event.deltaY));
  }, { passive: false, capture: true });

  window.addEventListener('keydown', (event) => {
    if (event.isComposing || event.defaultPrevented) return;
    const key = event.key.toLowerCase();
    const ctrl = event.ctrlKey && !event.altKey && !event.metaKey;
    const alt = event.altKey && !event.ctrlKey && !event.metaKey;
    const target = event.target as Element;
    let action: (() => void) | undefined;
    if (!popup.hidden) {
      const options = Array.from(popup.querySelectorAll('button'));
      const index = options.indexOf(document.activeElement as HTMLButtonElement);
      const step = key === 'arrowup' || (key === 'tab' && event.shiftKey) ? -1 : 1;
      action = () => {
        if (key === 'escape') { dismissMenu(); focusTerminal(); }
        else if (key === 'enter' || key === ' ') (options[index] ?? options[0])?.click();
        else if (key === 'home') options[0]?.focus();
        else if (key === 'end') options.at(-1)?.focus();
        else if (key === 'arrowdown' || key === 'arrowup' || key === 'tab') {
          const base = index === -1 && step < 0 ? 0 : index;
          options[(base + step + options.length) % options.length]?.focus();
        }
      };
    } else if (!command.hidden) {
      if (key === 'escape' || (ctrl && key === 'c')) action = () => { closeEditor(); focusTerminal(); };
    } else if (!search.hidden && ctrl && key === 'r') {
      action = () => mode.click();
    } else if (!settings.hidden && key === 'escape') {
      action = () => { handlers.dismissPanels(); focusTerminal(); };
    } else if (target.closest('input, select, [contenteditable=true]')) {
      return;
    } else if (ctrl && key === ',') action = handlers.settings;
    else if (ctrl && event.shiftKey && key === 'f') action = handlers.find;
    else if (ctrl && event.shiftKey && key === 'p') action = () => launch(true, true);
    else if (ctrl && event.shiftKey && key === 'j') action = openEditor;
    else if (ctrl && event.shiftKey && key === 'z') action = handlers.zoomPane;
    else if (ctrl && key === 'tab') action = () => switchTab(event.shiftKey ? -1 : 1);
    else if (ctrl && ['+', '=', '-', '0'].includes(key)) action = () => handlers.changeFont(key === '0' ? 0 : key === '-' ? -1 : 1);
    else if (alt && key === 'enter') action = fullscreen;
    else if (alt && event.shiftKey && ['+', '=', '-', '_'].includes(key)) action = () => handlers.split(['+', '='].includes(key) ? 'right' : 'down');
    else if (alt && !event.shiftKey && key.startsWith('arrow')) {
      if (handlers.focusPane(key)) {
        event.preventDefault();
        event.stopImmediatePropagation();
        return;
      }
      else if (key === 'arrowdown') action = () => launch();
    } else if (key === 'escape' && handlers.activeTerminal()?.hasSelection()) {
      action = () => handlers.activeTerminal()?.clearSelection();
    }
    if (action) {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (!event.repeat || ['+', '=', '-'].includes(key)) action();
    }
  }, true);

  function confirmClose(label: string, onClose: () => void) {
    openMenu([
      ['\ue711', label, 'Enter', onClose],
      ['\ue72b', 'Cancel', 'Esc', focusTerminal],
    ], (innerWidth - 296) / 2, (innerHeight - 80) / 2, true, 'Confirm close');
  }
  context.setAttribute('aria-hidden', 'true');
  return { theme: windowsTheme, closeEditor, confirmClose, trackSelection };
}
