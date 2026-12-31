import { expect, test } from '@playwright/test';
import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { createInterface } from 'node:readline';

let server: ChildProcessWithoutNullStreams;
let bootstrapUrl: string;
let serverStderr = '';

async function installLoopbackOnlyNetworkPolicy(
  page: import('@playwright/test').Page,
): Promise<void> {
  await page.route('**/*', async (route) => {
    const host = new URL(route.request().url()).hostname;
    if (host === 'localhost' || host === '127.0.0.1' || host === '[::1]') {
      await route.continue();
    } else {
      await route.abort('blockedbyclient');
    }
  });
}

test.beforeEach(async () => {
  const binary = process.env.RTERM_PRODUCTION_WEB_BINARY ?? '../target/release/rterm-web';
  serverStderr = '';
  server = spawn(binary, ['--listen', '127.0.0.1:0', '--web-root', 'dist']);
  server.stderr.on('data', (chunk: Buffer) => {
    serverStderr += chunk.toString('utf8');
  });
  bootstrapUrl = await new Promise<string>((resolve, reject) => {
    const timeout = setTimeout(
      () => reject(new Error(`production rterm-web did not start: ${serverStderr}`)),
      30_000,
    );
    createInterface({ input: server.stdout }).on('line', (line) => {
      const match = line.match(/^R-Term Web terminal: (http:\/\/\S+)$/);
      if (match?.[1]) {
        clearTimeout(timeout);
        resolve(match[1]);
      }
    });
    server.once('exit', (code) => {
      clearTimeout(timeout);
      reject(new Error(`production rterm-web exited before startup with code ${String(code)}`));
    });
  });
});

test.afterEach(async () => {
  if (!server?.pid || server.exitCode !== null || server.signalCode !== null) {
    return;
  }
  server.kill('SIGTERM');
  await new Promise<void>((resolve, reject) => {
    const timeout = setTimeout(() => {
      server.kill('SIGKILL');
      reject(new Error(`production rterm-web leaked after shutdown: ${serverStderr}`));
    }, 10_000);
    server.once('exit', () => {
      clearTimeout(timeout);
      resolve();
    });
  });
});

test('production Web package starts a real PTY, preserves exit status, and restarts', async ({
  page,
}) => {
  await installLoopbackOnlyNetworkPolicy(page);
  const response = await page.goto(bootstrapUrl);
  expect(response?.url()).not.toContain('token=');
  await expect(page.locator('#connection-status')).toHaveText('Connected');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.locator('#settings-toggle').click();
  await expect(page.locator('#desktop-controls')).toBeHidden();
  await page.locator('#settings-theme').selectOption('midnight');
  await expect(page.locator('#settings-popover')).not.toHaveAttribute('data-r-ui-theme');
  await page.reload();
  await expect(page.locator('#connection-status')).toHaveText('Connected');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'midnight');
  await page.locator('#settings-toggle').click();
  await page.locator('#settings-theme').selectOption('light');
  await page.reload();
  await expect(page.locator('#connection-status')).toHaveText('Connected');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  await page.locator('#settings-toggle').click();
  await page.keyboard.press('Escape');
  await expect(page.locator('#settings-popover')).toBeHidden();

  const terminal = page.locator('.workspace-view:not([hidden]) .terminal-container');
  await expect(terminal).toBeVisible();
  await terminal.click({ position: { x: 40, y: 40 } });
  await page.keyboard.type('exit 7');
  await page.keyboard.press('Enter');
  await expect(page.locator('#connection-status')).toHaveText('Exited (7)');

  await page.locator('#restart').click();
  await expect(page.locator('#connection-status')).toHaveText('Connected');
  await page.keyboard.type('exit 0');
  await page.keyboard.press('Enter');
  await expect(page.locator('#connection-status')).toHaveText('Exited (0)');
});

