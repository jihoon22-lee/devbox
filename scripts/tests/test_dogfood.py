import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location('dogfood', ROOT / 'scripts/dogfood.py')
DOGFOOD = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(DOGFOOD)
SHA = 'a' * 40

class Dogfood(unittest.TestCase):
    def test_installer_policy_matches_the_updater_and_skips_oversized_reads(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            installer = directory / 'Devbox-setup.exe'
            receipt = dict(source_sha=SHA, run_id='42', repository=DOGFOOD.REPO,
                           workflow='.github/workflows/windows.yml', version='1.0.0-dev', channel='prod',
                           installers={installer.name: hashlib.sha256(b'').hexdigest()})
            (directory / 'receipt.json').write_text(json.dumps(receipt))
            for size in (0, 256 * 1024 * 1024 + 1):
                with installer.open('wb') as file:
                    file.truncate(size)
                with self.subTest(size=size), patch.object(hashlib, 'file_digest', side_effect=AssertionError('read installer')):
                    with self.assertRaisesRegex(ValueError, 'Installer size'):
                        DOGFOOD.verify(directory, SHA, 42)

    def test_bundler_uses_fast_decompression_without_changing_install_mode(self):
        config = json.loads((ROOT / 'app/src-tauri/tauri.conf.json').read_text())
        nsis = config['bundle']['windows']['nsis']
        self.assertEqual(nsis.get('compression'), 'zlib')
        self.assertEqual(nsis['installMode'], 'currentUser')
        self.assertEqual(nsis['installerHooks'], './nsis/hooks.nsh')

    def test_provenance_channel_and_download_isolation(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            existing = directory / 'devbox-dogfood'
            existing.mkdir()
            (existing / 'keep').write_text('user')
            receipt = dict(source_sha=SHA, run_id='42', repository=DOGFOOD.REPO, workflow='.github/workflows/windows.yml', version='1.0.0-dev', channel='prod', installers={'Devbox-setup.exe': hashlib.sha256(b'fixture').hexdigest()})
            detail = dict(id=42, head_sha=SHA, head_branch='fixture', path=receipt['workflow'], head_repository={'full_name': DOGFOOD.REPO}, repository={'full_name': DOGFOOD.REPO}, event='workflow_dispatch', status='completed', conclusion='success', html_url='fixture-run')
            calls, override = [], {}
            def command(*args):
                calls.append(args)
                if args[0] == 'wslpath' or args[0] == '/bin/true':
                    return str(directory)
                if args[:2] == ('gh', 'api'):
                    if '/git/ref/' in args[2]:
                        return json.dumps({'object': {'sha': override.get('remote_sha', SHA)}})
                    if args[2].endswith('/actions/runs'):
                        self.assertTrue({'--paginate', '--slurp', 'head_sha=' + SHA, 'branch=fixture'} <= set(args))
                        return json.dumps([{'workflow_runs': [dict(detail, id=1, event='pull_request'), dict(detail, path='other.yml'), dict(detail, id=2, conclusion='failure'), dict(detail, id=3, conclusion='cancelled'), dict(detail, id=1, event='push' if receipt['channel'] == 'accept' else 'schedule')]}, {'workflow_runs': [detail]}])
                    self.assertEqual(args[2], f'repos/{DOGFOOD.REPO}/actions/runs/42')
                    return json.dumps(dict(detail, **override.get('detail', {})))
                if args[:3] == ('gh', 'run', 'watch'):
                    if override.get('watch'):
                        raise subprocess.CalledProcessError(1, args)
                    return ''
                self.assertEqual(args[:3], ('gh', 'run', 'download'))
                self.assertEqual(args[args.index('-n') + 1], 'devbox-setup' + ('-accept' if receipt['channel'] == 'accept' else ''))
                if override.get('download_error'):
                    raise subprocess.CalledProcessError(1, args)
                destination = Path(args[args.index('-D') + 1])
                (destination / 'Devbox-setup.exe').write_bytes(override.get('bytes', b'fixture'))
                (destination / 'receipt.json').write_text(json.dumps(dict(receipt, **override.get('receipt', {}))))
            with patch.object(DOGFOOD, 'command', side_effect=command), patch.object(DOGFOOD, 'resolve_powershell', return_value='/bin/true'):
                for arguments in [['--channel', 'dev'], ['--channel', 'other'], ['fixture', 'extra']]:
                    with patch.object(DOGFOOD.sys, 'argv', ['dogfood.py', *arguments]), self.assertRaises(SystemExit):
                        DOGFOOD.main()
                for channel in ['prod', 'accept']:
                    receipt['channel'] = channel
                    with patch.object(DOGFOOD.sys, 'argv', ['dogfood.py', 'fixture'] + (['--channel', channel] if channel == 'accept' else [])):
                        DOGFOOD.main()
                        for override in [dict(remote_sha='invalid'), dict(watch=True), dict(detail={'event': 'pull_request'}), dict(detail={'event': 'push' if channel == 'accept' else 'schedule'})] + [dict(detail={key: value}) for key, value in [('head_sha', 'b' * 40), ('head_branch', 'other'), ('path', 'other.yml'), ('head_repository', {'full_name': 'other'}), ('repository', {'full_name': 'other'}), ('event', 'schedule'), ('status', 'queued'), ('conclusion', 'failure')]]:
                            calls.clear()
                            with self.assertRaises((ValueError, subprocess.CalledProcessError)):
                                DOGFOOD.main()
                            self.assertFalse(any(call[:3] == ('gh', 'run', 'download') or call[0] == '/bin/true' for call in calls))
                        for override in [dict(download_error=True), dict(bytes=b'tampered')] + [dict(receipt={key: value}) for key, value in [('channel', 'accept' if channel == 'prod' else 'prod'), ('source_sha', 'b' * 40), ('run_id', '43'), ('repository', 'other'), ('workflow', 'other.yml')]]:
                            with self.assertRaises((ValueError, subprocess.CalledProcessError)):
                                DOGFOOD.main()
                        override = {}
            self.assertEqual(len(list(directory.glob('devbox-dogfood-a*'))), 2)
            self.assertEqual((existing / 'keep').read_text(), 'user')

    def test_resolve_powershell_prefers_absolute_system_path(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            sys_ps = root / 'system-powershell.exe'
            sys_ps.write_text('#!/bin/sh\n')
            sys_ps.chmod(0o700)
            with patch.object(DOGFOOD.shutil, 'which', return_value='/usr/bin/fake-ps'):
                self.assertEqual(DOGFOOD.resolve_powershell(str(sys_ps)), str(sys_ps))
                self.assertEqual(DOGFOOD.resolve_powershell(str(root / 'missing.exe')), '/usr/bin/fake-ps')

    def test_failed_runs_trigger_dispatch_and_in_progress_run_is_watched(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            receipt = dict(source_sha=SHA, run_id='99', repository=DOGFOOD.REPO, workflow='.github/workflows/windows.yml', version='1.0.0-dev', channel='prod', installers={'Devbox-setup.exe': hashlib.sha256(b'fixture').hexdigest()})
            detail = dict(id=99, head_sha=SHA, head_branch='fixture', path=receipt['workflow'], head_repository={'full_name': DOGFOOD.REPO}, repository={'full_name': DOGFOOD.REPO}, event='workflow_dispatch', status='completed', conclusion='success', html_url='fixture-run')
            dispatched = []
            def command(*args):
                if args[0] == 'wslpath' or args[0] == '/bin/true':
                    return str(directory)
                if args[:3] == ('gh', 'workflow', 'run'):
                    dispatched.append(args)
                    return ''
                if args[:2] == ('gh', 'api'):
                    if '/git/ref/' in args[2]:
                        return json.dumps({'object': {'sha': SHA}})
                    if '/contents/' in args[2]:
                        return json.dumps({'name': 'windows.yml'})
                    if args[2].endswith('/actions/runs'):
                        if not dispatched:
                            return json.dumps([{'workflow_runs': [dict(detail, id=5, conclusion='failure')]}])
                        return json.dumps([{'workflow_runs': [dict(detail, id=99, status='in_progress', conclusion=None)]}])
                    return json.dumps(detail)
                if args[:3] == ('gh', 'run', 'watch'):
                    self.assertEqual(args[3], '99')
                    return ''
                destination = Path(args[args.index('-D') + 1])
                (destination / 'Devbox-setup.exe').write_bytes(b'fixture')
                (destination / 'receipt.json').write_text(json.dumps(receipt))
            with patch.object(DOGFOOD, 'command', side_effect=command), patch.object(DOGFOOD, 'resolve_powershell', return_value='/bin/true'), patch.object(DOGFOOD.time, 'sleep'), patch.object(DOGFOOD.sys, 'argv', ['dogfood.py', 'fixture']):
                DOGFOOD.main()
            self.assertEqual(len(dispatched), 1)
            self.assertEqual(len(list(directory.glob('devbox-dogfood-a*'))), 1)
