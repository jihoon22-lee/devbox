"""Owned acceptance teardown and final decisions."""
import evidence as ev
import fixture
import foreign_files
import json
import re
import uuid
import view_fixture
import wsl_daemon
from common import dump, redact_text
from driver_support import a6_decision, m4_decision, seal_owned, wsl_owned
from evidence import UPGRADE_FLOWS, WINDOWS_FLOWS
from fixture import inspect_accept_absent
from pathlib import Path
from teardown import cleanup_stage, finalize, worktree_orphans


class SessionCleanup:
    def mcp_teardown_manifest(self):
        """Before a probe, verify the stage. An attempted probe also requires its complete admission."""
        def read(path):
            data, _ = view_fixture._regular(path, 4 * 1024 * 1024)
            return json.loads(data)

        if self.ownership is None:
            raise ValueError('Missing MCP Apps owner')
        path = Path(self.ownership)
        if (path.parent != self.evidence or not re.fullmatch(r'ownership-owned-[0-9a-f]{12}\.json', path.name)
                or self.outcome.get('ownership', str(path)) != str(path)):
            raise ValueError('Missing MCP Apps owner')
        if not hasattr(self, 'mcp_profile_state'):
            return self.load()
        m = self.mcp_owner.read(path)
        fixture.check_mcp_run(m)
        fixture.validate_plan(m)
        preflight = m['nativePreflight']
        seal = read(self.evidence / 'seal-owned-resources.json')
        instance = read(self.evidence / 'instance-proof-candidate.json')
        artifact = m['linuxArtifacts']['candidate']
        staged = instance['staged']
        if (path.name != 'ownership-' + m['token'] + '.json' or type(m['schema']) is not int or m['schema'] != 2
                or m['sourceSha'] != self.args.candidate_sha or m['phaseSha'] != m['sourceSha']
                or m['phase'] != 'candidate' or m['phaseVersion'] != self.binding['candidate']['version']
                or artifact['source_sha'] != m['sourceSha'] or artifact['version'] != m['phaseVersion']
                or instance['binarySha256'] != artifact['sha256'] or instance['runningBinaryPinned'] is not True
                or instance['status'] != 'PASS' or instance['instance'] != 'accept' or instance['phase'] != m['phase']
                or instance['sourceSha'] != m['sourceSha'] or instance['version'] != m['phaseVersion']
                or staged['status'] != 'PASS' or staged['sourceSha'] != m['sourceSha'] or staged['mode'] != m['mode']
                or staged['vaultPath'] != m['vaultPath'] or staged['configLocal'] != m['configLocalPath']):
            raise ValueError('Unconfirmed MCP Apps candidate')
        if (preflight['acceptAbsent'] is not True or preflight['sourceSha'] != m['sourceSha']
                or preflight['channel'] != 'accept' or preflight['windowsRoot'] != m['windowsRoot']
                or m['windowsRoot'] != 'C:\\dev\\devbox-s7-accept-' + self.token
                or preflight['installPath'] != self.local + '\\DevboxAccept-s7-' + self.token
                or not all(isinstance(preflight[k], str) and preflight[k] for k in ('appLocalData', 'appRoamingData'))
                or preflight != read(self.evidence / 'native-preflight.json')):
            raise ValueError('Unconfirmed MCP Apps installation')
        sockets = m['agentSocketIdentity']
        if (m['status'] != 'staged-before-install' or m['fixtureRootAbsentBefore'] is not True or m['mcpRuntimeSealed'] is not True
                or any(not isinstance(m[key], dict) or not m[key] for key in ('mcpInputIdentity', 'mcpProfileIdentity'))
                or not isinstance(sockets, list) or len(sockets) != 2 or any(type(x) is not int for x in sockets)
                or not isinstance(m['mcpRuntimeIdentity'], dict) or staged['mcpRuntimeIdentity'] != m['mcpRuntimeIdentity']
                or any(not isinstance(row, list) or len(row) not in (2, 3) or any(type(x) is not int for x in row)
                       for key in ('mcpInputIdentity', 'mcpProfileIdentity', 'mcpRuntimeIdentity') for row in m[key].values())
                or seal['status'] != 'PASS' or not isinstance(m['sealedPaths'], list) or seal['sealedPaths'] != m['sealedPaths']
                or view_fixture.interrupted_setup(m) or m['absentBefore'] != [str(p) for p in fixture.accept_paths()]
                or m['wslPreflight']['absentPaths'] != m['absentBefore']
                or not isinstance(m['absentParentsBefore'], list)
                or not set(m['absentParentsBefore']) <= {str(p) for p in fixture.parent_candidates()}):
            raise ValueError('Unconfirmed MCP Apps fixture')
        project = m['projectIdByName']['P-TOOLS']
        agents = m['agentIds']
        generation = m.get('chatGeneration')
        if (not re.fullmatch('[0-9a-f]{32}', project) or m['projectIds'] != [project]
                or m['projectIdByName'] != {'P-TOOLS': project}
                or not isinstance(agents, list) or len(agents) > 1 or agents and not re.fullmatch('a[0-9a-f]{32}', agents[0])
                or generation is not None and (not agents or type(generation) is not int or generation != 1)
                or self.mcp_profile_state == 'verified-closed' and generation != 1
                or self.mcp_profile_state == 'not-opened' and agents
                or any(m[key] != [] for key in ('runIds', 'mcpProcesses', 'agentWorktrees', 'terminalIds'))):
            raise ValueError('Unconfirmed MCP Apps project')
        return m

    def seal_before_cleanup(self):
        """Seal (or, after an upgrade's candidate phase, reseal) what the run created, so cleanup removes it by the rule."""
        attempted = {row['name'] for row in self.outcome['phases']}
        completed = self.coordinator.completed
        if not self.ownership or not any(n.startswith(('install-', 'setup-', 'native-install-', 'native-launch-', 'native-upgrade', 'native-update'))
                                         for n in attempted):
            return
        if 'seal-owned-resources' not in completed:
            name, action = 'seal-owned-resources', wsl_owned.seal
        elif (self.flow_name in UPGRADE_FLOWS and {'install-candidate', 'native-upgrade', 'native-update-begin', 'native-update'} & attempted
              and 'reseal-owned-resources' not in completed):
            name, action = 'reseal-owned-resources', wsl_owned.reseal
        else:
            return
        try:
            self.observed(name, lambda: seal_owned(self, action))
        except Exception as error:
            self.outcome['sealFailure'] = str(error)[:500]

    def teardown(self):
        native_flow = self.flow_name in WINDOWS_FLOWS
        mcp_attempt = native_flow and hasattr(self, 'mcp_profile_state')
        mcp_run = mcp_attempt or (native_flow and hasattr(self, 'mcp_stage'))
        lost = False
        if mcp_run:
            try:
                m = self.mcp_teardown_manifest()
                if not mcp_attempt:
                    # Setup may have stopped before its first seal. Only an unchanged
                    # original stage can still take the usual interrupted-setup path.
                    self.seal_before_cleanup()
                    m = self.mcp_teardown_manifest()
            except Exception:
                # A damaged manifest can contain arbitrary text and paths.
                # Never reseal, adopt another file or include the exception.
                m, lost = None, True
                self.outcome['mcpOwnershipLost'] = True
        else:
            if self.ownership is None:
                found = list(self.evidence.glob('ownership-owned-*.json'))
                self.ownership = found[0] if len(found) == 1 else None
            self.seal_before_cleanup()
            if self.before['wsl'] is None:
                return  # nothing was staged: no prod fingerprint was taken before the first mutation
            m = self.load() if self.ownership else None
        wsl_resources = [*m['absentBefore'], *(m.get('absentParentsBefore') or []), m['fixtureRoot']] if m else []
        operations = {'fingerprint_wsl': wsl_owned.fingerprint}
        if mcp_run and not lost:
            expected = view_fixture.manifest_text(m)
            operations['mcp_owner_unchanged'] = lambda: view_fixture.manifest_text(self.mcp_teardown_manifest()) == expected
            operations['wsl_cleanup'] = lambda: wsl_owned.cleanup(self.ownership, m)
        elif not lost:
            operations['wsl_cleanup'] = lambda: wsl_owned.cleanup(self.ownership, self.load())
        if m:
            operations['absent_after'] = lambda: self.absent_after(native_flow)
        windows_resources = []
        if native_flow:
            if not lost:
                operations['worktree_orphans'] = lambda: worktree_orphans(self.worktree_stat, self.start_tick)
            windows_resources = self.native_teardown(operations, m)
        context = {'ownership': str(self.ownership) if self.ownership else None, 'launched': self.launched and bool(self.ownership),
                   'installed': self.installed and bool(self.ownership), 'staged': self.stage_dir is not None,
                   'stageDirectory': str(self.stage_dir) if self.stage_dir is not None else None,
                   'retainedResources': [*wsl_resources, *windows_resources], 'wslResources': wsl_resources, 'windowsResources': windows_resources,
                   'legacyExternalPrefixes': self.legacy_prefixes, 'sides': ('wsl', 'windows') if native_flow else ('wsl',)}
        finalize(self.outcome, context, self.before, operations, lambda name, value: dump(self.evidence / (name + '.json'), value))
        self.after_teardown(native_flow)

    def native_teardown(self, operations, m):
        """Windows flows only: quit, the stopped proof, the uninstall (§5 poll), the Windows fingerprint, the stage."""
        ownership = lambda: self.windows(self.ownership)

        def quit_owned():
            return quit_after_update(lambda timeout=200, **params: self.native('native-lifecycle.ps1', timeout=timeout, Ownership=ownership(), **params),
                                     self.update_begun, lambda rows: dump(self.evidence / 'teardown-update-adopt.json', rows))

        def uninstall_owned():
            # 1.0.1 (D5, A7): with A7 selected, plant the `uninstall` foreign file set first. native-lifecycle reads it back
            # between the uninstaller's exit and the owned tree removal, and removes exactly that set.
            params = {}
            if 'A7' in self.cases and m:
                try:
                    import w1_windows
                    planted = foreign_files.plant(w1_windows.drvfs(m['nativePreflight']['installPath']), m['token'], 'uninstall', m['sourceSha'])
                    dump(self.evidence / 'foreign-uninstall-planted.json', planted)
                    self.a7 = {'planted': planted}
                    params['Foreign'] = self.windows(self.evidence / 'foreign-uninstall-planted.json')
                except Exception as error:
                    self.a7 = {'plantError': 'MCP Apps uninstall fixture unavailable' if hasattr(self, 'mcp_profile_state')
                               else redact_text(str(error), 300)}
            return self.native('native-lifecycle.ps1', timeout=300, Action='uninstall', Ownership=ownership(), **params)

        operations['fingerprint_windows'] = lambda: self.native('native-observe.ps1', Action='fingerprint')
        if hasattr(self, 'mcp_profile_state'):
            def profiles():
                # Only the original probe could identify these temporary
                # profiles. Never rediscover them by name after stopping it.
                if not self.outcome.get('mcpOwnershipLost') and self.mcp_profile_state in ('not-opened', 'verified-closed'):
                    return {'status': 'PASS', 'proof': self.mcp_profile_state}
                return {'status': 'FAIL', 'proof': 'unverified'}
            operations['mcp_app_profiles'] = profiles
        if (hasattr(self, 'mcp_stage') or hasattr(self, 'mcp_profile_state')) and self.outcome.get('mcpOwnershipLost'):
            return []
        operations.update({
            'quit': quit_owned,
            'assert_stopped': lambda: self.native('native-lifecycle.ps1', Action='assert-stopped', Ownership=ownership()),
            'windows_cleanup': uninstall_owned,
        })
        if m:
            operations['stage_cleanup'] = lambda: cleanup_stage(self.stage_dir, m['token'], m['sourceSha'])
        return [m['nativePreflight'][k] for k in ['installPath', 'appLocalData', 'appRoamingData', 'windowsRoot']] if m else []

    def absent_after(self, native_flow):
        """C5 (changes §5): after every cleanup step, the WSL proof plus a fresh native preflight (Windows flows) or drvfs."""
        value = {'wsl': inspect_accept_absent()}
        if native_flow:
            value['native'] = self.native_absent()
        else:
            value['drvfs'] = wsl_daemon.drvfs_absent(self.args.windows_local)
        value['status'] = 'PASS' if not native_flow or (value['native'] or {}).get('acceptAbsent') is True else 'FAIL'
        return value

    def native_absent(self):
        fresh = (self.args.candidate_sha[:8] + '-' + uuid.uuid4().hex[:8]).lower()
        return self.native('native-observe.ps1', Action='preflight', SourceSha=self.args.candidate_sha,
                           WindowsRoot='C:\\dev\\devbox-s7-accept-' + fresh, InstallPath=self.local + '\\DevboxAccept-s7-' + fresh)

    def a7_result(self, out):
        """Pure reads only: teardown's `windows` row and the native record this run's helper wrote in the evidence folder."""
        recorded = None
        try:
            token = json.loads(Path(self.ownership).read_text())['token']
            recorded = json.loads((self.evidence / ('native-' + token + '.json')).read_text(encoding='utf-8-sig'))
        except Exception:
            recorded = None
        row = next((r for r in out.get('cleanup', []) if r.get('action') == 'windows'), None)
        status, reason, comparison = a7_decision(self.a7, row, recorded)
        dump(self.evidence / 'cases' / 'A7.json', {'case': 'A7', 'status': status, 'reason': reason, 'state': self.a7, 'comparison': comparison})
        self.case_result('A7', status, ['cases/A7.json', 'teardown-windows.json'], reason, surface='installed-native', comparison=comparison)

    def after_teardown(self, native_flow):
        out = self.outcome
        files = ['driver-result.json', 'prod-after.json']
        if 'A6' in self.cases:
            status, reason = a6_decision(out)
            self.case_result('A6', status, files, reason, surface='installed-native', retainedResources=out.get('retainedResources'),
                             prodComparison=out.get('prodComparison'), acceptAbsentAfter=out.get('acceptAbsentAfter'))
        if 'A7' in self.cases:
            if out.get('mcpOwnershipLost'):
                self.case_result('A7', 'NOT_RUN', files, 'Uninstall withheld because ownership is unconfirmed', surface='installed-native')
            else:
                self.a7_result(out)
        if 'M4' in self.cases:
            status, reason, partial = m4_decision(out, native_flow)
            self.case_result('M4', status, files, reason, partial=partial, surface='installed-native' if native_flow else 'wsl-artifact',
                             prodComparison=out.get('prodComparison'), legacyExternalWriterChanged=out.get('legacyExternalWriterChanged'))
        if 'R-SC2' in self.cases and getattr(self, 'sc2', None):
            label, first = self.sc2
            dump(self.evidence / 'r-sc2.json', {'wave': label, 'firstDataPainted': first})
            self.case_result('R-SC2', 'NOT_RUN', ['r-sc2.json'], 'Record only: this wave measured the %s cold value; the other wave records the other '
                             'value and the controller shows both side by side' % label, partial=[label])