test('desktop settings use the app theme and keep window creation keyboard accessible', async ({ page }, testInfo) => {
  let created = 0;
  await page.exposeFunction('recordSettingsWindowCreation', () => {
    created += 1;
  });
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'userAgent', { value: 'Macintosh Mac OS X' });
    const { recordSettingsWindowCreation } = window as unknown as {
      recordSettingsWindowCreation: () => Promise<void>;
    };
    Object.assign(window, {
      isTauri: true,
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: 'main' } },
        transformCallback: () => 0,
        invoke: async (command: string) => {
          switch (command) {
            case 'plugin:window|is_maximized':
            case 'plugin:window|is_fullscreen':
              return false;
            case 'list_terminal_windows':
              return [{ label: 'main', title: 'R-Term' }];
            case 'create_terminal_window':
              return recordSettingsWindowCreation();
          }
        },
      },
    });
  });
  await installLoopbackOnlyNetworkPolicy(page);
  await page.goto(bootstrapUrl);
  await expect(page.locator('#connection-status')).toHaveText('Connected');

  const settings = page.getByRole('button', { name: 'Terminal settings' });
  const panel = page.getByRole('dialog', { name: 'Terminal settings' });
  const theme = panel.getByLabel('Theme');
  const newWindow = panel.getByRole('button', { name: 'New window' });
  const measuredSettings = [];
  for (const system of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: system });
    expect(await page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches)).toBe(system === 'dark');
    for (const [value, scheme, field, terminal, focusColor] of [
      ['midnight', 'light', 'rgb(241, 241, 244)', 'rgb(36, 26, 37)', 'rgb(0, 97, 199)'],
      ['light', 'light', 'rgb(241, 241, 244)', 'rgb(255, 249, 243)', 'rgb(0, 97, 199)'],
      ['dark', 'dark', 'rgb(48, 48, 51)', 'rgb(13, 17, 23)', 'rgb(120, 178, 255)'],
    ]) {
      await settings.focus();
      await page.keyboard.press('Enter');
      await theme.selectOption(value);
      await expect(page.locator('html')).toHaveAttribute('data-theme', value);
      await expect(panel).toHaveAttribute('data-r-ui-theme', scheme);
      await expect(theme).toHaveCSS('background-color', field);
      await expect(newWindow).toHaveCSS('background-color', field);
      await expect(theme).toHaveCSS('color-scheme', scheme);
      await expect(newWindow).toHaveCSS('color-scheme', scheme);
      await expect(page.locator('.terminal-pane')).toHaveCSS('background-color', terminal);
      await expect(page.locator('#settings-renderer')).not.toHaveCSS('background-color', field);
      const row = await panel.evaluate((settingsPanel) => {
        const createWindow = settingsPanel.querySelector<HTMLButtonElement>('#new-window')!;
        const fullScreen = settingsPanel.querySelector<HTMLButtonElement>('#window-fullscreen')!;
        const neighboringControls = settingsPanel.querySelectorAll(
          '.settings-field input, #settings-renderer, #settings-scrollback, #window-fullscreen, #window-list button',
        );
        const measure = () => Array.from(neighboringControls, (control) => {
          const { x, y, width, height } = control.getBoundingClientRect();
          return { id: control.id || control.textContent, x, y, width, height };
        });
        const scopedTheme = settingsPanel.dataset.rUiTheme;
        const current = measure();
        const { x, y, width, height } = fullScreen.getBoundingClientRect();
        const fullScreenHitArea = [y + 2, y + height / 2, y + height - 2, y + height + 1]
          .map((point) => document.elementFromPoint(x + width / 2, point) === fullScreen);
        // Compare against the original host classes at the same zoom and viewport.
        delete settingsPanel.dataset.rUiTheme;
        createWindow.classList.add('popover-action');
        const original = measure();
        createWindow.classList.remove('popover-action');
        settingsPanel.dataset.rUiTheme = scopedTheme;
        return { current, original, fullScreenHitArea };
      });
      expect(row.current).toEqual(row.original);
      expect(row.fullScreenHitArea).toEqual([true, true, true, false]);
      await page.screenshot({ path: testInfo.outputPath(`${system}-${value}.png`) });
      await settings.focus();
      await page.keyboard.press('Tab');
      await expect(panel.getByLabel('Font size')).toBeFocused();
      await page.keyboard.press('Tab');
      await expect(theme).toBeFocused();
      await expect(theme).toHaveCSS('outline-color', focusColor);
      await expect(theme).toHaveCSS('outline-width', '2px');
      await page.keyboard.press('Tab');
      await expect(panel.getByLabel('Renderer')).toBeFocused();
      await page.keyboard.press('Tab');
      await expect(panel.getByLabel('Scrollback')).toBeFocused();
      await page.keyboard.press('Tab');
      await expect(newWindow).toBeFocused();
      await expect(newWindow).toHaveCSS('outline-color', focusColor);
      await expect(newWindow).toHaveCSS('outline-width', '2px');
      const before = created;
      const trigger = system === 'light' ? 'Enter' : 'Space';
      await page.keyboard.press(trigger);
      await expect.poll(() => created).toBe(before + 1);
      await expect(panel).toBeHidden();
      measuredSettings.push({ system, theme: value, focusColor, trigger, ...row });
    }
  }
  await testInfo.attach('settings-controls-hit-areas', {
    body: JSON.stringify(measuredSettings, null, 2),
    contentType: 'application/json',
  });
});

