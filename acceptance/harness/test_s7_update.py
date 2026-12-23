from pathlib import Path
import copy
import driver
import foreign_files
import hashlib
import json
import os
import teardown
import tempfile
import unittest
import update_fixture
import update_flow
from test_s7_support import B_SHA, C_SHA, FakeClock
from test_s7_update_fakes import UpdateApp, release_fixture


class V101UpdateFixture(unittest.TestCase):
    """D5: the fixture the accept build reads (fixture.rs, release.rs), mirrored, and the version pair it can run."""

    def test_built_fixture_is_what_the_product_accepts(self):
        with tempfile.TemporaryDirectory() as tmp:
            record = release_fixture(tmp)
            folder = Path(tmp) / 'update'
            self.assertEqual(sorted(p.name for p in folder.iterdir()), ['installer.exe', 'metadata.json', 'owner.json'])
            owner = json.loads((folder / 'owner.json').read_text())
            self.assertEqual(set(owner), {'schema', 'channel', 'sourceSha', 'currentVersion', 'metadataSha256', 'installerSha256'})
            self.assertEqual((owner['schema'], owner['channel'], owner['sourceSha'], owner['currentVersion']), (1, 'accept', B_SHA, '0.0.0'))
            self.assertLessEqual(len((folder / 'owner.json').read_bytes()), 2048)
            release = json.loads((folder / 'metadata.json').read_text())
            asset = release['assets'][0]
            self.assertEqual((release['tag_name'], release['draft'], release['prerelease'], len(release['assets'])), ('v1.0.1', False, False, 1))
            self.assertEqual((asset['name'], asset['state'], asset['size']), ('devbox-1.0.1-setup.exe', 'uploaded', len(b'accept installer bytes')))
            self.assertEqual(asset['url'], 'https://api.github.com/repos/jihoon22-lee/devbox/releases/assets/1')
            self.assertEqual(asset['browser_download_url'], 'https://github.com/jihoon22-lee/devbox/releases/download/v1.0.1/devbox-1.0.1-setup.exe')
            self.assertEqual(asset['digest'], 'sha256:' + hashlib.sha256(b'accept installer bytes').hexdigest())
            self.assertEqual((record['targetVersion'], record['currentVersion'], record['accepted']['version']), ('1.0.1', '0.0.0', '1.0.1'))
            # The running build is the one named in owner.json; a build of another source SHA refuses the same folder.
            self.assertEqual(update_fixture.check_fixture(folder, B_SHA)['sourceSha'], B_SHA)
            with self.assertRaisesRegex(ValueError, 'sourceSha'):
                update_fixture.check_fixture(folder, C_SHA)

    def test_fixture_refusals(self):
        def broken(change):
            with tempfile.TemporaryDirectory() as tmp:
                release_fixture(tmp)
                folder = Path(tmp) / 'update'
                change(folder)
                with self.assertRaises((ValueError, KeyError)):
                    update_fixture.check_fixture(folder, B_SHA)

        def edit(name, mutate, rehash=True):
            def change(folder):
                value = json.loads((folder / name).read_text())
                mutate(value)
                data = json.dumps(value).encode()
                (folder / name).write_bytes(data)
                if name == 'metadata.json' and rehash:
                    owner = json.loads((folder / 'owner.json').read_text())
                    owner['metadataSha256'] = hashlib.sha256(data).hexdigest()
                    (folder / 'owner.json').write_text(json.dumps(owner))
            return change
        broken(lambda folder: (folder / 'installer.exe').write_bytes(b'other bytes, same folder'))
        broken(lambda folder: (folder / 'extra.txt').write_text('x'))
        broken(lambda folder: (folder / 'installer.exe').unlink())
        broken(edit('owner.json', lambda v: v.update(extra=1)))
        broken(edit('owner.json', lambda v: v.update(schema=2)))
        broken(edit('owner.json', lambda v: v.update(channel='prod')))
        broken(edit('owner.json', lambda v: v.update(currentVersion='1.0.0-rc.1')))
        broken(edit('owner.json', lambda v: v.update(currentVersion='1.0.1')))  # the release is not newer
        broken(edit('owner.json', lambda v: v.update(installerSha256='0' * 64)))
        broken(edit('owner.json', lambda v: v.update(padding='x' * 3000)))
        broken(edit('metadata.json', lambda v: v.update(draft=True)))
        broken(edit('metadata.json', lambda v: v.update(draft=False), rehash=False))  # the bytes changed, the hash did not
        broken(edit('metadata.json', lambda v: v.update(prerelease=True)))
        broken(edit('metadata.json', lambda v: v.update(tag_name='1.0.1')))
        broken(edit('metadata.json', lambda v: v.update(tag_name='v1.0.1-rc.1')))
        broken(edit('metadata.json', lambda v: v['assets'].append(dict(v['assets'][0]))))
        broken(edit('metadata.json', lambda v: v['assets'][0].update(name='Devbox Accept_1.0.1_x64-setup.exe')))
        broken(edit('metadata.json', lambda v: v['assets'][0].update(state='new')))
        broken(edit('metadata.json', lambda v: v['assets'][0].update(id=0)))
        broken(edit('metadata.json', lambda v: v['assets'][0].update(size=v['assets'][0]['size'] + 1)))
        broken(edit('metadata.json', lambda v: v['assets'][0].update(digest='sha1:' + '0' * 40)))
        broken(edit('metadata.json', lambda v: v['assets'][0].update(browser_download_url='https://example.invalid/x')))
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(ValueError, 'receipt sha256'):
                installer = Path(tmp) / 'setup.exe'
                installer.write_bytes(b'x')
                update_fixture.build_fixture(Path(tmp) / 'update', B_SHA, installer, '0' * 64, '1.0.1', '1.0.1')
            with self.assertRaises(FileExistsError):
                release_fixture(tmp)  # the folder exists: never written into twice

    def test_versions_and_shape(self):
        self.assertEqual(update_fixture.fixture_versions('1.0.1', '1.0.1'), ('0.0.0', '1.0.1'))
        self.assertEqual(update_fixture.fixture_versions('1.0.0', '1.0.1'), ('1.0.0', '1.0.1'))
        self.assertEqual(update_fixture.fixture_versions('1.0.1-rc.1', '1.0.1-rc.2'), ('0.0.0', '1.0.1'))
        self.assertEqual(update_fixture.fixture_versions('1.0.2', '1.0.1'), ('0.0.0', '1.0.1'))
        with self.assertRaises(ValueError):
            update_fixture.fixture_versions('0.0.0', '0.0.0')
        self.assertEqual(update_fixture.check_shape('same-version', '1.0.1', '1.0.1'), 'same-version')
        with self.assertRaisesRegex(ValueError, r'^update shape same-version needs equal bound versions \(1\.0\.0, 1\.0\.1\)$'):
            update_fixture.check_shape('same-version', '1.0.0', '1.0.1')
        self.assertEqual(update_fixture.check_shape('next-version', '1.0.0', '1.0.1'), 'next-version')
        for baseline, candidate in (('1.0.1', '1.0.1'), ('1.0.1', '1.0.0'), ('1.0.0', '1.0.1-rc.1')):
            with self.assertRaises(ValueError, msg=(baseline, candidate)):
                update_fixture.check_shape('next-version', baseline, candidate)
        with self.assertRaises(ValueError):
            update_fixture.check_shape('any', '1.0.1', '1.0.1')
        ports = {update_fixture.debug_port('%08x-%08x' % (i, i * 7)) for i in range(200)}
        self.assertTrue(all(39000 <= port < 39900 for port in ports))
        self.assertGreater(len(ports), 50)

    def test_stage_cleanup_knows_the_fixture_folder(self):
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp) / 'stage'
            stage.mkdir()
            (stage / teardown.MARKER).write_text(json.dumps({'token': 'owned-0123456789ab', 'sourceSha': C_SHA}))
            release_fixture(stage)
            (stage / 'Devbox Accept_setup.exe').unlink()
            (stage / 'update' / 'more.txt').write_text('x')
            refused = teardown.cleanup_stage(stage, 'owned-0123456789ab', C_SHA)
            self.assertEqual((refused['status'], stage.exists()), ('FAIL', True))
            (stage / 'update' / 'more.txt').unlink()
            self.assertEqual(teardown.cleanup_stage(stage, 'owned-0123456789ab', C_SHA)['status'], 'PASS')
            self.assertFalse(stage.exists())


