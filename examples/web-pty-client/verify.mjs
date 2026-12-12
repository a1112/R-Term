import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { on, once } from 'node:events';
import { chmod, copyFile, mkdir, mkdtemp, rm } from 'node:fs/promises';
import { request } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';

const endpoint = '/api/v1/terminal';
const open = { type: 'open', protocol: 1, cols: 80, rows: 24, profile: 'local-default' };
const cookieName = 'rterm_web_auth';
const deadline = () => AbortSignal.timeout(8_000);
const binary = resolve(process.argv[2] ?? 'target/debug/rterm-web');

async function withServer(workDir, shell, useServer) {
  await mkdir(workDir);
  const child = spawn(binary, ['--listen', '127.0.0.1:0', '--web-root', workDir, '--max-sessions', '1'], {
    cwd: workDir,
    env: { HOME: workDir, XDG_CONFIG_HOME: workDir, SHELL: shell, PATH: '/usr/bin:/bin', LC_ALL: 'C' },
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  const lines = createInterface({ input: child.stdout });
  const exited = new Promise((done) => child.once('close', (code) => done({ code })));
  try {
    const [line] = await Promise.race([
      once(lines, 'line', { signal: deadline() }),
      once(child, 'close').then(() => { throw new Error('rterm-web stopped before providing a ticket'); }),
    ]);
    const match = /^R-Term Web terminal: (http:\/\/127\.0\.0\.1:\d+\/\?token=[A-Za-z0-9_-]+)$/.exec(line);
    assert.ok(match, 'expected a loopback bootstrap URL');
    return await useServer(new URL(match[1]));
  } finally {
    lines.close();
    child.kill('SIGINT');
    if (!(await Promise.race([exited, delay(3_000, null, { ref: false })]))) {
      child.kill('SIGKILL');
      await exited;
    }
  }
}

async function bootstrap(ticket) {
  const response = await fetch(ticket, { redirect: 'manual', signal: deadline() });
  await response.body?.cancel();
  return response;
}

function rejectedUpgrade(origin, extraHeaders) {
  return new Promise((done, fail) => {
    const upgrade = request(new URL(endpoint, origin), {
      signal: deadline(),
      headers: {
        Connection: 'Upgrade',
        Upgrade: 'websocket',
        'Sec-WebSocket-Version': '13',
        'Sec-WebSocket-Key': randomBytes(16).toString('base64'),
        Origin: origin,
        ...extraHeaders,
      },
    }, (response) => {
      response.resume();
      done(response.statusCode);
    });
    upgrade.on('upgrade', (response, connection) => {
      connection.destroy();
      done(response.statusCode);
    });
    upgrade.on('error', fail);
    upgrade.end();
  });
}

async function withTerminal(origin, cookie, consume) {
  const url = new URL(endpoint, origin);
  url.protocol = 'ws:';
  const socket = new WebSocket(url, { headers: { Origin: origin, Cookie: cookie } });
  socket.binaryType = 'arraybuffer';
  const failures = new AbortController();
  const signal = AbortSignal.any([deadline(), failures.signal]);
  socket.addEventListener('error', () => failures.abort(new Error('WebSocket error')), { once: true });
  const messages = on(socket, 'message', { signal, close: ['close'] });
  const decoder = new TextDecoder();
  let output = '';
  let closeEvent;
  socket.addEventListener('close', (event) => { closeEvent = event; }, { once: true });
  try {
    await once(socket, 'open', { signal });
    return await consume({
      control: (command) => socket.send(JSON.stringify(command)),
      input: (text) => socket.send(Buffer.from(text)),
      async nextControl() {
        const { value } = await messages.next();
        assert.equal(typeof value?.[0].data, 'string', 'expected a JSON control frame');
        return JSON.parse(value[0].data);
      },
      async nextOutputLine() {
        while (!output.includes('\n')) {
          const { value } = await messages.next();
          assert.ok(value?.[0].data instanceof ArrayBuffer, 'expected binary PTY output');
          output += decoder.decode(value[0].data, { stream: true });
        }
        const newline = output.indexOf('\n');
        const line = output.slice(0, newline).replace(/\r$/, '');
        output = output.slice(newline + 1);
        return line;
      },
      async expectClosed() {
        assert.ok((await messages.next()).done && closeEvent?.wasClean, 'expected a clean WebSocket close');
      },
    });
  } finally {
    await messages.return();
    socket.close();
  }
}

async function startPty(terminal) {
  terminal.control(open);
  const { type, protocol, cols, rows, sessionId } = await terminal.nextControl();
  assert.deepEqual({ type, protocol, cols, rows }, { type: 'opened', protocol: 1, cols: 80, rows: 24 });
  assert.ok(sessionId);
  const ready = /^ready:([1-9]\d*)$/.exec(await terminal.nextOutputLine());
  assert.ok(ready, 'the fixture requires an actual PTY');
  return { sessionId, pid: Number(ready[1]) };
}

async function sizeLine(terminal) {
  terminal.input('size\n');
  return terminal.nextOutputLine();
}

async function verifySession(ticket) {
  const response = await bootstrap(ticket);
  assert.equal(response.status, 307);
  const redeemedAt = new Date().toISOString();
  assert.equal(response.headers.get('location'), '/');
  const setCookie = response.headers.get('set-cookie');
  const cookie = setCookie?.split(';', 1)[0];
  assert.ok(cookie?.startsWith(`${cookieName}=`) && !cookie.endsWith(ticket.searchParams.get('token')));
  const replay = await bootstrap(ticket);
  assert.equal(replay.status, 401);
  assert.equal(replay.headers.get('set-cookie'), null);

  const denied = {
    withoutCookie: await rejectedUpgrade(ticket.origin, {}),
    wrongOrigin: await rejectedUpgrade(ticket.origin, { Cookie: cookie, Origin: 'http://127.0.0.1:1' }),
    wrongHost: await rejectedUpgrade(ticket.origin, { Cookie: cookie, Host: 'localhost' }),
  };
  assert.deepEqual(denied, { withoutCookie: 403, wrongOrigin: 403, wrongHost: 403 });
  const wrongVersion = await withTerminal(ticket.origin, cookie, async (terminal) => {
    terminal.control({ ...open, protocol: 2 });
    const error = await terminal.nextControl();
    assert.equal(error.type, 'error');
    assert.equal(error.code, 'UNSUPPORTED_PROTOCOL');
    assert.equal(error.fatal, true);
    await terminal.expectClosed();
    return error.code;
  });
  const closed = await withTerminal(ticket.origin, cookie, async (terminal) => {
    const { sessionId, pid } = await startPty(terminal);
    terminal.input('probe\n');
    const output = await terminal.nextOutputLine();
    assert.equal(output, 'rterm-output:control-v1');
    const initial = await sizeLine(terminal);
    assert.equal(initial, 'size:24 80');
    terminal.control({ type: 'resize', cols: 113, rows: 37 });
    let resized = await sizeLine(terminal);
    // Resize and input use separate queues. Read the PTY until the resize is visible.
    for (let attempt = 0; resized === initial && attempt < 30; attempt += 1) {
      await delay(25);
      resized = await sizeLine(terminal);
    }
    assert.equal(resized, 'size:37 113');
    terminal.control({ type: 'close' });
    const exit = await terminal.nextControl();
    assert.equal(exit.type, 'exit');
    await terminal.expectClosed();
    assert.throws(() => process.kill(pid, 0), { code: 'ESRCH' });
    return { sessionId, pid, output, initial, resized, exit, ptyReaped: true };
  });
  const reopened = await withTerminal(ticket.origin, cookie, async (terminal) => {
    const { sessionId } = await startPty(terminal);
    assert.notEqual(sessionId, closed.sessionId);
    terminal.input('exit\n');
    const exit = await terminal.nextControl();
    assert.deepEqual(exit, { type: 'exit', code: 7, signal: null });
    await terminal.expectClosed();
    return { sessionId, exit };
  });
  return { origin: ticket.origin, redeemedAt, bootstrap: response.status, replay: replay.status, denied, wrongVersion, closed, reopened };
}

async function verifyPipedTicket() {
  const lines = createInterface({ input: process.stdin });
  try {
    const [line] = await once(lines, 'line', { signal: deadline() });
    const match = /^http:\/\/127\.0\.0\.1:([1-9]\d{0,4})\/\?token=[A-Za-z0-9_-]+$/.exec(line);
    assert.ok(match && Number(match[1]) <= 65535, 'expected a loopback bootstrap URL on stdin');
    return await verifySession(new URL(line));
  } finally {
    lines.close();
  }
}

async function verifyIsolatedServer() {
  const workRoot = await mkdtemp(join(tmpdir(), 'rterm-web-pty-'));
  try {
    const fixture = join(workRoot, 'pty-fixture.sh');
    await copyFile(new URL('./pty-fixture.sh', import.meta.url), fixture);
    await chmod(fixture, 0o700);
    return await withServer(join(workRoot, 'expiry'), fixture, async (unusedTicket) => {
      const verifyExpiryAt = performance.now() + 61_000;
      const live = await withServer(join(workRoot, 'live'), fixture, verifySession);
      console.error('PTY and authorization checks passed. Waiting for the untouched ticket to expire.');
      await delay(Math.max(0, verifyExpiryAt - performance.now()));
      const expired = await bootstrap(unusedTicket);
      assert.equal(expired.status, 401);
      assert.equal(expired.headers.get('set-cookie'), null);
      return { ...live, unusedExpiredTicket: expired.status };
    });
  } finally {
    await rm(workRoot, { recursive: true, force: true });
  }
}

const result = process.argv[2] === '--ticket-stdin' ? await verifyPipedTicket() : await verifyIsolatedServer();
console.log(JSON.stringify({ protocol: 1, clientPid: process.pid, ...result }, null, 2));
