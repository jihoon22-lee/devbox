"""Windows acceptance flows for the installed product."""
import agents_live
import daemon_rows
import evidence as ev
import json
import shutil
import subprocess
import time
from common import BASE, PS, dump, git, interop_probe, redact_text
from driver_support import DaemonOps, NativeOps, command, merge_manifest, native_command, probe_marker, seal_owned, wsl_owned
from evidence import Unavailable, wait_sc2
from fixture import MARKER, inspect_accept_absent
from pathlib import Path
from teardown import compare_prod


class WindowsFlows:
    def windows(self, path):
        return command(['wslpath', '-w', str(path)]).stdout.strip()

    def native(self, script, timeout=200, **params):
        """Run a reviewed helper via -Command (native_command); the execution policy is never set, overridden or bypassed by flag."""
        args = [PS, '-NoProfile', '-NonInteractive', '-Command', native_command(self.windows, script, params)]
        cold = script == 'native-lifecycle.ps1' and params.get('Action') in ('launch', 'stop-owned') and 'firstView' in self.cases
        if cold and getattr(self, 'cold_refused', False):
            raise Unavailable('Cold sequence stopped after desktop activity or missing input evidence')
        if 'Ownership' in params and hasattr(self, 'mcp_stage'):
            self.load()  # A lost stage still permits the read-only production fingerprint.
        if script == 'native-mcp-app.ps1':
            # One attempt receipt can authorize just one native UI sequence.
            # Even a lost interop connection can race a late PowerShell start.
            try:
                completed = command(args, timeout=timeout, check=False)
            except (OSError, subprocess.TimeoutExpired, UnicodeError):
                raise RuntimeError('MCP Apps native delivery was not confirmed') from None
            if completed.returncode:
                raise RuntimeError('MCP Apps native helper did not complete')
        else:
            completed = command(args, timeout=timeout)
        result = json.loads(completed.stdout.lstrip('\ufeff'))
        if cold and result == {'status': 'NOT_RUN', 'reason': 'desktop-input'}:
            self.cold_refused = True
            raise Unavailable('Desktop input changed or could not be checked')
        return result

    def windows_flow(self):
        import a4_windows_service
        import w1_windows
        from common import probe_script
        if self.answers.get('Q0') is not True:
            raise Unavailable(ev.reason('R-IOP'))
        try:
            self.outcome['interopProbe'] = interop_probe()
        except Unavailable as error:
            self.outcome['interopProbe'] = {'status': 'FAIL', 'reason': str(error)[:300]}
            raise Unavailable(ev.reason('R-IOP'))
        self.save()
        self.observed('validate', lambda: self.validate(parse=True))
        for case, script in (('G1', 'g1_live_member.py'), ('G2', 'g2_probe_timing.py')):
            if case in self.cases:
                result = command(['python3', '-B', BASE / script, '--worktree', self.args.worktree, '--source-sha', self.args.candidate_sha, '--out', self.evidence,
                                  '--evidence-root', self.root],
                                 timeout=600, check=False)
                dump(self.evidence / (case.lower() + '-driver.json'), {'exit': result.returncode, 'stdout': result.stdout[-20000:],
                                                                         'stderr': redact_text(result.stderr, 4000)})
                summary = json.loads(result.stdout) if result.stdout.strip().startswith('{') else {'status': 'FAIL'}
                self.case_result(case, summary.get('status', 'FAIL'), [x for x in [case.lower() + '-driver.json', summary.get('evidence')] if x],
                                 summary.get('error'), verdicts=summary.get('verdicts'), i1Premise=summary.get('i1Premise'))
        if self.flow_name == 'fresh' and 'A1' not in self.cases:
            raise Unavailable('Only interop gates selected')
        self.before['wsl'] = self.observed('prod-wsl-before', wsl_owned.fingerprint)
        self.before['windows'] = self.observed('prod-windows-before', lambda: self.native('native-observe.ps1', Action='fingerprint'))
        self.installer_gate()
        self.local = command([PS, '-NoProfile', '-NonInteractive', '-Command', "[Environment]::GetFolderPath('LocalApplicationData')"]).stdout.strip()
        if command(['wslpath', '-u', self.local]).stdout.strip() != self.args.windows_local:
            raise ValueError('The bound windowsLocal differs from this Windows LocalAppData')
        # Out of v1 prod scope (FLAGGED for review): the legacy v0.x catalog dir's integration snapshots are
        # rewritten by the user's running legacy apps; reported as legacyExternalWriterChanged, never dropped.
        self.legacy_prefixes = [self.local + '\\Devbox\\integration']
        self.outcome['legacyExternalPrefixes'] = self.legacy_prefixes
        self.observed('wsl-preflight', inspect_accept_absent)
        pre = self.observed('native-preflight', lambda: self.native('native-observe.ps1', Action='preflight', SourceSha=self.args.candidate_sha,
                                                                    WindowsRoot='C:\\dev\\devbox-s7-accept-' + self.token,
                                                                    InstallPath=self.local + '\\DevboxAccept-s7-' + self.token))
        self.stage_fixture('windows', pre)
        self.observed('stage-installer', self.stage_installers, needs=('stage-fixture',))
        script, _ = probe_script(self.args.worktree, self.args.candidate_sha)
        self.probe_marker = probe_marker(script)
        if self.flow_name == 'fresh':
            self.fresh_flow(a4_windows_service, w1_windows)
        elif self.flow_name == 'update':
            import update_flow
            update_flow.run(self)
        else:
            self.upgrade_flow()

    def stage_installers(self):
        windows_stage = self.local + '\\DevboxAccept-s7-stage-' + self.token
        target = Path(command(['wslpath', '-u', windows_stage]).stdout.strip())
        self.stage_dir, self.windows_stage = target, windows_stage
        self.outcome['stageDirectory'] = str(target)
        self.save()
        if hasattr(self, 'mcp_stage'):
            self.load()
        target.mkdir(mode=0o700)
        m = self.load()
        # Same owned token as the fixture manifest: native-lifecycle Check-Owner compares the stage root marker.
        (target / MARKER).write_text(json.dumps({'token': m['token'], 'sourceSha': m['sourceSha']}))
        staged = {}
        for side in self.sides:
            sub = target / side
            sub.mkdir(mode=0o700)
            source = Path(self.chains[side]['installerPath'])
            shutil.copyfile(self.chains[side]['receiptPath'], sub / 'receipt.json')
            shutil.copyfile(source, sub / source.name)
            staged[side] = {'stage': str(sub), 'windowsStage': windows_stage + '\\' + side, 'installer': source.name}
        return staged

    def install(self, side):
        """A1 rules (native-lifecycle install) for one side; the prod comparison around it must PASS."""
        self.installed = True
        ownership = self.windows(self.ownership)
        self.observed('native-install-' + side, lambda: self.native('native-lifecycle.ps1', timeout=300, Action='install', Ownership=ownership,
                                                                    Stage=self.windows_stage + '\\' + side, Distro=self.args.distro), needs=('stage-installer',))
        identity = self.observed('installed-identity-' + side, lambda: self.native('native-lifecycle.ps1', Action='installed-identity', Ownership=ownership,
                                                                                   LinuxSha256=self.chains[side]['linux']['sha256']))
        return identity, self.prod_compare('after-install-' + side)

    def prod_compare(self, name):
        after = {'wsl': wsl_owned.fingerprint(), 'windows': self.native('native-observe.ps1', Action='fingerprint')}
        dump(self.evidence / ('prod-' + name + '.json'), after)
        comparison = compare_prod(self.before, after, self.legacy_prefixes)
        if not comparison['prodUnchanged']:
            raise RuntimeError('Prod fingerprint changed (' + name + '); stopping before the next mutation')
        return comparison

    def launch_and_prove(self, side, reseal=False, **launch_params):
        """`launch_params` (1.0.1, the update flow): CdpPort and UpdateFixture of native-lifecycle's launch action."""
        def launch():
            self.launched = True
            value = self.native('native-lifecycle.ps1', Action='launch', Ownership=self.windows(self.ownership), **launch_params)
            value['stderrWsl'] = command(['wslpath', '-u', value['stderr']]).stdout.strip()
            return value
        launch_row = self.observed('native-launch-' + side, launch)
        self.set_phase(side)
        # S8-5 (Ruling 147): prove the instance first: the daemon answering means the app's setup wrote the units.
        # Sealing right after the launch missed the unit files written 3 s later (run 70b1b4f6-e228bf7f).
        proof = self.instance(side)
        self.seal_after_launch(reseal)
        sc2 = wait_sc2(Path(launch_row['stderrWsl']))
        dump(self.evidence / ('sc2-' + side + '.json'), sc2)
        return proof, sc2

    def seal_after_launch(self, reseal):
        """Seal (or reseal) once the started app has deployed and run its setup; retried for at most 120 s."""
        deadline = time.monotonic() + 120
        while True:  # the app deploys and runs setup first
            try:
                if reseal:
                    self.observed('reseal-owned-resources', lambda: wsl_owned.reseal(self.ownership, self.load()))
                else:
                    self.observed('seal-owned-resources', lambda: seal_owned(self, wsl_owned.seal))
                break
            except Exception:
                if hasattr(self, 'mcp_stage') and self.mcp_stage.lost:
                    raise
                if time.monotonic() >= deadline:
                    raise
                time.sleep(2)

    def fresh_flow(self, a4_windows_service, w1_windows):
        mcp_app = 'MCPAPP' in self.cases
        if mcp_app and not ev.mcp_app_run(self.flow_name, self.cases, self.answers):
            raise Unavailable('MCP Apps requires its own approved fresh run')
        identity, comparison = self.install('candidate')
        self.case_result('A1', 'PASS', ['artifact-chain-candidate.json', 'verified-workflow-candidate.json', 'native-install-candidate.json',
                                        'installed-identity-candidate.json', 'prod-after-install-candidate.json'], surface='installed-native',
                         installerSha256=self.chains['candidate']['installerSha256'], bundledLinuxSha256=identity['bundledLinuxSha256'], prodComparison=comparison)
        if 'A2' not in self.cases:
            return
        launch_params = {}
        draft = tuple(self.cases) == ev.DRAFT_CASES
        view = next((name for name in ev.VIEWS if name in self.cases), None)
        if 'SC10' in self.cases or draft or view:
            from update_fixture import debug_port
            launch_params['CdpPort'] = debug_port(self.token)
        proof, sc2 = self.launch_and_prove('candidate', **launch_params)
        self.matrix['gates']['native_identity'] = {'status': 'PASS', 'evidence': ['native-launch-candidate.json', 'installed-identity-candidate.json']}
        self.matrix['gates']['fixture'] = {'status': 'PASS', 'evidence': ['instance-proof-candidate.json']}
        self.matrix['gates']['trust_answer'] = {'status': 'PASS', 'evidence': ['review-approval-used.json']}
        first = sc2['firstDataPainted']
        launch = json.loads((self.evidence / 'native-launch-candidate.json').read_text())
        painted = ev.visible_paint(launch.get('pid'), first)
        plain = type(launch.get('cdpPort')) is int and launch['cdpPort'] == 0 and launch.get('updateFixture') in (None, '')
        self.case_result('A2', 'PASS' if painted else 'FAIL', ['native-launch-candidate.json', 'instance-proof-candidate.json', 'sc2-candidate.json'],
                         None if painted else 'Expected one visible first-data-painted line for the owned PID', surface='installed-native',
                         measurement={'firstDataPainted': first, 'startPhases': sc2['startPhases'], 'instrumented': 'CdpPort' in launch_params or (mcp_app and not plain),
                                      'condition': 'cold app process, WSL running, accept daemon first start after setup'})
        self.sc2 = (self.binding['candidate']['version'], first)
        if not painted:
            return
        if mcp_app:
            if not plain:
                self.case_result('MCPAPP', 'NOT_RUN', ['native-launch-candidate.json'],
                                 'A normal launch without instrumentation could not be verified', surface='installed-native')
                return
            import mcp_app_probe
            self.run_case('MCPAPP', lambda: mcp_app_probe.run(self))
            return
        if view:
            import pf_windows
            self.run_case(view, lambda: pf_windows.view(self, NativeOps(self), view, sc2))
            return
        if 'idle16' in self.cases:
            import pf_windows
            self.run_case('idle16', lambda: pf_windows.idle16(self, NativeOps(self), sc2, proof, wsl_owned.unit_state))
            return
        if 'firstView' in self.cases:
            import pf_windows
            self.run_case('firstView', lambda: pf_windows.first_view(self, NativeOps(self), sc2))
            return
        if draft:
            import draft_probe
            self.run_case('DRAFT', lambda: draft_probe.run(self))
            return
        if 'SC10' in self.cases:
            import sc10
            self.run_case('SC10', lambda: sc10.run(self))
            return
        win = NativeOps(self)
        # 1.0.1 (#678): A8 needs the window as A2 left it (shown, first data painted) and leaves it so for the rows after it.
        import a8_window
        self.run_case('A8', lambda: a8_window.run(self, win, wsl_owned.unit_state))
        w1 = w1_windows.W1(self.rpc, self.load, self.case_result, self.evidence, win, self.answers, self.probe_marker, self.commit_p_win)
        # W1.run's execution order, so an error lands on the row that was running.
        self.guarded(('W1-D', 'W1-AB', 'W1-G', 'W1-H', 'W1-E', 'W1-F'), w1.run)
        self.run_case('A4', lambda: self.a4(a4_windows_service))
        rows = daemon_rows.DaemonRows(self.rpc, self.load, self.case_result, self.evidence, self.flow_name, daemon=DaemonOps(self), win=win,
                                      counter=self.counter)
        show = lambda spec: git(self.args.worktree, 'show', spec)
        self.run_case('N1-ACCEPT', lambda: rows.n1_accept(self.args.candidate_sha, show))
        self.run_case('CS3', rows.cs3)
        self.run_case('CS10', rows.cs10)
        self.run_case('C1', rows.c1)

    def a4(self, a4_windows_service):
        owned = self.load()
        row = a4_windows_service.run(owned, lambda: merge_manifest(self.ownership, owned), self.rpc, self.evidence,
                                     lambda name, value: dump(self.evidence / (name + '.json'), value))
        dump(self.evidence / 'a4-windows-service.json', row)
        self.case_result('A4', row['status'], ['a4-windows-service.json'], row.get('reason'), surface='installed-native',
                         measurement={k: row.get(k) for k in ('timeline', 'readyAfterGoSeconds', 'port')})

    def commit_p_win(self, text):
        """W1 (마): the one owned P-WIN edit (fixture.W1_EDITED_SERVICE), committed in the owned project."""
        project = Path(self.load()['projectPaths']['P-WIN'])
        (project / '.devbox/devbox.toml').write_text(text)
        daemon_rows.git_owned(project, 'add', '.devbox/devbox.toml')
        daemon_rows.git_owned(project, 'commit', '-qm', 's7 w1 edited service')

    def upgrade_flow(self):
        """Changes §6: the rc.1 installer, the rc.1 app's first start, U1 preparation, then the rc.2 installer over it."""
        _, comparison = self.install('baseline')
        proof, sc2 = self.launch_and_prove('baseline')
        self.sc2 = (self.binding['baseline']['version'], sc2['firstDataPainted'])
        self.matrix['gates']['native_identity'] = {'status': 'PASS', 'evidence': ['native-launch-baseline.json', 'installed-identity-baseline.json']}
        self.matrix['gates']['fixture'] = {'status': 'PASS', 'evidence': ['instance-proof-baseline.json']}
        live = self.live()
        state = agents_live.u1_prepare(live, {}, lambda: self.mcp(baseline=True))
        ownership = self.windows(self.ownership)
        self.observed('stop-rc1-app', lambda: self.native('native-lifecycle.ps1', Action='stop-owned', Ownership=ownership))
        self.observed('assert-rc1-stopped', lambda: self.native('native-lifecycle.ps1', Action='assert-stopped', Ownership=ownership))
        self.observed('native-upgrade', lambda: self.native('native-lifecycle.ps1', timeout=300, Action='upgrade', Ownership=ownership,
                                                            Stage=self.windows_stage + '\\candidate'), needs=('assert-rc1-stopped',))
        self.observed('installed-identity-candidate', lambda: self.native('native-lifecycle.ps1', Action='installed-identity', Ownership=ownership,
                                                                          LinuxSha256=self.chains['candidate']['linux']['sha256']))
        self.prod_compare('after-upgrade')
        self.launch_and_prove('candidate', reseal=True)
        self.matrix['gates']['upgrade_identity'] = {'status': 'PASS', 'evidence': ['native-upgrade.json', 'instance-proof-candidate.json']}
        self.matrix['gates']['trust_answer'] = {'status': 'PASS', 'evidence': ['review-approval-used.json']}
        self.save()
        self.upgrade_rows(live, state, win=NativeOps(self))