class V101UpdateCommands(unittest.TestCase):
    """D5: the screen's command order, the wait for the product's runner, the connection gap and the decision."""

    def test_commands_follow_the_settings_screen(self):
        app, clock, steps = UpdateApp(), FakeClock(), []
        update_flow.drive_update(app, '1.0.1', clock, steps)
        order = [command for command, _ in app.calls]
        compact = [command for i, command in enumerate(order) if command != 'update_status' or i == 0 or order[i - 1] != 'update_status']
        self.assertEqual(compact, ['update_status', 'update_check', 'update_status', 'update_download', 'update_status', 'update_install_summary',
                                   'update_install_confirm'])
        download = next(args for command, args in app.calls if command == 'update_download')
        confirm = next(args for command, args in app.calls if command == 'update_install_confirm')
        self.assertEqual(set(download), {'Generation'})
        self.assertEqual((confirm['Generation'], confirm['ConfirmationId']), (app.snapshot['generation'] - 1, app.ticket))
        self.assertEqual(app.snapshot['phase'], 'installing')
        self.assertEqual(len(steps), len(app.calls))
        # The automatic check may already have found the release: no second check, the same download.
        found = UpdateApp(phase='checking')
        update_flow.drive_update(found, '1.0.1', FakeClock())
        self.assertNotIn('update_check', [command for command, _ in found.calls])

    def test_refusals_never_reach_the_confirm(self):
        for app, message in ((UpdateApp(enabled=False), 'did not take the update fixture'), (UpdateApp(blocked='nativeActive'), 'does not allow the install'),
                             (UpdateApp(target='9.9.9'), 'offers 9.9.9')):
            with self.assertRaisesRegex(update_flow.UpdateFailed, message):
                update_flow.drive_update(app, '1.0.1', FakeClock())
            self.assertNotIn('update_install_confirm', [command for command, _ in app.calls])
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'rejected'):
            update_flow.snapshot_of({'ok': False, 'label': 'main', 'error': 'staleOperation'}, 'update_download')
        for label in ('popout-capture', None, ''):  # a window that does not name itself `main` is not accepted
            with self.assertRaisesRegex(update_flow.UpdateFailed, 'not answered by the main window', msg=repr(label)):
                update_flow.snapshot_of({'ok': True, 'label': label, 'value': UpdateApp().snapshot}, 'update_status')
        unnamed = UpdateApp()
        original = unnamed.__call__

        def without_label(command, **integers):
            reply = original(command, **integers)
            return dict(reply, label=None) if command == 'update_install_summary' else reply
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'update_install_summary was not answered by the main window'):
            update_flow.drive_update(without_label, '1.0.1', FakeClock())
        self.assertNotIn('update_install_confirm', [command for command, _ in unnamed.calls])
        slow = UpdateApp(download_polls=10 ** 6)
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'The download ended in phase downloading'):
            update_flow.drive_update(slow, '1.0.1', FakeClock())

    def rows(self, *rows):
        rows = list(rows)
        return lambda: rows.pop(0) if len(rows) > 1 else rows[0]

    def test_watch_follows_the_runner_to_the_new_app(self):
        runner, installer = {'pid': 5, 'name': 'runner.exe', 'startedUtc': 'a'}, {'pid': 6, 'name': 'installer.exe', 'startedUtc': 'b'}
        keep = {'pid': 9, 'creation': '1', 'parentPid': 5, 'sleep900': True}
        observe = self.rows({'oldAlive': [1], 'staged': [runner], 'newApps': [], 'outcomes': [{'outcome': 'armed', 'error': ''}]},
                            {'oldAlive': [], 'staged': [runner, installer], 'newApps': [], 'keepAlive': [keep], 'outcomes': [{'outcome': 'running', 'error': ''}]},
                            {'oldAlive': [], 'staged': [runner], 'newApps': [{'pid': 7}], 'outcomes': [{'outcome': 'installed', 'error': ''}]},
                            {'oldAlive': [], 'staged': [], 'newApps': [{'pid': 7}], 'outcomes': []})
        kept = []
        summary = update_flow.watch_update(observe, lambda: {'phase': 'installing', 'error': None}, FakeClock(), rows=kept)
        self.assertEqual((summary['runnerSeen'], summary['installerSeen'], summary['keepAlive'], summary['outcomes']),
                         (True, True, [keep], ['armed:', 'running:', 'installed:']))
        self.assertEqual((summary['oldExitedAfter'], summary['newAppAfter'], len(kept), summary['installed']), (1.0, 3.0, 4, 'recorded'))

    def test_watch_needs_the_runners_installed_record(self):
        running = {'oldAlive': [], 'staged': [{'name': 'installer.exe'}], 'newApps': [], 'outcomes': [{'outcome': 'running', 'error': ''}]}
        app_only = {'oldAlive': [], 'staged': [], 'newApps': [{'pid': 7}], 'outcomes': []}
        # The relaunched app removed the stage folder it had read: the product only does that for an installed record.
        summary = update_flow.watch_update(self.rows(running, app_only), lambda: None, FakeClock())
        self.assertEqual(summary['installed'], 'acknowledged')
        # A new app process and no record at all (the folder was never seen): not a success, however long it runs.
        clock = FakeClock()
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'did not finish within 20 s') as caught:
            update_flow.watch_update(self.rows(app_only), lambda: None, clock, bound=20)
        self.assertEqual((caught.exception.detail['installed'], caught.exception.detail['stageSeen']), (None, False))
        # A stage folder that still holds another record, with a new app process: still no success.
        waiting = {'oldAlive': [], 'staged': [], 'newApps': [{'pid': 7}], 'outcomes': [{'outcome': 'committed', 'error': ''}]}
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'did not finish within 20 s'):
            update_flow.watch_update(self.rows(running, waiting), lambda: None, FakeClock(), bound=20)
        # A failed record is read first: a process that runs the owned executable does not turn it into a success.
        failed = {'oldAlive': [], 'staged': [], 'newApps': [{'pid': 7}], 'outcomes': [{'outcome': 'failed', 'error': 'relaunch'}]}
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'failed:relaunch'):
            update_flow.watch_update(self.rows(running, failed), lambda: None, FakeClock())
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'failed:installer'):
            update_flow.watch_update(self.rows({'oldAlive': [], 'staged': [], 'newApps': [{'pid': 7}], 'outcomes': [{'outcome': 'installed', 'error': ''},
                                                                                                                    {'outcome': 'failed', 'error': 'installer'}]}),
                                     lambda: None, FakeClock())

    def test_watch_ends_on_a_failed_or_abandoned_install(self):
        failed = self.rows({'oldAlive': [], 'staged': [{'name': 'runner.exe'}], 'newApps': [], 'outcomes': [{'outcome': 'running', 'error': ''}]},
                           {'oldAlive': [], 'staged': [], 'newApps': [], 'outcomes': [{'outcome': 'failed', 'error': 'relaunch'}]})
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'failed:relaunch') as caught:
            update_flow.watch_update(failed, lambda: None, FakeClock())
        self.assertTrue(caught.exception.detail['runnerSeen'])
        left = self.rows({'oldAlive': [1], 'staged': [], 'newApps': [], 'outcomes': []})
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'left the install .phase ready, error quitRejected'):
            update_flow.watch_update(left, lambda: {'phase': 'ready', 'error': 'quitRejected'}, FakeClock())
        clock = FakeClock()
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'did not exit for the install within 120 s'):
            update_flow.watch_update(left, lambda: None, clock)  # the app cannot be asked and never exits
        self.assertLess(clock.now - 1000.0, 130)
        never = self.rows({'oldAlive': [], 'staged': [{'name': 'installer.exe'}], 'newApps': [], 'outcomes': []})
        clock = FakeClock()
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'did not finish within 30 s'):
            update_flow.watch_update(never, lambda: None, clock, bound=30)

    def jumping(self, clock, *polls):
        """Rows that each take a while to arrive: a poll whose Windows call was repeated returns long after the one before."""
        polls = list(polls)

        def observe():
            seconds, row = polls.pop(0) if len(polls) > 1 else polls[0]
            clock.now += seconds
            return row
        return observe

    def test_a_slow_poll_does_not_widen_the_watch_limits(self):
        alive = {'oldAlive': [1], 'staged': [{'name': 'runner.exe'}], 'newApps': [], 'outcomes': []}
        done = {'oldAlive': [], 'staged': [], 'newApps': [{'pid': 7}], 'outcomes': [{'outcome': 'installed', 'error': ''}]}
        installing = lambda: {'phase': 'installing', 'error': None}
        clock = FakeClock()
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'did not exit for the install within 120 s') as caught:
            update_flow.watch_update(self.jumping(clock, (115, alive), (15, done)), installing, clock)
        self.assertEqual(caught.exception.detail['oldExitedAfter'], 131.0)
        clock = FakeClock()
        gone = dict(alive, oldAlive=[])
        with self.assertRaisesRegex(update_flow.UpdateFailed, 'did not finish within 600 s'):
            update_flow.watch_update(self.jumping(clock, (10, gone), (600, done)), installing, clock)

    def test_a_slow_answer_does_not_widen_the_check_and_download_limits(self):
        for phase, seconds, message in (('checking', 61, 'The check ended in phase available .* after its 60 s limit'),
                                        ('downloading', 301, 'The download ended in phase ready .* after its 300 s limit')):
            app, clock = UpdateApp(), FakeClock()

            def call(command, **integers):
                if command == 'update_status' and app.snapshot['phase'] == phase:
                    clock.now += seconds
                return app(command, **integers)
            app.download_polls = 1
            with self.assertRaisesRegex(update_flow.UpdateFailed, message):
                update_flow.drive_update(call, '1.0.1', clock)
            self.assertNotIn('update_install_confirm', [command for command, _ in app.calls])

    def test_connection_gap(self):
        old, new = (10, '500'), (20, '900')
        gap = update_flow.connection_gap
        self.assertEqual(gap([(1.0, {old}), (4.0, set()), (9.5, {new})])['gapSeconds'], 5.5)
        self.assertEqual(gap([(1.0, {old}), (4.0, {new})])['gapSeconds'], 0.0)  # replaced between two samples
        self.assertEqual(gap([(1.0, {old}), (2.0, {old, new}), (4.0, {new})])['gapSeconds'], 0.0)
        for changes, why in (([], 'no sample'), ([(1.0, set()), (2.0, {new})], 'no accept bridge was connected at the start'),
                             ([(1.0, {old})], 'the old bridge never went'), ([(1.0, {old}), (3.0, set())], 'no new bridge connected')):
            self.assertEqual((gap(changes)['gapSeconds'], gap(changes)['why']), (None, why))
        clock, script = FakeClock(), [{old}, {old}, set(), set(), {new}, {new}]
        sampler = update_flow.BridgeSampler(read=lambda: script.pop(0), clock=clock)
        last = None
        for _ in range(6):
            last = sampler.sample(last)
            clock.sleep(0.1)
        result = sampler.result()
        self.assertEqual((result['loops'], result['changes'], result['gapSeconds']), (6, 3, 0.2))
        self.assertAlmostEqual(result['maxStepSeconds'], 0.1, places=3)

    def test_bridge_processes_are_read_from_proc(self):
        with tempfile.TemporaryDirectory() as tmp:
            proc = Path(tmp)

            def process(pid, argv, environ):
                folder = proc / str(pid)
                folder.mkdir()
                (folder / 'cmdline').write_bytes(b'\0'.join(argv) + b'\0')
                (folder / 'environ').write_bytes(b'\0'.join(environ) + b'\0')
                (folder / 'stat').write_text('%d (devbox) S 1 %s\n' % (pid, ' '.join(str(n) for n in range(4, 30))))
            process(11, [b'/home/u/.local/share/devbox-desktop-accept/bin/devbox', b'bridge'], [b'A=1', b'DEVBOX_INSTANCE=accept'])
            process(12, [b'/home/u/.local/share/devbox-desktop/bin/devbox', b'bridge'], [b'DEVBOX_INSTANCE=prod'])  # the user's own app
            process(13, [b'/x/devbox', b'bridge', b'extra'], [b'DEVBOX_INSTANCE=accept'])
            process(14, [b'sh', b'-c', b'devbox bridge'], [b'DEVBOX_INSTANCE=accept'])
            process(15, [b'/x/devbox', b'mcp'], [b'DEVBOX_INSTANCE=accept'])
            (proc / 'self').mkdir()
            self.assertEqual(update_flow.accept_bridges(proc), {(11, '21')})
            self.assertEqual(update_flow.accept_bridges(proc, uid=os.getuid() + 1), set())

    def test_witness_and_decision(self):
        before = {'bootId': 'b1', 'uptimeSeconds': 100.0, 'pid1Start': '7'}
        self.assertTrue(update_flow.distro_stayed_up(before, dict(before, uptimeSeconds=160.0)))
        for after in (dict(before, bootId='b2', uptimeSeconds=160.0), dict(before, pid1Start='8', uptimeSeconds=160.0), dict(before, uptimeSeconds=3.0), {}):
            self.assertFalse(update_flow.distro_stayed_up(before, after))
        whole = {'installerRan': True, 'identity': True, 'version': True, 'newAppStarted': True}
        self.assertEqual(update_flow.decide(whole, 'same-version'), ('PASS', None))
        self.assertEqual(update_flow.decide(dict(whole, identity=None, newAppStarted=False)), ('FAIL', 'Failed or unobserved parts: identity, newAppStarted'))
        for key in ('installerRan', 'identity'):  # the two parts that say which build runs must be there
            self.assertEqual(update_flow.decide({k: v for k, v in whole.items() if k != key})[0], 'FAIL', key)
            self.assertEqual(update_flow.decide(dict(whole, **{key: False}))[0], 'FAIL', key)
        self.assertEqual(update_flow.decide(dict(whole, version=False), 'same-version')[0], 'FAIL')  # recorded, and it must still hold
        self.assertEqual(update_flow.deciding(whole, 'same-version'), ['identity', 'installerRan', 'newAppStarted'])
        self.assertEqual(update_flow.deciding(whole, 'next-version'), ['identity', 'installerRan', 'newAppStarted', 'version'])
        witness = update_flow.wsl_witness()
        self.assertRegex(witness['bootId'], '^[0-9a-f-]{36}$')


