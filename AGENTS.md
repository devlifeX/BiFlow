# BiFlow agent rules

Follow these rules in every change. If a rule is missing or a new failure mode appears, update this file in the same change.

## Done gate (hard rule)

A change is **not done** until the parts you touched build and test with **zero failures and zero warnings from project code**. Do not report the task complete, skip the gate, or leave a warning or red command.

**Commits are gated.** `.githooks/pre-commit` runs the CI-mirror checks
(`cargo fmt --all --check`, workspace Clippy with `-D warnings`, workspace
tests, `cargo deny check`, `pnpm check`) on the areas a commit touches.
Activate it once per clone with `git config core.hooksPath .githooks`.
Never commit with `--no-verify` to skip a failing check; fix the failure.
A red GitHub Actions run on a plain push is a process failure, not bad luck.

After every change, run only what that change affects:

1. Frontend (TypeScript, UI, scripts, or package manifests): `pnpm check` and `pnpm build`
2. Rust (`.rs`, crate `Cargo.toml`, or `Cargo.lock`): `cargo test -p <crate>` and `cargo clippy -p <crate> --all-targets -- -D warnings` for each **changed workspace crate**. Cargo already rebuilds only dirty units. Do **not** `cargo clean`. Do **not** run `cargo test --workspace` and `cargo build --workspace` after every task.
3. Rust formatting: after any `.rs` change, run `cargo fmt --all --check` **before** reporting the change done. Clippy and tests do not prove rustfmt. If the check fails, apply `cargo fmt --all` and re-check. CI runs this first on Linux and Windows.
4. User-visible UI (layout, chrome, Dashboard, Diagnostics, Settings, or any screen in `docs/screenshots/`): refresh the README shots in the same change with `BIFLOW_CAPTURE_README=1 pnpm exec playwright test e2e/readme-screenshots.spec.ts`. Update README alt text if a shot's subject changed. A UI change is not done while the landing-page images still show the previous layout.

If many crates or workspace dependencies changed, use one incremental `cargo test --workspace` plus `cargo clippy --workspace --all-targets -- -D warnings`. Do not follow them with a second full `cargo build --workspace`.

If Node, pnpm, or Cargo is missing, install it first (see `./build.sh`) and re-run. A missing toolchain is not a pass.

If a required command fails or emits a warning from project code, fix it in the same change and re-run that command. Do not hide warnings with a broad `allow`; a narrow suppression is acceptable only when the condition is intentional and documented at the suppression site. Hundreds of `Compiling` lines mean a cold `target/` cache, not a required full rebuild.

## Testing

- Add or update an **e2e test** for every primary user flow (install missing apps, connect/disconnect, cloud rule sync, custom direct rules, diagnostics DIRECT vs VPN).
- Add or update **unit tests** for core logic (Rust crates, especially `iran-split-core`, rules, and installers) and UI logic (store, mock transport, React screens).
- `pnpm test` runs UI unit tests. `cargo test --workspace` runs core unit tests. `pnpm test:e2e` runs Playwright against the mock UI.
- Do not merge a behavior change that has no covering unit test, and do not add a primary flow without an e2e assertion.

## Rust diagnostics

- Read the current per-user `biflow/debug.log` first when diagnosing a runtime report. It is permanent newline-delimited JSON across application sessions and is also included by **Diagnostics → Export**. Do not assume it exists before the app has launched, and do not commit a generated `debug.log`.
- Every new or changed desktop user action, background task, platform/helper boundary, warning, ignored failure, and error path in Rust must emit structured `tracing` events that reach `debug.log`. Reuse the command trace helpers in `src-tauri/src/diagnostics.rs` at Tauri boundaries. The separately privileged helper must emit the same safe fields to its service journal; the desktop records each helper request and result in `debug.log` without making the root service write into a user's data directory.
- A command or check that repeats on a timer uses `diagnostics::trace_poll` or `record_poll`, which log only a change of outcome (ADR 0143). Never put `trace_action` or an `info!` success event on a timer.
- Action events must identify `event`, `section`, `initiator`, `cause`, and `trace_route`; use a stable operation/request UUID as `trace_id` when available. Never log passwords, controller secrets, tokens, credentials, subscription links, raw URLs, full settings, direct-rule values, diagnostic targets, or unredacted user content.
- Do not ignore fallible Rust operations with `let _ =` unless failure is provably irrelevant. Log the warning/error and cause when execution continues, and preserve a regression test for diagnostic lifecycle, redaction, and file-size behavior.
- `debug.log` stays in append mode across process launches and is flushed after every event. Do not truncate, rotate, cap, or delete it automatically on startup or shutdown. Only the explicit Diagnostics delete action clears its contents; it must keep the active file handle usable and resume logging immediately.
- Every `debug.log` must carry an `environment.snapshot` event (ADR 0110): OS and build, firewall and security products, other VPN/proxy processes and tunnel adapters, default routes, system/WinHTTP/env proxies, listeners on BiFlow and client ports, kubeconfig cluster routing, and `findings`. It is logged at startup, on Connect, on Running/Degraded/Error transitions, after Diagnostics delete, when the file is recreated after an outside delete, and on export (`environment.json`). Log only classes (`loopback`, `private`, `public_ip`, `domain`) and ports, never addresses, hostnames, usernames, or the full process list. The snapshot also carries functional state: the stack and helper (version included), Hiddify's real service mode and inbound ports, the OpenVPN binary and `.ovpn` profile audit, clock skew, and policy routing. It is also logged on Pause and Disconnect. When a new host-specific or functional failure is diagnosed, add the signal that would have exposed it to `src-tauri/src/environment/` and a `findings` entry in the same change. Collector parsers live in `linux.rs`/`windows.rs` and are unit-tested on every host.

## Errors and lessons

