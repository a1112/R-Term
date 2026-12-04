# Native Release Packages

Use this guide to assemble and smoke-test an unsigned native archive from a
local R-Term build. Run the assembly and smoke commands from the repository
root. See [reproducible local assembly](#reproducible-local-assembly).

## Current CI and release template

`R-Term independence` is the repository's sole active workflow. Pushes to
`main` and pull requests run repository, PTY, SSH, native-window and package
contract checks on Windows, macOS and Linux. A separate Ubuntu job runs Web
lint, unit tests and build. [Active workflow](../.github/workflows/windows.yml)

The six-target packaging matrix, fixed-runner performance, signing,
attestation and publication jobs are retained under `docs/trial/legacy-workflows/`
as a historical release template. [Archived Release template](trial/legacy-workflows/release.yml)

## Verification status (2026-08-02)

The historical Windows x64 run assembled an unsigned ZIP, extracted it to a
separate directory and passed packaged-binary smoke on code baseline
`83ade73a9d11e165dc66e82e8f6ca1b910c2946c`. Its manifest records
`source_commit=local`. The Linux OpenSSH service guards added in `f02acff6`
passed local static verification. That record leaves five other platform
targets and exact-commit release provenance open. See the
[verification ledger](production-parity-verification.md) and
[performance baseline](performance-baseline.md).

## Package

The archived build and attestation matrices use these six stable artifact names.
For unsigned local assembly, insert `-unsigned` before the archive extension.

- `R-Term-windows-x64.zip`
- `R-Term-windows-arm64.zip`
- `R-Term-linux-x64.tar.gz`
- `R-Term-linux-arm64.tar.gz`
- `R-Term-macos-x64.tar.gz`
- `R-Term-macos-arm64.tar.gz`

Every unpacked package contains the common files below.

- the native executable and platform console launcher
- `README.md`
- `LICENSE` and `NOTICE`
- `examples/rterm-profiles.toml`
- `licenses/fonts/`, with the licenses and provenance manifest for the embedded
  deterministic Noto subsets
- `manifest.json`, recording package/version, artifact format, Rust and runtime
  targets, PTY backend, executable path, signing state, required files, and each
  payload file's relative path, size, and SHA-256
- `SHA256SUMS`, covering every package file except itself

Windows packages provide `rterm.exe` and `rterm-console.cmd`. Linux packages
provide `rterm` and `rterm-console.sh`. macOS packages provide
`R-Term.app/Contents/MacOS/rterm`, a root CLI launcher, and
`rterm-console.sh`; the bundle `Info.plist` names the same executable and version.
The POSIX packager also includes the bundled Zsh syntax-highlighting license.

## Release Triggers

The archived template records manual dispatch on the default branch for
unsigned artifacts and a `v*` tag path for protected publication. It also has
a Stage 7-only dispatch option. Unsigned archives carry the `-unsigned` suffix
and `manifest.json` records `signing.unsigned: true`. The template's publish
job accepts the six stable signed assets and their verification files.
[Archived triggers and jobs](trial/legacy-workflows/release.yml)

Reactivating the template requires checking it against current package outputs.
For example, the archived Windows signing job searches for `rterm-app.exe`,
while the local packager writes `rterm.exe`. Hosted certification also requires
a fingerprinted performance runner, protected baseline variables, reviewers,
signing credentials, attestation permissions and a `v*` tag ruleset limiting
creation to authorized release maintainers and commits on the protected default
branch. The template gives `contents: write` only to its publish job. See the
[Windows signing template](trial/legacy-workflows/release.yml#L803) and
[Windows packager](../scripts/ci/package-native.ps1).

## Verification Gates

The local smoke scripts check the unpacked `manifest.json`, required files,
executable modes where applicable and `SHA256SUMS`. They run the process harness
self-test, packaged `version --json`, launcher preflight and a ten-frame native
GPU/PTY integration test. The integration test launches the unpacked executable
through `RTERM_TEST_APP_EXECUTABLE`. SSH-enabled builds also run OpenSSH loopback.
With the default local-only build, the smoke scripts check that SSH, SFTP and SCP
report disabled support. See the [POSIX smoke script](../scripts/ci/package-smoke.sh)
and [Windows smoke script](../scripts/ci/package-smoke.ps1).

The archived Release template records the additional hosted gates. Fixed-runner
performance uses two warmups, seven measured samples, absolute budgets and the
10% same-machine median limit. Protected jobs cover Windows Authenticode, Linux
cosign, macOS signing, notarization and stapling, final package smoke, SBOM,
provenance and publishing. See the [fixed-runner baseline](performance-baseline.md)
and [release template](trial/legacy-workflows/release.yml).

From the unpacked directory, use `doctor --json`, `self-test --json` and
`bench --json` for additional diagnostics. `doctor` reports terminal size,
child terminal environment, default shell and OpenSSH tool availability.
`self-test` checks local PTY output and can check OpenSSH tools when built with
SSH support. The deterministic terminal-runtime benchmark emits parser
throughput, p95 chunk latency, response count, visible output bytes, bell count,
scrollback lines and final cursor position, plus offscreen renderer p95 frame
time, rendered pixels, rendered pixel throughput, idle CPU usage, process
resident memory, virtual memory, and accumulated CPU time. It also exercises
the deterministic algorithmic gates and reports threshold failures in
`threshold_violations`. Fixed-runner certification applies the timing, idle CPU
and RSS budgets to measured medians. The 16 ms render budget measures the
offscreen `PixelRenderer` proxy.
The packaged launcher preflight proves that each platform launcher resolves only
the executable inside the same unpacked package.

## Reproducible local assembly

The assembly scripts accept an already-built native binary, create the package
directory, generate `manifest.json` and `SHA256SUMS`, and write the complete
archive beside that directory. Use the [Windows packager](../scripts/ci/package-native.ps1)
or the [POSIX packager](../scripts/ci/package-native.sh).

For a local Windows x64 archive, build, assemble, extract, then run smoke against
the extracted directory.

```powershell
cargo build --locked --release -p rterm-app --bin rterm
./scripts/ci/package-native.ps1 `
  -Binary ./target/release/rterm.exe `
  -PackageRoot ./dist/R-Term-windows-x64-unsigned `
  -ArtifactName R-Term-windows-x64-unsigned.zip `
  -RuntimeTarget windows-x86_64 `
  -PtyBackend windows-conpty `
  -Version 0.1.0 `
  -Unsigned
New-Item -ItemType Directory ./dist/local-smoke
Expand-Archive `
  -LiteralPath ./dist/R-Term-windows-x64-unsigned.zip `
  -DestinationPath ./dist/local-smoke
./scripts/ci/package-smoke.ps1 `
  -PackageRoot ./dist/local-smoke/R-Term-windows-x64-unsigned `
  -ExpectedTarget windows-x86_64 `
  -ExpectedPtyBackend windows-conpty `
  -ExpectedArtifactName R-Term-windows-x64-unsigned.zip `
  -ExpectedUnsigned
```

The POSIX scripts expose the corresponding `--binary`, `--package-root`,
`--artifact-name`, `--runtime-target`, `--pty-backend`, `--version`,
`--unsigned` and `--expected-*` flags. Extract the archive first and pass the
extracted package directory as `PackageRoot` or `--package-root`. Cargo may
compile the Rust integration-test harness. `RTERM_TEST_APP_EXECUTABLE` points
the harness to the validated executable inside that unpacked artifact.

## Console Startup After Download

After extracting the ZIP, use these commands to check the default local package.

```powershell
.\rterm.exe doctor
.\rterm.exe version --json
.\rterm.exe self-test --json
.\rterm.exe bench --json --render-frames 30 --idle-ms 200
.\rterm.exe bench --json --workload ansi-scroll-query --bytes 1048576 --chunk-size 8192 --render-frames 30 --idle-ms 1000 --min-throughput-bytes-per-sec 1048576 --max-chunk-p95-us 5000 --max-render-frame-p95-us 16000 --max-idle-cpu-percent 3 --max-process-memory-bytes 268435456
.\rterm.exe console
.\rterm-console.cmd
.\rterm.exe local
```

To include SSH, SFTP and SCP, add `--features transfer-tools` to the build
command before assembly. The following examples require that build and the
relevant OpenSSH tools or connection setup.

```powershell
.\rterm.exe ssh ops@example.com
.\rterm.exe ssh -p 2222 -i C:\Users\ops\.ssh\id_ed25519 -l ops example.com
.\rterm.exe ssh ops@example.com uptime -p
.\rterm.exe ssh --target prod --preflight
.\rterm.exe sftp ops@example.com
.\rterm.exe sftp -P 2222 -i C:\Users\ops\.ssh\id_ed25519 ops@example.com
.\rterm.exe sftp -F C:\Users\ops\.ssh\prod_config -o ProxyJump=bastion prod
.\rterm.exe sftp -J bastion -C -vv prod
.\rterm.exe sftp -l 4096 prod
.\rterm.exe sftp -b batch.txt -B 32768 -R 64 prod
.\rterm.exe scp local.txt ops@example.com:/tmp/remote.txt
.\rterm.exe scp app.log audit.log ops@example.com:/tmp/logs/
.\rterm.exe scp -l 4096 local.txt prod:/tmp/remote.txt
.\rterm.exe scp -p local.txt prod:/tmp/remote.txt
.\rterm.exe scp -R -s local.txt prod:/tmp/remote.txt
.\rterm.exe scp -P 2222 -i C:\Users\ops\.ssh\id_ed25519 -r logs ops@example.com:/tmp/logs
.\rterm.exe scp -F C:\Users\ops\.ssh\prod_config -o ProxyJump=bastion local.txt prod:/tmp/remote.txt
.\rterm.exe scp -J bastion -C -vv local.txt prod:/tmp/remote.txt
.\rterm.exe scp -O -T -B local.txt prod:/tmp/remote.txt
.\rterm.exe scp ops@example.com:/tmp/remote.txt local.txt
.\rterm.exe scp ops@example.com:/var/log/app.log ops@example.com:/var/log/audit.log logs
.\rterm.exe scp ops@example.com --upload local.txt /tmp/remote.txt
.\rterm.exe ssh -F C:\Users\ops\.ssh\prod_config -o ProxyJump=bastion prod
.\rterm.exe ssh -J bastion -C -vv prod
.\rterm.exe ssh -T -W db.internal:5432 prod
.\rterm.exe ssh -E ssh-debug.log -Q cipher prod
.\rterm.exe ssh -L 127.0.0.1:15432:db.internal:5432 -D 127.0.0.1:1080 -N prod
.\rterm.exe ssh --native --trust-on-first-use --host example.com --user ops --agent
```

## GPU backend memory matrix

The Windows GPU backend memory matrix is a report-only diagnostic. It launches
fresh 80x24 windows at the benchmark-only 100% DPI scale for the CPU, DX12,
Vulkan, and GL probes. A GPU result is accepted only when the final renderer is
GPU and the reported backend exactly matches the requested backend; unsupported
initialization and renderer/backend fallback are retained as explicit probe
failures in `aggregate.json`. The 45 MiB comparison is evidence for backend
attribution and is not a shared pull-request gate.

Keep build outputs and evidence off a space-constrained workspace drive. For
example, from the repository root on Windows:

```powershell
$env:CARGO_TARGET_DIR = 'L:\rterm-targets\stage7-release-certification'
./scripts/ci/run-gpu-backend-memory-matrix.ps1 `
  -Profile release `
  -Warmups 5 `
  -Samples 30 `
  -OutputDirectory 'L:\rterm-evidence\gpu-backend-memory-matrix'
```

The command builds with Cargo's locked dependency graph unless `-SkipBuild` is
passed. Every measured launcher process writes one JSON document beneath
`raw/<probe>-NN.json`; the deterministic summary is `aggregate.json`.

`-AppPath` and `-LauncherPath` are test-only injection points and require
`-SkipBuild`. Evidence produced with them records `binary_source = "override"`
and `certification_eligible = false`; it cannot support Stage 7 or fixed-runner
certification. Normal runs record `binary_source = "cargo-target"`, but are
eligible only for the release profile with at least 5 warmups and 30 measured
runs. Eligibility metadata does not by itself certify a run.

## Release Indicators

Use these indicators to decide whether a build is ready for a wider console
pilot:

- Package build and smoke pass for each intended target at the exact candidate
  commit. Hosted tag evidence becomes available after the reviewed template and
  its protected prerequisites are active.
- Package identity: packaged `version --json` reports the expected version and
  backends.
- Startup health: packaged `doctor --json` exits successfully.
- Local PTY and tool health: packaged `self-test --json` captures the expected
  PTY marker from a child process and verifies that `ssh -V`, `sftp -h`, and
  `scp -h` can launch.
- Benchmark baseline: packaged `bench --json` reports terminal-runtime
  throughput, p95 chunk processing latency, visible output bytes, response
  count, bell count, scrollback lines, and final cursor position from a
  deterministic ANSI/CSI/OSC workload, plus offscreen render frame p95 and
  rendered pixel throughput from `PixelRenderer`, plus idle CPU usage,
  process resident memory, virtual memory, and accumulated CPU time from the
  current process resource sampler. Protected fixed-runner certification
  enforces approved absolute budgets and rejects medians that regress by more
  than 10% from a fingerprint-matched same-machine baseline.
- Profile readiness: packaged profile checks validate bundled profiles and
  verify that the native-window smoke profile resolves `--metrics-json`.
- Console coverage: explicit `console` launcher, local shell, positional
  `[USER@]HOST` SSH/SFTP/SCP launches, SSH trailing remote commands, SCP
  `HOST:PATH` single-source and multi-source upload/download operands, common
  OpenSSH short options (`ssh -p/-l/-i/-J/-F/-o/-4/-6/-A/-a/-C/-q/-v/-L/-R/-D/-N`,
  SSH control options `-B/-b/-c/-E/-e/-I/-m/-O/-P/-Q/-S/-W/-w/-f/-G/-g/-K/-k/-M/-n/-s/-T/-t/-X/-x/-Y/-y`,
  `sftp -P/-i/-J/-F/-o/-4/-6/-A/-a/-C/-q/-v/-l/-b/-B/-R/-D/-S/-s/-X/-c`, and
  `scp -P/-i/-J/-F/-o/-4/-6/-A/-a/-C/-q/-v/-l/-3/-O/-T/-B/-p/-R/-s/-D/-S/-X/-c/-r`),
  OpenSSH config targets, profiles, metrics, and native russh startup remain
  covered by workspace tests.
- Runtime observability: console sessions can emit `--metrics` or
  `--metrics-json`; native-window sessions can report PTY, render, input, and
  terminal-damage metrics, plus snapshot damage-update and full-rebuild counts;
  native-window render metrics also split full and dirty frame paths;
  non-interactive parser runs can emit `bench --json`.
- Safe startup: `--preflight` is available for console/local, SSH, SFTP, and
  SCP profile or direct launches.