class V101ForeignFiles(unittest.TestCase):
    """D5 (G2): the owned marker files across the update (UP2) and the uninstall (A7)."""
    TOKEN = 'owned-0123456789ab'

    def install(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        install = Path(tmp.name) / 'DevboxAccept-s7-x'
        install.mkdir()
        (install / foreign_files.MARKER).write_bytes(b'\xef\xbb\xbf' + json.dumps({'token': self.TOKEN, 'sourceSha': C_SHA}).encode())
        (install / 'Devbox.exe').write_bytes(b'product')
        return install

    def test_plant_read_back_and_remove(self):
        install = self.install()
        planted = foreign_files.plant(install, self.TOKEN, 'update', C_SHA)
        names = [entry['relative'] for entry in planted['files']]
        self.assertEqual(len(names), 4)
        self.assertTrue(all(name.startswith('s7-foreign-%s-u' % self.TOKEN) for name in names))
        self.assertEqual(sum('/' in name for name in names), 1)  # one file in the one folder
        self.assertEqual(planted, foreign_files.manifest(self.TOKEN, 'update'))
        rows = foreign_files.observe(install, planted)
        comparison = foreign_files.compare(planted, rows)
        self.assertEqual((comparison['status'], comparison['missing'], comparison['changed']), ('PASS', [], []))
        with self.assertRaisesRegex(ValueError, 'already exists'):
            foreign_files.plant(install, self.TOKEN, 'update', C_SHA)
        uninstall = foreign_files.plant(install, self.TOKEN, 'uninstall', C_SHA)  # the two sets never share a name
        self.assertFalse({e['relative'] for e in uninstall['files']} & set(names))
        cleanup = foreign_files.remove(install, planted)
        self.assertEqual((cleanup['status'], len(cleanup['removed']), cleanup['left']), ('PASS', 5, []))
        self.assertEqual(foreign_files.decision(comparison, cleanup), ('PASS', None))
        left = sorted(p.name for p in install.iterdir())
        self.assertEqual([n for n in left if n.startswith('s7-foreign-%s-u' % self.TOKEN)], [])
        self.assertIn('Devbox.exe', left)  # only the planted names are removed
        self.assertEqual(foreign_files.compare(uninstall, foreign_files.observe(install, uninstall))['status'], 'PASS')

    def test_changed_missing_and_replaced_files_fail(self):
        install = self.install()
        planted = foreign_files.plant(install, self.TOKEN, 'update', C_SHA)
        text, binary, empty, inner = [install / entry['relative'] for entry in planted['files']]
        binary.write_bytes(binary.read_bytes()[:-1] + b'x')  # same length, other bytes
        empty.unlink()
        inner.unlink()
        inner.symlink_to(text)
        comparison = foreign_files.compare(planted, foreign_files.observe(install, planted))
        self.assertEqual(comparison['status'], 'FAIL')
        self.assertEqual((comparison['missing'], comparison['changed']), ([planted['files'][2]['relative']], [planted['files'][1]['relative'], planted['files'][3]['relative']]))
        self.assertEqual(foreign_files.decision(comparison)[0], 'FAIL')
        self.assertEqual(foreign_files.compare(planted, None)['status'], 'FAIL')
        self.assertEqual(foreign_files.compare(planted, [])['status'], 'FAIL')
        # The Windows helper's rows: upper-case hashes compare equal; a reparse point does not.
        rows = [{'relative': e['relative'], 'exists': True, 'length': e['length'], 'sha256': e['sha256'].upper()} for e in planted['files']]
        self.assertEqual(foreign_files.compare(planted, rows)['status'], 'PASS')
        rows[0]['reparsePoint'] = True
        self.assertEqual(foreign_files.compare(planted, rows)['changed'], [planted['files'][0]['relative']])

    def test_cleanup_leaves_what_it_did_not_plant(self):
        install = self.install()
        planted = foreign_files.plant(install, self.TOKEN, 'uninstall', C_SHA)
        stranger = install / planted['directory'] / 'not-ours.txt'
        stranger.write_text('x')
        cleanup = foreign_files.remove(install, planted)
        self.assertEqual(cleanup['status'], 'FAIL')
        self.assertTrue(stranger.is_file())
        self.assertEqual(foreign_files.decision({'status': 'PASS'}, cleanup)[0], 'FAIL')

    def test_only_the_fixed_plan_of_the_run_is_accepted(self):
        install = self.install()
        planted = foreign_files.plant(install, self.TOKEN, 'update', C_SHA)
        for change in (lambda m: m['files'][0].update(relative='Devbox.exe'), lambda m: m['files'][0].update(relative='../outside.txt'),
                       lambda m: m.update(directory='resources'), lambda m: m.update(token='owned-ffffffffffff'), lambda m: m['files'].pop()):
            bad = copy.deepcopy(planted)
            change(bad)
            for action in (foreign_files.observe, foreign_files.remove):
                with self.assertRaises(ValueError):
                    action(install, bad)
            with self.assertRaises(ValueError):
                foreign_files.compare(bad, [])
        self.assertTrue((install / 'Devbox.exe').is_file())
        other = self.install()
        with self.assertRaisesRegex(ValueError, 'owner mismatch'):
            foreign_files.plant(other, 'owned-ffffffffffff', 'update', C_SHA)
        with self.assertRaisesRegex(ValueError, 'owner mismatch'):
            foreign_files.plant(other, self.TOKEN, 'update', B_SHA)
        for bad in ('owned-xyz', '../x', None):
            with self.assertRaises(ValueError):
                foreign_files.plan(bad, 'update')
        with self.assertRaises(ValueError):
            foreign_files.plan(self.TOKEN, 'other')

    def test_a7_decision(self):
        planted = foreign_files.manifest(self.TOKEN, 'uninstall')
        rows = [{'relative': e['relative'], 'exists': True, 'length': e['length'], 'sha256': e['sha256']} for e in planted['files']]
        self.assertEqual(driver.a7_decision(None, None, None)[0], 'NOT_RUN')
        self.assertEqual(driver.a7_decision({'plantError': 'denied'}, None, None)[0], 'FAIL')
        read = {'foreignAfterUninstall': rows, 'foreignUninstallerEnded': True, 'foreignStable': True, 'foreignWaitMs': 1400}
        status, reason, comparison = driver.a7_decision({'planted': planted}, {'action': 'windows', 'status': 'PASS', 'result': read}, None)
        self.assertEqual((status, comparison['uninstallerEnded'], comparison['stable'], comparison['waitMs']), ('PASS', True, True, 1400))
        self.assertEqual(driver.a7_decision({'planted': planted}, {'action': 'windows', 'status': 'FAIL', 'error': 'x'}, read)[0], 'PASS')  # read before the action failed
        # Every file read back, but before the uninstaller's end or while the folder still changed: never a PASS.
        for change, message in (({'foreignUninstallerEnded': False}, 'had not finished within 30 s'), ({'foreignUninstallerEnded': None}, 'had not finished'),
                                ({'foreignStable': False}, 'differ'), ({'foreignStable': None}, 'differ')):
            status, reason, comparison = driver.a7_decision({'planted': planted}, {'result': dict(read, **change)}, None)
            self.assertEqual((status, comparison['status']), ('FAIL', 'PASS'), change)
            self.assertIn(message, reason)
        self.assertEqual(driver.a7_decision({'planted': planted}, {'result': {'foreignAfterUninstall': rows}}, None)[0], 'FAIL')  # an older helper's rows
        status, reason, comparison = driver.a7_decision({'planted': planted}, {'action': 'windows', 'status': 'FAIL', 'error': 'x'}, None)
        self.assertEqual((status, comparison), ('FAIL', None))
        self.assertIn('before the planted files were read back', reason)
        gone = [dict(rows[0], exists=False)] + rows[1:]
        status, reason, comparison = driver.a7_decision({'planted': planted}, {'result': dict(read, foreignAfterUninstall=gone)}, None)
        self.assertEqual((status, comparison['missing']), ('FAIL', [planted['files'][0]['relative']]))