QUIT_ROUNDS = 3
ADOPT_WAIT_SECONDS = 600  # native-lifecycle's own upper bound for update-adopt's wait
ADOPT_RETRY_SECONDS = 120


def quit_after_update(lifecycle, update_begun, save=lambda rows: None, rounds=QUIT_ROUNDS):
    """Teardown's quit (1.0.1). Without an update: the exact stop of the recorded processes, as before.

    Once an update began, each round first waits (at most ADOPT_WAIT_SECONDS, then ADOPT_RETRY_SECONDS, inside the helper) until the product's
    update runner and installer have ended, records the app the runner relaunched and pins the installed bytes
    (update-adopt), then stops every recorded process exactly (PID, executable path and start time). A relaunch can
    arrive after a stop, so update-observe is read again and the round repeats while a runner, an installer or an
    owned app process is present, at most `rounds` times. A failing adopt never skips the stop. The result is FAIL
    when a round's adopt or stop failed for good or a process is left: a debug-port app or a runner must never be left
    running unreported. `lifecycle(timeout=..., **params)` runs one native-lifecycle action."""
    if not update_begun:
        return lifecycle(Action='stop-owned')
    rows, left, error = [], None, None
    for number in range(1, rounds + 1):
        row = {'round': number}
        rows.append(row)
        error = None
        wait = ADOPT_WAIT_SECONDS if number == 1 else ADOPT_RETRY_SECONDS
        for name, call in (('adopt', lambda: lifecycle(timeout=wait + 80, Action='update-adopt', WaitSeconds=wait)),
                           ('stop', lambda: lifecycle(Action='stop-owned'))):
            try:
                row[name] = call()
            except Exception as failure:
                row[name + 'Error'] = redact_text(str(failure), 600)
                error = error or row[name + 'Error']
        try:
            seen = lifecycle(Action='update-observe')
            left = {key: seen.get(key) or [] for key in ('oldAlive', 'newApps', 'staged')}
        except Exception as failure:
            row['observeError'] = redact_text(str(failure), 600)
            error, left = error or row['observeError'], None
        row['left'] = left
        save(rows)
        if left is not None and not any(left.values()) and error is None:
            return {'status': 'PASS', 'stopped': True, 'rounds': rows}
    save(rows)
    raise RuntimeError('After %d rounds of update-adopt and stop-owned an owned process may still run (%s); retained'
                       % (rounds, error or 'left: ' + json.dumps(left)))