test('macOS desktop keeps the full-height layout usable at desktop and compact sizes', async ({ page }, testInfo) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'userAgent', { value: 'Macintosh Mac OS X' });
    Object.assign(window, {
      isTauri: true,
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: 'main' } },
        transformCallback: () => 0,
        invoke: async (command: string) => {
          if (command === 'plugin:window|is_maximized' || command === 'plugin:window|is_fullscreen') {
            return false;
          }
          if (command === 'list_terminal_windows') {
            return [];
          }
        },
      },
    });
  });
  await installLoopbackOnlyNetworkPolicy(page);
  await page.goto(bootstrapUrl);
  await expect(page.locator('#connection-status')).toHaveText('Connected');
  await expect(page.locator('html')).toHaveAttribute('data-native-window-controls', 'true');
  await expect(page.locator('#window-controls')).toBeHidden();
  await expect(page.locator('.terminal-shell > .console-workbench > .session-rail > .window-titlebar')).toHaveCount(1);
  await expect(page.locator('.terminal-shell > .console-workbench > .console-main > .terminal-header > #window-controls')).toHaveCount(1);
  await expect(page.locator('.workspace-context')).toHaveAttribute('data-tauri-drag-region', '');

  for (const { width, height } of [{ width: 1200, height: 760 }, { width: 640, height: 360 }]) {
    await page.setViewportSize({ width, height });
    const rail = await page.locator('.session-rail').boundingBox();
    const content = await page.locator('.console-main').boundingBox();
    expect(rail).not.toBeNull();
    expect(content).not.toBeNull();
    expect(rail!.y).toBeCloseTo(0, 0);
    expect(content!.y).toBeCloseTo(rail!.y, 0);
    expect(content!.height).toBeCloseTo(rail!.height, 0);
    expect(content!.height).toBeCloseTo(height, 0);
    expect(content!.x).toBeGreaterThan(rail!.x);
    await expect(page.locator('#session-tabs')).toHaveAttribute('aria-orientation', 'vertical');
  }

  await page.setViewportSize({ width: 390, height: 400 });
  await expect(page.locator('#session-tabs')).toHaveAttribute('aria-orientation', 'horizontal');
  for (const selector of ['#new-session', '#search-toggle', '[data-split-action="right"]',
    '[data-split-action="down"]', '[data-split-action="three"]', '#settings-toggle',
    '#terminal', '#command-input', '#command-run', '.terminal-statusbar']) {
    const element = page.locator(selector);
    await expect(element).toBeVisible();
    const box = await element.boundingBox();
    expect(box).not.toBeNull();
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.y).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(390);
    expect(box!.y + box!.height).toBeLessThanOrEqual(400);
  }

  // Repeated navigation scrolls the selected suggestion inside its popup,
  // rather than moving the surrounding window at a short viewport height.
  await page.locator('#command-input').fill('git ');
  await expect(page.locator('#command-suggestions [role="option"]')).toHaveCount(8);
  for (let index = 0; index < 6; index += 1) {
    await page.keyboard.press('ArrowDown');
  }
  const selected = await page.locator('#command-suggestions').evaluate((list) => {
    const option = list.querySelector<HTMLElement>('[aria-selected="true"]');
    if (!option) throw new Error('suggestion selection is missing');
    const bounds = list.getBoundingClientRect();
    const selectedBounds = option.getBoundingClientRect();
    return {
      top: selectedBounds.top - bounds.top,
      bottom: bounds.bottom - selectedBounds.bottom,
      scroll: list.scrollTop,
      pageScroll: document.scrollingElement?.scrollTop,
    };
  });
  expect(selected.top).toBeGreaterThanOrEqual(0);
  expect(selected.bottom).toBeGreaterThanOrEqual(0);
  expect(selected.scroll).toBeGreaterThan(0);
  expect(selected.pageScroll).toBe(0);
  await page.screenshot({ path: testInfo.outputPath('compact-command-suggestions.png') });
  await page.keyboard.press('Escape');
  await page.locator('#settings-toggle').click();
  await expect(page.locator('#desktop-controls')).toBeVisible();
});

