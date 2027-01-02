# Acceptance evidence and recovery

[Harness preparation and running a flow](README.md)

## Installed MCP Apps

Use the reviewed Windows `fresh` procedure in §2.4 with Q0 and exactly
`--cases A1,A2,MCPAPP,A6,A7,M4`. Use a separate binding and a desktop that has been idle for
30 seconds. Any new input ends the probe. This run opens no debugging port and accepts no WebView2
launch overrides. It is excluded from the usual fresh, update and performance lists.

Review the helper hashes and the pinned copy of [the stdio fixture](../../crates/api/tests/support/mcp_window.py).
The driver registers only P-TOOLS. The native helper matches the approved install, PID, start time,
top-level window and owned window before interacting with either surface. It finds
[UI Automation elements](https://learn.microsoft.com/en-us/dotnet/framework/ui-automation/obtaining-ui-automation-elements)
under those windows. It uses [control patterns](https://learn.microsoft.com/en-us/dotnet/framework/ui-automation/ui-automation-control-patterns-for-clients)
to read values, check the expected action and scroll a target into view. In the separate WebView2 fixture,
invoking a button or toggling it through UI Automation completed the action but the input guard then stopped
the probe.

For a main-window action, the helper looks up the [native accessible object](https://learn.microsoft.com/en-us/windows/win32/api/oleacc/nf-oleacc-accessibleobjectfromwindow)
twice under the same owned rendering window. Both lookups must agree on the identity of that object.
Its role, name, document and bounds must match the UI Automation target. The helper checks the original
window and input time again before sending a single [default action](https://learn.microsoft.com/en-us/windows/win32/api/oleacc/nf-oleacc-iaccessible-accdodefaultaction)
or [setting an empty field](https://learn.microsoft.com/en-us/windows/win32/api/oleacc/nf-oleacc-iaccessible-put_accvalue).
It never clicks by screen position, changes the clipboard or sends keystrokes. A main UI approval must
belong to its own document. A missing or ambiguous control stops the sequence. Never try a second
action or another provider after dispatch.

The isolated page issues its own requests. The native helper only reads that page. Its actions are confined
to the main Devbox document. The manual page and its buttons are exercised separately by
[`mcp-apps.spec.ts`](../../app/e2e/mcp-apps.spec.ts). Report manual button operation on Windows separately.

The harness adds `--exercise` and the private run's `mcp-exercise` directory to the reviewed stdio command.
Only this mode lists the additional fixture resource `ui://devbox-demo/step`. A request for it waits for
one of five signals, in order. The server writes a fresh challenge to a new `.wait` file. The native helper
checks the expected on-screen status, the pinned browser and window, and the original input time before
creating the matching `.go` file. The server records `.seen` before returning that single step. A missing
reply, incorrect order or changed ownership stops the exercise. Never reconstruct the files or repeat a
step. Keep this evidence private. A released signal permits the fixture to make a request. Only the main
Devbox window can approve it. The actual result must still be observed.

1. Call `show_demo` with an empty object. Check the original result and the isolated app's receipt of input
   and result. Read the declared UI resource. Decline the draft and the extra call. Verify absence of both markers.
2. Return to the result and reopen the app. Approve only the displayed `confirm_demo` with value 17.
   Verify the single marker, close the view and disconnect. The JSON result must remain available.
3. Start the pinned synthetic chat and leave its permission request unanswered. Reconnect and open the app
   again. Review the draft recipient and text. After accepting, return to the same tab and verify the composer
   and exactly one original instruction. No live account or additional model turn is used.

`mcp-app-attempt.json` reserves one attempt before the native call. Keep this file even after a timeout.
Each `mcp-view-*-attempt.json` marks a proposed opening. A corresponding `mcp-view-*-browser.json`
records the owned browser identity and the temporary directory's leaf name for independent inspection
after interruption. Neither file authorizes cleanup or establishes that the browser closed.
The helper records each distinct browser and temporary profile as soon as the owned window and its browser
are visible, then verifies the same window, process and profile when the view reports ready.
`cases/MCPAPP.json` records the ordered checks, the script hash and receipts. The `releasedSignals`
field records complete signal exchanges separately from the observed steps. A valid interruption records
the first unfinished step, its phase and a reason from fixed lists. The record omits control text, input
times and exception messages. A changed [session input time](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getlastinputinfo)
does not identify its source. Stop even if a window just took focus. Never reset the initial value, issue the
action again or assume that the person at the keyboard caused the change. A desktop input stop or unavailable
UI Automation yields NOT_RUN only with valid evidence. Failed steps, missing receipts and contradictory
markers yield FAIL. A phase retained with an invalid result cannot prove that a call succeeded or a view closed.

`teardown-mcp-app-profiles.json` records `not-opened` when the validated sequence stopped before requesting
the first view, or `verified-closed` after checking that all three browsers, profiles and windows are gone.
Otherwise it records `unverified`. A6 and M4 fail and `retainedResources` flags the MCP Apps WebView2 resources
for review, even if the probe itself was NOT_RUN. Normal uninstall and WSL cleanup still require their usual
ownership and stop checks. The production comparisons still run. Never infer ownership from a temporary
folder name, search for other browsers or retry desktop input to complete this proof.

From the first exclusive ownership record, the driver keeps each staging write in memory. This includes
which parent folders were absent and the identities of the socket directory, inputs and configuration.
It checks the phase and seal against what this run wrote before candidate registration and before cleanup.
An interrupted stage can still clean up its proven WSL resources. The interrupted Windows run remains
failed. A probe also checks the candidate, preflight and seal between cleanup operations.
Missing, linked or changed ownership stops all remaining changes. Keep the installation, installer stage,
fixtures and any attempt file for review. The driver still reads the WSL and Windows production fingerprints,
marks A6 and M4 as FAIL and leaves A7 as NOT_RUN. If a probe was attempted, it records the profiles as
`unverified`. A declined probe alone does not prevent cleanup of an unchanged installation.

Keep the run directory and follow §5 if interrupted. Inspect any retained fixture paths before taking action.
Never discard a changed fixture tree. Last-input checks and visibility checks are independent of control matching.

## Installed performance

Use the approved Windows `fresh` procedure in §2.4 with Q0 and exactly one of the following case lists per run.
Each list needs its own binding. The ordinary runs omit all five.

- `--cases A1,A2,firstView,A6,A7,M4` keeps A2 separate. The next 20 launches each follow a verified exit.
  Leave the desktop idle for 30 seconds beforehand and throughout. Each launch and forced stop requires the original
  last-input tick. On activity or a failed read, a running app and its data are retained for recovery.
  `cases/firstView.json` holds the samples for both first-view and sc2-first.
- `--cases A1,A2,idle16,A6,A7,M4` records the empty state, registers 16 fixture projects and uses A8's gated close.
  Leave the app in the tray for 600 seconds. `cases/idle16.json` holds one-core CPU and decimal MB of daemon RSS.
  Only these two case files go to the verdict reader, alongside measurements from the same SHA.
- `--cases A1,A2,chatView,A6,A7,M4` runs the pinned `synthetic` executable with isolated Python and bytecode off.
  Only that script is executable by its owner. The probe uses synthetic events, including an in-memory paste
  that leaves the system clipboard untouched. It reserves a second instruction, pauses the
  queue, refuses the request and checks six ordered answer rows and a visible interior row's offset after tray handover.
  The private host socket directory must be absent before staging. Cleanup verifies its identity and removes only the
  recorded task generation's socket after scopes stop. The second
  start shows the original process. A cold process restart remains unmeasured.
- `--cases A1,A2,noteView,A6,A7,M4` checks a date cell, table and editor focus, and closing the view menu at
  100%, 125% and 150% app scale. Escape cancels date editing, then leaves the table for the body.
  It does not open the system date picker.
- `--cases A1,A2,runView,A6,A7,M4` uses same-named task definitions and a disabled personal schedule. It checks
  the skip policy and sends the fixed personal navigation event to the main window. It never enables the schedule,
  starts either task, or clicks a Windows banner.

For a guarded failure in these last three views, read `cases/<case>-error.json`. A reply bound to the launch
and case records `failure.step` and `failure.reason`, also in the case's `viewFailure`. The handover check
uses `chatReturn` in the error and stays under `chatView`. Only known step and reason codes are saved.
An unrecognized reply or a transport error gives a generic failure without page text.
When running the unit tests from the separate harness copy, set `S7_WORKTREE` to the checkout as in the
[preparation instructions](README.md). The conversation tests use that revision's tmux configuration.
To include both optional scripted daemon tests, set `CONVERSATION_TEST_BIN` to the absolute path of the
matching WSL debug CLI with `dev-gateway` support. Check that loopback ports 1450 and 1451 are free first.
The sandbox replaces `/tmp`. Keep the checkout, harness copy and CLI outside that directory. The tests
create private homes under `/var/tmp`. Only the watch supervisor receives the checkout's app directory,
as the working directory for its Vite process.
The scripted tests use synthetic tools. Leave the real-use conversation run out of unit verification.

## 3. W1 (라): a controller step, not a harness case

W1 (라) needs interop (R-IOP). Run it with Wave 1, after Q0, and before the `fresh` flow. It needs no install.

1. Under the default lock:

   ```sh
   cd $W && source ~/.cargo/env
   python3 -B scripts/verify-resources.py -- cargo test -p devbox-cli --lib -j 2 --no-run
   ```

   Note the test binary path from the `Executable unittests src/lib.rs (...)` line.
2. Inside the `windows-acceptance` session:

   ```sh
   env $ENVV python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
     env DEVBOX_TEST_WINDOWS_POWERSHELL=/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe \
         'DEVBOX_TEST_WINDOWS_DIR=C:\Users\<windows user>\AppData\Local\Temp' \
     <test binary> windows_exec::probe_tests::the_holder_receipt_waits_for_an_orphan_that_outlives_the_bootstrap --ignored --exact
   ```

   If this session already holds the lock, run the same `env ... <test binary> ...` without the wrapper. A nested
   wrapper waits, then exits 75.

PASS only when that run's output shows `1 passed; 0 failed` for that test.

## 4. Evidence

Each run writes to `$S7/runs/<sha8>-<hex8>/` (mode 0700):

| File | Content |
|---|---|
| `acceptance.json` | The matrix. Every selected case has a status; unselected cases are NOT_RUN. |
| `driver-result.json` | Phases, cleanup, `retainedResources`, `prodComparison`, `acceptAbsentAfter`, `bridgeRepeats` (§5). |
| `bridge-repeats.jsonl` | Only after a repeat: one row per repeated Windows call (§5). |
| `review-approval-used.json` | The approval this run used. |
| `cases/<ID>.json`, `cases/<ID>-mcp.json`, `cases/<ID>-step.json` | Per-case evidence, the MCP pairs (redacted), and a failing step. |
| `cases/<ID>-error.json` | The error that ended a case as FAIL: type, bounded message, exit code and redacted stderr. |
| `cases/<ID>-stop.json` | A stop pattern that ended a block: the pattern's name, the lines that matched it (`matches`: at most 5, each with 2 lines above and below; `matchCount`) and the last 15 captured lines. All of it is redacted and cut to 400 characters a line. The case row keeps the same as `stop`. |
| `console-windows-samples.json` | W1-F (a): the watcher's achieved interval, skipped samples, the first sample's windows and every console window that appeared later. |
| `cases/A8.json` | A8: each phase's window and action time, the commands with the window state before and after, the idle gates (`gates`: each check and the last input times), every 100 ms sample (`samples.columns`), the child reads (`childReads`), the `docker` children (first and last seen, arguments), the bridges (`late`: found after the first sample), `mode`, `failKinds`, `notRunKind`, `bridgeShares`, `agentLate` and `final` (the state left as `left`, any repair). |
| `fixture-cleanup.json`, `cleanup-product-steps.json` | The owned cleanup: units, the fixture root, the parents removed or kept. |
| `ownership-owned-*.json` | The owned-resource manifest. |
| `product-scripts.json`, `mcp-closed.json` | The bound product scripts used, and the closed MCP processes. |

After a Windows flow, `teardown-wsl-worktree-orphans.json` checks for live processes of the current WSL user
whose parent is PID 1, whose kernel start tick is newer than the run's start tick, and whose cwd has the exact
device and inode of the acceptance checkout. A match fails teardown and records only its PID and start tick.
The scan sends no signals. After an access denial it reads the process owner, state, parent, start tick and
working directory again, once, within the original ten-second limit. Persistent denial, uncertain identity
after the denial or a missed deadline fails the check. Keep the original verdict when a later read succeeds.
The controller can review the retained process.

The driver prints `{status, evidenceDirectory, cases}` at the end.

**Status rules:**
- A FAIL in any case makes the run FAIL.
- NOT_RUN rows carry the matrix's sentence. A partial row shows `NOT_RUN(부분: ...)`.
- A row that sends to a tool records `sendGate`: for each send, the state and the stop check just before it, and
  whether it was sent.
- Case rows also keep, where they apply: `checks`, `attentionBoundSeconds`, `toolExit`, `trustFlagSet`,
  `configSha256`, `toolBinary` and `passiveNotices` (see §"Rules the harness keeps").
- W1-F (a) comes from one long-lived watcher (`native-observe.ps1 -Action console-watch`). It samples every
  250 ms from before the first W1 run to the end of W1-F. Any console window that appears after the first sample
  fails (a), whoever owns it, the user's own windows included. (a) is NOT_RUN when the largest gap is over 500 ms, a
  sample is skipped or cut, or the watcher ends early.
- A second is active when the bridge moved more than 25 % of V0's bytes per second in it; active seconds count when at
  least 2 s apart. A8 passes when V0 has at least 3 counted ones, S1 and R1 move more than 25 % of V0's bytes per second
  with at least 2 counted ones, the first within 3 s of the action, and H1 and M1 have no `docker` child after the settle and at most 25 % of V0's bytes per second. The
  action is the moment the agent posted SC_RESTORE, or the moment the second start ended (it hands over first), both on
  the agent's stopwatch. A shown phase needs no `docker` child: the daemon reads the containers only every 30 s.
  - With enough activity, late or slow polling fails as `visible-without-polling`. A hidden phase with polls fails as
    `hidden-with-polling` (#678 not fixed). A window or app that went fails as `window-gone`, a second app that kept
    running as `second-instance`.
  - Fewer than 3 active seconds in V0 or 2 in either S1 or R1 give NOT_RUN (`no-signal`) unless another
    failure is proven. A gap of more than 0.5 s between samples or 0.2 s
    between child reads, a changed daemon, a command whose effect did not show, and `user-active` also give NOT_RUN. The row's
    `notRunKind` names which.

## 5. If a run is interrupted

- **A Windows call that never started is repeated.** WSL sometimes finds no 512 KiB of contiguous memory for one of the
  four WSL interop connections of a PowerShell call (`page allocation failure: order:7`). The call then ends after 10 s
  with exit 1, nothing on stdout and only `UtilAcceptVsock:...: accept4 failed 110` lines on stderr. Windows PowerShell
  was not started (WSL 2.7.12: `CreateProcess` follows all four connects), so the same call is safe to make again. One
  very short gap remains: when the fourth connection completes just after WSL's last wait ended, the program starts and
  is not reliably ended. After a WSL update, read the source again. The harness repeats at most 5 times, after 2, 4, 8, 8
  and 8 s, then fails as for any other command. Any other result, a timeout included, is never repeated.
  - Calls through `run_checked`, the interop probe and `validate.py`'s parser check can repeat.
    `native-mcp-app.ps1` runs at most once per reserved attempt, including on this bridge error.
    `run_probe` and the long-lived `LineProcess` helpers also stop after one failed start. Such a failure
    can end G1 or G2 (both use both), A4 (its unrelated listener), A8 (the window agent) or W1-F (the console watcher).
  - **Wait; do not kill the driver.** With a dead bridge each call takes 90 s and nothing is printed: the clean-up takes
    about 6 min (about 18 min in the update flow). Killing the driver then leaves the test build installed.
  - `bridgeRepeats` in `driver-result.json` lists each repeat (UTC time, helper script and action where the call names
    them, attempt). The child helpers write theirs to `bridge-repeats.jsonl`, which the driver merges in;
    `bridgeLogError` says when that file could not be read.
- **Teardown runs in `finally`.** It handles every failure the driver can catch: the seal, the owned cleanup, the
  prod comparison and the accept-absent proof.
- **If the driver process itself was killed**, the next run's preflight refuses while accept residue exists. That
  is fail-closed. Act only when teardown did not finish, and never delete anything by hand. Then (review C6):
  1. Read that run's `ownership-owned-<token>.json`.
     - If the run folder has no `seal-owned-resources.json` and the run reached install or setup, seal first, then
       clean up, both under the lock (review 6, R6-M1). The driver writes that file only after its seal returns
       (`driver.py:380-386`). `sealedPaths` alone does not show the seal, because the stage writes its own folders
       there first. The CLI `seal` does not write the file, so seal at most once: if cleanup then refuses, stop and
       leave the residue for the controller.

       ```sh
       cd $W && env $ENVV PYTHONDONTWRITEBYTECODE=1 python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
         python3 -B $H/wsl-owned.py seal --ownership $S7/runs/<run>/ownership-owned-<token>.json
       cd $W && env $ENVV PYTHONDONTWRITEBYTECODE=1 python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
         python3 -B $H/wsl-owned.py cleanup --ownership $S7/runs/<run>/ownership-owned-<token>.json
       ```

     - If it has `sealedPaths` but no `resealed` key, and its `flow` is an upgrade flow (`wsl-upgrade` or `upgrade`,
       or `update` once its update began: the run folder has `native-update-begin.json`), reseal first, then clean up, each under the lock (review 5, R5-M1). The run stopped between the rc.2 install and
       its reseal, and cleanup alone refuses at a unit file or accept path that the rc.2 phase changed or created.
       Reseal is not a second seal: it accepts a changed file only as a setup-managed unit that starts with the setup
       marker.

       ```sh
       cd $W && env $ENVV PYTHONDONTWRITEBYTECODE=1 python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
         python3 -B $H/wsl-owned.py reseal --ownership $S7/runs/<run>/ownership-owned-<token>.json
       cd $W && env $ENVV PYTHONDONTWRITEBYTECODE=1 python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
         python3 -B $H/wsl-owned.py cleanup --ownership $S7/runs/<run>/ownership-owned-<token>.json
       ```

     - Otherwise, when `sealedPaths` is present, run only the `cleanup` command. Never seal again: a second seal would
       re-hash the files.
     - Any refusal leaves the residue for the controller to review.
     - **After a WSL restart (N1).** A restart empties the tmpfs `/tmp`, and the fixture root with it. The same
       commands still work: `seal`, `reseal` and `cleanup` go on when `lstat` proves the root absent.
       - They skip only the root's own steps: its projects with their tasks, runs and terminals, its worktrees, the
         vault and the marker. The units' stop still ends those processes.
       - Every other owned resource is removed by its manifest and seal rows, as before. The printed result says
         `"fixtureRoot": "absent"`, and so does `fixture-cleanup.json`.
       - A root that exists but is not the owned 0700 directory with the matching marker still refuses. Every other
         action, the driver's own teardown included, still needs the root.
  2. For a Windows flow, report the Windows residue read-only. The paths are `nativePreflight.installPath` and
     `nativePreflight.windowsRoot` from that run's ownership manifest. The command is below this list.
- **There is no standalone native cleanup entry point.** Removing Windows residue needs the controller's
  decision.

**After a killed `update` run (1.0.1).** If the run folder has `native-update-begin.json`, the product's update may
have replaced the owned executable and relaunched the app with the debug port open, so the plain stop alone refuses
(the executable pin). With the controller's decision, run these four in this order, each under the lock, and stop at the
first one that fails (everything is then retained and reported):

```sh
PSX=/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe
HW=$(wslpath -w $H); OWN=$(wslpath -w $S7/runs/<run>/ownership-owned-<token>.json)
L="[Console]::OutputEncoding=New-Object Text.UTF8Encoding; & ([ScriptBlock]::Create([IO.File]::ReadAllText('$HW\native-lifecycle.ps1'))) -Ownership '$OWN' -HelperRoot '$HW'"
$PSX -NoProfile -NonInteractive -Command "$L -Action 'update-adopt' -WaitSeconds '600'"   # waits for the runner, records the relaunched app
$PSX -NoProfile -NonInteractive -Command "$L -Action 'stop-owned'"                        # exact PID, path and start time only
$PSX -NoProfile -NonInteractive -Command "$L -Action 'assert-stopped'"                    # no owned app, runner or debug port left
$PSX -NoProfile -NonInteractive -Command "$L -Action 'uninstall'"
```

If `stop-owned` reports an app that started after it, repeat `update-adopt` and `stop-owned` before `assert-stopped`
(the driver's own teardown does this up to three times). Then the WSL steps of item 1 follow.

The read-only residue report (step 2):

```sh
PSX=/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe
HW=$(wslpath -w $H)
$PSX -NoProfile -NonInteractive -Command "[Console]::OutputEncoding=New-Object Text.UTF8Encoding; & ([ScriptBlock]::Create([IO.File]::ReadAllText('$HW\native-observe.ps1'))) -Action residue -InstallPath '<installPath>' -WindowsRoot '<windowsRoot>'"
```

## 6. Optional live-artifact unit test

The suite skips the live-artifact test unless both of these are present:
- `S7_LIVE_ARTIFACTS=1`;
- `$S7/test-binding.json`.

```json
{"candidate": {"sha": "<CAND>", "runId": 41423905881, "version": "1.0.0-rc.2", "artifacts": "windows-run-rc2"},
 "baseline": {"sha": "<RC1>", "runId": 41374466543, "version": "1.0.0-rc.1", "artifacts": "windows-run-rc1"}}
```

```sh
(cd $H && S7_LIVE_ARTIFACTS=1 python3 -B -m unittest test_s7_harness.Provenance.test_live_artifacts -v)
```

## 7. The update flow and the foreign files (1.0.1)

Two release gates of 1.0.1 have never run on an installed app: the app's own update, and what the installer and
the uninstaller do to files they did not install.

### 7.1 What the product allows (read from the source; re-check the lines against the bound SHA)

- **The fixture.** An accept build (`cfg devbox_update_fixture`, `app/src-tauri/build.rs:19-30`) reads the environment
  variable `DEVBOX_UPDATE_FIXTURE` once at start (`app/src-tauri/src/platform/update.rs:26-48`) and opens that folder
  with `Fixture::open(path, source)` (`app/src-tauri/src/core/update/fixture.rs:35-95`). `source` is the 40-hex
  `SOURCE_SHA` the build was compiled with. The folder holds:
  - `owner.json` (at most 2048 bytes, exactly these keys): `schema` 1, `channel` `"accept"`, `sourceSha` equal to the
    **running** build's `SOURCE_SHA`, a stable `currentVersion`, `metadataSha256`, `installerSha256`;
  - `metadata.json` (at most 1 MiB): a GitHub release. `release::select` (`release.rs:46-100`) needs a tag `v<stable>`
    above `currentVersion`, not a draft or prerelease, and exactly one asset: id above 0, name
    `devbox-<version>-setup.exe`, state `uploaded`, the exact API and download URLs, a size of 1 byte to 256 MiB, and a
    digest `sha256:<64 hex>`;
  - `installer.exe`: exactly that size and sha256.
- **The source SHA.** `Fixture::open` compares only `owner.json`'s `sourceSha` with the running build
  (`fixture.rs:48`). Nothing names the installer's source SHA: the installer is bound by size and sha256 only. So a
  version-N build can be given the installer of another source SHA.
- **The version.** The baseline's accept fixture runner validates the manifest target before installation and checks the
  installed `devbox-version.txt` before relaunch. For `same-version`, bind the same full version on both sides. The
  fixture offers its stable x.y.z core and the runner expects the full resource version, including any RC suffix.
  For `next-version`, bind a stable candidate whose x.y.z is higher than the baseline's. The runner expects exactly
  the manifest target and refuses a lower target or a target with prerelease or build metadata.
  See `Binding::fixture_relaunch_version` in `core/update/runner.rs` and `validate` and `expected_version` in
  `platform/update_runner/execute.rs`. The tagged 1.0.1 accept runner always expects its own resource version (§7.4).
- **The commands.** The Settings screen calls, in this order (`app/src/features/settings/nativeUpdate.ts:155-162,
  202-226`, `Update.tsx:96-113`, `UpdateConfirmation.tsx:97, 124-128`): `update_status` (and the `devbox://update`
  event), `update_check`, `update_download {generation}`, `update_install_summary {generation}`,
  `update_install_confirm {generation, confirmationId}`.
- **No user gesture is needed.** No update command checks the calling window or a gesture
  (`platform/update.rs:93-142`, `platform/update_install.rs:15-47`). The quit approval is not a click either:
  `update_install_confirm` starts a quit round, the app sends `devbox://prepare-quit` to every document window
  (`platform/quit.rs:138-175`), and each window's own code answers with `quit_prepared`. The harness calls the five
  commands in the main window and never `quit_prepared`, `quit_window_ready` or `quit_app`: every window approves
  through its real code. The dialog's own rule that the daemon counts must have loaded
  (`UpdateConfirmation.tsx:117-123`) is screen-only; the harness records that `agents.list` answered instead.

### 7.2 What the `update` flow does

1. The gates, the prod fingerprints and the stage, as in `upgrade`. Both sides are bound; the baseline is the running
   build.
2. `native-lifecycle install` of the baseline, then `update_fixture.build_fixture` writes `<owned stage>\update\`
   (`installer.exe` is a byte copy of the candidate's accept installer, checked against its receipt).
3. `native-lifecycle launch -CdpPort <port> -UpdateFixture <owned stage>\update`. The port is 39000–39899, derived from
   the run token; the launch refuses an occupied port.
4. One owned shell task (`s7-shell`: bash, no tool) is created; its tmux session identity is read. With UP2 selected the
   `update` set of foreign files is planted in the install folder.
5. `update-begin`, then the screen's commands through `native-cdp.ps1`: `update_status`, `update_check` only while the
   phase is idle or failed, `update_download`, `update_install_summary`, `update_install_confirm`. The app checks by
   itself at start, so the release is often already `available` and `update_check` is not sent at all (it was not in
   run `ceda4811-e2f2d5b7`; see its `update-commands.json`). Then `update-observe` is polled until the product's runner
   has ended and the relaunched app runs; `update-adopt` records that app and pins the installed bytes.
   - Each poll is one PowerShell start through WSL interop, so the polls are usually 4 to 6 s apart (3.4, 9.8, 13.8 and
     18.9 s after the confirm in that run), not a fixed interval; a repeated call (§5) can add up to 80 s.
   - `runner.oldExitedAfter` and `runner.newAppAfter` are therefore upper bounds: the time of the first poll that saw
     the old app gone, or the new app running. The time limits are judged on them, so a late answer never passes.
     `update-observe.json` keeps every poll with its time `t`.
   - `connection.gapSeconds` does not depend on those polls: it is sampled inside WSL every 100 ms
     (`connection.maxStepSeconds` is the longest step between two samples).
6. The instance proof and the reseal for the candidate, `update_status` on the new app (its `currentVersion`),
   `installed-identity` (the bundled Linux binary equals the candidate's artifact) and the prod comparison.

Guards before the update can change anything: `update-begin` refuses unless NSIS's memory of the product (the default
value of `HKCU\Software\github\Devbox Accept`, as every earlier run recorded it) is this run's owned install path
and `%LOCALAPPDATA%\Devbox Accept` does not exist; the launch refuses unless the fixture's `installer.exe` is byte for
byte the staged candidate installer. If `%LOCALAPPDATA%\Devbox Accept` exists afterwards, `update-adopt` and
`assert-stopped` fail and everything is retained.

The watch ends as a success only on the runner's own `installed` record, or when the relaunched app has removed the
stage folder it read (the product does that only for an installed record); a `failed`, `unknown` or `cancelled`
record is read first.

**UP1** passes only when all of these hold: the installed executable changed and the runner recorded the install
(`installerRan`); exactly one relaunched app answers in its `main` window (`newAppStarted`); the reported version,
`devbox-version.txt` and the bundled version equal the candidate's bound version (`version`); the relaunched build is
the candidate (`identity`); the WSL boot id and PID 1 are unchanged (`distroUp`); the tmux session, pane and task are
the same (`tmuxSurvived`); the connection gap was measured (`connectionGapMeasured`); prod is unchanged.

`identity` and `installerRan` decide which build runs. The product shows its source SHA nowhere at run time, so
`identity` is three facts together (`identityHow` in `cases/UP1.json`): the installed `devbox-linux` is byte for byte
the candidate run's Linux artifact, whose receipt names the candidate SHA; the running daemon is that same artifact
(the instance proof of the candidate phase); and the relaunched app refuses the fixture it inherited, whose
`owner.json` names the baseline SHA, so its compiled `SOURCE_SHA` is not the baseline's. In the shape `same-version`
both builds report the same version, so `version` is recorded and must hold but is left out of `decidingParts`.

**What UP1 proves about the daemon depends on the two Linux binaries.** The app deploys its bundled `devbox-linux` and
restarts the daemon only when that binary differs from the installed one.
- **Same binary in both builds** (run `ceda4811-e2f2d5b7`: one sha256 for both): the daemon is not redeployed and not
  restarted. The instance proofs before and after show the same PID and the same systemd InvocationID. UP1 then proves
  the **app** update and restart only: the new app connects to the daemon that was already running. It says nothing
  about a daemon swap.
- **Different binaries:** the relaunched app deploys the candidate's binary and restarts the daemon; the candidate
  instance proof then holds another PID and InvocationID, and UP1 also covers the daemon swap under a running tmux task.

UP1 records which one happened as `daemonReplaced` (true or false, from the two instance proofs; `daemon` keeps both
sides). It is never judged, because not replacing is correct for equal binaries, but it must be known: a run whose
proofs lack the PID or InvocationID fails `daemonRecorded`. When it is false, the case's reason says so, also on a PASS.

The gap is a measurement without a threshold: inside WSL, every 100 ms, from the first sample without the old app's
`devbox bridge` process to the first sample with a new one.

**UP2** reads the `update` set back after the installer ran and removes exactly that set. **A7** (also in `fresh`)
plants the `uninstall` set before the plain uninstall; `native-lifecycle uninstall -Foreign` reads it back before the
owned tree removal, and removes exactly that set. Both pass only when every file is still there with the same length
and sha256.

A7's read counts only after the uninstaller's own end. The NSIS uninstaller goes on in a copy of itself after
`uninstall.exe` returned, so the helper first waits (read-only, at most 30 s) until `uninstall.exe` is gone and the
uninstaller removed its `Uninstall\Devbox Accept` registration, then reads the files twice, 1 s apart. A7 fails when
that end was not seen (`uninstallerEnded`) or the two reads differ (`stable`), whatever the files looked like.

Limits to state with a result:
- `distroUp` is weak evidence for the product's keep-alive: the harness itself runs inside the distro. The observed
  `wsl.exe ... --exec sleep 900` child of the runner (`keepAlive`) is the direct evidence. It ends by itself within
  15 minutes and is recorded, not stopped.
- The debug-port app is ended in teardown: `update-adopt` (it waits up to 600 s for the product's runner and installer,
  then records the relaunched app), `stop-owned`, then `update-observe` again; the round repeats, at most three times,
  while a runner, an installer or an owned app process is present. `assert-stopped` then requires that no process runs
  the owned executable, no update runner or installer runs, and the debug port is closed. If any of that fails,
  nothing is uninstalled, the stage is kept whole, the resources are retained and the run is FAIL.

### 7.3 What the first live runs showed (2026-11-25)

Run `ceda4811-e2f2d5b7` (`update`, shape `same-version`, baseline `a09a9966`, candidate `ceda4811`, both 1.0.0):
UP1, UP2, A7 and M4 passed. Run `a09a9966-fcc46e17` (`fresh` with A1, A2, A6, A7, M4) passed before it.

Shown by those runs:
- The PowerShell helpers parse, and the C# of `process-launch.ps1` compiles: the installed self-check ran through it.
- The product's runner started from the harness-launched app (`runner.runnerSeen`): its job breakaway works when the
  app was started by a WSL-started PowerShell. The installer ran from the stage (`installerSeen`), and the relaunched
  app removed the stage folder (`runner.installed` is `acknowledged`).
- The debug-port listener descended from the owned app, before and after the update, and the relaunched `--minimized`
  app had a `main` page that answered `update_status`.
- The relaunched app read the old build's stage records and started (no blocked-start message box).
- The connection gap was 19.27 s (`connection.gapSeconds`, 447 samples, longest step 0.15 s). The old app was first
  seen gone 9.8 s and the new app first seen 18.9 s after the confirm (upper bounds, §7.2).
- The planted files survived the update (UP2) and the uninstall (A7; the uninstaller's end was seen after about 3 s,
  `comparison.waitMs` 2961 and 3668). The installer kept the owner marker (`adoption.markerRecreated` false).
- NSIS's memory was the owned install path, and no default install folder appeared (`defaultInstallPresent` false).
- The runner's `wsl.exe ... --exec sleep 900` was seen as its child (`runner.keepAlive`) and left to end by itself, as
  the product designs it (at most 15 minutes).
- Teardown needed one round: nothing was left to adopt, the exact stop ended the relaunched app, and
  `assert-stopped` passed (no owned app, runner or open debug port).
- `update_check` was not sent: the app's own startup check had already reached `available`.

Still unproven:
- **A daemon swap.** Both builds bundled the same Linux binary, so the daemon kept its PID and InvocationID (§7.2).
  A run with two builds whose `devbox-linux` differ is needed for that.
- **The shape `next-version`.** This same-version run did not exercise a version change. A version-crossing run needs
  a baseline with the fixture runner described in §7.1.
- **Teardown with a runner or installer that never ends.** The bounded wait, the three rounds and the retained result
  are covered by unit tests with fakes only.
- **A blocked start.** If the candidate cannot read the baseline's stage records (`core/update/runner_recovery.rs:61-130`,
  `platform/update_runner.rs:309-338`; a record field the two source SHAs do not share, `runner_files.rs:46-57`), it
  shows a message box and exits with 3. The harness would see a process without a page (`newAppStarted` fails) and
  teardown would record and stop it. That path has not run live.
- **The input rows of opencode and pi** (the rules under "Keys and typed commands"): no live capture yet.

### 7.4 Choosing the baseline

An update run exercises the baseline's runner (prepare, quit round, commit, installer, relaunch) and the candidate's
startup. Bind each accept installer to its own source SHA, build receipt and artifact digest.

- For `--update-shape same-version`, choose another source SHA with the same full version as the candidate.
- For `--update-shape next-version` from 1.0.1 to 1.0.2, use a 1.0.1 accept build containing
  `Binding::fixture_relaunch_version` and bind the 1.0.2 candidate as the target. Record the baseline SHA so the
  report identifies the 1.0.1 runner that actually ran. The unmodified tagged 1.0.1 accept runner checks
  `devbox-version.txt` against 1.0.1 and refuses to relaunch a 1.0.2 installation.