def a7_decision(state, cleanup_row, recorded):
    """A7 (1.0.1): the `uninstall` foreign file set after the product's uninstaller, before the owned tree removal.
    `state` is the planted set or its plant error, `cleanup_row` teardown's `windows` row, and `recorded` native-lifecycle's
    own record (used when the action failed after the read). Returns (status, reason, comparison)."""
    if not state:
        return 'NOT_RUN', 'The owned uninstall did not run, so no foreign file was planted', None
    if 'plantError' in state:
        return 'FAIL', ev.ROW_TEXT['A7.noplant'] + ' (' + state['plantError'] + ')', None
    result = (cleanup_row or {}).get('result')
    if not isinstance(result, dict) or result.get('foreignAfterUninstall') is None:
        result = recorded
    if not isinstance(result, dict) or result.get('foreignAfterUninstall') is None:
        return 'FAIL', 'The uninstall ended before the planted files were read back; they are retained with the owned install', None
    comparison = foreign_files.compare(state['planted'], result['foreignAfterUninstall'])
    # The read counts only after the uninstaller's own end (uninstall.exe and its Uninstall registration gone), and
    # only when two reads 1 s apart agree: a read during its file work could pass on files it was still going to remove.
    comparison.update(uninstallerEnded=result.get('foreignUninstallerEnded'), stable=result.get('foreignStable'), waitMs=result.get('foreignWaitMs'))
    if result.get('foreignUninstallerEnded') is not True:
        return 'FAIL', 'The uninstaller had not finished within 30 s of its exit when the planted files were read; the read proves nothing', comparison
    if result.get('foreignStable') is not True:
        return 'FAIL', 'Two reads of the planted files 1 s apart differ: the install folder was still changing', comparison
    status, reason = foreign_files.decision(comparison)
    return status, reason, comparison
