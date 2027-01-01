import contextlib
import copy
import hashlib
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
RELEASE_VERSION = '1.2.0'
SHA = 'a' * 40
NOTES = 'Notes "quoted" `literal` $(touch escaped)\nsecond line\n\n'
ASSET = dict(id=9, size=7, state='uploaded', digest='sha256:' + hashlib.sha256(b'fixture').hexdigest())

class Release(unittest.TestCase):
    def scenario(self, change=None, existing=None, failure=False, writes=None, preflight=False, version='1.2.3'):
        TAG, asset = 'v' + version, dict(ASSET, name=f'devbox-{version}-setup.exe')
        with tempfile.TemporaryDirectory() as temporary, contextlib.chdir(temporary):
            root = Path(temporary)
            for name, text in [('Cargo.toml', '[workspace.package]\nversion="1.2.3"'), ('app/src-tauri/Cargo.toml', '[package]\nversion="1.2.3"'), ('app/package.json', '{"version":"1.2.3"}'), ('app/src-tauri/tauri.conf.json', '{"version":"1.2.3"}')]:
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text.replace('1.2.3', version))
            directory = root / 'artifact'
            directory.mkdir()
            (directory / 'Devbox-setup.exe').write_bytes(b'fixture')
            receipt = dict(source_sha=SHA, run_id='42', repository='jihoon22-lee/devbox', workflow='.github/workflows/windows.yml', channel='prod', version=version, installers={'Devbox-setup.exe': ASSET['digest'][7:]})
            release = dict(id=7, tag_name=TAG, name=TAG, body=NOTES, target_commitish=SHA, prerelease='-rc.' in version, draft=existing != 'public') if existing else None
            state = dict(release=release, assets=[copy.deepcopy(asset)] if existing else [], notes=NOTES)
            environment = dict(GITHUB_EVENT_NAME='push', GITHUB_REF='refs/tags/' + TAG, SOURCE_SHA=SHA, GITHUB_RUN_ID='42', GITHUB_REPOSITORY=receipt['repository'], GH_TOKEN='fixture-only', GH_CONFIG_DIR=str(root / 'empty-gh'))
            calls = []
            if change:
                change(state, receipt, environment, directory)
            (directory / 'receipt.json').write_text(json.dumps(receipt))
            def fake(args, **kwargs):
                self.assertNotIn('shell', kwargs)
                if args[0] == 'git':
                    if args[1:3] == ('cat-file', 'tag'):
                        if state.get('lightweight'):
                            raise subprocess.CalledProcessError(1, args)
                        return ('object ' + SHA + '\ntype commit\ntag ' + TAG + '\n\n' + state['notes']).encode()
                    if args[1] in ('fetch', 'merge-base'):
                        self.assertEqual(args[2:], ('--no-tags', 'origin', '+refs/heads/main:refs/remotes/origin/main') if args[1] == 'fetch' else ('--is-ancestor', SHA, 'refs/remotes/origin/main'))
                        if args[1] == 'merge-base' and state.get('off_main'):
                            raise subprocess.CalledProcessError(1, args)
                        return ''
                    if args[1] == 'ls-remote':
                        return 'b' * 40 + '\trefs/tags/' + TAG + '\n' + state.get('remote', SHA) + '\trefs/tags/' + TAG + '^{}'
                    self.assertEqual(args[:2], ('git', 'rev-parse'))
                    return 'b' * 40 if args[-1] == 'refs/tags/' + TAG else SHA
                self.assertEqual(args[:2], ('gh', 'api'))
                endpoint = args[2]
                method = args[args.index('--method') + 1]
                calls.append(method)
                if state.get('lookup_error') and method == 'GET':
                    raise subprocess.CalledProcessError(1, args, output='HTTP ' + str(state['lookup_error']))
                if endpoint.endswith('/releases') and method == 'GET':
                    self.assertTrue({'--paginate', '--slurp'} <= set(args))
                    return json.dumps([[], [state['release']] * (2 if state.get('duplicate') else 1) if state['release'] else []])
                if method == 'POST' and endpoint.endswith('/releases'):
                    payload = json.loads(Path(args[args.index('--input') + 1]).read_text())
                    self.assertEqual(payload['body'], NOTES)
                    self.assertTrue(payload['draft'])
                    self.assertIs(payload['prerelease'], '-rc.' in version)
                    state['release'] = dict(payload, id=7)
                elif method == 'POST':
                    self.assertEqual(Path(args[args.index('--input') + 1]).read_bytes(), b'fixture')
                    self.assertEqual(endpoint, 'https://uploads.github.com/repos/jihoon22-lee/devbox/releases/7/assets?name=' + asset['name'])
                    state['assets'] = [dict(asset, **state.get('uploaded', {}))]
                    return json.dumps(state['assets'][0])
                elif endpoint.endswith('/assets'):
                    return json.dumps([state['assets']])
                elif endpoint.endswith('/assets/9'):
                    return json.dumps(dict(state['assets'][0], **state.get('fresh', {})))
                else:
                    self.assertEqual(endpoint, 'repos/jihoon22-lee/devbox/releases/7')
                    self.assertIn(method, ['GET', 'PATCH'])
                    if method == 'PATCH':
                        self.assertEqual(json.loads(Path(args[args.index('--input') + 1]).read_text()), {'draft': False})
                        self.assertEqual(state['assets'], [asset])
                        self.assertGreaterEqual(calls.count('GET'), 4)
                        state['release']['draft'] = False
                return json.dumps(state['release'])
            with patch.dict(os.environ, environment, clear=True), patch.object(sys, 'path', [str(ROOT / 'scripts'), *sys.path]), patch.object(sys, 'argv', ['release.py'] + ([] if preflight else [str(directory)])), patch.object(subprocess, 'check_output', side_effect=fake), patch.object(subprocess, 'Popen', side_effect=AssertionError('Unmocked process')):
                if failure:
                    if isinstance(failure, str):
                        rejected = self.assertRaises(ValueError)
                    else:
                        rejected = self.assertRaises(subprocess.CalledProcessError)
                    with rejected as error:
                        runpy.run_path(str(ROOT / 'scripts/release.py'), run_name='__main__')
                    if isinstance(failure, str):
                        self.assertEqual(str(error.exception), failure)
                    else:
                        self.assertEqual(error.exception.cmd[:len(failure)], failure)
                else:
                    runpy.run_path(str(ROOT / 'scripts/release.py'), run_name='__main__')
            self.assertEqual([call for call in calls if call != 'GET'], writes or [])
            self.assertFalse((root / 'escaped').exists())
            if not failure and not preflight and state['release']:
                self.assertEqual((state['release']['draft'], state['release']['prerelease']), (False, '-rc.' in version))

    def test_release_version_matches_manifests_and_local_packages(self):
        def cargo(path):
            with (ROOT / path).open('rb') as file:
                return tomllib.load(file)

        workspace = cargo('Cargo.toml')['workspace']
        app = cargo('app/src-tauri/Cargo.toml')
        versions = {'Cargo.toml': workspace['package']['version'],
                    'app/src-tauri/Cargo.toml': app['package']['version']}
        for path in ('app/package.json', 'app/src-tauri/tauri.conf.json'):
            versions[path] = json.loads((ROOT / path).read_text(encoding='utf-8'))['version']
        for path, version in versions.items():
            with self.subTest(manifest=path):
                self.assertEqual(version, RELEASE_VERSION)

        # An accidental opt-out from version inheritance must not drop a crate from the check.
        members = [cargo(f'{path}/Cargo.toml')['package'] for path in workspace['members']]
        shared = {p['name'] for p in members}
        for member in members:
            with self.subTest(member=member['name']):
                self.assertIn(member['version'], ({'workspace': True}, RELEASE_VERSION))
        native = {app['package']['name']}
        for table in (app, *app.get('target', {}).values()):
            for section in ('dependencies', 'dev-dependencies', 'build-dependencies'):
                for name, dep in table.get(section, {}).items():
                    if isinstance(dep, dict) and 'path' in dep and dep.get('package', name) in shared:
                        native.add(dep.get('package', name))

        for path, required in [('Cargo.lock', shared), ('app/src-tauri/Cargo.lock', native)]:
            with self.subTest(lock=path):
                # Cargo omits source for local packages. Ignore registry and Git versions.
                local = [p for p in cargo(path)['package'] if 'source' not in p]
                self.assertLessEqual(required, {p['name'] for p in local})
                self.assertEqual([(p['name'], p['version']) for p in local
                                  if p['name'] in shared | native and p['version'] != RELEASE_VERSION], [])

    def test_success_and_retries(self):
        for options in [dict(writes=['POST', 'POST', 'PATCH']), dict(existing='draft', writes=['PATCH']), dict(existing='public'), dict(preflight=True)]:
            with self.subTest(options=options):
                self.scenario(version=RELEASE_VERSION, **options)
        for kind in ['PGP SIGNATURE', 'SSH SIGNATURE', 'SIGNED MESSAGE']:  # A signed tag publishes only its message.
            self.scenario(lambda s, r, e, d: s.update(notes=NOTES + f'-----BEGIN {kind}-----\nfixture\n-----END {kind}-----\n'), writes=['POST', 'POST', 'PATCH'])

    def test_release_candidate_publishes_as_prerelease(self):
        for options in [dict(writes=['POST', 'POST', 'PATCH']), dict(existing='draft', writes=['PATCH']), dict(existing='public'), dict(preflight=True)]:
            self.scenario(version='1.2.3-rc.1', **options)
            self.scenario(version='0.10.0-rc.12', **options)
        for version in ['1.2.3-rc.0', '1.2.3-rc.01', '1.2.3-rc', '1.2.3-beta.1', '1.2.3-rc.1+build', '1.2.3-RC.1', '1.2.3-rc.1.2', '1.2.3-rc.-1']:
            self.scenario(version=version, failure='Invalid release tag')  # Manifests agree, so only the tag grammar rejects.
        self.scenario(lambda s, r, e, d: e.update(GITHUB_REF='refs/tags/v1.2.3'), version='1.2.3-rc.1', failure='Tag/manifest mismatch')
        for version, existing in [('1.2.3-rc.1', 'draft'), ('1.2.3-rc.1', 'public'), ('1.2.3', 'draft'), ('1.2.3', 'public')]:  # Existing prerelease flag must match the tag.
            self.scenario(lambda s, r, e, d: s['release'].update(prerelease=not s['release']['prerelease']), existing=existing, version=version, failure='Conflicting release metadata')

    def test_event_gate(self):
        for key, value in [('GITHUB_EVENT_NAME', 'pull_request'), ('GITHUB_EVENT_NAME', 'workflow_dispatch'), ('GITHUB_REF', 'refs/heads/main')]:
            self.scenario(lambda s, r, e, d: e.update({key: value}))

    def test_preflight_rejections(self):
        for tag in ['v01.2.3', 'v1.2.3-dev', 'v1.2.3+meta', 'v1.2']:
            self.scenario(lambda s, r, e, d: e.update(GITHUB_REF='refs/tags/' + tag), failure='Invalid release tag')
        for tag in ['v1.2.4', 'v1.2.3-rc.1']:
            self.scenario(lambda s, r, e, d: e.update(GITHUB_REF='refs/tags/' + tag), failure='Tag/manifest mismatch')
        for state, reason in [
            (dict(lightweight=True), ('git', 'cat-file', 'tag')),
            (dict(remote='c' * 40), 'Remote annotated tag mismatch'),
            (dict(duplicate=True), 'Ambiguous release tag'),
            (dict(off_main=True), 'Tag commit is not on origin/main'),
        ]:
            self.scenario(lambda s, r, e, d: s.update(state), existing='draft', failure=reason)
        for notes in ['', ' \n', '-----BEGIN PGP SIGNATURE-----\nx\n']:
            self.scenario(lambda s, r, e, d: s.update(notes=notes), failure='Annotated tag message is empty')
        for status in [401, 403, 404, 429, 500]:
            self.scenario(lambda s, r, e, d: s.update(lookup_error=status), failure=('gh', 'api', 'repos/jihoon22-lee/devbox/releases'))
        self.scenario(lambda s, r, e, d: e.update(SOURCE_SHA='c' * 40), failure='Tag/source mismatch')
        for name in ['Cargo.toml', 'app/package.json', 'app/src-tauri/Cargo.toml', 'app/src-tauri/tauri.conf.json']:
            self.scenario(lambda s, r, e, d: Path(name).write_text(Path(name).read_text().replace('1.2.3', '1.2.4')), failure='Tag/manifest mismatch')

    def test_receipt_rejections(self):
        singleton = 'Expected singleton versioned prod installer'
        self.scenario(lambda s, r, e, d: r.update(version='1.2.3'), version='1.2.3-rc.1', failure=singleton)
        for key, value in [('source_sha', 'c' * 40), ('run_id', '43'), ('repository', 'other'), ('workflow', 'other.yml'), ('channel', 'accept')]:
            self.scenario(lambda s, r, e, d: r.update({key: value}), failure='Artifact provenance mismatch')
        self.scenario(lambda s, r, e, d: r.update(version='1.2.4'), failure=singleton)
        self.scenario(lambda s, r, e, d: r.update(installers={}), failure='Empty installer receipt')
        self.scenario(lambda s, r, e, d: r.update(installers={'Devbox-setup.exe': '0' * 64}), failure='Installer SHA256 mismatch')
        self.scenario(lambda s, r, e, d: (d / 'second.exe').write_bytes(b'fixture'), failure='Installer list mismatch')
        self.scenario(lambda s, r, e, d: r['installers'].update({'second.exe': ASSET['digest'][7:]}) or (d / 'second.exe').write_bytes(b'fixture'), failure=singleton)
        self.scenario(lambda s, r, e, d: (d / 'Devbox-setup.exe').unlink(), failure='Installer list mismatch')

    def test_asset_rejections(self):
        for change in [dict(digest='sha256:' + '0' * 64), dict(digest=None), dict(size=0), dict(name='other.exe')]:
            for existing in ['draft', 'public']:
                self.scenario(lambda s, r, e, d: s['assets'][0].update(change), existing=existing, failure='Conflicting or incomplete release asset')
            self.scenario(lambda s, r, e, d: s.update(uploaded=change), failure='Conflicting or incomplete release asset', writes=['POST', 'POST'])
        self.scenario(lambda s, r, e, d: s['assets'][0].update(state='starter'), existing='draft', failure='Incomplete upload left a partial starter asset; delete it from the release before retrying')
        self.scenario(lambda s, r, e, d: s['assets'][0].update(state='starter'), existing='public', failure='Incomplete upload left a partial starter asset; delete it from the release before retrying')
        self.scenario(lambda s, r, e, d: s.update(uploaded=dict(state='starter')), failure='Incomplete upload left a partial starter asset; delete it from the release before retrying', writes=['POST', 'POST'])
        self.scenario(lambda s, r, e, d: s['assets'].append(dict(ASSET)), existing='public', failure='Expected exactly one public asset')
        self.scenario(lambda s, r, e, d: s.update(fresh=dict(digest=None)), failure='Conflicting or incomplete release asset', writes=['POST', 'POST'])
        self.scenario(lambda s, r, e, d: s['assets'].clear(), existing='draft', writes=['POST', 'PATCH'])
        self.scenario(lambda s, r, e, d: s['assets'].clear(), existing='public', failure='Expected exactly one public asset')
        for change in [dict(body='foreign'), dict(prerelease=True), dict(target_commitish='c' * 40)]:
            self.scenario(lambda s, r, e, d: s['release'].update(change), existing='draft', failure='Conflicting release metadata')

    def test_workflow_gates_and_musl_failure(self):
        workflow = (ROOT / '.github/workflows/windows.yml').read_text()
        release = workflow.split('  release:\n')[1]
        # The PR-only windows-verify ancestor is skipped on a tag. Without a status
        # function GitHub adds implicit success(), which skipped the v1.0.2 publisher.
        condition = ' '.join(release.split('    if: ', 1)[1].split('    runs-on:', 1)[0].split())
        self.assertEqual(condition, """${{ !cancelled() && github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v') && needs.changes.result == 'success' && needs.linux-tests.result == 'success' && needs.linux-bin.result == 'success' && needs.windows.result == 'success' }}""")
        for required in ["needs: [changes, linux-tests, linux-bin, windows]", 'fetch-depth: 0', 'name: devbox-setup, path: installer', 'GH_TOKEN: ${{ github.token }}']:
            self.assertIn(required, release)
        self.assertNotIn('always()', release)
        self.assertEqual(workflow.count('contents: write'), 1)
        self.assertIn('fetch-depth: 0', workflow.split('  linux-bin:')[0])
        command = next(line.split('- run: ')[1] for line in workflow.splitlines() if 'cargo test --locked -p devbox-cli' in line)
        self.assertEqual(command, 'python3 scripts/verify-resources.py -- cargo test --locked -p devbox-cli -p devbox-daemon --lib --release --target x86_64-unknown-linux-musl')
        tests = workflow.split('  linux-tests:\n')[1].split('  linux-bin:\n')[0]
        self.assertIn(command, tests)
        self.assertNotIn('continue-on-error', tests)
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            fake = root / 'python3'
            fake.write_text('#!/bin/sh\nexit 42\n')
            fake.chmod(0o700)
            result = subprocess.run(['/bin/bash', '-eo', 'pipefail', '-c', command + '\ntouch built'], cwd=root, env={'PATH':str(root)}, capture_output=True)
            self.assertEqual(result.returncode, 42)
            self.assertFalse((root / 'built').exists())

    def test_linux_packaging_preserves_symbols_and_keeps_line_tables_with_the_build(self):
        workflow = (ROOT / '.github/workflows/windows.yml').read_text()
        split = 'bash scripts/package-linux.sh "$target/x86_64-unknown-linux-musl/release/devbox" out/devbox-linux'
        self.assertIn(split, workflow)
        self.assertLess(workflow.index(split), workflow.index("hashlib.sha256(Path('out/devbox-linux').read_bytes())"))
        self.assertIn('name: devbox-linux-symbols', workflow)
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            src = root / 'sample.c'
            src.write_text('#include <stdio.h>\nint main(void) { puts("ready"); return 0; }\n')
            subprocess.run(['cc', '-g', src, '-o', 'raw'], cwd=root, check=True)
            original = (root / 'raw').read_bytes()
            subprocess.run(['bash', ROOT / 'scripts/package-linux.sh', 'raw', 'shipped'],
                           cwd=root, env=dict(os.environ, RUNNER_TEMP=folder), check=True)
            self.assertEqual(subprocess.check_output([root / 'shipped']), b'ready\n')
            self.assertEqual((root / 'raw').read_bytes(), original)
            self.assertLess((root / 'shipped').stat().st_size, len(original))
            sections = subprocess.check_output(['readelf', '-SW', 'shipped'], cwd=root)
            self.assertNotIn(b'.debug_line ', sections)
            self.assertIn(b'.gnu_debuglink', sections)
            addr = next(row.split()[0] for row in subprocess.check_output(['nm', 'shipped'], cwd=root).splitlines()
                        if row.endswith(b' T main'))
            line = subprocess.check_output(['addr2line', '-e', 'devbox-linux.debug', addr], cwd=root)
            self.assertIn(b'sample.c:2', line)
