# S7-14 accept acceptance harness (1.0.0-rc.2)

## About this copy (2026-11-25, ADR 0018)

This folder is the versioned source of the Windows acceptance harness. Until 2026-11-25 it lived only in the Git
common-dir of one PC.

- **Imported as run.** The import at commit `a09a9966` was byte-for-byte the harness that accepted the 1.0.0 code
  candidate `cc704e6f` (runs `cc704e6f-a17b22a5` and `cc704e6f-282b323d`); its helper hashes equalled that run's
  approved `helperSha256`.
- **Since 1.0.1 the code differs from that copy.** Added: run arguments for the artifact folders, branches and distro
  in the binding; the key settle and the exact input-row rule; one launcher for every start of the owned executable;
  ASCII-only PowerShell helpers; the running prod app in the prod fingerprint; the `update` flow with UP1, UP2 and A7
  (list below). This code was reviewed in full before its first live runs, `a09a9966-fcc46e17` (`fresh`) and
  `ceda4811-e2f2d5b7` (`update`), both on 2026-11-25.
- **Run copy.** Runs still happen from the run copy in the Git common-dir (`devbox-verification/s7/harness/`), because
  the driver keeps its run state next to the code: `answers.json` (the user's answers), `source-binding.json`,
  `review-approval.json` and `helper-manifest.json`. Those files are not in the repository.
- **Before a run:** the run copy is synced from the repository (copy the code from here, then confirm with `diff -r`
  that it is the same). A helper that changed since the last approval changes `helperSha256`, which the independent
  reviewer approves again together with the binding (§2.3).
- **Not wired into CI.** Run the harness tests by hand (`python3 -B -m unittest discover`), as §1 says.
- The text below still says rc.2 in places and uses that run's paths; it is kept as written.

### Installed terminal timings

SC10 is opt-in and never mixed with the ordinary fresh or update runs. Start with a clean checkout at the verified
Windows build SHA. Build the probe using `pnpm --filter app exec vite build --config acceptance/vite.config.ts`
under the resource guard. Verify the resulting `app/dist/acceptance/terminal-probe.js` against the fixed SHA-256 in
both `sc10.py` and `native-cdp.ps1` before approving either helper. Changes to the probe require independent review.
The probe stays out of shipped assets. Use the fresh procedure below with exactly `--cases A1,A2,SC10,A6,A7,M4`.

This explicit run adds a process-local debug port to a fresh accept launch. Its first paint is marked instrumented.
The client checks ownership, the loopback listener, the pinned bytes, and the exact labels of two temporary agent
popouts. The existing terminal probe opens synthetic sessions in one and measures ping latency in the other. The
driver recomputes the percentiles from `cases/SC10.json`, including late replies. The probe closes its own sessions.
After those intervals and session cleanup, the pinned probe opens Settings and the performance tab in the owned
accept main window. It checks the app identifier before clicking. Only numeric readings leave the panel.
`cases/SC10.json` records `performanceView` separately from the terminal budget and compares the displayed bridge
and visible first agent-list paint to the same process's A2 trace. Check both results independently.
The ordinary owned-process teardown closes both windows with the test app and verifies that the port is gone.
See the [measurement description](../../app/acceptance/README.md). No prod WebView is inspected.

If an echo input fails, `failureAt` stays `echo` even if cleanup also fails. A verified `echoFailure` records the
one-based `ordinal` in `warmup` (1–10) or `sample` (1–200), `reason` (`timer`, `ended`, `endedBeforeWrite`, or
`writeRejected`), rounded `elapsedMs` (0–60000, null before a write), and the booleans `otherData` and `closeFailed`.
The last flag concerns the immediate close. `cleaned` records whether window A's final cleanup succeeded.
`cleanupIds` lists owned terminals reported by cleanup errors. Window B's final ping stop has its own boolean
`stopPingsFailed`, even after an earlier failure. Only a confirmed stop yields false. The helper and driver
validate the record before saving. Missing confirmation, invalid types or incomplete echo evidence always fail.

### Installed draft protection

Use the reviewed fresh procedure with exactly `--cases A1,A2,DRAFT,A6,A7,M4`. This separate run requires Q0 and
its own approval. It stages one fixed note in the owned vault and starts the candidate with the process-local
debug port. A2 is marked instrumented. The note popout and the main window can take focus.

Only this launch passes a DRAFT argument to the owned accept executable. The launch helper checks the approval,
helper hashes, fresh profile, source and port derived from the run directory name. The ownership marker has a
separate token. The accept build checks its compiled source, the argument and exact loopback flags before
registering a Tauri document-start script. Production builds exclude it.

The first top-level document in each expected window must start without user activation. Host script execution
can also set sticky activation later. Every check requires uninterrupted capture listeners and zero trusted input
counts for the monitored Event Timing events, including the activation triggers. Each step checks the process,
port and source binding and requires fresh replies from the other windows. Missing evidence, document replacement,
frames, unavailable storage or a trusted input stop the probe. The fresh profile stores only ready and stop flags
for these checks. No event data or counts leave the document.

The fixed WebView steps check the owned listener, accept identifier, origin, labels and routes. They edit only
an initially empty hidden capture. The main window receives `devbox://quit`. After a second synthetic edit, the
probe clicks the previous confirmation once, verifies the new warning and the retained draft, cancels and
clears only its own text. Once `s7-draft.md` is ready, it rechecks that Agents is still selected in the main
window. It focuses the note editor and dispatches a synthetic Ctrl+6 to that editor only.
Main must move from `/agents` to `/tools` while the same note editor stays open. A failed guard stops further input.

`cases/DRAFT.json` contains the owned PID, port and boolean checks. On a failed check, `failure.step` identifies
the first unfinished step and `failure.reason` gives a fixed code. The driver rejects unknown codes, extra fields
and checks that completed out of order. The probe never records page addresses, titles, contents or error text.
The synthetic WebView tests run the embedded JavaScript in Node without connecting to a browser. Ordinary teardown
closes the owned app, verifies port closure and removes the fixture. DRAFT does not submit a capture, approve
the replacement draft, install an update or test physical keyboard handling.

### Changes for 1.0.1 (the code here differs from the imported run copy)

Each item is a lesson of the 1.0.0 acceptance.

- **Artifact folders and branches are run arguments.** `--candidate-artifacts <name>` (and `--baseline-artifacts`) name
  the folder under the evidence root; `--candidate-branch` and `--baseline-branch` name the dispatch branch (defaults
  `main` and `v1/s7-rc1-accept`). All four are in the approval's `binding`, so the reviewer still pins them. No helper
  names a candidate any more.
- **Keys settle before the next input.** codex 0.172.0 lost the first character of text typed 4–8 ms after Escape. See
  "Keys and typed commands" under the rules.
- **One launcher for the owned executable.** See "Starting the owned app" under the rules.
- **PowerShell helpers are pure ASCII.** `validate.py` fails on a non-ASCII byte in a `.ps1` without a UTF-8 BOM.
- **The app's own update, and foreign files.** The new `update` flow and the cases UP1, UP2 and A7 (§7).
- **Polling follows the window (A8, #678).** In `fresh` right after A2, A8 hides, shows, minimizes and restores the owned
  main window and checks that the app's display polls stop and come back with it, judged by the accept bridge's bytes. See "The owned window (A8)" under the
  rules and the status rules in §4. Not yet run live.
- **Start phases.** The app logs `start-phase run=<id> phase=<name> elapsed_ms=<n>` for each step of its start, on the
  clock of first-data-painted. A2 keeps them as `startPhases` in `sc2-candidate.json` and its measurement; C1 keeps
  those of its relaunch in `relaunch`. A start-phase line of another form is left out and counted (`startPhasesIgnored`).

This harness accepts the 1.0.0-rc.2 candidate on this PC. It is built from the reviewed S6-6b harness and follows
`.superpowers/sdd/10-s7-s8-release/s7-14-harness-changes.md` and `s7-14-matrix.md`. Only the controller runs it, and
only after an independent review of these files.

## Rules the harness keeps

- **One lock.** Every run takes one `windows-acceptance` lock from `scripts/verify-resources.py`. The lock fd is
  handed to sub-helpers, and each live entry point checks it first.
- **Owned resources only.** Every accept path must be absent before the run and is removed after it. Anything
  uncertain is retained and reported as FAIL.
  - The owned fixture projects live in `/tmp/devbox-s7-fixture-<token>/`, outside any repository: mode 0700, with the
    owner marker, named in the manifest (`fixtureRoot`) and proven absent before the run (`fixtureRootAbsentBefore`).
    The owned cleanup removes it only after the manifest's location, name, mode and marker checks pass again. After a
    WSL restart has emptied `/tmp`, the owned recovery goes on without it (§5, N1).
  - The parents the product creates when they are absent (for example `~/.local/share/devbox` or a
    `*.target.wants` folder) are recorded as `absentParentsBefore`. Cleanup removes only those, and only when empty.
  - The evidence stays under `$S7/runs/`.
- **Prod is read-only.** WSL prod (and Windows prod in the Windows flows) is fingerprinted before and after.
  - Since 1.0.1 the Windows fingerprint also holds the running prod app (PID and start time of every `Devbox.exe` in a
    prod install folder) and the `devbox://` open command as text. A prod process that is gone, restarted or new is the
    difference kind `prodProcessChanged`; a changed command is `prodProtocolChanged`. Each fails the comparison (M4, A6
    and every check during a flow), with both sides kept in `prodComparison`. The harness never starts or stops a prod
    app, so a prod app the user starts or quits during a run also shows there: the controller reads the two sides.
- **Parameters, not literals.** The candidate and the baseline are arguments, never literals in helper code.
- **Two-part approval.** `helperSha256` covers the code. `binding` covers the run inputs: source binding, flow,
  cases, answers, SHAs, runs, artifact bytes and LocalAppData.
- **Answers gate actions.** `answers.json` holds the user's answers:
  - Q0 gates the Windows flows;
  - Q1 and Q2 gate the trust keys;
  - Q3 gates K1X-TMUXUP;
  - Q4 gates W1-D;
  - Q5 gates the approval Enter.
- **Interop attribution.** `interopBroken` is a bound input. While it is true, a stall that broken interop explains
  records NOT_RUN with R-IOP-STALL and keeps the original failure as counts only. Any other failure stays FAIL.
- **Real tools, tightly held.** Tools run only in owned accept tasks, with the fixed texts and the turn budgets.
  - tmux is used only as `/usr/bin/tmux -L devbox-accept`, on recorded targets, with the Enter guard.
  - Tool trust is read as one bool (the `hasTrustDialogAccepted` key of `~/.claude.json`) and one sha256
    (`~/.codex/config.toml`). Neither file is printed, copied or written.
- **Stop patterns.** A capture that matches `update`, `login`, `terms`, `onboarding` or `api-key` (for pi also
  `pi-trust`) stops the block: no further key is sent and the remaining rows are NOT_RUN (R-PROMPT). The patterns
  themselves are unchanged in fix round 2; the controller rules on `api-key` after run 3.
  - **A stop-pattern change (Ruling 83).** pi's passive update banner is an allowed notice: it is not a stop,
    for pi only. It is exactly these three lines in a row, each whole once surrounding spaces and box padding are
    stripped, where `<x.y.z>` is `\d+\.\d+\.\d+`:

    ```text
    Update Available
    New version <x.y.z> is available. Run pi update
    Changelog: https://pi.dev/changelog
    ```

  - A pi capture whose `update` matches all fall inside such banners does not stop, and the other patterns are
    still checked on it. The banner goes to the case as `passiveNotices`: its redacted lines and `seen`, the number
    of captures that showed it.
  - **A second allowed notice (Ruling 154).** claude's login-expiry warning is not a stop, for claude only. It is
    exactly this line, where `<N>` is `\d+` and the word is `day` or `days`, the whole line once surrounding spaces
    and box padding are stripped:

    ```text
    ⚠ Your login expires in <N> days · run /login to renew
    ```

  - A claude capture whose `login` matches all fall on such lines does not stop; any other `login` match in the same
    capture still stops. It goes to `passiveNotices` like pi's banner: its redacted line and `seen`.
  - **The cut banner (Ruling 87).** A capture is at most the last 60 lines, so the banner can lose its first line
    above the top edge. That edge is the 60-line window's, or the pane's own top: run 3's captures are 50 rows, with
    no history above. When the capture's rows 0 and 1 are exactly the banner's last two lines, stripped the same way,
    those two rows are the banner too, whatever the capture's length. Its notice has `"cut": true`. Only the top edge
    cuts: the bottom is the live screen.
  - Every other update text still stops, for every tool. So does the banner, whole or cut, on any other tool, and on
    pi when another line of the same capture also matches `update`. The banner's last two lines anywhere but rows 0
    and 1, and a lone `Update Available`, stop too.
- **Folder-trust rows (H1X-TRUST, H2X-TRUST).**
  - (b)'s attention bound is `TIMEOUTS['trustAttention']`, 7.0 s, measured from the first capture that showed the
    trust screen (Ruling 86). It is the product's output detection, "2 to about 6 s" (`crates/agents/src/watch.rs:56-57`;
    a third watcher tick, `:111-116`, `:177`, `:191`), plus 1 s for the screen to settle, the poll and the RPC.
  - codex's output-detected waits whose parts count `attention` use the same 7.0 s, from the `waiting_checks` call
    right after the screen showed: H2X-RESUME (b), H2X-SCREENS and P1X (a). H2X-FEEDBACK and the shell rows leave
    `attention` out of their parts and still record it against 2 s. The hook-detected wait, claude's permission
    prompt in P1 (and U1 추가), keeps 2 s.
  - Each `waiting_checks` call adds its `checks` dict, every key and value, to the case's `checks` list. The case also
    keeps the last call's `attentionSeconds` and `attentionBoundSeconds`.
  - A tool that ends before its trust screen ends the row NOT_RUN with `<row>.toolExit`. "Ends" is the product's
    end line on the pane, or a task that is `failed`, `review` or `closed`, or has `toolExited`. The row keeps
    `toolExit`: the exit code and the redacted last 15 lines, trailing blank lines dropped.
  - The codex `config.toml` sha256 is read before `agents.create`. Every path, absent and tool exit included, keeps
    the claude flag (`trustEntryPresent`, `trustFlagSet`) or the codex hash (`configSha256`: before, after,
    unchanged).
- **Which binary each task ran (`toolBinary`, P-DEF-1).** At the first `agents.get` that names a real-tool task's
  terminal, the harness reads that task's owned `~/.local/share/devbox/accept/agents/<id>/start.sh` once
  (`crates/agents/src/prepare.rs:220`). It must be a regular file of at most 64 KiB; it is opened without following
  a link and never executed. The creating case keeps only:
  - its `export PATH=` lines, redacted;
  - the program the tool line runs: the first word, or the absolute path for a shared folder;
  - for a bare name, the realpath of `<PATH-front folder>/<program>`.

  A read that fails is kept as `error`.
- **CS4.** The descendant sampler flags any process whose argv holds the word `devbox-probe` (the product probe's
  `$0`: `bash -lic … devbox-probe <program>`, `crates/agents/src/command_path.rs:181`), a `bash -ic`, or an agent
  CLI `--version`.
- **CL1 and CL3 on the product's designed close paths (Ruling 84).**
  - CL1 (a): a task with one commit, `agents.review` and the squash merge; the automatic cleanup runs the passing
    teardown. Its output, worktree and branch must survive with `agents.worktree_dirty` after the task closes.
    (c): a failing teardown that writes nothing leaves `cleanupError` `agents.teardown_failed` and a cleanup
    candidate. (b): with a passing teardown that writes nothing, the cleanup preview and `agents.cleanup` of exactly
    (c)'s candidates. (d): a passing teardown writes `s7-teardown.txt`. The first discard must return
    `agents.state_changed` and leave the task in review with its branch and worktree. Only after checking that
    output, a fresh preview and a new discard check may the harness confirm again and verify removal.
  - CL1 record only (`failingDiscard`): a discard with the failing teardown is refused with
    `agents.teardown_failed`; the task's state 10 s later; then the same two-step discard after the fix. A row error never
    leaves the failing teardown committed.
  - CL3 never discards. The squash merge's automatic cleanup must be refused with `agents.worktree_has_submodules`,
    and the folder must stay under `submodules`. `agents.cleanup` of it must be refused the same way, naming the
    folder. The command is typed only while the folder exists and `git worktree list` lists it.
  - The daemon's refusal carries only the code and the path. The message checked in CL3 (a) is the app's rendering
    of it (`app/src/rpc/agentMessages.ts:99-101`), mirrored by the harness.
- **No bytecode.** The driver refuses to start while `$H/__pycache__` exists, and runs every child Python with `-B`.
- **The remaining send window (review M11).** Right before each `agents.send` or MCP send, the harness reads
  `agents.get` and captures the pane again; it sends only while the state is `waiting` and no stop pattern shows,
  and records each check as `sendGate`. A screen that appears after that re-check and before the send is still not
  seen. The re-check narrows the window; it does not close it.
- **Keys and typed commands (1.0.1).**
  - After any key or paste, the next text, key or paste to the same pane first waits until 0.6 s (`KEY_SETTLE`) have
    passed, then re-captures until two captures in a row are equal, at most 3 s after the key (`KEY_SETTLE_MAX`).
    `Pane` does this itself, so no row can skip it. `Live.press` settles right after a key that is not Enter, so a
    product send (`agents.send`, MCP) that follows a key waits too. The case keeps `keySettles`: the count, the longest
    wait, and the waits that ended without two equal captures.
  - The Enter of a typed command (rule (i)) needs a capture taken after the text, whose **input row is exactly the
    text**. The input row is the last captured line that starts with the tool's prompt marker (`❯` for claude, `›` for
    codex). `quit/quit`, `quit`, or the text anywhere else on the screen do not pass. `Pane.enter_allowed` checks it,
    so every caller is covered; `Live.command` checks the same before it asks.
  - opencode and pi have no known marker (no capture of their input row exists yet). For them one more whole line must
    equal the text than in the capture taken right before typing, and no line may hold the text inside other text.
    The first live run that reaches H3, H3X-ENV or H4 must read `noEcho` and `inputRows` in the case file.
  - A command whose row never was the text gets no Enter. On a known input row the harness clears what its own typing
    left with C-u (`cleared`), so the next command does not land on it. The case keeps `noEcho` and `inputRows`.
  - CL3's shell command is typed only once the new terminal shows a prompt on two captures in a row (at most 10 s). It
    gets its Enter only once the last line ends with the command; above it the command may stand at most once more, as a
    whole line (the terminal's echo of text that arrived before the prompt). Without that the row keeps `echoed: false`
    and (b) fails. CL3 now captures its shell terminal, so the stop patterns apply to that screen too.
- **Starting the owned app (1.0.1).**
  - The owned executable starts only through `process-launch.ps1`: `CreateProcess` with a handle list of exactly NUL and
    the two log files (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`), so the app inherits nothing else. That covers the launch
    and, since 1.0.1, the installed self-check (`Invoke-OwnedLoggedProcess`: a bounded wait and the exit code on the
    creation handle).
  - Never start a program with `Start-Process -RedirectStandardOutput/-RedirectStandardError` (or `-NoNewWindow`) from a
    PowerShell that WSL started. That call creates the child with every inheritable handle of the PowerShell process,
    the WSL interop pipes included, and the calling WSL command does not return before the child exits. `validate.py`
    fails on such a line in a helper.
  - The installers and the uninstaller start with a plain `Start-Process -PassThru` (ShellExecute: no handle is
    inherited) and are waited for with a bound.
  - `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` (the debug port) and `DEVBOX_UPDATE_FIXTURE` are set only in the launching
    helper's own environment block and restored right after the start; never a user or machine variable.
- **The owned window (A8, 1.0.1).**
  - A8 drives one long-lived window agent, `native-window.ps1`: one command on stdin, one JSON line back with
    the command's number `n` (a late answer is never taken for the next command). Each stdin read has a real bound (a
    StreamReader on the raw stdin; `Console.In` reads synchronously on .NET Framework), and every other wait is bounded:
    the case takes at most 90 s of its own plus at most 120 s waiting for an idle user. Phases: V0 as A2 left it, 12 s;
    H1 WM_CLOSE, 2 s settle, 12 s; S1 a second start of the owned executable, 8 s; M1 SC_MINIMIZE, 2 s settle, 12 s; R1
    SC_RESTORE, 8 s.
  - The app is A2's record only: the exact PID, executable path and start time, on the pinned owned executable. The
    window is that PID's one visible, not minimized, unowned top-level `Tauri Window` titled `devbox` with a caption.
    Before each post the agent checks again that the app is the same process and the handle is still its window of that
    class; otherwise it posts nothing and A8 fails (`window-gone`). WM_CLOSE goes only while the app has its tray window
    (`tray_icon_app`): the product then hides to the tray instead of quitting.
  - **User-idle gate.** S1 takes the foreground (when Windows refuses it, the app's own focus call presses Alt with
    `SendInput`: the product's input, not the harness's), and M1 and R1 move the focus. So before H1, S1, M1, R1 and each
    repair the driver waits until the session had no keyboard or mouse input for 30 s (`GetLastInputInfo`, read-only),
    at most 120 s in all, and the agent checks again right before it acts. Otherwise A8 stops there, NOT_RUN
    `user-active`; `gates` keeps every check and the last input times. The app's own Alt at S1 counts as input, so M1
    usually waits up to 30 s.
  - WM_CLOSE and WM_SYSCOMMAND with SC_MINIMIZE (0xF020) or SC_RESTORE (0xF120) are the only window messages a helper
    posts: fixed lines of `native-window.ps1`, called only from the agent's Post-Command after both checks, to that
    handle only. `validate.py` fails on any other `PostMessage` line, file or call site (`scan_window_posts`) and on a
    user32 import outside its read-only list (`scan_user32`).
  - The second start goes through the launcher (`Invoke-OwnedHandover`: the same handle list, a 5 s wait on the creation
    handle, no debug port, no update fixture). The running app's single-instance handler shows and focuses its window, and
    the second process ends. It is recorded (`purpose: second-launch`) either way. A8 never stops it; teardown's exact
    stop does.
  - The signals are WSL `/proc` reads only. The `docker` children of the daemon that A2's instance proof holds (its PID,
    unit InvocationID and binary) are read every 20 ms, because a `docker ps` lived 30–40 ms on this PC. The daemon
    reads the containers only every 30 s, so these children judge the hidden phases only (none allowed); a shown phase
    is judged by the bridge bytes: at least two active seconds two apart in S1 and R1, and three in V0, the reference.
    The read and
    written bytes of the accept bridges (`devbox bridge` on that binary with `DEVBOX_INSTANCE=accept`) are read every
    100 ms; a bridge found later (a reconnect) counts from that read.
  - How the window is left (`windowLeft`):
    - all phases done: shown and restored;
    - stopped by the agent, a refused or ineffective command or the time bound: set back by the product's own paths (the
      second start for a hidden window, SC_RESTORE for a minimized one), each behind the gate and its bound, else left
      hidden or minimized;
    - `user-active`: as the last completed phase left it (shown before H1, hidden after H1, minimized after M1), since
      the repair needs the same gate;
    - `window-gone` or `second-instance`: nothing more is sent; the second app is recorded and teardown stops it.
  - The rows after A8 do not need a shown window: W1, A4 and N1-ACCEPT do not use it, CS3, CS10 and C1 stop and relaunch
    the app, and teardown stops the exact records.
- **CS3 on Windows.** Wait for the relaunched app's PID to report its first data paint before comparing the active daemon's MainPID and InvocationID. Then run the harness's fixed-environment setup once to establish its baseline. The next identical setup must keep that daemon and report a skipped restart. Both setup reports are saved in the case evidence.
- **PowerShell helper encoding (1.0.1).** Windows PowerShell 5.1 reads a `.ps1` without a BOM in the ANSI code page
  (CP949 on the acceptance PC), so a non-ASCII character silently becomes other characters. Every helper `.ps1` is pure
  ASCII; `validate.py` (`scan_ps1_encoding`) allows only pure ASCII or a UTF-8 BOM with valid UTF-8.
- **Things it never does:**
  - download, dispatch or select a workflow run, or write through `gh`;
  - install or run the prod installer;
  - change or bypass the PowerShell execution policy;
  - send keys or mouse input to a window, or post a window message other than A8's three to the owned main window (and
    those only after 30 s without user input);
  - run `wsl --shutdown`;
  - touch Docker, the firewall or any network setting.

## Files

| File | Role |
|---|---|
| `driver.py` | The entry point and case coordinator. Source and artifact checks live in driver_support, Windows flows in driver_windows and teardown in driver_cleanup. |
| `common.py` | Lock proof, evidence root, `interop_probe`, the product probe bytes, exact identity stop. |
| `evidence.py` | Case lists, `NEEDS`, gates, `record` with the answer and interop rules, receipt and artifact checks, the two-part approval. |
| `matrix-text.json` | The matrix sentences for NOT_RUN reasons and record-only rows (bound by `helperSha256`). |
| `answers.json` | The user's Q0–Q5 answers and the controller's `interopBroken` state (bound by `binding`). |
| `fixture.py` | Accept path allowlist, `bind_source`/`verify_source`, the owned fixture plan (`wsl` and `windows` modes), stage. |
| `bind_source.py` | Writes `source-binding.json` for the exact candidate (and baseline) SHA. It uses `git show` only. |
| `wsl-owned.py` | Prod WSL fingerprint, accept instance proof, the owned-only RPC allowlist, seal and reseal, exact cleanup, the K1X tmux restart. |
| `wsl_daemon.py` | WSL flows: the product's own install and exec scripts from the bound `deploy.rs`, `setup --json`, startup doctor. |
| `agents_live.py` | Real-tool rows: fixed texts, `TurnBudget`, `Pane` (tmux and the Enter guard), stop patterns, `trust_probe`. |
| `daemon_rows.py` | Daemon rows: CS3/CS4/CS5/CS10, SV1, NT1, CL1–CL3, C1, N1-ACCEPT. |
| `mcp_stdio.py` | The owned `devbox --instance accept mcp` client. It allows only `devbox_agents` and `devbox_agent_send`. |
| `w1_windows.py` | W1 Windows exec rows: control files, the W1-F console watcher, the W1-H probe sampler and the exact holder stop. |
| `a4_windows_service.py` | A4 Windows service readiness. |
| `g1_live_member.py`, `g2_probe_timing.py` | G1 and G2 interop gates. The driver runs them in the `fresh` flow. |
| `a8_window.py` | A8: the `/proc` sampler (the accept bridge bytes, the daemon's `docker` children), the window agent's commands, the run. |
| `a8_decision.py` | A8's phases, thresholds and decision. Pure. |
| `native-observe.ps1` | Read-only: preflight, prod fingerprint, identity, residue, `console-windows`, `console-watch`. |
| `native-lifecycle.ps1` | Install from the owned stage, upgrade, launch, stop, uninstall with the 30 s registration poll; `update-begin`, `update-observe`, `update-adopt` and `-Foreign` for the update flow. |
| `native-window.ps1` | A8's window agent: `native-lifecycle.ps1`'s ownership checks (line for line), the window type (read-only user32 calls and the three fixed posts), and the commands. |
| `process-launch.ps1` | Handle-list launcher (start, start-and-wait for the self-check, and A8's second start, which it never stops). |
| `native-cdp.ps1` | The only client of the owned app's WebView2 debug port. It uses five update commands or a dedicated SC10 or DRAFT probe, with bounded waits. |
| `draft_probe.py` | DRAFT launch checks, ordered evidence and the allowed failure codes. |
| `update_fixture.py` | The accept update fixture as the product reads it, and the update shape. Pure. |
| `update_flow.py` | The `update` flow: the app's commands in the screen's order, the runner watch, the connection gap, UP1 and UP2. |
| `foreign_files.py` | The owned marker files of UP2 and A7: plant, read back, compare, remove. Pure. |
| `teardown.py` | Failure-tolerant finalize, prod comparison, stage cleanup. |
| `coordinator.py`, `installed_binary.py` | Phase gates; the pinned Linux binary. |
| `validate.py` | Static checks. `--write-manifest` writes `helper-manifest.json`. |
| `test_s7_harness.py` | Provenance and native script checks. The other test_s7_* modules group fake fixtures and pure tests by subsystem. |

## 0. Variables

Use one shell for everything below.

```sh
export PYTHONDONTWRITEBYTECODE=1          # no __pycache__ may appear in $H; the driver refuses while one exists
W=/home/jihoon/projects/devbox-wt/v1-s7-rc2
C=/home/jihoon/projects/devbox/.git
S7=$C/devbox-verification/s7
H=$S7/harness
ENVV="XDG_RUNTIME_DIR=/run/user/1000 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus DEVBOX_VERIFY_CGROUP=required"
CANDRUN=41423905881                       # windows.yml run of v1/s7-rc2
RC1RUN=41374466543                        # windows.yml run of v1/s7-rc1-accept (success)
CANDART=windows-run-rc2                   # the candidate's folder name under $S7 (--candidate-artifacts)
RC1ART=windows-run-rc1                    # the baseline's folder name under $S7 (--baseline-artifacts)
CANDBRANCH=v1/s7-rc2                      # the branch of the candidate's dispatch (--candidate-branch; default main)
RC1=$(git -C $W rev-parse 'v1.0.0-rc.1^{commit}')   # must print 28eb2a9111c83f4345e1b7ed2ae04d6849fa116e
# The update flow (1.0.1, §7): the baseline accept build that runs first and updates itself to the candidate.
BASE=<40-hex SHA of the baseline build>   # choose the running build for the bound update shape (§7.4)
BASERUN=<windows.yml run of $BASE>        # --baseline-run
BASEART=<its folder name under $S7>       # --baseline-artifacts, e.g. windows-run-1.0.0-a09a9966
WINLOCAL=/mnt/c/Users/<windows user>/AppData/Local # see `ls /mnt/c/Users`; no Windows program is needed
```

## 1. Preparation (controller, no lock)

1. **Wait for the candidate CI run.** Run 41423905881 must be completed with conclusion `success`. Only then
   take the candidate SHA from the branch:

   ```sh
   gh api repos/jihoon22-lee/devbox/actions/runs/$CANDRUN --jq '[.status, .conclusion, .event, .head_branch, .head_sha]'
   # expect ["completed","success","workflow_dispatch","v1/s7-rc2","<same as below>"]
   CAND=$(git -C $W rev-parse v1/s7-rc2)
   ```

   If the run failed, stop. The driver's `verify_run` refuses any run that did not succeed.
2. **Download the candidate artifacts.** The harness never downloads. The rc.1 artifacts are already in
   `$S7/windows-run-rc1/artifacts/`.

   ```sh
   gh run download $CANDRUN -R jihoon22-lee/devbox -D $S7/$CANDART/artifacts
   ```

   Each `artifacts/` directory must hold exactly `devbox-setup/`, `devbox-setup-accept/` and `devbox-linux/`.
   The folder name is one plain path component (letters, digits, `.`, `_`, `-`; not `runs` or `harness`), a real
   directory directly under `$S7`, never a symlink. The driver refuses anything else before the lock.
3. **Make the evidence root private.** `evidence_root` refuses an `s7/` that is not mode 0700. Today it is 0755.

   ```sh
   chmod 700 $S7
   ```

4. **Check both artifact directories.** This is pure. The command is below the list, unindented, because
   it is a heredoc.
5. **Run the unit tests and the static checks.** Run these after any harness change.

   ```sh
   (cd "$H" && S7_WORKTREE="$W" python3 -B -m unittest discover -v)
   python3 -B $H/validate.py --worktree $W --source-sha "$CAND" --write-manifest
   ```

   - `validate.py` exits 0 with `"status": "PASS"` and writes `helper-manifest.json`.
   - Without `--powershell-parse`, the report records `"PowerShellParse": "NOT_RUN: needs interop; ..."`. The WSL
     flows never run a `.ps1`.
   - Before a Windows flow, rerun it under the lock with the parse, after interop is restored:

     ```sh
     cd $W && env $ENVV python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
       python3 -B $H/validate.py --worktree $W --source-sha "$CAND" --powershell-parse --write-manifest
     ```

Step 4, the artifact check:

```sh
python3 -B - "$H" "$S7" "$CAND" "$RC1" "$CANDART" "$RC1ART" <<'EOF'
import sys; sys.path.insert(0, sys.argv[1])
import evidence
s7, cand, rc1, candart, rc1art = sys.argv[2:]
for name, sha, run, version in ((candart, cand, 41423905881, '1.0.0-rc.2'), (rc1art, rc1, 41374466543, '1.0.0-rc.1')):
    d = evidence.artifact_dir(s7, name)
    chain = evidence.verify_artifact_dir(d, sha, run, version)
    print(version, chain['installerName'], chain['installerSha256'], evidence.artifact_digest(d))
EOF
```

## 2. Each flow: bind, approve, run

Run the flows in this order:
1. `wsl-fresh`;
2. `wsl-upgrade`;
3. after the user restores interop (Q0 yes) and the interop probe passes, `fresh`;
4. then `upgrade`;
5. then `update` (1.0.1, §7), which needs Q0 only: it uses no real tool.

With Q0 false, a Windows flow records every case NOT_RUN (R-IOP) and changes nothing.

### 2.1 Bind the source (one binding per flow)

The fresh flows bind the candidate only (`baseline: null`). The upgrade flows also bind rc.1. The `update` flow binds
its own baseline, `$BASE` (the build that runs first).

`bind_source.py` refuses to overwrite `source-binding.json`. Before rebinding, move the previous file into the
run that used it (`runs/<sha8>-<hex8>/`). It is that run's evidence.

```sh
# wsl-fresh and fresh
python3 -B $H/bind_source.py --worktree $W --candidate-sha "$CAND"
# wsl-upgrade and upgrade
mv $H/source-binding.json $S7/runs/<previous run>/source-binding.json
python3 -B $H/bind_source.py --worktree $W --candidate-sha "$CAND" --baseline-sha "$RC1"
# update: the baseline is the build that runs first, not rc.1; the gates then check the two bound versions (§7.1)
mv $H/source-binding.json $S7/runs/<previous run>/source-binding.json
python3 -B $H/bind_source.py --worktree $W --candidate-sha "$CAND" --baseline-sha "$BASE"
```

A new binding changes `binding.sourceBindingSha256`, so that flow's binding part must be approved again.

### 2.2 Answers

`answers.json` holds the user's answers. The controller records them:
- Q0–Q5 as booleans;
- `interopBroken`;
- `"source": "user"`, `"recordedBy": "controller"` and `recordedAt`.

Today Q0–Q4 are false, Q5 is true (Ruling 79) and `interopBroken` is true. The controller changes a value only on a user answer, or, for
`interopBroken`, only after the user restores interop and a Windows-flow interop probe passes. Any change breaks
`binding` (`answersSha256`) until it is approved again.

### 2.3 Approval (the independent reviewer)

`$H/review-approval.json` must be exactly:

```json
{"status": "APPROVE",
 "helperSha256": {"<file>": "<sha256>", "...": "..."},
 "binding": {"sourceBindingSha256": "...", "flow": "...", "cases": ["..."], "answersSha256": "...",
             "windowsLocal": "/mnt/c/Users/<user>/AppData/Local", "distro": null,
             "candidate": {"sha": "...", "runId": 41423905881, "branch": "v1/s7-rc2", "artifacts": "windows-run-rc2",
                           "artifactSha256": "..."},
             "baseline": null}}
```

- **`helperSha256`** equals `runtimeHelperSha256` in `helper-manifest.json`. It covers every non-test `.py` and
  `.ps1` plus `matrix-text.json`. It changes only when the code changes.
- **`binding`** is what the driver computes:
  - `sourceBindingSha256` is `sha256sum $H/source-binding.json`;
  - `answersSha256` is `sha256sum $H/answers.json`;
  - `cases` is the flow's list from `evidence.FLOWS`, or the `--cases` subset in run order;
  - `branch` is that side's `--candidate-branch`/`--baseline-branch` (the run's `head_branch` must equal it);
  - `artifacts` is that side's folder name under the evidence root (`--candidate-artifacts`/`--baseline-artifacts`);
  - `artifactSha256` is `evidence.artifact_digest` of that side's `artifacts/` directory;
  - `baseline` is `null` for the fresh flows, or `{sha: RC1, runId: 41374466543, branch, artifacts, artifactSha256}`
    for the two-sided flows (`wsl-upgrade`, `upgrade`, `update`);
  - `updateShape` exists only for the `update` flow (`same-version` or `next-version`, §7);
  - `distro` is `--distro` for the Windows flows (the WSL distro the owned app is pointed at) and `null` for the WSL
    flows.

The next command prints the values the driver will compute for one flow. Pass the same arguments as the run.

```sh
python3 -B - "$H" --flow wsl-fresh --candidate-sha "$CAND" --candidate-run $CANDRUN --candidate-artifacts $CANDART \
  --candidate-branch $CANDBRANCH --windows-local "$WINLOCAL" <<'EOF'
import json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
import driver, evidence
args = driver.parse(sys.argv[2:])
root = driver.evidence_root(args.evidence_root, create=False)
sides = driver.sides_of(args)
for side, row in sides.items():
    row['artifactSha256'] = evidence.artifact_digest(evidence.artifact_dir(root, row['artifacts']))
print(json.dumps({'helperSha256': evidence.helper_hashes(driver.BASE),
                  'binding': evidence.approval_binding(driver.BINDING_FILE.read_bytes(), args.flow, args.cases,
                                                       Path(args.answers).read_bytes(), sides['candidate'],
                                                       sides.get('baseline'), args.windows_local,
                                                       update_shape=args.update_shape, distro=args.distro)}, indent=2))
EOF
```

This printout is not an approval. The reviewer:
1. reviews the code;
2. checks each value against its own source: the two `sha256sum` values, the CI run, the receipts from step 1.4,
   the answers;
3. only then writes the file with `"status": "APPROVE"`.

After the first review, a new flow, SHA, run, branch, artifact folder, case list or answer changes only `binding`,
which is a small diff to re-review. For the `update` flow this printout leaves the version pair unchecked; the driver's
gates check it (`update_fixture.check_shape`). The driver refuses before the lock when either part differs. The message starts with
`helperSha256:` or `binding:`.

### 2.4 Run

Each run is one command under one lock, from the worktree, with no `__pycache__` in `$H`. Every flow needs
`--candidate-artifacts` and `--windows-local`. The two-sided flows also need `--baseline-artifacts`. The Windows flows
also need `--distro`. `--candidate-branch` defaults to `main`. `--baseline-branch` defaults to `v1/s7-rc1-accept` for the
upgrade flows and has no default for `update`, which refuses to start without it.

```sh
cd $W
# wsl-fresh
env $ENVV PYTHONDONTWRITEBYTECODE=1 python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
  python3 -B $H/driver.py --flow wsl-fresh --candidate-sha "$CAND" --candidate-run $CANDRUN --candidate-artifacts $CANDART \
    --candidate-branch $CANDBRANCH --windows-local "$WINLOCAL"
# wsl-upgrade
env $ENVV PYTHONDONTWRITEBYTECODE=1 python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
  python3 -B $H/driver.py --flow wsl-upgrade --candidate-sha "$CAND" --candidate-run $CANDRUN --candidate-artifacts $CANDART \
    --candidate-branch $CANDBRANCH --baseline-sha "$RC1" --baseline-run $RC1RUN --baseline-artifacts $RC1ART \
    --windows-local "$WINLOCAL"
# fresh (only with Q0 true): Wave 1
env $ENVV PYTHONDONTWRITEBYTECODE=1 python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
  python3 -B $H/driver.py --flow fresh --candidate-sha "$CAND" --candidate-run $CANDRUN --candidate-artifacts $CANDART \
    --candidate-branch $CANDBRANCH --windows-local "$WINLOCAL" --distro "$WSL_DISTRO_NAME"
# upgrade (only with Q0, Q1 and Q2 true): Wave 2
env $ENVV PYTHONDONTWRITEBYTECODE=1 python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
  python3 -B $H/driver.py --flow upgrade --candidate-sha "$CAND" --candidate-run $CANDRUN --candidate-artifacts $CANDART \
    --candidate-branch $CANDBRANCH --baseline-sha "$RC1" --baseline-run $RC1RUN --baseline-artifacts $RC1ART \
    --windows-local "$WINLOCAL" --distro "$WSL_DISTRO_NAME"
# update (only with Q0 true; 1.0.1, §7): the baseline accept install updates itself to the candidate installer.
# This same-version example uses two main builds. For next-version use its approved shape and baseline branch (§7.4).
env $ENVV PYTHONDONTWRITEBYTECODE=1 python3 -B scripts/verify-resources.py --lock windows-acceptance -- \
  python3 -B $H/driver.py --flow update --candidate-sha "$CAND" --candidate-run $CANDRUN --candidate-artifacts $CANDART \
    --baseline-sha "$BASE" --baseline-run $BASERUN --baseline-artifacts $BASEART --baseline-branch main \
    --update-shape same-version --windows-local "$WINLOCAL" --distro "$WSL_DISTRO_NAME"
```

**What the driver checks:**
- **Before the lock:** the arguments, the approval, the artifact digests, the answers and the source binding.
- **Under the lock:**
  - HEAD is `$CAND` on `v1/s7-rc2` with a clean status;
  - `verify_source` and the gates again;
  - the CI run through the read-only `gh api`;
  - the receipts.

**`--cases`** picks a subset in the flow's order. The subset is bound, so it needs its own approved binding.
- `fresh --cases G1,G2` exercises only the interop gates.
- In `fresh`, every installed case needs A1 and A2 (A8 too), and A6, A7 and M4 need A1.

**A8 and the PC's user (1.0.1).** A8 takes the foreground once (S1: the second start shows the accept window) and
minimizes and restores the accept window. It waits for 30 s without keyboard or mouse input before each change and skips
the rest otherwise (NOT_RUN `user-active`, after at most 120 s of waiting). Leave the PC alone while A8 runs.
- In `update`, UP2 needs UP1.

**Rows already passed.** Rows that passed with `surface: "wsl-artifact"` are not repeated on `installed-native`
(Ruling 79 D3).

**C1 (Ruling 79 D1)** passes on these, after `setup --json --restart`:
- the notice;
- the config file bytes are unchanged;
- the state is normal after the restore.

A plain app relaunch is recorded only. Before running setup from the CLI, C1 reads that launch's stderr log (waiting at most
60 s for its first-data-painted line) and keeps its first-data-painted and `start-phase` lines in `relaunch`.
This gives the app time to release the setup lock even when the existing daemon can already answer requests.

Continue with [the W1 controller step, evidence, interrupted-run recovery and update flow](README-flows.md).