- When you hit an error and fix it, record the cause and the fix under [Lessons](#lessons) so the next agent does not repeat it.
- Prefer a regression test alongside the lesson.

## Architecture decisions

- Record non-obvious choices as ADRs in `docs/adr/`.
- After each behavioral or architectural change, add a new ADR or update the existing one. Keep `docs/adr/README.md` current.

## UI design system (hard rule)

- `docs/DESIGN.md` is the binding UI contract: compact card density, the
  footer-button pattern for action cards, equal-height tiles, usage-ordered
  sections, horizontal rule-list rows, collapsible client cards, the shared
  per-client color palette, sticky apply banner, themed scrollbars, and the
  per-page boot skeleton.
- Read it before touching any component; do not regress a rule silently. If
  a rule must change, change `docs/DESIGN.md` in the same commit.

## Version

- The only version source is the `version` file in the repository root (semver `X.Y.Z`).
- Initial version is `1.0.0`. Increase it after every user-facing or process change (`1.0.1`, `1.1.0`, …).
- Do not edit version strings in `package.json`, `Cargo.toml`, or `tauri.conf.json` by hand. Run `pnpm version:sync` (also runs at the start of `pnpm check` and `pnpm build`) so those files follow `version`.
- Runtime UI and Tauri bootstrap read `version` directly (`__APP_VERSION__` / `include_str!`).

## Lessons

- A fresh checkout of 6.3.1 still locks `serde_json` 1.0.151. The advisory
  gate requires at least 1.0.157 for RUSTSEC-2026-0649, 0650 and 0659.
  Use a targeted Cargo update and keep the advisory checks enabled.

- Finish formatting frontend files before starting Playwright. Vite reloads
  the page on a formatter write, which can reset a running test to Home and
  detach its active control. Rerun the suite with stable sources.

- Applying URL extraction to a regex can silently pin a different site.
  Preserve escapes at both the form and store boundaries. Serialize the
  validated pattern as a string and deserialize with `try_from` because Serde
  rejects combining `transparent` and `try_from`. Verify the saved spelling,
  live connection matching and the vendored Mihomo parser (ADR 0145).

- Use a platform-native Hiddify path in dependency status fixtures and assert
  which file was selected. A Linux AppImage fixture on macOS only passed when
  a real Hiddify app was installed on the developer's host (ADR 0141).

- A settings recovery fixture must compare with an ordinary load of the saved
  settings. macOS normalizes the TUN name and DNS port on load, so comparing
  with the immediate save result fails even when recovery succeeds (ADR 0142).

- A Finder-launched application can have a different PATH from the terminal.
  Check both standard Homebrew prefixes for the OpenVPN CLI in the desktop,
  and refresh the check on window focus after installation. Track CLI
  presence separately from supported side-tunnel routing. Use the desktop's
  candidate list for environment snapshots and remove the old collector's
  `PathBuf` import when the list moves (ADR 0075).

- A path or a file that reaches the helper over IPC is attacker input, even
  from the authorized user: the helper is root and the desktop is not. "Regular,
  non-symlink file" is not trust. Check who can change the file and every
  directory above it (ADR 0141).
- Do not filter another program's config language with a list of bad words.
  OpenVPN quotes, includes, escapes, `setenv opt`, and closes an inline block on
  a prefix. Parse it once, allow a known list, and run the rendered copy.
- A dropped future is not a rollback. A timeout around a multi-step operation
  needs its own cleanup step and a test that asserts the released state, not
  only that the lifecycle lock cleared (ADR 0144).
- Returning Ok because "the same kind of operation is already busy" lets two
  callers run together. Serialize work that shares a prepared generation, and
  re-check the phase after waiting.
- Replacing an application folder deletes whatever the app keeps beside its
  executable. Hiddify's portable build stores subscriptions there. Read the
  upstream source for its data folder before removing the old one.
- Go encodes a nil slice as `null`. `#[serde(default)]` does not accept it, so
  an idle Mihomo produced "error decoding response body". Run the bundled
  binary with no traffic when writing a controller fixture.
- A permanent log plus a one-second poll grew to 4.8 GB. Measure bytes per
  minute with the window open when adding an event.
- Never print files from the side-tunnel data folder while diagnosing. They can
  hold VPN credentials; list names and sizes only. `NamedTempFile` is not
  deleted by a crash, so clear leftovers at startup.
- A runtime `cfg!(target_os = "macos")` branch changes what shared tests see on
  a Mac while Linux and Windows stay green. Give each platform list its own
  function and test that function by name on every host.
- `cfg(unix)` constants used by a shared type are dead code in the Windows
  library build. Run `cargo xwin clippy` after changing the helper.

- Hiddify can rename Linux release assets and wrap its Windows portable files
  in an outer directory. Verify the publisher's asset names and SHA-256 values,
  assert the real ZIP layout in the installer fixture, and publish the complete
  directory only after locating the executable. Stage explicit files after
  frontend verification because TypeScript rewrites its tracked build cache.
  Join filesystem path components separately in fixtures as well as native
  installer code so the path source contract passes on every host.
- Keep Hiddify executable inspection in the environment apps collector. Inline
  diagnostics for the misplaced ZIP push the shared environment collector over
  Clippy's line limit. Bind the path from `TempDir::keep` when retaining a
  failed rollback's backup.
- A spawned browser opener is not a successful handoff. Check the launcher exit
  status and pass Windows URLs as data to the system association resolver.
  Linux `xdg-open` can stay attached to the browser, so leave a still-running
  process alive after the handoff wait (ADR 0075).

- Parallel PRs can reserve the same ADR number and version. Keep both ADRs,
  renumber the incoming one, and sync the next version from the root
  `version` file after retaining the current main lockfile.
- A pinned fallback does not pin an installer that tries `releases/latest`
  first. Hiddify's automatic installer and manual fallback guide must use the
  same tested release on Linux and Windows (ADR 0139).

- The advisory database can make an unchanged lockfile fail the gate. Update
  vulnerable transitive crates through Cargo and replace unmaintained direct
  dependencies. The `chrono` migration must preserve RFC 3339 strings in
  existing rule files, cloud metadata, IPC, and diagnostic logs. Use fixed
  timestamps from the previous format in round-trip tests. Reuse the diagnostic
  UTC formatter because an inline formatter expanded the environment collector
  past Clippy's function-length limit (ADR 0138).

- `cfg(unix)` or a non-Windows fallback does not imply Linux desktop tools
  are available. macOS client download buttons must hand approved URLs to
  `/usr/bin/open`; use the Homebrew OpenVPN formula page for the CLI and
  verify command construction without opening a browser (ADR 0075).
- A working opener does not prove the download URL still works. Happ's
  old download page returned HTTP 403 on macOS. Verify the publisher's
  universal DMG through the final redirect and update both preset catalogs
  so the frontend destination and native allowlist agree (ADR 0074).

- A fixed sleep does not prove a child has installed its signal handler on a
  busy native runner. The graceful-stop fixture must read an explicit flushed
  readiness message after handler installation, keep the child alive through
  ignored signals, and assert the eventual SIGKILL status. Preserve the real
  graceful wait assertion; do not rerun the race or relax it into a false pass.
- A native collector's caller and shared command runner must have matching OS
  coverage. Adding a macOS `scutil` caller while retaining a Windows/Linux-only
  `run_command` cfg breaks the desktop on macOS even when the portable parser
  tests and helper/core cross-Clippy pass. Include macOS in the runner and its
  timeout constant's cfg policy; native desktop CI remains a required check.
- Configured DNS addresses do not prove usable resolution. A detached host can
  have no owned tunnel or proxy while its original resolver returns private
  answers for a public control name. Record answer classes, empty responses,
  lookup failures, and timeouts without logging names or addresses. A successful
  lookup is not proof of HTTP reachability, and intermittent HTTP success is not
  proof that a previous timeout was caused by DNS or the app (ADR 0137).
- Initialize a diagnostic fixture's top-level fields in its struct literal.
  Assigning them immediately after `Default::default()` fails strict Clippy's
  `field_reassign_with_default`, even when neighboring nested-field setup passes.
- Native packet-monitor text can carry a UTF-16 BOM. Detect its encoding before
  parsing a private diagnostic artifact; do not assume UTF-8 or treat a decoder
  failure as evidence about network behavior.

- A completed Stop already handed the original proxy client back. Its private
  baseline has been retired, so calling `stop_user_proxy` again during Quit or
  repeated Stop can mistake a retained child handle for ownership and kill the
  returned client behind an enabled system proxy. Verify absent capture and
  retry pending handoff without reclaiming the client. Cover Stop followed by
  Quit and by Stop, not only Quit directly from Running (ADR 0136).
- Give concurrent verification invocations distinct output files on Windows.
  PowerShell cannot truncate a gate log while an earlier process still owns its
  redirected handle; await completion before reusing that log path.

- Native Windows `MSFT_NetAdapter.AdminStatus` is numeric (Up=1, Down=2), not
  the formatted `Up`/`Down` text. Use native-shaped fixtures, skip an already
  disabled adapter, and reenable it before reconnect. Frame IO's five seconds
  is not a native lifecycle budget. Serialize the helper through the end of
  release so a timed-out Stop cannot disable a later Connect (ADR 0135).
- Launch detached installation scripts with the same known PowerShell runtime
  used to prepare them. A legacy Windows PowerShell child can inherit an
  incompatible module path and fail to find `Get-FileHash` before installation.

- Missing native inspection is not successful cleanup. Windows must not use
  `ifconfig` or a no-op adapter remover; verify its owned adapter, routes, and
  DNS with native commands. A disabled retained adapter must be reenabled before
  reconnect. On macOS, record the core's actual `utunN` with a per-launch UUID,
  retain incomplete DNS/device recovery after process exit, reject an empty live
  resolver, and run idempotent startup cleanup without requiring a controller.
  Exercise production scripts with mocked native commands so network regression
  tests cannot disconnect the developer (ADR 0134).
- PowerShell functions with `[Parameter]` already have common parameters.
  Declaring `ErrorAction` again breaks a native-command fixture before it tests
  behavior; shadow cmdlets with compatible parameter signatures.
- A LAN gateway is not proof of a DNS service. Do not replace restored macOS
  DHCP/static resolvers with a guessed gateway when native resolver state is
  delayed; retain the original recovery record and retry (ADR 0134).
- Apple-target Rust std alone cannot cross-check C dependencies from Windows.
  Use an Apple-target compiler; a Zig wrapper must translate cc-rs's
  `arm64-apple-macosx` target to `aarch64-macos`. PowerShell also does not expand
  wildcard path arguments for `rg`; pass the directory plus `-g` instead.

- Keep user-reported domains, URLs, account identifiers, and infrastructure out
  of documentation, example comments, test fixtures, and PR descriptions. Use
  generic wording, reserved example domains, or synthetic offline fixtures when
  a particular suffix is essential to a test.

- An unavailable original proxy client is an incomplete handoff, not a safe
  reason to delete its baseline. Keep the record, return a cleanup error, and
  allow Disconnect/Quit to retry after the client returns; never re-enable a
  dead proxy. Verify the owned process as well as the TUN before handoff, even
  when the helper reports cleanup complete. Expose pending restoration in Error
  diagnostics too (ADR 0133, 6.2.85).
- A queued retry initially retains the previous Error phase. Phase waiters must
  wait for lifecycle work to become idle before accepting a terminal phase or
  error; otherwise Restart/Disconnect immediately returns the old failure while
  its retry is still queued. Cover the actual Stop retry, not only direct
  shutdown, in cleanup regressions (ADR 0133).
- A missing Playwright download is not an e2e failure in application behavior.
  Install its pinned browser or select the installed test browser explicitly
  through `BIFLOW_CHROMIUM_PATH`, then rerun the failed test.

- A native DMG fixture must select its filesystem and use a unique volume name;
  do not depend on a runner's image-creation defaults. Preserve hdiutil exit
  status and stderr in fixture assertions. A generic attach assertion hid the
  upstream macOS failure while fork CI passed. Exercise the production attach
  helper in that test; bound attach/detach and retain staging on an unconfirmed
  detach rather than retrying arbitrary failures or deleting mounted paths
  (ADR 0131, 6.2.84).

- Reuse an existing `String` with `clone_from` when comparing a normalized
  Linux proxy snapshot. Its native Clippy cfg rejects assignment from `clone`,
  which the Windows workspace check cannot see (ADR 0132).

- Clearing a user's already-enabled local proxy during Connect is temporary
  ownership, not permission to discard their working network after Disconnect.
  Capture before launching clients, retain that first baseline, and hand it back
  only after verified TUN cleanup, only to a reachable loopback client, and only
  when the settings have not changed outside BiFlow. Never restore into Running
  or overwrite a corporate proxy/PAC choice. Keep a borrowed client alive and
  cover the live-proxy and dead-proxy cases separately (ADR 0132).
- An unused app must not clear a user proxy merely because Quit was requested.
  Cleanup only state the app took over; a helper's presence is not ownership.
- `BiFlow` in new Rust documentation needs Markdown backticks under strict
  Clippy. An old test requiring a clear call during an early cancelled Connect
  tested an implementation detail; assert preserved original proxy state instead.
  Environment finding fixtures must set `biflow.stack_phase`, which the finding
  policy actually consumes, rather than only the duplicate runtime snapshot.

- Relaunch helpers that append JSONL must use the diagnostic writer's flat
  event schema, including timestamp, level, and top-level event/action fields.
  A nested `fields` object makes the launch result invisible to the normal log
  reader; cover the actual JSON record shape in native tests (ADR 0131).

- A parameter used only by a macOS cfg branch cannot be underscore-prefixed:
  native Clippy rejects `used_underscore_binding`. Use its ordinary name and
  consume the operation ID in the shared structured installer event so every
  host compiles it without unused-variable warnings (ADR 0131).
- `gh pr edit` can require unrelated `read:org` scopes through its GraphQL
  metadata query. Update the PR through the repository REST endpoint with a
  structured JSON input file instead of expanding credential permissions.

- Fetch upstream main and compare the latest release before building a patch.
  An older feature branch can carry a higher version while missing later fixes.
  Base the patch on current main and preserve its accepted platform behavior.
- NSIS staging must use `$COMMONPROGRAMDATA`; `$PROGRAMDATA` is not a defined
  variable and silently corrupts the helper argument. Require the valid spelling
  and reject the retired token in installer contracts, then compile the generated
  installer with `/WX` before installing it (ADR 0130).
- Refreshing main does not refresh a lockfile's yanked releases. Replace
  `async-executor` 1.14.0 and `clipboard-win` 5.4.1 through `cargo update -p`
  when the advisory check flags them; do not add an advisory ignore.
- Repeated Quit requests must all prevent exit until owned network cleanup
  completes. Drain client maintenance and pending Connect, reject new actions,
  and retain cleanup errors for retry instead of exiting after a warning
  (ADR 0130). Clear recovery's operation ID before releasing its lifecycle lock,
  and cover the next user Pause so a successful repair cannot strand that lock.
- A controller can report a stale enabled TUN after sleep. Use native timer gaps
  and Windows unlock alongside persistent component failures, preserve idle
  intent, and exclude the health/recovery work itself from timer-gap detection.

- Failed installers must restore only a connection they actually paused. Track
  that intent explicitly for every package kind; the paused phase alone does not
  distinguish an installer pause from a user pause (ADR 0131). Update the
  diagnostic fields with that decision too; retaining the removed `kind` local
  in the recovery event breaks the desktop compilation.
- Update-flow e2e changes must keep the Pause readiness assertion enabled;
  only the repeated update action is disabled during restart. Broad replacement
  of `toBeEnabled()` assertions reverses that setup and breaks the primary flow.
- Scope About update assertions to its region: the network footer also has
  a `status` role, so a page-wide status locator matches two elements.

- macOS ships Bash 3.2, where expanding an empty array under `set -u` fails
  even after `array=()`. Guard optional build arguments with
  `${array[@]+"${array[@]}"}` and test signed/unsigned argument forwarding
  with `/bin/bash` on macOS. Chocolatey can return 503 without providing
  NSIS; retry a bounded number of times and verify `makensis /VERSION`
  before packaging. Wait for a release attempt to finish before retrying
  individual jobs, because retrying can cancel other active matrix jobs
  (ADR 0125). New verification commands in CI must also have a matching step
  in `scripts/ci-local.mjs`; they are not setup-only exemptions.

- macOS route parsers used only by native cleanup still compile in Linux and
  Windows library builds unless gated with `cfg(any(target_os = "macos", test))`.
  Keep their pure route-deletion tests running on every host. Update vulnerable
  lockfile dependencies instead of ignoring RustSec advisories. The updater is
  used only for signed downloads; keep its unused archive installer disabled so
  it cannot reintroduce a second, vulnerable ZIP dependency (ADR 0124).

- Copy native display preferences out of their mutex before `TrayIcon::set_title`.
  That operation can synchronously wait for the main thread; keeping the settings
  lock in an argument temporary can block a concurrent settings/shutdown action
  on that same thread (ADR 0119).

- Tauri's Linux tray `set_title` maps to AppIndicator's visible label, not just
  a tooltip. Reuse the existing icon for Ubuntu panel speeds and initialize the
  sampler after tray creation. A successful label submission does not prove a
  panel host rendered it; keep that distinction in diagnostics (ADR 0118).
  Backtick `AppIndicator` in Rust doc comments to satisfy Clippy's `doc_markdown`.

- UI Automation can return S_OK with a null child on a leaf. The generated
  windows-rs wrapper converts that null interface to `Error::empty()`, so
  matching an assumed E_POINTER hid a usable taskbar. Inspect the HRESULT
  and optional pointer at the narrow COM boundary; preserve actual errors.
  Cache the layout and properties together instead of querying Current values
  while Explorer replaces XAML nodes (ADR 0116).
- Python on a Windows host can default to cp1256. A `write_text()` containing
  arrows can truncate the destination before encoding fails. Use explicit
  UTF-8 and stage/replace files atomically, or use `apply_patch` for source edits.
- Bounding only Vitest maximum workers can conflict with its automatic
  minimum. Set both `VITEST_MIN_FORKS`/`VITEST_MAX_FORKS` and
  `VITEST_MIN_THREADS`/`VITEST_MAX_THREADS` when bounding workers.
- The mock transport stores settings in memory; page reload resets them.
  Assert settings retention across navigation in mock e2e tests and test disk
  persistence at `ConfigStore`, rather than expecting browser reload to prove it.
- A screenshot installer loop can count the final Install button before an
  earlier asynchronous install removes it, then wait forever clicking a vanished
  locator. Await the reduced button count after each install before looping.
- Windows can recycle an HWND after Explorer destroys a taskbar child. Check
  its owning thread before any write, hide, or destroy operation, and verify its
  parent before positioning it; `IsWindow` alone does not prove ownership.
- Mixed-case windows-rs SDK constants can trigger `non_upper_case_globals`
  when used in Rust patterns. Compare their values with an array's `contains`
  rather than suppressing the warning (ADR 0116).
- Windows dev-profile gate invocations must use native backslashes. A synthetic
  `E:/...` profile produced mixed separators in the existing diagnostics path
  contract test; rerun with `E:\...` rather than calling that gate a pass.
- Explorer's accessibility provider can transiently fail a taskbar snapshot.
  Hide on the failed layout, retry a bounded burst before backing off, and test
  eventual recovery rather than requiring uninterrupted attachment. Keep the
  safe snapshot-stage HRESULT in diagnostics (ADR 0116).

- A WSL target cache on a nearly full Windows system drive can expand the
  distro VHD and, together with WSL swap, exhaust C: during GTK compilation.
  Concurrent Vitest workers then fail allocation and WSL can return I/O errors.
  Put the Linux `CARGO_TARGET_DIR` on a drive with free space, keep Rust jobs
  bounded, and run frontend checks separately with `VITEST_MAX_FORKS` and
  `VITEST_MAX_THREADS` bounded on memory-constrained hosts. Re-run every failed
  gate after recovering the environment; do not call resource errors a pass.

- A path-policy test that calls `AppPaths::from_resolved_profile` creates data
  and cache directories. Fake absolute `/host/...` paths need root privileges
  on Linux and leak test state across runs. Use distinct production and
  development roots inside `tempfile::tempdir()` for every filesystem-writing
  fixture, even when only asserting path resolution (ADR 0115, 6.2.61).

- Moving platform helper paths left Linux-only tests in `lib.rs` referring to
  removed constants and `linux_helper_paths_with_overrides`, plus a duplicate
  `use super::*` that Windows never compiled. Keep constant assertions beside
  the constants in `platform_paths`, test explicit development overrides via
  the shared pure resolver on every host, and scan all cfg branches for the
  retired names. Run Linux tests and Clippy in WSL before committing Linux
  changes from Windows; a Windows workspace gate cannot validate Linux cfg
  (ADR 0115, 6.2.61).

- A source-contract scanner must consume a module's cfg attributes before
  scanning its first test. `cfg(test)` is not a platform restriction, and
  `cfg(any(windows, test))` runs on every test host. Keep an in-memory negative
  regression that restores the original Windows-only assertion in the first
  staging test, plus fixtures checking item scope and Windows-only exemptions
  (ADR 0115).

- A guard placed at the _caller_ of a privileged installer is not a guard on
  it. The development refusal lived only in the `install_helper` Tauri command,
  while `prepare_stack_start` calls `helper_install::install_helper` directly
  for a missing helper and for a version-mismatch reinstall — and the Windows
  placeholder pipe makes the helper read as unavailable, which steers Connect
  straight into the production SYSTEM installer. Put the refusal in the
  installer itself and pin it with a source contract that fails when a
  per-platform elevation routine is called from anywhere else.
- A test that asserts a predicate is not a test of the behavior. Checking
  `is_development()` proves nothing about whether a _route_ is refused; assert
  on the decision the installer actually consumes, and name the refused route in
  the message so the log identifies the caller.
- `cargo test` must pass **with `BIFLOW_DEV_PROFILE` set** as well as bare.
  That variable is the normal way this project is developed, so a unit test
  reading the process environment fails for exactly the developer most likely
  to run it. Give every policy a pure `*_for` core taking explicit inputs and
  assert on that; keep the `OnceLock` wrapper to one untested line.
- "Never use the production X" needs an explicit fallback, not the production
  default. Returning the installed Mihomo binary when no development override
  exists runs production's binary against development configuration while the
  dependency card claims everything is fine. Fall back inside the user's data
  root so the dependency reads as missing and `./dev.sh` is the fix.
- A reusable library must never substitute a relative path for a missing host
  directory. `dirs::config_dir()` returning `None` became `"."`, which would
  write the config document and the permanent `debug.log` beside the working
  directory. Fail loudly instead; only a development run may ignore the host
  directories, because it discards them anyway.
- A reusable library crate must never read `BIFLOW_DEV_PROFILE` itself.
  `ConfigStore::load` hid the environment read inside the one place that
  actually changed behavior (the Mihomo port/TUN remap), so isolation was
  untestable, uncontrollable by an embedder, and made `cargo test` depend on
  the ambient environment of the machine running it. Resolve profile identity
  once at an explicit process boundary into a `ResolvedProfile` and pass it
  down (ADR 0115). Related: the port/TUN remap is persisted and one-way, so a
  store that loads a document it previously isolated must not be expected to
  restore production identity — assert that the reload stays isolated instead.
- Profile identity was reconstructed independently in seven places, so
  `debug.log` and the config file agreed by coincidence rather than by
  construction. When two consumers must agree about a path, derive both from
  one policy and assert the agreement; a test comparing two independently
  computed paths proves nothing. `create_services` now also checks the open
  log against the resolved profile and records
  `profile.diagnostics_path_mismatch` (ADR 0115).
- A "this must never be used in development" placeholder still has to sit
  _outside_ the production tree. `C:\ProgramData\iran-split\runtime-dev-missing`
  looked obviously unreachable but nested inside the privileged runtime the
  installed app owns, so a later bug could have written there. Assert
  non-inequality **and** non-containment of the placeholder against the
  production location (ADR 0115).
- A `BIFLOW_DEV_PROFILE` run on Windows had no development override at all, so
  it isolated its config, ports, and TUN and then drove the installed SYSTEM
  helper, staging generations into the machine-wide privileged
  `C:\ProgramData\iran-split\staging`. `dev.sh` provisions a per-user
  transient helper on Linux only, so Windows has no real alternative — but
  "cannot isolate" must mean "report unavailable", never "inherit
  production". Point the pipe at an unreachable name and stage under the
  development profile instead (ADR 0115).
- An item defined `#[cfg(any(windows, test))]` _compiles_ on Linux, so a test
  asserting against a `WINDOWS_*` constant fails there on the value, not on the
  type. No host compiler catches that. Compare against the platform's own
  production constant, and keep a `WINDOWS_*` reference out of an
  unconditional test — a source contract catches it before CI does (ADR 0115).
- A discovery step upstream of a policy decision silently bypasses the policy.
  `first_existing(mihomo_candidates(..))` includes `PATH`, so it ran before
  the profile rule and returned a production `mihomo.exe`; testing the policy
  function in isolation proved nothing because the call order was the bug.
  Pass the _discovered_ result into the policy, and let only the profile
  override decide the answer (ADR 0115).
- A shell entrypoint that cannot share the Rust implementation is still a
  contract. `dev.sh` and `iran-split-config::profile` must agree on the
  variable names, the export ordering relative to `prepare_dev_helper`, and
  the `config`/`data`/`cache` subdirectory layout, or the helper and the app
  resolve different profiles. Pin all three in
  `scripts/dev-profile-contract.test.mjs`; strip comments first, or a
  documented variable satisfies the assertion.
- A delete-pending Windows `debug.log` can still pass `Path::exists()` while
  its append handle is open. Close the flushed handle before testing the
  path, reopen only in append mode, and keep the recreation signal so the
  environment snapshot is emitted again. Run the existing delete/recreate
  regression on Windows/Wine as well as Linux (ADR 0114).
- macOS users can share a primary group; socket mode 0660 does not authenticate
  one desktop UID. Use Tokio `UnixStream::peer_cred()` on both Unix backends,
  and accept only the configured UID or root (ADR 0114).
- `networksetup -setdnsservers` requires `Empty` to restore DHCP DNS. A bare
  service argument fails and leaves 127.0.0.1 configured after Mihomo stops.
  Persist the original DNS privately before changing it, retain it across
  helper restarts and failed restores, and propagate command failures.
  Regression-test partial rollback and retry on every host (ADR 0114).
- Read the helper version before passing its health Result by value; reading
  it after `helper_component(helper_result)` fails E0382 on both Linux and
  Windows. `helper_status` also returns a Result, so inspect its successful
  value before reading `version`. Keep ownership order identical in every
  platform backend and update cfg-Windows assertions when shared YAML changes.
- macOS install paths can contain quotes as well as spaces. Quote shell
  arguments first and encode the enclosing AppleScript string separately;
  replace helper.toml atomically with root ownership and mode 0600. DMG
  updates must copy the exact BiFlow.app before deleting the installed app,
  detach even after install failure, and never recursively delete a mount
  directory after failed detach (ADR 0114).

- `RuleManager` must publish a candidate rule document before replacing its
  in-memory copy. Mutating memory first leaves an unpublished revision visible
  after a failed atomic rename; a restart then silently loses the change.
  Block the destination with a directory in a cross-platform regression test
  (ADR 0097).
- GitHub Releases asset names and HTTPS downloads do not authenticate update
  bytes. Require an exact version/architecture asset, a matching signed Tauri
  manifest, and signature verification before pausing the stack. Sign `.deb`
  in addition to AppImage/NSIS and fail closed when a signed manifest is stale
  or missing; keep raw updater errors/URLs out of `debug.log` (ADR 0098).
- An upgrade guard is a persistent recovery record, not a best-effort hint.
  Abort before pausing the stack if it cannot be recorded; never delete it
  before confirming the protected rule document survived. Preserve a missing
  document warning across repeated app launches (ADR 0098).
- A multiline YAML or JavaScript patch can be functionally correct yet fail
  the strict `pnpm check` formatting gate. Run Prettier on touched files, then
  re-run the full check; never interpret formatting warnings as a pass.

- Never merge extras into Chocolate4U snapshots. Extra CIDRs need
  containment-diff against `iran-networks.txt` plus a first-party CDN page
  or an Iranian ASN; RIPEstat IR leftovers are often announced from
  LeaseWeb/OVH and must not be unioned into DIRECT (ADR 0084).
- Tehran Index sector HTML under-counts the registry. Harvest
  `https://tehranindex.com/companies` (and remaining live sector slugs)
  before concluding a non-`.ir` Iranian site is already covered; ship
  only first-party pages that verify, and leave TLS-dead leftovers in
  the considering dump (ADR 0085).
- Pinning `google.com` to a client also pins Search/AI companion roots
  (`gstatic.com`, `googleapis.com`, `googleusercontent.com`,
  `googletagmanager.com`) unless they are already pinned (ADR 0086).
  `DOMAIN-SUFFIX,google.com` does not cover those CDNs, so the search
  page can sit on Windscribe while scripts stay on Hiddify and Google
  stays “basic.” Close companion connections on apply. Chrome Secure DNS
  still bypasses Mihomo fake-ip.
- Pin/list changes must overlay the new generation into the running Mihomo
  workdir and `PUT /configs` with that file's bytes in `payload`. An empty
  `path` returns 204 and leaves the previous `MATCH` loaded. On Windows a
  nested absolute path is rejected even when it sits under the runtime home,
  so also copy the generation files onto that home (ADR 0083, ADR 0100).
  `StartMihomo` on a new generation id kills TUN, so Google (and every
  other tab) resolves over system DNS during the gap and comes back on
  MATCH/Hiddify instead of Windscribe. Close only connections for the
  moved pin so the live table updates without dropping unrelated sites.
  YAML rule-provider paths stay relative to `-d`. A PUT `path` of
  `config.yaml` is not absolute, so Meta 1.19+ answers HTTP 400
  (`path is not a absolute path`) and the pin never applies.
  Log the generation id and the live `MATCH` proxy after every reload.
  Clip the controller message at 4096 characters, not 200, or the
  `SAFE_PATHS` home is cut off (ADR 0101). On Windows do not emit
  `routing-mark`; give the side-tunnel adapter a high-metric default
  route so bound traffic can leave without replacing the system route.
  A TAP adapter is layer 2: an on-link `0.0.0.0/0` makes Windows ARP for
  every destination, so DNS and sites stay unreachable. Use the OpenVPN
  `route-gateway` from stderr and delete the on-link route (ADR 0104).
  `netsh` "already exists" is the old on-link route still winning; do not
  treat it as success. `BiFlow.exe probe windscribe` connects to
  `1.1.1.1:80` from the bound adapter and writes the reason to
  `probe-report.txt` (ADR 0105).
  A reload is not successful until `GET /rules` shows the `MATCH` proxy
  from the config that was just sent. The client list must describe that
  live proxy; a saved default Mihomo is not using stays muted with the
  reason (ADR 0102).
- Enabled-client pins must keep the Mihomo group name even when that
  egress is missing from live handles. Rewriting them to `REJECT`/`DIRECT`
  made a Windscribe pin on `google.com` look like it never applied, and
  `*.google.com` followed the same broken outbound. Keep a stub group for
  the named client (closed loopback SOCKS for side tunnels) and fail-close
  only `MATCH` when the default client is down.
- A readiness test that requires `elapsed < 2s` on HTTP 401 shares the
  controller `connect_timeout` (2s). Windows/Wine first-request latency
  can cross that line after the 401 already mapped to Unauthorized.
  Assert against a budget well below the 20s readiness wait (8s), and
  map controller 401 to `MihomoError::Unauthorized` before
  `error_for_status` so `wait_until_ready` does not sit on the timeout.
- `cfg(windows)` code and tests never compile on the Linux host, and a
  full `--target x86_64-pc-windows-msvc` clippy from Linux dies in `ring`'s
  build script. When changing anything the Windows crates assert on
  (generated YAML strings, group names, spawn helpers), grep the
  `iran-split-platform-win` and `iran-split-helper` test modules for the
  old strings before pushing — CI's Windows job is the first compiler
  those files ever see. Put generated-config assertions in
  `iran-split-mihomo` (cross-platform, takes `Platform::Windows`) instead
  of duplicating them under `cfg(windows)`. A helper that only the Windows
  call site uses is dead code in the Linux library build even when a test
  calls it; gate it with `cfg(any(windows, test))` so Clippy on Ubuntu
  stays quiet and the test still runs (ADR 0103). A Windows-only body
  inside an `async` helper also fails Linux `dead_code` (unread struct
  fields) and `clippy::unused_async` (no await left). Share the lock /
  field read on every host and `cfg` only the privileged work.
- tokio's `process::Command` exposes `creation_flags` inherently on
  Windows; importing `std::os::windows::process::CommandExt` for it trips
  `-D unused-imports` (and `items-after-statements` if placed mid-body).
  The std trait import is only needed for `std::process::Command`.
- Dev and release builds must never share a profile: config schema
  migration is one-way and the rules document format moves, so one dev run
  bricked the installed app twice (config.toml `UnsupportedSchema`, then
  `direct-rules.json` missing legacy `rules` field). `dev.sh` exports
  `BIFLOW_DEV_PROFILE` and every path — config, data, cache, debug.log,
  and the helper `staging_dir` — must derive from that one variable; the
  helper staging path silently diverging produced `INVALID_GENERATION`.
- A document another build wrote must never keep this build from
  starting: `RuleManager::load` quarantines undecodable JSON to
  `.corrupt` and starts empty instead of failing the Tauri setup hook.
- A dev-profile app must never run the production helper installer: when
  the transient dev helper is gone (dev.sh exited but the window
  survived), the Install button ran the packaged 4.7.2 pkexec installer
  with the dev staging dir and reconfigured the SYSTEM helper against the
  dev profile. `install_helper` refuses under `BIFLOW_DEV_PROFILE` and
  points at ./dev.sh; recovery is one Install click from the installed
  app (it rewrites helper.toml with production paths).
- `open_external_url` is allowlist-gated. New UI links fail silently as
  "URL is not allowlisted" unless the allowlist grows with them; derive it
  from the preset catalog so it cannot drift from the buttons.
- An HTML file input does not expose a filesystem path in the Tauri
  webview. Side-tunnel profiles (OpenVPN, Windscribe, later WireGuard)
  must be chosen through `pick_client_profile` so the helper reads the
  original file and relative `ca` / `cert` references still resolve. Do
  not log the chosen path.
- `blocking_pick_file` from a sync Tauri command deadlocks the GTK/WebKit
  main thread. GNOME then offers Force Quit while the window looks hung.
  Open the dialog with the callback picker from an async command and await
  a oneshot. Never block the invoke thread on the file dialog.
- An inner timeout must exceed the operations it wraps: the 5s live-apply
  budget raced `validate_with_binary`'s own 10s, so every pin move timed
  out and silently restored the previous document ("moves don't apply").
- `StartSideTunnel` can legitimately run for the command's
  `timeout_seconds` while OpenVPN starts. The desktop helper IPC client must
  wait `timeout_seconds + margin` for that reply only; a flat 5s read on
  Windows turned every slow Windscribe start into `helper request timed out`.
  Use `iran-split-ipc::helper_ipc_reply_timeout` on both platform backends.
- Connect uses progressive side-tunnel budgets (15s, then 30s, then 60s) with
  a client-registry retry button; pass the chosen seconds through
  `start_stack` / `retry_side_tunnels` so the helper and IPC stay aligned.
- A `BIFLOW_DEV_PROFILE` Connect that gets HTTP 401 from `127.0.0.1:19090`
  is talking to the installed app's Mihomo (different secret), not a down
  controller. Fail immediately as `ControllerUnauthorized`; remap the
  production defaults to 19091/17891/2053 and TUN `biflow-dev`; never fall
  back to `/run/iran-split/helper.sock` when the dev profile is set.
  `./dev.sh` must read TUN name from the dev-profile config, not
  `~/.config/biflow/config.toml`.
- `sr-only` labels are absolutely positioned; without a positioned
  ancestor they anchor to the page and extend
  `documentElement.scrollHeight` once their form scrolls below the fold,
  failing the no-document-overflow e2e. Prefer `aria-label` on the input.
- A link rendered inside a `disabled` button never receives clicks;
  catalog rows must keep the download link outside the add-client button.
- Preset defaults are guesses until verified on a real install: Happ runs
  an Xray core listening on 10808 (not 3067), and its process bypass must
  include `xray`/`v2ray` or the core's own egress loops back into the TUN.
  Debian installs `/usr/bin/happ` → `/opt/happ/bin/Happ`; a case-sensitive
  PATH lookup for `Happ` reports "executable was not found". Search
  well-known paths and ignore filename case. `google.com` is a debug-only
  reachability probe — release builds still route it and still show it in
  live connections / Dashboard packets when Mihomo has that traffic. Hide
  it only on the Reachability card.
- Changing a live-connection route hot-reloads Mihomo (`apply_user_rules` →
  `reload_core`). Do not `setRows([])` when that poll fails or returns empty
  during `actionPending`; the table flashing empty made pins look like
  they never applied. After the reload, close only the moved host so it
  reconnects on the new outbound. Enabled-client pins keep the Mihomo group
  even when that egress is still coming up (ADR 0082); Windscribe traffic
  only leaves through the tunnel once the side tunnel is actually running.
- Windscribe rides the OpenVPN driver. The missing-binary banner and
  catalog row must offer the OpenVPN installer page, not only the
  Windscribe config generator. Do not tell operators to run the Windscribe GUI.
- A filtered DNS name such as `ber-449.whiskergalaxy.com` must be resolved
  through the already-running Hiddify SOCKS port before OpenVPN starts, and
  `openvpn.exe` must be a DIRECT process bypass before that spawn. Otherwise
  the live TUN captures OpenVPN, the poisoned name never becomes a public
  IP, and the helper only reports that the tunnel did not come up (ADR 0093).
  On Windows OpenVPN 2.7 the adapter is the ovpn-dco device the log names
  (`device […] opened`). `--dev-node tun-<id>` and `--windows-driver wintun`
  do not create that adapter (ADR 0099).
- Backticks inside a double-quoted shell search pattern are command
  substitutions. Quote `rg` patterns with single quotes when they contain
  Markdown code spans so validation does not accidentally execute the text.
- Large `apply_patch` edits against actively changing or freshly formatted files can miss shifted context. Split lifecycle, command, and e2e instrumentation into narrow patches against freshly inspected line ranges; a failed patch applies no partial changes.
- A Rust raw byte string containing `\n` stores a backslash and `n`, not a newline. Diagnostic JSONL tests must use a real newline byte so they exercise redaction instead of the malformed-event fallback.
- Playwright `getByText` can match both a heading and descriptive text containing the same phrase. Select diagnostics cards with an exact heading role.
- Playwright `getByText("Reachable")` is a substring match, so it also hits every "Unreachable" label. Pass `{ exact: true }` when one status label is a suffix of another.
- An isolated `CARGO_TARGET_DIR` can consume enough disk to make a later workspace link fail with `No space left on device`. Remove only the known disposable isolated target; never use `cargo clean` on the shared incremental cache.
- On Windows, Rust may need temporary object files under `%TEMP%` even when `target/` is on another drive. If workspace tests fail with OS error 112 and the system drive is low, point `TEMP` and `TMP` at a known directory on a drive with free space, then rerun the same checks.
- In the managed sandbox, `pnpm version:sync` can fail with `spawn EPERM` when pnpm launches the configured Node binary. Re-run the same synchronization command with approved execution; do not bypass the root `version` source by hand-editing generated manifest versions.
- `build.ps1` must not run `corepack enable`. That writes `pnpm` under `C:\Program Files\nodejs` and a normal PowerShell gets `EPERM`. Call `corepack prepare pnpm@9.0.1` and then `corepack pnpm` (ADR 0087).
- Structured audit calls can push an existing Rust handler over Clippy's `too_many_lines` limit. Extract request execution plus its start/result audit events into a focused helper instead of suppressing the warning.
- Diagnostics contains several independent live regions, so Playwright `getByRole("status")` is ambiguous after multiple actions. Assert the unique result text or scope the locator to the relevant card.
- Cross-target Clippy sees only the active `cfg` branch; a helper that can fail only on Linux may look unnecessarily wrapped on Windows. Imports used only inside a `#[cfg(target_os = "windows")]` block must carry the same cfg, or Ubuntu Clippy reports `unused_imports` under `-D warnings`. Prefer a total cross-platform helper when a safe fallback exists, and validate both host and `cargo xwin clippy` targets.
- A native Tauri dev launch is not operational when its privileged helper is absent. `dev.sh` must prepare and verify the helper boundary before starting the UI, and must keep the root helper's executable/config/runtime outside the mutable workspace.
- Shell EXIT and signal traps must not invoke privileged cleanup twice. Convert INT, TERM, and HUP to exit statuses and keep one EXIT cleanup handler; put per-user dev locks below the private user runtime directory, not shared `/tmp`.
- Linux Helper configuration is a root security boundary: stage replacements on the same `/etc/iran-split` filesystem, set root ownership and mode 0600, then rename atomically. Do not copy a temp file over a live config with `install`, which can expose a truncated config to the service after interruption.
- Store actions that combine settings with rule mutations must inspect an explicit persistence result; never continue after a swallowed settings-save error. Compensation across the two documents is not crash-atomic and must remain documented/tested as incomplete until a backend transaction or recovery journal closes the gap (ADR 0096).
- Rust `format!` strings used to generate PowerShell must escape embedded quotes as `\"`; a bare PowerShell quote terminates the Rust string even when the generated script would be valid. Run `cargo fmt` immediately after changing these templates.
- Prettier `end_of_line = lf` conflicts with a Windows worktree using `core.autocrlf=true` and reports repository-wide formatting failures for line endings alone. Use EditorConfig `auto`; Windows CI still sets `core.autocrlf=false` so its canonical checkout remains LF.
- Keep both root Prettier scripts explicit with `--end-of-line auto`; Prettier CLI defaults to LF even when EditorConfig says `auto`, otherwise a Windows developer with autocrlf enabled sees hundreds of false format failures.
- Bash entrypoints executed from WSL must have LF line endings or the shebang resolves as `bash\r`. Pin Unix shell scripts with `.gitattributes` `eol=lf` and syntax-check/invoke them from WSL after editing on Windows.
- Values read from Windows-edited config files in shell scripts must strip a trailing carriage return before passing them to tools; rustup rejects `1.88.0\r` as an invalid toolchain. Keep build-script contract tests for this normalization.
- Windscribe profiles can retain a mixed `ncp-ciphers` list containing AES-256-CBC even when BiFlow passes AEAD-only `--data-ciphers`. On Windows OpenVPN 2.7 this disables ovpn-dco and can fall back to TAP, which has no usable gateway. Drop `ncp-ciphers` only from the Windows sanitized temporary copy and keep regression fixtures for Windows removal and Linux preservation (ADR 0106).
- Git Bash on Windows does not resolve `pnpm.cmd` as `pnpm`. The pre-commit hook must use `pnpm` when present and fall back to `pnpm.cmd`, with a script contract test, so the CI-mirror frontend gate still runs.
- Windows TUN `strict-route` and macOS TUN `auto-route` can disrupt localhost services independently of Mihomo's DIRECT rules. Put loopback CIDRs in `tun.route-exclude-address` on both; keep Linux unchanged. Also put `localhost` and `+.localhost` in `fake-ip-filter` — `+.local` does not cover `localhost`, and on macOS the helper points system DNS at Mihomo so the name can receive a `198.18.0.0/16` fake-ip that then collides with `private.txt` (witness: `http://localhost:4200`). Configure `kubectl.exe` and other app process routes through List Management rather than hard-coding their outbound (ADRs 0108–0109).
- When extending `RoutePinsDocument`, also extend `RawPinsDocument` and every explicit struct initializer; use `#[serde(default)]` so existing saved rule files remain readable.
- `getByText("1 running", { exact: true })` can match multiple application rows; scope repeated values to a row or select a locator with `.first()` in Playwright assertions.
- A missing Playwright Chromium executable is an environment setup failure. Install it with `pnpm exec playwright install chromium`, then rerun the e2e command.
- Windows may reserve the default Playwright port 1420 (for example, inside an excluded TCP range), making Vite fail with `EACCES` even when no process listens there. Use the validated `BIFLOW_E2E_PORT` override for local e2e runs instead of changing system port reservations.
- When a List Management component loads running apps through `useEffect`, include its memoized `refresh` callback in the dependency array so the frontend zero-warning lint gate passes.
- Normalize absolute POSIX artifact paths with `node:path.resolve` before comparing them on Windows; path joining converts separators while an unnormalized root string does not.
- `powershell_single_quote` returns a complete quoted PowerShell literal. When interpolating it into a generated script, do not add another quote pair around the placeholder; double-quoted paths then become invalid PowerShell and the downloaded NSIS installer never starts. Assert the full generated assignment in the Rust regression test (ADR 0098).
- On Windows with a small page file, the pre-commit workspace test can exhaust virtual memory when Cargo compiles crates in parallel (`os error 1455`), corrupting dependent rlib reads. Re-run the full hook with `CARGO_BUILD_JOBS=1`; do not interpret the follow-on metadata errors as source failures.

- A Windows diagnostic PowerShell run with `-File <temp .ps1>` can exit 1 in milliseconds with no stdout (execution policy set by GPO, or temp-file access), and a stdout-only runner then logs a bare exit code. Run scripts with `-EncodedCommand` (UTF-16LE Base64), force UTF-8 output, and keep the first stderr line in the error (ADR 0110).

- On Windows, top-level `ipv6: false` makes Mihomo drop the TUN inet6 address. sing-tun `strict-route` then installs an unconditional WFP "block ipv6" connect filter that only exempts Mihomo, so `localhost` -> `::1` fails instantly while connected. A route exclusion cannot fix a WFP block. Keep top-level `ipv6: true` on Windows and restrict AAAA through `dns.ipv6: false` instead (ADR 0112). Mihomo v1.19.29 does **not** apply `inet6-address` to the Wintun adapter even when it is in the config (`GET /configs` reports `inet4-address` but no `inet6-address`, adapter only gets link-local `fe80::`), so `strict-route: true` still installs the block filter and `::1` stays refused. Windows must use `strict-route: false` until a Mihomo build that actually sets the inet6 address is available; `dns.ipv6: false` keeps the IPv6 leak surface minimal (ADR 0112).
- `spawn_mihomo` uses `kill_on_drop(false)` so connectivity survives a helper crash, but when the helper restarts (reboot, reinstall, new session) `self.child` is empty and the previous Mihomo is an orphan still holding the controller port and TUN adapter. The new Mihomo cannot bind `127.0.0.1:19090`, the desktop silently talks to the stale process, and a new config (e.g. `inet6-address`) is never applied. Before spawning, reclaim only a process whose exact executable and generation arguments belong to this helper runtime. Never use name-only `taskkill /IM` or `pkill -x`: those also terminate the installed/dev profile and unrelated clients. Treat only Unix pkill exit 1 as an intentional no-match; audit and propagate other failures (ADRs 0112, 0114).
- Sniffer `override-destination: true` with fake-ip DNS breaks IP-based TLS connections that carry an SNI. kubectl connecting to a cluster API IP (78.109.203.123:443) with a `tls-server-name` SNI has its destination overridden to the SNI's fake-ip (198.18.x.x), so even a `PROCESS-NAME,kubectl.exe,DIRECT` rule connects to the fake-ip and the TLS handshake fails with EOF. Generate `override-destination: false` so the connection keeps its original IP; domain-based rules still use the sniffed SNI (ADR 0112).
- `ipv6: true` alone is not enough on Mihomo v1.19.29: `GET /configs`
  reported `inet4-address` but no `inet6-address`, so the TUN had no inet6
  address, strict-route still installed the WFP "block ipv6" filter, and
  `loopback_ipv6_blocked` (with `client_ipv4_only_but_localhost_prefers_ipv6`)
  persisted on 6.2.51. Emit `tun.inet6-address: fdfe:dcba:9876::1/126`
  explicitly so the TUN keeps its inet6 address and the block filter is
  never installed. The user must Disconnect/Connect once to recreate the
  TUN with the new address (ADR 0112).
- Node 26 ships an experimental `localStorage` global that stays
  `undefined` unless `--localstorage-file` is passed, and jsdom 26 defers
  to it instead of providing its own, so `window.localStorage` is also
  absent under vitest. `i18n/config.ts` read the saved language at
  module-load time, so every frontend test failed with "Cannot read
  properties of undefined (reading 'getItem')". Install a minimal
  in-memory `Storage` shim from a `setupFiles` entry that runs _before_
  `src/test/setup.ts` (ES module imports are hoisted, so the shim must
  live in its own file listed first), and guard the i18n read with
  `typeof localStorage !== "undefined"`. Keep the shim returning
  `string | undefined` (not `false` from `&&`) so the `lng` option stays
  typed `string | undefined`.

- On macOS the LAN resolver (the router, e.g. `192.168.31.1`) is on the
  directly-connected `en0` subnet, so DNS queries to it route around the
  TUN and Mihomo's `dns-hijack: any:53` never sees them; the router then
  cannot resolve blocked domains (facebook.com → "No answer") and foreign
  sites never open even though Hiddify is up. Mihomo runs as root via the
  helper, so it can bind `127.0.0.1:53`. `MihomoConfig::normalize_dns_port_for_platform`
  rewrites `dns_port` to `MACOS_DNS_PORT = 53` at config load (alongside
  `normalize_tun_name_for_platform` → `utun9`), and the helper's
  `apply_system_dns`/`restore_system_dns` snapshot every network service's
  DNS via `networksetup`, point them all at `127.0.0.1` on Connect, and
  restore the snapshot on Disconnect. That same redirect is why
  `localhost` must skip fake-ip (`fake-ip-filter: localhost`, `+.localhost`)
  and why macOS TUN must `route-exclude-address` `127.0.0.0/8` and `::1/128`:
  otherwise `http://localhost:4200` resolves to `198.18.0.0/16` and never
  reaches the real loopback listener. The helper is the only thing that
  can hold port 53 and re-point the system resolver; the desktop cannot.
  Ship a helper-version field in `RuntimeHealth`/`StackSnapshot` so a new
  app with DNS code auto-reinstalls an older installed helper on Connect
  (`prepare_stack_start` version-mismatch check) instead of silently
  using the stale daemon. The helper daemon runs under launchd with a
  minimal environment, so `Command::new("networksetup")` can fail PATH
  lookup silently and leave the system DNS on the router; use the
  absolute path `/usr/sbin/networksetup` in the helper's DNS helpers and
  log a `helper.dns_apply_empty` warning when no services are enumerated.
  A macOS `.app` bundle (Hiddify is Flutter) can take over a minute to
  initialize Launch Services, build the UI, and open the proxy port; the
  45s default `start_timeout_seconds` is too short on a cold start, so
  `client_start_timeout` doubles the budget on macOS and
  `launch_local_proxy_if_needed` uses that deadline instead of the raw
  configured seconds. Clearing a Hiddify system proxy on macOS must set
  every `networksetup` proxy kind to `off`; replaying the snapshot's
  `*_enabled` flags leaves HTTP/SOCKS pointed at Hiddify, and the browser
  then returns 502 for `localhost` (ADR 0062). Use `/usr/sbin/networksetup`
  in the desktop backend too — a GUI `PATH` can omit `/usr/sbin`.

- Older Pillow has no `Image.Resampling`; generate icons with `Image.LANCZOS` / `Image.BICUBIC`.
- Inner `#![allow(...)]` attributes must be the first item in a Rust module, before `use`.
- Vitest coverage config requires `provider: "v8"` (or `istanbul`) in this Vite version.
- `let unsubscribe = () => undefined` is typed `() => undefined` and cannot store a `() => void` unlisten function; annotate `let unsubscribe: () => void`.
- Playwright e2e against Vite mock state must call `window.__BIFLOW_RESET_MOCK()` and reload, because the mock module keeps process-wide state.
- `__APP_VERSION__` must be declared inside `declare global` in `vite-env.d.ts`. That file is a module (`export {}`), so a top-level `declare const` is not visible to `tsc`.
- Vitest does not enable Testing Library auto-cleanup when `globals` are off. Call `cleanup()` in `src/test/setup.ts` `afterEach`. Do not import `store/app` from setup: that loads `desktop` before `vi.mock` and breaks store unit tests.
- Typed ESLint (`recommendedTypeChecked`) must be scoped to `*.{ts,tsx}` and those files must be in a tsconfig `include`. Ignore `eslint.config.js` / `postcss.config.js`. Mock async methods and Vitest spies need `require-await` / `unbound-method` off in those files.
- The diagnostics **Test flow** button stays disabled until the target field is non-empty.
- The Zustand store is a process singleton. App tests that change `page` must reset store state in `beforeEach`, or the next test stays on Settings and never sees the dashboard heading.
- `getByRole(..., { name: "Install" })` substring-matches **Installing…**. Use `{ name: /^Install$/ }` in Vitest and `{ exact: true }` in Playwright.
- Playwright `getByRole("button", { name: "Connect" })` also matches the status-bar **Internet connected** control and each client card's Connect button. Select the stack control with `[data-connection-action='connect']` and `[data-connection-action='disconnect']`. After click the accessible name becomes the current stage. Stage labels last only a few hundred milliseconds, so record them with a `MutationObserver` instead of sequential `getByRole` name waits. Basic mode has no sidebar **BiFlow** wordmark, so wait for the mode switch instead.
- `scripts/sync-version.mjs` must only sync manifests when it is the process entry point. Importing `readAppVersion` from tests or `build-plan.mjs` must not rewrite `package.json`.
- After installing rustup, the same shell must prepend `$HOME/.cargo/bin` (or `source "$HOME/.cargo/env"`) or `cargo` is still missing. Both `./build.sh` and `./dev.sh` do this before every toolchain check, including clean/non-interactive shells.
- Hiddify/Mihomo Install buttons must use PATH and `~/.local/bin`, not only `~/.local/share/biflow`. Mock UI reads the same locations at Vite startup; Playwright still forces missing deps via `sessionStorage` so e2e can test Install.
- `zip` 2.6.1 is yanked on crates.io. The desktop extractor and `tauri-plugin-updater` must share one major (`4.6.1`); pinning `3.0.0` makes `cargo deny` report a duplicate `zip`.
- A filtered OpenVPN hostname is resolved once through Hiddify and stored in `side-tunnel-remotes.json`. The imported `.ovpn` is never rewritten. Later starts reuse that address when Hiddify is down (ADR 0094).
- Edition 2021 + rustc 1.88 does not allow `if cond && let Some(...)` let-chains. Split into nested `if`.
- `u32::from([100, 64, 0, 0])` does not compile; use `u32::from_be_bytes([100, 64, 0, 0])` for CGNAT `100.64.0.0/10`.
- Workspace Clippy is `pedantic`, and warnings are errors. The Rust gate includes incremental `cargo clippy -p <changed crate> --all-targets -- -D warnings`; fix every diagnostic before completion.
- `iran-split-cli` uses `toml::from_str` in `main`; add `toml.workspace = true` or `cargo test --workspace` fails compiling the CLI binary tests.
- Tauri `bundle.resources` globs must match at least one file. Keep `resources/licenses/NOTICE.txt` so `../resources/licenses/*` does not fail the desktop build script.
- After `execute(..., request.payload)`, do not call `request.reply(...)`; `payload` was moved. Copy `request_id` / `protocol_version` first, then build a new `Envelope`.
- `iran-split-mihomo` tests use `chrono::Utc::now()`; add `chrono` under `[dev-dependencies]` or `cargo test --workspace` fails.
- Latest `cargo-xwin` (0.20+) needs rustc 1.89. Pin `0.19.2` in `build.sh` so Windows cross-compile install works on the repo toolchain 1.88.
- Run the Tauri CLI from the workspace root, which owns `src-tauri`. Do not delegate the root `tauri` script through `pnpm --filter @iran-split/desktop`; pnpm changes into `apps/desktop`, and Tauri then cannot discover `src-tauri/tauri.conf.json`. Tauri shell hooks also run from the workspace root, so `beforeDevCommand` / `beforeBuildCommand` use `apps/desktop`; `frontendDist` remains config-relative as `../apps/desktop/dist`.
- `./dev.sh` and `./dev.sh dev` must compile and launch the native Tauri application so the UI uses Rust commands and events. Keep browser/mock development behind the explicit `./dev.sh web` command; `desktop` remains a native alias.
- Native Linux `./dev.sh` must provision a per-UID transient privileged helper before Tauri starts, verify its root-owned helper/Mihomo copies and private socket, pass only debug-build path overrides, and stop/remove the transient unit on every exit path. Never run the UI as root or execute a mutable workspace binary from the root helper.
- Build requirement checks must not run `apt-get update` or request `sudo` when all packages are already installed. Let `apt_install_missing` update package indexes only after it finds a missing package.
- Do not `cargo clean` or re-run `cargo test --workspace` plus `cargo build --workspace` after every task. That recompiles hundreds of dependency crates. Use `cargo test -p <changed crate>` so Cargo rebuilds only dirty units.
- A Linux Tauri CLI only accepts Linux values for `--bundles`. For a Windows cross-build, pass `--runner cargo-xwin --target x86_64-pc-windows-msvc` without `--bundles nsis`; Tauri selects NSIS from the target and uses host `makensis`.
- Snapshot the root version at build start, select exact versioned source artifacts, and reject a mid-build version change. Never copy the first wildcard match or label a package with a version different from its embedded metadata.
- Tauri's synchronous `setup` callback is not entered into a Tokio reactor. Do not call `tokio::spawn` implicitly from constructors used there; pass `tauri::async_runtime::handle().inner()` into the Rust engine and spawn through that explicit handle. Keep a regression test that constructs the engine outside an entered runtime.
- Tauri array resources containing `../` are placed below `_up_`; runtime code that reads `$RESOURCE/rules` or `$RESOURCE/dependencies` must use object resource mappings with explicit target paths. Validate the pinned rule manifest and target-specific Mihomo checksum in both dev and build hooks.
- Startup health inspection must probe helper, Hiddify, Mihomo, TUN, and DNS independently. A missing helper must not short-circuit the other probes or leave user-visible component state as `unknown`; show a precise stopped, running, degraded, unavailable, or error state with a reason.
- Ship the verified target-specific Mihomo executable as a Tauri resource and install from it before attempting the network. Network downloads remain a fallback, verify both archive and executable SHA-256, and retry once without environment proxies when the proxy-aware request fails.
- Public-IP connectivity checks must be bounded and performed by Rust, with proxy-aware and direct clients. The React status bar displays only the typed result and must not call third-party location services directly.
- Playwright forks inherit both `NO_COLOR` and `FORCE_COLOR` in this execution environment, which makes every Node child print a warning. Delete `process.env.NO_COLOR` in `playwright.config.ts` before Playwright starts its web server and workers.
- Version synchronization must replace only the existing JSON `version` value. Re-serializing the entire manifest changes Prettier's compact array layout, so `precheck` makes `format:check` fail immediately afterward.
- React Fast Refresh warns when a component module also exports a plain helper. Put shared helpers such as country-flag conversion in a separate module so `eslint --max-warnings 0` stays clean.
- `cargo deny check` uses an explicit license allow list. Add `MPL-2.0` (cssparser via Tauri/wry), `Apache-2.0 WITH LLVM-exception`, `CDLA-Permissive-2.0`, and `BSL-1.0` (`clipboard-win` via `tauri-plugin-clipboard-manager`) when the lockfile needs them; do not blanket-allow. Workspace `path` crates look like `*` wildcards unless `allow-wildcard-paths = true` and those crates are unpublished (`publish = false`); cargo-deny 0.20 does not apply the path exception to public crates. Transitive unmaintained crates (GTK3 via Tauri, unic via urlpattern, proc-macro-error via glib) fail unless `unmaintained = "workspace"`.
- Windows Clippy `unnecessary_wraps` fires on `#[cfg(not(unix))]` permission stubs that always `Ok(())`. Keep `Result` on the Unix chmod path and a `()` no-op off Unix, with `cfg` at the call site. Helper `main` must `cfg` Unix-only imports such as `tracing_subscriber::EnvFilter`; Windows Clippy treats them as unused.
- `github.ref_protected` is false for typical `v*` tags, so a release job with that `if` never runs. Trigger `.github/workflows/release.yml` on `push: tags: ["v*"]` and on `main` when that version has no finished release. Verify before building, upload workflow artifacts, and publish only after every platform succeeds. A tag created with the workflow token does not start a second workflow, so the publish job must create the missing `v<version>` tag itself and upload the macOS disk image in that same job (ADR 0123).
- Ubuntu 24.04 renamed AppImage's FUSE 2 runtime package to `libfuse2t64`. Use that exact package in the Ubuntu 24.04 workflow and let `build.sh` select `libfuse2t64` or `libfuse2` from the local apt catalog.
- A palette-only UI request changes the existing RGB tokens in `apps/desktop/src/index.css`. Do not add a second theme runtime, shared component CSS system, or TSX behavior/layout changes unless the request explicitly includes them.
- Vitest's jsdom transform can expose a non-`file:` `import.meta.url`. Tests that inspect frontend source files should resolve them from the package test working directory (for example, `path.join(process.cwd(), "src/index.css")`).
- Windows `cargo clippy --workspace --all-targets` still enumerates the Linux platform workspace crate. Keep `#![cfg(target_os = "linux")]` as its first item so Tokio's `UnixStream` and Linux-only code are not compiled for Windows.
- Tokio Windows named-pipe `ClientOptions::open` returns a synchronous `io::Result`, not a future. Open it inside a timeout-wrapped async retry loop; retry only `ERROR_PIPE_BUSY` and map other errors or timeout to helper unavailable.
- Windows-only modules are invisible to host Clippy. Use explicit imports there; `use super::*` fails the Windows `clippy::wildcard_imports` gate. Windows Clippy `borrow_as_ptr` rejects `&mut value` at a Win32 `*mut T` out-parameter; write `&raw mut value`. Keep a source contract test, and prove the crate with `cargo xwin clippy -p iran-split-helper-winacl --all-targets --target x86_64-pc-windows-msvc -- -D warnings`.
- Windows Clippy rejects case-sensitive extension checks and `Default::default()` for unit structs. Compare `Path::extension()` with `eq_ignore_ascii_case`, and construct `WindowsBackend` directly.
- Linux `/run` is commonly mounted `noexec`. `./dev.sh` must install development helper and Mihomo executables under `/var/lib/biflow-dev-<uid>/bin`, not under `/run/biflow-dev-<uid>`.
- Mihomo Meta 1.19+ restricts rule-provider paths to the process workdir. Generate relative filenames (`private.txt`, …), validate with `mihomo -t -d <generation>`, and capture stdout as well as stderr when reporting rejections.
- Empty custom direct-rule providers stay at `ruleCount == 0`. Count them ready when they have no error; require bundled Iran/private providers to load rules. Include the last controller/provider status in readiness timeouts.
- Probe Hiddify egress before starting TUN. After TUN, a desktop SOCKS probe can fail in milliseconds because AppImage comm `Hiddify-Linux-x` was not DIRECT. Use clash's `PROCESS-NAME-WILDCARD,*Hiddify*,DIRECT`, generate_204 probes, and do not kill Hiddify on Mihomo rollback. A listening Hiddify port is not egress: try `socks5h` then `http` on the mixed port, Cloudflare then gstatic `generate_204`, and `.no_proxy()`. Do not reuse `MihomoError::Http` for that probe — the log then blames the controller. Pin Linux DoH to `#VPN` as well as Windows, or Google/MATCH hosts stay on fake-ip when WAN DoH is blocked.
- Bundled rule snapshots are SHA-256 verified byte-for-byte. Mark `resources/rules/*` as `-text` in `.gitattributes` and disable `core.autocrlf` on Windows CI checkout or `pnpm rules:check` fails on Windows.
- Directory `sync_all` via `OpenOptions::read` on a folder path is Unix-only. On Windows it returns `PermissionDenied`; gate `sync_directory` with `#[cfg(unix)]` and no-op off Unix. Call `fs::OpenOptions` inside the Unix function. A crate-level `use std::fs::OpenOptions` is unused on the Windows cfg branch and fails `cargo clippy --workspace -D warnings` on `windows-2025`.
- `#[cfg(debug_assertions)] { return expr; }` fails `clippy::needless_return` under CI `-D warnings` because Clippy compiles only the active cfg branch. Use a tail expression without `return` or a trailing semicolon. The same applies to `#[cfg(windows)]` / `#[cfg(target_os = "linux")]` last-statement returns.
- Switching the live default route from DIRECT to a local proxy can select a
  proxy that was optional and had no handle during initial Connect. A live
  settings apply must run local-proxy recovery before staging Mihomo, and
  recovery must update the primary egress IP when that client is now the
  default; otherwise readiness reports Hiddify unavailable even while its
  proxy answers (ADR 0076).
- GitHub `windows-2025` (and current `windows-latest`) does not include NSIS. Install `makensis` on that runner before a Tauri NSIS bundle. After Chocolatey install, add the NSIS directory to `$GITHUB_PATH` and the current `$env:Path`; `$GITHUB_PATH` only applies to later steps, so `Get-Command makensis` in the same step otherwise fails. Set `core.autocrlf false` globally **before** checkout. Cache Cargo at the workspace root (`./target`), not `src-tauri/target`. `swatinem/rust-cache` keys on `runner.os` (`Linux`), not the Ubuntu version: a 22.04 job that restores a 24.04 `target/` skips rebuilding `tauri` and rustc reports `E0463 can't find crate for tauri`. Set `prefix-key: ${{ matrix.os }}` (or `matrix.platform` on release) and prove WebKit with `pkg-config --exists webkit2gtk-4.1`. Keep the rust OS matrix `fail-fast: false` so a Linux Clippy failure cannot cancel Windows.
- A shell-script contract test looking for the literal `mihomo -t` fails when the maintainer wrapper invokes `"${MIHOMO}" -t -d`. Match the quoted binary expansion.
- GitHub Actions job-level `if` cannot use the `matrix` context (`available contexts are github, inputs, needs, vars`). Filter a dry-run OS matrix in a prior `select` job and expand with `fromJSON(needs.select.outputs.include)`.
- `pnpm install --frozen-lockfile` fails in CI when `apps/desktop/package.json` specifiers drift from `pnpm-lock.yaml`. Keep `@types/node` on 24.x with the Node 24 pin and regenerate the lockfile in the same change.
- `cargo fmt --all --check` is the first Rust CI step and part of the done gate. Clippy and tests can pass while rustfmt still wants a one-line `.and_then` or a wrapped `assert!`. Run the check before calling the change done; apply `cargo fmt --all` in the same change if it fails.
- Tauri 2.5 AppImage bundling downloads `AppRun-x86_64` with ureq/rustls. GitHub can close TLS without `close_notify`, which rustls reports as `peer closed connection without sending TLS close_notify`. Prefetch the tools into `~/.cache/tauri` with `curl --retry` (`scripts/prefetch-appimage-tools.sh`) before `tauri build`; Tauri skips the download when the files already exist.
- `bundle.createUpdaterArtifacts` plus a committed updater public key makes local `tauri build` fail with `A public key has been found, but no private key` after the packages already exist. When `TAURI_SIGNING_PRIVATE_KEY` is unset, `build.sh` merges `createUpdaterArtifacts: false` so unsigned local packages still finish. GitHub Release signing that fails with `incorrect updater private key password: Missing comment in secret key` is a secret-format or password mismatch, not a bundler bug: the NSIS/deb/AppImage already exist. Use repository secrets (not environment secrets); store the Base64 private key from `pnpm tauri signer generate`; set `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` only when the key was generated with a password. Do not export an empty password env var at workflow scope. Validate with `scripts/prepare-tauri-signing.mjs --require --verify-sign` before `tauri-action`. Invoke the Tauri CLI as `node node_modules/@tauri-apps/cli/tauri.js`; `spawn("pnpm")` is `ENOENT` on Windows runners. After rotating keys, commit the new `plugins.updater.pubkey` in the same change.
- `pnpm tauri build --bundles deb,appimage` always rebuilds the frontend, the release binary, and both packages. Split `build.sh` into compile/deb/appimage/collect (and compile/nsis/collect on Windows). Skip a stage when this version's artifact already exists; `--from STAGE` starts at the failed stage; `--force` rebuilds all. Skip `beforeBuildCommand` when `apps/desktop/dist/index.html` is present, and prefetch AppImage tools only in the AppImage stage. macOS `bundle_dmg.sh --skip-jenkins` writes the `.dmg` into cwd and `hdiutil convert` fails with `File exists` if a leftover from the Finder-AppleScript attempt is still there; delete `rw.*.dmg` plus the versioned name and run the fallback from `target/release/bundle/dmg` so `macos_dmg_path` matches.
- `set -e` treats a trailing `[[ -f missing ]] && log` as a failed function. `print_summary` must use `if` so a Linux-only package run does not exit 1 after writing artifacts.
- WebKitGTK 2.44+ DMA-BUF rendering paints a blank Tauri window on VMware SVGA and NVIDIA while JavaScript and IPC still run. Set `WEBKIT_DISABLE_DMABUF_RENDERER=1` before GTK starts; also set `WEBKIT_DISABLE_COMPOSITING_MODE=1` on virtual/NVIDIA GPUs and `LIBGL_ALWAYS_SOFTWARE=1` on virtual machines. Workspace `unsafe_code = "forbid"` blocks `env::set_var`, so `exec()` the process with those variables instead of `Command::status()`-waiting on a child (that leftover parent keeps a terminal open). Do not wait until after `tauri::Builder::build`. Closing the window leaves the process in the tray; `tauri-plugin-single-instance` then shows that old window when a new package is launched. Include the full `X.Y.Z` version in the Linux D-Bus id (`app.biflow.desktop.v1_2_6`) so a newly built package is not swallowed by an older tray instance. The plugin `semver` feature only suffixes the major version and does not separate 1.2.2 from 1.2.5.
- A Windows GUI exe without `#![cfg_attr(windows, windows_subsystem = "windows")]` is a console binary, so Explorer and NSIS open a cmd window behind the UI. Put that attribute on `src-tauri/src/main.rs` and `iran-split-helper`; logs already go to `debug.log`. Pin Linux `.desktop` `Terminal=false` via `bundle.linux.deb.desktopTemplate`.
- cargo-xwin 0.19.2 downloads CRT vsix and SDK/UCRT payloads with ureq. Microsoft CDNs often close that body early (`io: unexpected end of file` / `Failed to setup MSVC CRT`). Prefetch the VS 16 channel manifest, vsman, CRT Desktop/Store vsix, SDK MSI, and UCRT cabs with `curl --retry` into `~/.cache/cargo-xwin/xwin/dl` using xwin's cache filenames (`scripts/list-xwin-payloads.py`), export `XWIN_ARCH=x86_64` and `RAYON_NUM_THREADS=1`, and retry the Windows compile. Do not `cargo install xwin --version 0.6.6`; that crate version is yanked. A `--max-time 180` curl limit is too short for the 44 MiB CRT Desktop vsix and 139 MiB UCRT cab.
- Windows cannot `File::set_len(0)` on a handle opened with `.append(true)` (`PermissionDenied` / `SetEndOfFile` on `FILE_APPEND_DATA`). Close the handle, truncate, then reopen append so Diagnostics delete keeps logging. Dependency status tests must write `mihomo_install_path(data)` (`bin` + `mihomo.exe` on Windows). Do not hardcode Unix `/tmp/...` strings in Windows `reveal_command` assertions; use `path.to_string_lossy()`.
- `vendor/mihomo/linux-x86_64/mihomo` is a real file on Windows checkouts. A test that runs that ELF fails with "not a valid Win32 application"; use `vendor/mihomo/windows-x86_64/mihomo.exe` and `Platform::Windows` on Windows. Do not spawn `cmd /C start` or `xdg-open` from unit tests.
- Windows `resource_dir()` is the directory that contains `BiFlow.exe`. Collecting only that exe omits `rules/`, so bootstrap `CloudRuleStore::status` fails with `os error 3` (`ERROR_PATH_NOT_FOUND`). Embed the bundled snapshot, materialize it into the user data directory when packaged files are missing, and copy `resources/rules` next to the portable exe.
- Packaged Linux/Windows apps never started a helper. Ship `iran-split-helper` plus an elevated installer (systemd/`pkexec` on Linux, scheduled task and a Medium-integrity named-pipe SDDL on Windows). Do not run the helper from an AppImage or portable path as root. Stage `packaging/staged/` before `tauri build` and GitHub Release `tauri-action`. Linux `./build.sh windows` must `cargo xwin build` the helper for `x86_64-pc-windows-msvc`; `cargo build --target` looks for `link.exe` and fails. Linux-only items in `helper_install.rs` (`LINUX_HELPER_ROOT`, candidate helpers, `/proc` uid parsing, and test `PathBuf` imports used only by those tests) must be `#[cfg(target_os = "linux")]`; otherwise Windows `dead_code` / `unused_imports` fails the desktop lib. Prove with `cargo xwin clippy -p iran-split-desktop --all-targets --target x86_64-pc-windows-msvc -- -D warnings`.
- Windows Clippy also lints **doc comments** in `#[cfg(windows)]` modules that host Clippy never compiles. `clippy::doc_markdown` rejects bare camel-case identifiers such as `ProgramData`; backtick them. All-caps words (`SYSTEM`, `TUN`) are not flagged. Grep windows-gated `///` lines for camel-case words before tagging a release.
- `actions/download-artifact` preserves each upload's own directory layout, and `merge-multiple: true` does not flatten it. The Linux artifact arrives as `appimage/*.AppImage` and the Windows one as `target/release/bundle/nsis/*-setup.exe`, so a non-recursive `readdirSync` in `scripts/generate-latest-json.mjs` found 0 signed updater artifacts and failed publish after both builds succeeded. Walk the tree, match on `basename`, and reject duplicate bundles per platform.
- Running the packaged app with `sudo` makes `install_helper` pass `--authorized-uid 0`, and `install-helper.sh` refuses root (exit 2). Reject uid 0 in `install_linux` before spawning `pkexec` and tell the operator to relaunch without sudo. Capture the script with `Command::output()` and append its last stderr line; `.status()` discards the only line that says which check failed, leaving the dialog on a bare "privileged helper installation failed".
- An `AppImage` FUSE-mounts itself as the calling user, and without `allow_other` that mount denies every other uid **including root**. `pkexec <path inside /tmp/.mount_*>` therefore dies with `Error accessing …: Permission denied` (exit 127) before the script runs. Copy the script, helper, Mihomo, and unit into a 0700 directory under the app data dir and elevate those paths; a `.deb` install already sits in root-owned `/usr/lib/biflow` and must stay in place so the polkit action's `exec.path` annotation still matches. Hash the packaged originals and let the elevated script re-verify the copies. Do not stage under `/run` (noexec, ADR 0015) — pkexec has to exec the script.
- pkexec exit 126 is a dismissed polkit dialog; 127 means it could not execute the program at all. Treating both as "cancelled" hides real failures behind a message that blames the operator.
- Windows `Start-Process -Verb RunAs -Wait` reports PowerShell's exit code, not the elevated child's, so a failed helper install and a refused UAC prompt both looked like success and only surfaced later as an unreachable-helper timeout. Add `-PassThru`, `$ErrorActionPreference = 'Stop'`, `exit $process.ExitCode`, and map a refused prompt to `ERROR_CANCELLED` (1223).
- `pnpm github:action-test` (`scripts/ci-local.mjs`) runs every `ci.yml` gate before a push, including the `rust (windows-2025)` Clippy job via `cargo xwin clippy --workspace --all-targets --target x86_64-pc-windows-msvc -- -D warnings`. That job is the one that keeps breaking, because host Clippy only compiles the host cfg. A missing `cargo-xwin` or `cargo-deny` is reported as a failure, not a skip. `scripts/ci-local.test.mjs` fails when a workflow gains a `run:` command that no local step mirrors, so the two cannot drift. Windows `cargo test --workspace` still cannot run on a Linux host; the mirror prints that gap instead of implying full coverage.
- Hiddify sometimes opens on a blank window because a generated profile config or its runtime state is corrupt. Diagnostics → **Fresh Hiddify start** (`fresh_hiddify_start`, `src-tauri/src/hiddify_reset.rs`) moves `configs/`, `data/`, and `*.log` into a timestamped folder under `<data>/backups/` and relaunches Hiddify. Never touch `db.sqlite` (subscriptions) or `shared_preferences.json` (settings), and never act on a directory that holds none of the marker files — the resolved path gets emptied. Terminate the running instance by matching `/proc/<pid>/exe` (Linux) or the image name (Windows) against the discovered executable; a command-line substring match also hits terminals and editors.
- Windows Clippy only **type-checks** `#[test]` bodies. An assertion that is true on Linux and false on Windows — `Path::new("/run/…").is_absolute()` is `false` on Windows, because a leading `/` is root-relative there, not absolute — compiles clean and fails only when the test binary runs on `windows-2025`. Gate Linux-path tests with `#[cfg(unix)]`. `pnpm github:action-test` mirrors that job with `cargo xwin test --workspace --target x86_64-pc-windows-msvc`, which needs `wine64`; without it the step fails with the install command rather than silently skipping. The step exports `WINEARCH=win64` and a project-local `WINEPREFIX=target/.wine` — the default wrapper builds a WOW64 prefix and stops on `wine32 is missing`, and the target is 64-bit anyway.
- `include_str!("lib.rs")` plus `!contains(forbidden)` matches the assertion itself when the needle is a contiguous literal in the same file. `#![cfg(windows)]` crates never run that test on Linux, so 4.3.0 shipped green locally and failed `cargo test --workspace` on `windows-2025`. Scan only the production half before `mod tests {`, split the needle, and keep the same check in `scripts/tauri-contract.test.mjs`.
- `iran-split-platform-win` implements the full `PlatformBackend`, not a stub (ADR 0033). Keep `#![cfg(windows)]` as its first item, mirror any change to `iran-split-platform-linux` on both sides, and call `generate_config` with `Platform::Windows` — that flag is what emits `strict-route`. Read TUN state from Mihomo's `/configs`, never by enumerating adapters: `GetAdaptersAddresses` needs `unsafe`, which the workspace forbids outside `iran-split-helper-winacl`. `scripts/tauri-contract.test.mjs` fails when a trait method is left unimplemented or the two backends stage different generation files.
- About → **Check for updates** uses the public GitHub Releases API
  (`/repos/devlifeX/BiFlow/releases/latest`), not signed `latest.json`. There is
  no startup poll. Two attempts with a 60s timeout cover transient DNS/TLS.
  `UpdateCoordinator` stays idempotent and must never return `"an update is
already in progress"`. Cache the last `UpdateInfo` (never log asset URLs).
  Debian is `pkexec apt-get install -y` then phase `installed` (quit and reopen).
  AppImage and NSIS spawn a wait-for-PID helper and `app.exit(0)`. Do not copy
  `BiFlow.exe` over a per-machine NSIS install. Clippy `doc_markdown` flags
  `DBack` and `AppImage` in rustdoc; backtick them. A `map_err` that only
  emits then returns the same error is `inspect_err`. A source contract must
  allow rustfmt to split `.try_begin(` onto the next line.
- A `.deb` install puts the helper at `/usr/lib/biflow/iran-split-helper`, which is also `install-helper.sh`'s destination, so `install(1)` aborts with "are the same file" and the in-app Install fails. Compare `readlink -f` of source and destination and re-apply ownership and mode in place instead of copying.
- Dashboard and every other page grow inside the shell's `overflow-y-auto`. A page root with `h-full overflow-y-auto` locks height to the viewport and traps the live-routing SVG. Use `flex flex-col gap-4 pb-2` like Direct Rules.
- Diagnostics accepts any pasted form (`https://www.example.ir/`, `host:port`, IPv6) and reduces it with `extractHost` before calling `test_route`; the rule parser rejects URLs outright. The flow result offers the opposite move — Add to direct for a VPN host, Add to VPN for a direct one — and re-tests afterwards so the card shows the new routing.
- User route pins are one list (ADR 0034/0068): `RoutePinsDocument.pins` with `Outbound::Direct | Client { client_id }`. `pinRoute` takes `"direct"` or a ClientId uuid. Disabled-client pins stay in the document and are grey in Direct Rules but are not emitted to Mihomo. Deleting a client confirms with pin count and can move pins; MATCH `default_route` falls back to Direct. Pins store the PSL registrable root (private suffixes included); `api.shop.example.com` is `example.com`, `user.github.io` is not all of `github.io`. `pin` must not wait on DoH. Writers emit `+.example.com` and never copy `resolved_ips` into IP providers. Precedence in `RuleSet::decide` must match generated Mihomo rules — private/LAN first, then enabled client pins, then DIRECT pins, then bundled Iran domains, then curated `iran-business-domains`, then `MATCH` to `default_route`. Never let a private, loopback, or CGNAT address onto a LocalProxy. Helper `GENERATION_FILES` accept the fixed names plus `custom-<uuid>-domains.txt` / `custom-<uuid>-ips.txt` where `<id>` is `[0-9a-f-]{36}`. Live apply when the stack is running or degraded; persist-only when stopped.
- `resources/rules/manifest.json` `commit` is the **upstream Chocolate4U** revision the rules came from, not a BiFlow commit. Building a `raw.githubusercontent.com/devlifeX/BiFlow/<commit>/…` URL from it always 404s and surfaces as "cloud rule download failed". Fetch snapshot files from the same branch the manifest itself is fetched from; the per-file SHA-256 in the manifest is what guarantees integrity, not the ref.
- Windows `.join("biflow/debug.log")` keeps the `/`, so Explorer `/select,C:\…\biflow/debug.log` is ignored and opens This PC. Join `biflow` and `debug.log` as separate components, normalize leftover `/` to `\`, and pass `/select,` with `raw_arg`. The same class of bug is `mihomo_file_name()` returning `"bin/mihomo.exe"` — join `bin` and the file name separately. Helper Install must not elevate `C:\ProgramData\iran-split\bin\iran-split-helper.exe`: a leftover copy `fs::copy`s onto itself and a GUI-subsystem helper leaves stderr empty. Elevate the packaged helper, skip same-file copy, write `ProgramData\iran-split\install.log` on failure, and use NSIS `$PROGRAMDATA` (not `$COMMONPROGRAMDATA`) for helper/Mihomo install destinations. Packaged Windows helper staging is `$PROGRAMDATA\iran-split\staging` (ADR 0064). NSIS `perMachine` `$LOCALAPPDATA` expands to `C:\ProgramData`, so `$LOCALAPPDATA\biflow\runtime\generations` recorded `C:\ProgramData\biflow\runtime\generations` while the desktop wrote under the user's LocalAppData. The elevated installer ignores a mismatched `--staging-dir`, grants Builtin\Users modify with `icacls`, and the desktop stages into `WindowsPaths.generation_staging_dir`.
- `Start-Process -ArgumentList @('--mihomo', 'C:\Program Files\…')` concatenates array entries without quoting, so clap sees `C:\Program` and `Files\…`, exits 2 inside `Arguments::parse()`, and never reaches `persist_install_error`. Pass one Windows-quoted command line. Use `try_parse()` and write a redacted clap kind (`unexpected argument`) to `install.log` before `error.exit()`.
- `schtasks /TR "\"exe\" --config \"file\""` stores one broken action: `/Create` and `/Run` return 0, the GUI-subsystem helper never starts, and the desktop times out with “installed but is not reachable yet” while every pipe open is `os error 2`. Register the task from UTF-16 XML with separate `Command` and `Arguments`, wait for `\\.\pipe\iran-split-helper-v1` before returning success, and persist `run_named_pipe` failures to `install.log`.
- Never probe a named pipe with `Path::exists()`. It calls `fs::metadata`, an NPFS object has no file attributes to return, and the check reports a healthy helper as missing — turning a working install into a 15s timeout. Open the pipe the way the desktop does and treat only `ERROR_FILE_NOT_FOUND` (2) as absent; a busy instance or a denied ACL still proves it exists. Related Task Scheduler footguns: `<AllowHardTerminate>false</AllowHardTerminate>` makes `schtasks /End` a no-op, so a reinstall then dies on `ERROR_SHARING_VIOLATION` copying over the running helper's own image; `schtasks` writes UTF-16 to a pipe (sometimes with no BOM), so `from_utf8_lossy` alone silently yields text nothing can be found in; and `install.log` is read back one line at a time, so every message written to it must be collapsed to one line first.
- Windows `register_runtime_generation` failing with `INVALID_GENERATION` / `cannot find the file specified (os error 2)` at `C:\ProgramData\biflow\runtime\generations` is the 4.2 NSIS `$LOCALAPPDATA` all-users expansion (ADR 0064), not a missing generation UUID. Do not point helper.toml at a user profile: an elevated Install records the administrator's `%LOCALAPPDATA%` and every later run as the normal user misses it — the Windows twin of the Linux `sudo` uid-0 bug. Reinstalling the 4.3 helper rewrites staging to `C:\ProgramData\iran-split\staging` and the ACL. Never let `canonicalize` errors reach the client bare; name the staging root and the generation directory so one log line identifies the mismatch.
- `RuleManager::pin` must not wait on DoH. Resolve remains metadata-only on `refresh()`. A live apply rebuilds the generation, overlays it into the running Mihomo workdir, and `PUT /configs`; success is persist plus apply when the stack is running or degraded.
- The connection glow rings the shell from `.connection-glow::after` (a fixed, `pointer-events: none` overlay), never the shell's own border — a real border shifts the fixed 1120x760 layout. `running` is green, `paused` amber, every other phase unringed; `data-connection-glow` carries the state so e2e can assert it without reading colours. The pulse is disabled under `prefers-reduced-motion`.
- `install.log` is the only channel out of the elevated Windows helper (`Start-Process -Verb RunAs` cannot redirect stdio and the helper is a `windows` subsystem binary), so the desktop must delete it **before** elevating. The helper overwrites it only when it reaches its own error path; a process that dies earlier leaves the previous attempt's line behind, and reporting a stale reason is worse than reporting none.
- Assigning `field.value` in a custom paste menu does not update a controlled React input. Use the native value setter from `Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")` and dispatch a bubbling `InputEvent`. Capture the target before the clipboard read; unmount or disable afterwards is a no-op. `addRule`/`pinRoute` must rethrow so the form clears only on success. Native WebView2/WebKitGTK `navigator.clipboard.readText()` is often `NotAllowedError`; read and write through `tauri-plugin-clipboard-manager` in Tauri and keep `navigator.clipboard` for Vite/Playwright. Surface a short paste/copy/cut error instead of swallowing it. Direct Rules must `extractHost` before `addRule` so a pasted URL is accepted.
- Session traffic is an in-memory delta accumulator on the desktop process. Do not load `traffic-totals.json`. A repeated poll of the same Mihomo snapshot must add zero. Mihomo totals include each proxy client's own upstream (bypass `ProcessName` connections to DIRECT), so traffic through Hiddify was counted twice and every Connect added its URL-test burst. Subtract bypass-connection deltas, sample from a 2 s backend loop, and hold the store lock across the request (ADR 0111).
- On Linux the running Mihomo workdir under `/var/lib/iran-split` is root-only. A desktop read of the overlaid `config.yaml` fails with `EACCES`, so every Live apply failed and client recovery retried every 10 s. Send the desktop's staged copy of the same generation (the helper verifies its SHA-256). Each staged generation is ~1 MB: prune staging to the newest few before creating one (ADR 0111).
- A Windows Connect that dies at Mihomo readiness with `error sending request for url` is not an internal server error. `CoreError::Platform` maps to `errors.internal` in the UI; map a readiness timeout to `ControllerTimeout`. The controller client must use `no_proxy()` or Hiddify's HTTP proxy intercepts `127.0.0.1:19090`. The helper must not `env_clear()` Windows Mihomo down to PATH-only — restore `SYSTEMROOT` (and spawn with `CREATE_NO_WINDOW`), wait briefly for an immediate exit, and ship `wintun.dll` next to `mihomo.exe`.
- A later Windows field log reached `ready: 7` / `rules_loaded: 65734` and then rolled Mihomo back with "process or TUN disappeared". `GET /configs` is still the TUN authority (no adapter enumeration), but `tun.device` on Windows is often `Meta` or empty — treat truthy `tun.enable` as active, retry the post-readiness process/TUN check for 5s, and split the error. Generate Windows YAML like clash-master: `find-process-mode: always`, `ipv6: false`, `auto-redirect: false`, DoH `#VPN`.
- macOS `utun` devices must be named `utunN`; the kernel `com.apple.net.utun`
  control rejects arbitrary names such as `clash-iran`, so Mihomo never
  creates the TUN and the readiness check sees `mihomo.tun_or_process_missing`
  even though the controller is ready. Normalize `mihomo.tun_name` to `utun9`
  on macOS at config load time (`MihomoConfig::normalize_tun_name_for_platform`,
  `is_valid_macos_tun_name`), and detect the TUN through `GET /configs`
  `tun.enable` — the live `utun` device name is kernel-assigned and need not
  equal the configured name, so `ifconfig <name>` is unreliable (mirror the
  Windows backend, ADR 0104). Launch a `.app` bundle (Hiddify/Happ) through
  `open <bundle>.app` via Launch Services, not the inner Mach-O binary
  directly; running the inner executable starts the process but the
  Flutter/Electron app often never opens its proxy port because it expects
  the bundle environment (`enclosing_app_bundle`).
- The privileged helper validates `mihomo_sha256` on startup and refuses to
  serve with an empty hash (`UnsafeConfig("mihomo_sha256 must be lowercase
SHA-256")`); launchd `KeepAlive` then restarts it in a crash loop and the
  desktop times out with `helper.install_timeout`. `install_macos` must
  compute `sha256_file(&mihomo_stage)` and write the real digest into
  `helper.toml`, not an empty string (mirror `install_linux`).
- An interrupted `cargo test`/`clippy` can leave `corrupt metadata` in `target/debug/deps/*.rmeta`. Delete only the file rustc names (and its sibling `.rlib`) and rebuild that crate. Do not `cargo clean`.
- A `tokio::sync::watch` subscriber misses intermediate `operation_stage`
  values when several `update()` calls run in one worker poll. Yield after
  each announced milestone, and collect stages with `tokio::join!` against
  `receiver.changed()` so the waiter is armed before the operation is queued.
- `pause_stack` used to treat `Stopped` as already complete without checking the lifecycle lock, so Pause succeeded while Connect was still reserved. Reject any other `busy` kind before the idempotent phase shortcuts.
- Workspace Clippy `map_unwrap_or` rejects `option.map(f).unwrap_or(default)`. Use `map_or(default, f)` at the tray setup site and similar lookups.
- `pnpm format:check` includes `docs/considering/*.md`. Compact table separators (`|---|---|`) fail Prettier and the frontend GitHub Action. Run `pnpm exec prettier --write` on new markdown before merge.
- Bundled rule bytes are pinned with `resources/rules/*.json -text`, which covers both `manifest.json` and `iran-business-domains.sources.json`. Contract tests must match that glob; requiring a literal `manifest.json -text` line fails after the curated catalog lands.
- `RuleSet::from_sources` takes the curated catalog as a fourth iterator. Merging those names into `iran_domains` hides the Mihomo order (Iran list, then business catalog, then `MATCH`) from `test_route` and the CLI.
- Playwright `listitem` text for a subdomain pin is the registrable root (`example.ir`, not `www.example.ir`). Responsive screenshots prefer `/opt/cursor/artifacts/screenshots` and fall back to `test-results/responsive-screenshots` when that path is not writable.
- Pause never calls `stop_user_proxy` (Hiddify stays up) but must `clear_hiddify_system_proxy` when the OS proxy still points at Hiddify. Connect must not set the OS proxy; Resume restores the user-data snapshot without logging the endpoint. CLI `DemoBackend` must implement those required trait methods as no-ops; Windows `cargo test --workspace` compiles `iran-split-cli` and fails first if they are missing.
- Basic mobile always shows `data-testid="bottom-nav"`. Tapping Rules, Diagnostics, or Settings writes Advanced and opens that page; Dashboard and About stay in Basic.
- `list_active_connections` may log a row count, never hosts or URLs. Outbound is the last Mihomo `chains` entry (`DIRECT` → `"direct"`, otherwise the client uuid).
- Playwright `getByRole("cell", { name: "DIRECT" })` on live connections matches both the route badge and the outbound `<select>` that also lists DIRECT. Assert the badge `span` or the select value.
- `test_route` is `RuleSet::decide` only. A DIRECT pin can still resolve to Mihomo fake-ip (`198.18.0.0/16`) while Cloudflare DoH answers the lookup. Default DIRECT DNS is Mihomo fake-ip; do not emit `nameserver-policy` or DIRECT `fake-ip-filter` entries unless the operator picks Shecan/Electro/Radar/Mokhaberat/Custom. Pause/Connect after a DNS or pin change. Log the preset name, never custom resolver IPs. Radar `10.x` is a valid DIRECT DNS address; do not reject all RFC1918 resolvers. Schema 2 rewrites the 3.9 implicit Shecan default back to fake-ip. Schema 3 moves `[hiddify]` into `clients` and sets `default_route` to that Hiddify id.
- Do not add `Outbound::OpenVpn`, `openvpn_rules`, `AppConfig.openvpn`, `StackSnapshot.openvpn`, or `starting_openvpn`. New products are catalog presets on `LocalProxy` or `OwnedSideTunnel`. YAML group names come from the ClientId, never the UI label.
- `docs/adr/README.md` is Prettier-formatted like every markdown table: a hand-added index row with different column widths fails `pnpm check`. Run `pnpm exec prettier --write` on any touched ADR/markdown before the gate.
- `createClientInstance`'s `id` parameter inherits `crypto.randomUUID()`'s template-literal type, so a plain literal like `"happ-id"` fails `tsc`. Use UUID-shaped constants (`"11111111-1111-1111-1111-111111111111"`) in tests.
- An import used only by `mod tests` in a platform crate (e.g. `DefaultRoute`) must live inside the test module; at the top of the file the lib build fails `-D unused-imports`.
- Happ and v2rayN share catalog default port 10808 and `generate_config` rejects duplicate local ports (`configured ports must be unique`). Multi-client tests (and operators) must move one client off the shared default.
- Backend tests that call ensure/recover paths must `config.clients.clear()` before pushing fixtures: the default Hiddify instance points at 127.0.0.1:12334, and on a dev host a real Hiddify may be listening — the test would probe a live proxy.
- Native Windows packaging uses `build.ps1`; keep it limited to the portable `.exe` and NSIS installer and aligned with `build.sh` for version, stages, helper staging, and artifact names (ADR 0087).
- Windows script tests must avoid Unix shell spawns on `win32`, accept CRLF checkout lines in YAML/Rust/lockfile assertions, and invoke Python through `py -3` instead of the Microsoft Store `python3` alias. Otherwise the Windows test job reports false failures before testing project behavior.
- Windows helper reinstalls write `C:\ProgramData\iran-split\helper.toml` under elevation; retry sharing/access errors briefly because Defender or the previous helper can hold the machine-wide file during reinstall, then preserve the original I/O cause (ADR 0088).
- If Windows helper install artifacts remain persistently locked, do not keep reusing them: write timestamped config and Task XML files below the machine-wide runtime directory and point the new scheduled task at them, leaving old files untouched (ADR 0089).
- Windows keeps a running `mihomo.exe` write-locked even when the packaged and installed bytes are identical. Before copying helper payloads during reinstall, compare length and SHA-256 and skip the copy when they match; path equality alone does not prevent `os error 32` (ADR 0090).
- Connect progress must not call the helper or the Mihomo controller on a short interval: those calls queue behind `StartMihomo` and steal the controller while providers load. After Mihomo has exited, TUN status must treat a closed controller port as inactive instead of waiting on HTTP. Pause keeps a successful egress probe so Resume can skip `generate_204` and a repeated `mihomo -t` when the config hash is unchanged. A stack `error` phase must show `technical_details`, not only the word error (ADR 0091).
- A live default-route change hot-reloads Mihomo but leaves existing sockets on the previous outbound, so the diagram keeps drawing them on Hiddify. Close every connection when the reload has no single-host rebind, and drop a diagram packet as soon as a newer poll places that host on another branch (ADR 0100).
- A Windscribe `.ovpn` with `client` pulls `redirect-gateway`, DNS, and `block-outside-dns` even when those lines are absent from the file. `--route-noexec` does not stop that. Sanitize a temp copy and `--pull-filter ignore` those pushes, plus `tcp-nodelay`. OpenVPN 2.7 drops Wintun; `AES-256-CBC` in `ncp-ciphers` disables ovpn-dco. Pass `--data-ciphers AES-256-GCM:AES-128-GCM` and `--script-security 2` (level 0 blocks OpenVPN's own `netsh`). Wait for `Initialization Sequence Completed`, and read the adapter name from stdout. Put per-client Connect failures on the card, not the global dialog (ADR 0099).
- Debian calls `prerm upgrade <new-version>` before unpacking an upgrade and
  `postinst configure` afterward; stopping/disabling the Helper in every
  `prerm` leaves the upgraded app without its service. Preserve existing
  root-owned authorization/configuration, update only the packaged Mihomo
  digest atomically, restart, and verify the service in `postinst`. A fresh
  GUI or pkexec package install may not carry `SUDO_*`; never guess the desktop
  UID. Leave Helper provisioning to the app's explicit authorization flow and
  explain that state. On NSIS, always pop and check `nsExec::ExecToLog`'s
  result; an unchecked privileged-helper error must fail the package operation
  (ADR 0095).
- Cargo normalizes hyphens in target names to underscores when creating Windows
  PDB files. Give a package's binary and library distinct target names or Cargo
  emits an output-collision warning during every build (ADR 0107).

- UI Automation discovery on a thread owning the taskbar child timed out
  after initial attachment, even with an own-HWND exclusion condition. Use a
  separate windowless MTA for UIA, keep the HWND owner pumping messages, and
  transfer only copied geometry asynchronously. Reject stale results after
  shell events. The native smoke test must span several periodic discovery
  passes, not only initial attachment (ADR 0116).

- A taskbar child can pass HWND existence/visibility checks and paint into
  its DC while Explorer's XAML hides it from the composed desktop. Use an
  layered child, declare Windows 10/11 compatibility in the shared
  application/test manifest, and force bounded GDI repaints on the owner timer.
  Regression-test actual composed glyph pixels with a single CAPTUREBLT copy;
  per-pixel desktop GetPixel calls stall on GPU readbacks. Scope smoke cleanup
  to the test PID so an installed BiFlow child is never mistaken for a leak
  (ADR 0116).

- Corrected proxy session counters still omit other applications and physical
  link overhead. A Task Manager adapter-throughput display must use that physical
  adapter's OS OutOctets/InOctets independently of the routing engine. Require
  HardwareInterface and operational-up status, choose one physical route, and
  reset the rate baseline on adapter changes; summing TUN + NIC double-counts
  traffic. An opaque layered fill also hides Explorer's taskbar tint: retain
  layered composition but color-key only the background, and test composed
  background continuity and rightmost placement (ADR 0117).

- Quit used to leave the helper-owned Mihomo TUN up while the desktop-owned
  local proxy died with the process, and macOS DNS stayed on `127.0.0.1`.
  Treat `localhost` / `127.0.0.1` / `::1` as one loopback proxy, clear every
  configured local-proxy port, and still delete the TUN when that clear
  fails. Stop Mihomo with `SIGTERM` before `SIGKILL` so it can remove its
  own routes, flush the OS DNS cache, and release the capture if the desktop
  has been gone for 90 seconds (ADR 0120). An update exit stays on Pause.
- A successful macOS DNS restore can still leave every service on
  `127.0.0.1` when `system-dns.toml` captured the tunnel resolver, or when
  `networksetup` returns success while `scutil --dns` does not change. Names
  then fail and a raw IP can still connect. Never store or write loopback as
  the original DNS. If the live resolver is still loopback, set the private
  default gateway, and delete `netstat` routes that still name the TUN. Kill
  a scoped Mihomo orphan on stop when the child handle is already empty
  (ADR 0121).
- Calling `sizeToFit` and `setFrame` on the macOS status button every second
  enters `NSStatusItemScene updateSettings`, which `performAsyncAndWait`s.
  On macOS 26 that wait can sit on the main thread until force quit (73
  minutes on 23 October 2026) while `MenuItem::with_id` from a worker blocks
  forever on the same thread. Change only the attributed title when the
  column width is unchanged, and rebuild the tray menu on the main thread
  only when phase or busy changes (ADR 0122).
- A `--skip-jenkins` DMG retry that drops `--app-drop-link` ships a disk
  image with no Applications alias. Keep the same positions and background
  as `tauri.macos.conf.json` on that retry (ADR 0128).
- macOS `NET_RT_IFLIST2` `if_data64.ifi_ibytes` does not match `netstat -ib`
  on current Darwin. Menu bar speeds must read `IFMIB_IFDATA` /
  `IFDATA_GENERAL`. Wi-Fi reports `IFT_ETHER`, so classify with
  `SIOCGIFMEDIA` and require `IFM_ACTIVE`. Exclude `utun`, `awdl`, `bridge`,
  `anpi`, and the other virtual prefixes even when their flags look up.
  `TrayIcon::set_title` is one proportional line and `None` does not clear
  it, so the menu bar item changes width as the digits change. Draw upload
  above download with the arrow on the right, in an 11-column 9-point
  monospaced attributed title on the `TaoTrayTarget` status button. Hide the
  status icon while that title is shown and restore the retained image when
  it is cleared. Widen both lines together when a fixed unit is longer
  (ADR 0122).

- Apple Silicon in-app update asks the Tauri updater for platform
  `macos-aarch64`. A `latest.json` that only lists Linux and Windows fails
  with "the platform macos-aarch64 was not found in the response platforms
  object" even when the GitHub Release already has
  `BiFlow_*_aarch64.dmg`. Sign that disk image in the release job and publish
  it as the `macos-aarch64` entry. The platform key must stay identical to
  `signed_target` for `InstallKind::Dmg` on `aarch64` (ADR 0126).
- A macOS-only update outcome must be `#[cfg(target_os = "macos")]` on the
  enum variant and on every match arm. Linux and Windows Clippy compile
  that variant as dead code when only the macOS installer constructs it
  (ADR 0129).
- `cargo deny check` fails a pull request when `rustls-webpki`, `tokio`,
  `webpki-roots`, or `webpki-root-certs` fall inside a new RustSec range.
  Update them with `cargo update -p`. `webpki-roots` has two majors, so
  name `webpki-roots@1` (RUSTSEC-2026-0381, 0382, 0383, 0386).
- Downloading/opening a DMG does not install an update. The requested macOS
  automatic updater supersedes ADR 0129: await authorized replacement, verify
  bundle identity and version before swapping, preserve rollback backups on any
  rollback failure, and launch as the desktop user only after the old PID exits
  (ADR 0131). Keep mounted staging out of automatic recursive cleanup before
  starting attach, including cancellation. Linux `.deb` still waits for a manual
  restart; AppImage and NSIS use their existing replace helpers.