test('desktop window actions use the current window and other views retain their PTYs', async ({
  page,
  context,
}) => {
  const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
  await page.exposeFunction('recordWindowCommand', (command: string, args: Record<string, unknown>) => {
    calls.push({ command, args });
  });
  await page.addInitScript(() => {
    let maximized = false;
    let fullscreen = false;
    Object.defineProperty(navigator, 'userAgent', { value: 'Windows NT' });
    Object.assign(window, {
      isTauri: true,
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: 'main' } },
        transformCallback: () => 0,
        invoke: async (command: string, args: Record<string, unknown>) => {
          const { recordWindowCommand } = window as unknown as {
            recordWindowCommand: (command: string, args: Record<string, unknown>) => Promise<void>;
          };
          await recordWindowCommand(command, args);
          switch (command) {
            case 'list_terminal_windows':
              return [{ label: 'main', title: 'R-Term' }, { label: 'terminal-2', title: 'R-Term — Window 2' }];
            case 'plugin:window|toggle_maximize':
              maximized = !maximized;
              break;
            case 'plugin:window|is_maximized':
              return maximized;
            case 'plugin:window|set_fullscreen':
              fullscreen = Boolean(args.value);
              break;
            case 'plugin:window|is_fullscreen':
              return fullscreen;
          }
        },
      },
    });
  });

  await installLoopbackOnlyNetworkPolicy(page);
  await page.goto(bootstrapUrl);
  await expect(page.locator('#connection-status')).toHaveText('Connected');
  await page.setViewportSize({ width: 1113, height: 626 });
  const menu = page.getByRole('button', { name: 'Terminal menu' });
  const openSettings = async () => {
    await menu.click();
    await page.getByRole('menuitem', { name: 'Settings' }).click();
  };
  await expect(page.locator('.session-rail')).toBeHidden();
  await expect(page.locator('#command-form')).toBeHidden();
  await expect(page.locator('.terminal-statusbar')).toBeHidden();
  await expect(page.locator('.terminal-header')).toHaveCSS('height', '40px');
  await expect(page.getByRole('tablist')).toHaveAttribute('aria-orientation', 'horizontal');
  await expect(page.getByRole('tab')).toHaveCSS('width', '240px');
  await expect(page.getByRole('button', { name: 'Minimize window' })).toHaveCSS('width', '46px');
  await page.keyboard.press('Control+Shift+J');
  await expect(page.locator('#command-input')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('#command-form')).toBeHidden();
  await page.keyboard.press('Control+Shift+F');
  await expect(page.locator('#search-input')).toBeFocused();
  await page.keyboard.press('Escape');
  await openSettings();
  await expect(page.locator('#desktop-controls')).toBeVisible();
  await expect(page.getByRole('button', { name: 'R-Term (current)' })).toHaveAttribute('aria-current', 'true');
  await page.keyboard.press('Escape');
  await expect(page.locator('#settings-popover')).toBeHidden();
  await expect(page.getByRole('textbox', { name: 'Terminal input' })).toBeFocused();
  await openSettings();
  await page.getByRole('button', { name: 'New window' }).click();
  await expect.poll(() => calls.filter(({ command }) => command === 'create_terminal_window').length).toBe(1);

  const secondary = await context.newPage();
  await installLoopbackOnlyNetworkPolicy(secondary);
  await secondary.goto(page.url());
  await expect(secondary.locator('#connection-status')).toHaveText('Connected');

  await openSettings();
  await page.getByRole('button', { name: 'R-Term — Window 2' }).click();
  await expect.poll(() => calls).toContainEqual({ command: 'focus_terminal_window', args: { label: 'terminal-2' } });
  await openSettings();
  await page.getByRole('button', { name: 'Enter full screen' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-window-expanded', '');
  await expect(page.locator('.terminal-header')).toBeHidden();
  await page.keyboard.press('Control+Comma');
  await page.locator('#desktop-controls').getByRole('button', { name: 'Exit full screen' }).click();
  await expect(page.locator('html')).not.toHaveAttribute('data-window-expanded');
  await expect(page.locator('.terminal-header')).toBeVisible();
  await page.getByRole('button', { name: 'Maximize window' }).click();
  await page.getByRole('button', { name: 'Restore window' }).click();
  await expect(page.locator('html')).not.toHaveAttribute('data-window-expanded');
  await page.getByRole('button', { name: 'Minimize window' }).click();
  await expect.poll(() => calls).toContainEqual({ command: 'plugin:window|minimize', args: { label: 'main' } });

  const terminal = page.locator('.terminal-container');
  await terminal.click({ position: { x: 40, y: 40 } });
  await page.keyboard.press('Control+Shift+N');
  await expect.poll(() => calls.filter(({ command }) => command === 'create_terminal_window').length).toBe(2);
  await page.keyboard.press('Control+Shift+Backquote');
  await expect.poll(() => calls.filter(({ command }) => command === 'focus_terminal_window').length).toBe(2);
  await page.keyboard.press('Control+Shift+W');
  await expect.poll(() => calls).toContainEqual({ command: 'plugin:window|close', args: { label: 'main' } });
  await page.close();

  await secondary.locator('.terminal-container').click({ position: { x: 40, y: 40 } });
  await secondary.keyboard.type('exit 9');
  await secondary.keyboard.press('Enter');
  await expect(secondary.locator('#connection-status')).toHaveText('Exited (9)');
});
