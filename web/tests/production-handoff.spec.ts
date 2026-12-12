import { expect, test, type Page } from '@playwright/test';
import { spawn, type ChildProcessWithoutNullStreams, type ChildProcessByStdio } from 'node:child_process';
import { once } from 'node:events';
import { chmod, copyFile, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import type { Readable } from 'node:stream';
import { setTimeout as delay } from 'node:timers/promises';
import type { ServerMessage } from '../src/protocol';

const terminalPath = '/api/v1/terminal';
const uiOutput = 'rterm-output:ui-v1';

// The bootstrap URLs contain short-lived credentials. Keep them out of traces.
test.use({ trace: 'off' });

async function readTickets(server: ChildProcessByStdio<null, Readable, null>) {
  const lines = createInterface({ input: server.stdout, signal: AbortSignal.timeout(8_000) });
  let primary;
  for await (const line of lines) {
    const match = /^R-Term Web (terminal|handoff): (http:\/\/127\.0\.0\.1:\d+\/\?token=[A-Za-z0-9_-]+)$/.exec(line);
    if (match?.[1] === 'terminal') {
      primary = new URL(match[2]);
    } else if (primary && match?.[1] === 'handoff') {
      return { primary, handoff: new URL(match[2]) };
    }
  }
  throw new Error('rterm-web did not provide both one-time tickets');
}

function observeTerminal(page: Page) {
  const observed = { url: '', output: '', opened: null as Extract<ServerMessage, { type: 'opened' }> | null };
  page.on('websocket', (socket) => {
    if (new URL(socket.url()).pathname !== terminalPath) return;
    observed.url = socket.url();
    socket.on('framereceived', ({ payload }) => {
      if (typeof payload !== 'string') {
        observed.output += payload.toString('utf8');
      } else {
        const control = JSON.parse(payload) as ServerMessage;
        if (control.type === 'opened') observed.opened = control;
      }
    });
  });
  return observed;
}

function processWasReaped(pid: number) {
  try {
    process.kill(pid, 0);
    return false;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ESRCH') return true;
    throw error;
  }
}

async function runConsumer(client: ChildProcessWithoutNullStreams, ticket: URL) {
  const exited = once(client, 'close');
  let output = '';
  let stderr = '';
  client.stdout.on('data', (data: Buffer) => { output += data.toString('utf8'); });
  client.stderr.on('data', (data: Buffer) => { stderr += data.toString('utf8'); });
  client.stdin.end(`${ticket.href}\n`);
  const [exitCode] = await exited;
  expect(exitCode, stderr).toBe(0);
  return JSON.parse(output);
}

test('production Web hands off a real PTY to an independent process after closing the page', async ({
  page, context, browser,
}, testInfo) => {
  test.skip(process.platform === 'win32', 'The PTY fixture uses POSIX sh and stty');
  const runDir = await mkdtemp(join(tmpdir(), 'rterm-web-handoff-'));
  const shell = join(runDir, 'pty-fixture.sh');
  const binary = resolve(process.env.RTERM_PRODUCTION_WEB_BINARY ?? '../target/release/rterm-web');
  const args = ['--listen', '127.0.0.1:0', '--web-root', resolve('dist'), '--max-sessions', '1', '--handoff-ticket'];
  const events: Record<string, unknown>[] = [];
  const record = (event: string, fields: Record<string, unknown> = {}) => {
    const at = new Date().toISOString();
    events.push({ at, event, ...fields });
    return at;
  };
  try {
    await copyFile(new URL('../../examples/web-pty-client/pty-fixture.sh', import.meta.url), shell);
    await chmod(shell, 0o700);
    const server = spawn(binary, args, {
      cwd: runDir,
      env: { HOME: runDir, XDG_CONFIG_HOME: runDir, SHELL: shell, PATH: '/usr/bin:/bin', LC_ALL: 'C' },
      stdio: ['ignore', 'pipe', 'inherit'],
    });
    const stopped = once(server, 'close');
    try {
      if (!server.pid) await stopped;
      const backendPid = server.pid!;
      const { primary, handoff } = await readTickets(server);
      expect(handoff.origin).toBe(primary.origin);
      expect(handoff.href === primary.href).toBe(false);
      record('backendReady', { binary, args, backendPid, origin: primary.origin });
      await context.route('**/*', async (route) => {
        if (new URL(route.request().url()).origin === primary.origin) await route.continue();
        else await route.abort();
      });
      const ui = observeTerminal(page);
      const response = await page.goto(primary.href).catch(() => { throw new Error('R-Term Web failed to load'); });
      expect(response?.status()).toBe(200);
      expect(response?.url()).toBe(`${primary.origin}/`);
      const redirect = await response?.request().redirectedFrom()?.response();
      expect(redirect?.status()).toBe(307);
      await expect(page.locator('#connection-status')).toHaveText('Connected');
      await expect.poll(() => ui.opened?.protocol).toBe(1);
      expect(ui.url).toBe(primary.origin.replace('http:', 'ws:') + terminalPath);
      const firstCookie = (await context.cookies(primary.origin)).find(({ name }) => name === 'rterm_web_auth');
      expect(Boolean(firstCookie)).toBe(true);
      record('uiOpened', { browser: browser.version(), bootstrapStatus: redirect?.status(), pageStatus: response?.status(),
        terminalUrl: ui.url, opened: ui.opened });
      await page.locator('#command-input').fill('ui-probe');
      await page.locator('#command-run').click();
      await expect.poll(() => ui.output.includes(uiOutput)).toBe(true);
      const uiPtyPid = Number(/^ready:([1-9]\d*)/m.exec(ui.output)?.[1]);
      expect(uiPtyPid).toBeGreaterThan(0);
      await page.locator('#search-toggle').click();
      await page.locator('#search-input').fill(uiOutput);
      await expect(page.locator('#search-count')).toHaveText('1 / 1');
      await page.screenshot({ path: testInfo.outputPath('ui-output.png') });
      record('uiOutput', { command: 'ui-probe', output: uiOutput, searchMatches: 1, uiPtyPid });

      await page.close();
      expect(page.isClosed()).toBe(true);
      expect(context.pages()).toHaveLength(0);
      await context.close();
      record('uiClosed', { pageClosed: true, remainingPages: 0 });
      await expect.poll(() => processWasReaped(uiPtyPid)).toBe(true);
      process.kill(backendPid, 0);
      record('uiPtyReaped', { uiPtyPid, backendPid });

      const clientArgs = [resolve('../examples/web-pty-client/verify.mjs'), '--ticket-stdin'];
      const client = spawn(process.execPath, clientArgs, { signal: AbortSignal.timeout(20_000) });
      const clientStarted = record('independentClientStarted', { executable: process.execPath, args: clientArgs, clientPid: client.pid });
      const independent = await runConsumer(client, handoff);
      expect(independent.origin).toBe(primary.origin);
      expect(independent.clientPid).toBe(client.pid);
      expect(independent.redeemedAt >= clientStarted).toBe(true);
      expect(independent.closed.sessionId).not.toBe(ui.opened?.sessionId);
      expect(independent.closed.pid).not.toBe(uiPtyPid);
      expect(independent.reopened.exit.code).toBe(7);
      process.kill(backendPid, 0);
      record('independentClientFinished', { backendPid, ...independent });

      const oldCookie = await fetch(primary.origin, { headers: { Cookie: `${firstCookie!.name}=${firstCookie!.value}` } });
      await oldCookie.body?.cancel();
      expect(oldCookie.status).toBe(401);
      record('formerBrowserCookieRejected', { status: oldCookie.status });
    } finally {
      server.kill('SIGINT');
      if (!(await Promise.race([stopped, delay(3_000, null, { ref: false })]))) {
        server.kill('SIGKILL');
      }
      const [exitCode, signal] = await stopped;
      record('backendStopped', { exitCode, signal });
    }
  } finally {
    await writeFile(testInfo.outputPath('handoff.json'), `${JSON.stringify({ events }, null, 2)}\n`);
    await rm(runDir, { recursive: true, force: true });
  }
});
