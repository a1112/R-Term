# Terminal WebSocket v1

`rterm-web` serves one local PTY per authorized socket. The same handler serves
the Web UI, Tauri, and independent clients. The server owns the PTY, its size,
and its lifecycle. The native desktop keeps its existing in-process PTY access.

## Run the independent client

Run the example on macOS or Linux with Node.js 22 LTS or newer and an existing
`rterm-web` binary. Pass the binary's path to reuse any compatible build.

```sh
node examples/web-pty-client/verify.mjs ./target/debug/rterm-web
```

To build just the server if needed, run `cargo build --locked -p rterm-web`.
The example launches the normal binary on ephemeral loopback ports with a
temporary home and a fixed shell fixture. It needs no Web assets, browser,
Tauri window, or npm packages. It reports JSON with the observed HTTP status,
PTY output, row and column values, and exit events. A separate server leaves its
ticket untouched for 61 seconds so the check exercises real expiration.

## Authorize the client

1. Start `rterm-web`, for example with `rterm-web --listen 127.0.0.1:0`, and
   obtain the bootstrap URL from the launching process's `R-Term Web terminal`
   line. The `token` query value is a credential. Keep the URL and cookie out
   of logs and command-line arguments.
2. Send `GET /?token=<ticket>` within 60 seconds of server startup. Expect
   `307 Temporary Redirect` with `Location: /` and
   `Set-Cookie: rterm_web_auth=<value>; HttpOnly; Path=/; SameSite=Strict`.
   A program can capture the cookie with redirects disabled. The ticket is
   consumed once and the response is marked `Cache-Control: no-store`.
   Invalid, expired, and previously redeemed tickets return `401`.
3. Upgrade at `ws://<loopback-host>:<port>/api/v1/terminal`. Include
   `Cookie: rterm_web_auth=<value>` and the exact expected `Origin`. The default
   origin is `http://<loopback-host>:<port>` using the literal host and port in the
   bootstrap URL. The `Host` header must also match that listener. An existing
   development proxy can use the server's `--allowed-origin` option when needed.
   A missing cookie, incorrect cookie, or Host/Origin mismatch returns `403`
   before upgrade. An authorized upgrade at the session limit returns `429`.

The cookie grants the local terminal access of the server's OS user and can
open multiple sockets on that server until it shuts down or a handoff rotates
the cookie. Only share the bootstrap URL with a caller authorized for that
terminal. A client that calls this protocol uses the existing local authorization
and the `local-default` profile. The server accepts loopback listeners only.

## Hand off after closing the Web UI

The local launcher can opt in with `rterm-web --listen 127.0.0.1:0
--handoff-ticket`. It receives the regular `R-Term Web terminal` URL and one
`R-Term Web handoff` URL on stdout. Open the regular URL in the Web UI, then
close the page before passing the handoff URL to an authorized client. The
handoff URL becomes redeemable after the first exchange and expires 60 seconds
after issuance. Both use `GET /?token=<ticket>` and can be redeemed once.
Redeeming the handoff rotates the cookie for subsequent HTTP requests and
WebSocket upgrades. Any already open sockets keep their own PTYs until close.

To reproduce the handoff with the hosted product page, build `web/dist` and
`rterm-web`, then run the production browser test using a local Chromium.

```sh
RTERM_PRODUCTION_WEB_BINARY="$PWD/target/debug/rterm-web" \
  npm --prefix web run test:e2e:production -- --grep 'production Web hands off'
```

The browser test captures `handoff.json` and `ui-output.png` in the Playwright
results. It records the UI output, page closure, and old PTY teardown before it
launches `verify.mjs --ticket-stdin`. The independent process reads the fresh
URL from a pipe, redeems it, and opens a new PTY on the same listener. The
receipt reports the new session and exit without storing either credential.

## Wire messages

Send the first control message within five seconds of the WebSocket upgrade.
Controls are JSON WebSocket **text** messages. Terminal input and output are
WebSocket **binary** messages containing raw PTY bytes. Output boundaries can
split lines and UTF-8 sequences. The server accepts up to 8 KiB of control
text and up to 64 KiB per incoming WebSocket message.

| Operation | Client sends | Server returns |
| --- | --- | --- |
| Open | `{"type":"open","protocol":1,"cols":80,"rows":24,"profile":"local-default"}` | `{"type":"opened","protocol":1,"sessionId":"<id>","cols":80,"rows":24}` with optional `shell` and `cwd`, then binary output |
| Input | A binary message, such as UTF-8 bytes for `probe\n` in the fixture | Binary PTY output. The fixture emits `rterm-output:control-v1`. |
| Resize | `{"type":"resize","cols":113,"rows":37}` | Applied asynchronously. The fixture uses `stty size` inside the PTY and reads `37 113` in rows-first order. |
| Close | `{"type":"close"}` | After teardown, an `exit` event and WebSocket close. The exit code and signal for termination vary by platform. |

The server accepts 2–500 columns and 1–300 rows. A natural shell exit sends the
same `exit` event, for example `{"type":"exit","code":7,"signal":null}`.
Disconnecting releases that socket's PTY. An authorized reconnect opens a fresh
PTY with a new session ID. The ID is informational in v1, which has no session
reattach or replay operation.

For example, sending protocol `2` gets an error such as
`{"type":"error","code":"UNSUPPORTED_PROTOCOL","message":"unsupported protocol version","fatal":true}`
followed by WebSocket close. An unsupported profile yields `UNKNOWN_PROFILE`.
Invalid sizes yield `INVALID_COLUMNS` or `INVALID_ROWS`. A full resize queue
can yield nonfatal `RESIZE_BACKPRESSURE`. A fatal error ends the session.

The [server route and authorization](../crates/rterm-web/src/server.rs),
[protocol types](../crates/rterm-web/src/protocol.rs), and
[independent client](../examples/web-pty-client/verify.mjs) are the source
references for an SDK or another consumer of this interface.
