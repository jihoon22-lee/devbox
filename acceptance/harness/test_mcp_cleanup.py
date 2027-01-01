"""Reproduce the driver's WSL cleanup against temporary files and fake unit/RPC operations."""
from contextlib import ExitStack
import hashlib
import json
import shutil
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import fixture
from common import update_manifest
from test_mcp_app_probe import AGENT, PROJECT, ProbeFixture
from test_s7_support import wsl_owned as owned


class Cleanup(ProbeFixture):
    def setUp(self):
        super().setUp()
        self.vault = Path(self.load()['vaultPath'])
        self.scope = 'devbox-accept-agent-' + AGENT + '-1.scope'
        stack = ExitStack()
        self.addCleanup(stack.close)
        # The only mimicked runtime path is a private temporary socket folder.
        self.socket_folder = fixture.AGENT_SOCKETS
        self.config = Path(self.load()['configPath']).parent
        self.runtime = self.config / 'accept'
        update_manifest(self.manifest, lambda m:m.update(
            absentBefore=[str(self.config),str(self.socket_folder)], agentIds=[AGENT], chatGeneration=1,
            projectIds=[PROJECT], projectIdByName={'P-TOOLS':PROJECT}))
        stack.enter_context(patch.object(owned, 'accept_paths', return_value=[self.config,self.socket_folder]))
        stack.enter_context(patch.object(owned, 'parent_candidates', return_value=[]))
        stack.enter_context(patch.object(owned, 'accept_runtime_units', side_effect=[[self.scope], []]))
        stack.enter_context(patch.object(owned, 'unit_state', side_effect=lambda unit: {
            'LoadState':'loaded' if unit == self.scope else 'not-found', 'ActiveState':'inactive'}))
        stack.enter_context(patch.object(owned.subprocess, 'run', return_value=SimpleNamespace(returncode=0,stdout='',stderr='')))
        stack.enter_context(patch.object(Path, 'is_socket', return_value=True))
        self.stops = stack.enter_context(patch.object(owned, 'run_checked'))
        self.mcp = stack.enter_context(patch.object(owned, 'stop_mcp', return_value=[]))
        self.product = stack.enter_context(patch.object(owned, 'end_product_objects', return_value=[]))
        self.git = stack.enter_context(patch.object(owned, 'owned_worktrees', return_value=[]))
        self.remove = stack.enter_context(patch.object(owned, 'remove_absent_parents', return_value=[]))
        self.sent.write_bytes(b'I')
        self.marker.write_bytes(b'17')

    def cleanup(self):
        result = owned.cleanup(self.manifest, self.load())
        self.mcp.assert_called_once()
        self.git.assert_not_called()
        self.assertTrue(any(call.args[0][-2:] == ['stop', self.scope] for call in self.stops.call_args_list))
        self.assertFalse(self.socket_folder.exists())
        return result

    def retained(self, early=True):
        result = self.cleanup()
        if early:
            self.product.assert_not_called()
        self.assertEqual(result['status'], 'FAIL')
        self.assertEqual(result['fixtureRoot'], 'retained')
        self.assertEqual(result['retainedResources'], [str(self.root)])
        self.assertTrue((self.root / fixture.MARKER).is_file())
        report = json.loads((self.evidence / 'fixture-cleanup.json').read_text())
        self.assertEqual(report['retainedResources'], [str(self.root)])
        self.assertEqual(report['status'], 'FAIL')
        self.assertNotIn('foreign-sentinel', json.dumps(report))

    def stage_runtime(self, *names):
        self.runtime.mkdir()
        for name in names:
            (self.runtime / name).write_text('foreign-sentinel')
        proof = self.evidence / 'instance-proof-candidate.json'
        data = json.loads(proof.read_text())
        entries = {}
        for path in (self.runtime, *self.runtime.iterdir()):
            st = path.lstat()
            entries[path.name] = [st.st_dev, st.st_ino, st.st_ctime_ns]
        data['staged'] = {'vaultPath': str(self.vault), 'mcpRuntimeIdentity': entries}
        proof.write_text(json.dumps(data))

    def seal(self):
        return owned.seal(self.manifest, self.load())

    def retained_profile(self):
        result = self.cleanup()
        self.assertEqual(result['status'], 'FAIL')
        self.assertEqual(set(result['retainedResources']), {str(self.root), str(self.config)})
        self.assertTrue((self.config / 'config.toml').is_file())
        self.assertTrue(self.tool.exists())
        self.assertNotIn('foreign-sentinel', (self.evidence / 'fixture-cleanup.json').read_text())

    def test_verified_files_alone_are_removed_without_git_or_recursive_walk(self):
        self.stage_runtime('env', 'tmux.conf')
        def guard(opener):
            def guarded(path, *args, **kwargs):
                if isinstance(path, (str, Path)):
                    self.assertNotIn(Path(path).name, ('env', 'tmux.conf'))
                return opener(path, *args, **kwargs)
            return guarded
        with ExitStack() as stack:
            stack.enter_context(patch.object(owned.shutil, 'rmtree', side_effect=AssertionError('unexpected recursion')))
            stack.enter_context(patch.object(owned.os, 'open', guard(owned.os.open)))
            stack.enter_context(patch.object(Path, 'open', guard(Path.open)))
            self.seal()
            for name in ('accept', 'env', 'tmux.conf'):
                path = self.runtime if name == 'accept' else self.runtime / name
                st = path.lstat()
                self.assertEqual(self.load()['mcpRuntimeIdentity'][name], [st.st_dev, st.st_ino, st.st_ctime_ns])
            self.assertNotIn('foreign-sentinel', self.manifest.read_text())
            self.assertEqual(self.cleanup()['status'],'PASS')
        self.assertFalse(self.root.exists())
        self.assertFalse(self.config.exists())

    def test_setup_files_seen_for_the_first_time_during_cleanup_are_retained(self):
        self.stage_runtime('env', 'tmux.conf')
        self.retained_profile()
        self.assertTrue((self.runtime / 'env').is_file())

    def test_missing_setup_identity_is_not_a_new_seal(self):
        self.stage_runtime('env')
        self.seal()
        update_manifest(self.manifest, lambda m:m.pop('mcpRuntimeIdentity', None))
        with self.assertRaises(ValueError):
            self.seal()
        self.retained_profile()

    def test_clearing_an_existing_seal_cannot_restore_staging_authority(self):
        self.stage_runtime('env')
        self.seal()
        update_manifest(self.manifest, lambda m:m.update(mcpRuntimeIdentity=None))
        with self.assertRaises(ValueError):
            self.seal()
        self.retained_profile()

    def test_seal_before_setup_cannot_adopt_a_later_runtime(self):
        (self.evidence / 'instance-proof-candidate.json').unlink()
        self.seal()
        self.runtime.mkdir()
        (self.runtime / 'tmux.conf').write_text('foreign-sentinel')
        with self.assertRaises(ValueError):
            self.seal()
        self.retained_profile()

    def test_a_late_file_with_an_expected_name_is_not_owned(self):
        self.stage_runtime('env')
        self.seal()
        (self.runtime / 'tmux.conf').write_text('foreign-sentinel')
        self.retained_profile()
        self.assertEqual({p.name for p in self.runtime.iterdir()}, {'tmux.conf', 'env'})

    def test_matching_contents_cannot_replace_the_sealed_env_on_a_second_seal(self):
        self.stage_runtime('env', 'tmux.conf')
        stale = self.load()
        self.seal()
        before = self.load()
        self.seal()
        other = self.root.parent / 'replacement'
        other.write_text('foreign-sentinel')
        other.replace(self.runtime / 'env')
        with self.assertRaises(ValueError):
            self.seal()
        with self.assertRaises(ValueError):
            owned.seal(self.manifest, stale)
        with self.assertRaises(ValueError):
            owned.reseal(self.manifest, self.load())
        self.assertEqual(self.load(), before)
        self.retained_profile()
        self.assertTrue((self.runtime / 'env').is_file())

    def test_runtime_directory_replaced_even_when_empty_is_retained(self):
        self.stage_runtime()
        self.seal()
        self.runtime.rename(self.root.parent / 'previous-runtime')
        self.runtime.mkdir()
        self.retained_profile()
        self.assertTrue(self.runtime.is_dir())

    def test_unregistered_runtime_is_not_sealed_on_setup_failure(self):
        self.stage_runtime('env')
        (self.evidence / 'instance-proof-candidate.json').unlink()
        with self.assertRaises(ValueError):
            self.seal()
        self.retained_profile()

    def test_replaced_runtime_between_instance_proof_and_first_seal_is_not_owned(self):
        self.stage_runtime('env', 'tmux.conf')
        other = self.root.parent / 'replacement'
        other.write_text('foreign-sentinel')
        other.replace(self.runtime / 'env')
        with self.assertRaises(ValueError):
            self.seal()
        self.assertIsNone(self.load()['mcpRuntimeIdentity'])
        self.retained_profile()

    def test_missing_runtime_after_the_instance_proof_does_not_seal_an_empty_set(self):
        self.stage_runtime('env')
        self.runtime.rename(self.root.parent / 'elsewhere')
        with self.assertRaises(ValueError):
            self.seal()
        self.assertIsNone(self.load()['mcpRuntimeIdentity'])

    def test_another_fixture_cannot_supply_the_setup_proof(self):
        self.stage_runtime('env')
        proof = self.evidence / 'instance-proof-candidate.json'
        data = json.loads(proof.read_text())
        data['staged']['vaultPath'] += '-other'
        proof.write_text(json.dumps(data))
        with self.assertRaises(ValueError):
            self.seal()
        self.retained_profile()

    def interrupt_setup(self):
        """The first template in setup::render_units, before the daemon can answer."""
        self.sent.unlink()
        self.marker.unlink()
        self.stage_runtime('env', 'tmux.conf')
        (self.evidence / 'instance-proof-candidate.json').unlink()
        unit = 'devbox-accept@accept.socket'
        template = fixture.UNIT / 'devbox-accept@.socket'
        paths = [self.config, self.socket_folder, template]
        names = list(map(str, paths))
        update_manifest(self.manifest, lambda m:m.update(
            agentIds=[], chatGeneration=None, projectIdByName={}, projectIds=[],
            absentBefore=names, wslPreflight=dict(absentPaths=names, runtimeUnits=[])))
        template.write_bytes(owned.SETUP_MARKER +
                             b'[Unit]\nDescription=devbox daemon socket (%i)\n\n[Socket]\n'
                             b'ListenStream=%t/devbox-%i.sock\nSocketMode=0600\n\n[Install]\nWantedBy=sockets.target\n')
        template.chmod(0o600)
        stack = ExitStack()
        self.addCleanup(stack.close)
        stack.enter_context(patch.object(owned, 'UNIT', fixture.UNIT))
        stack.enter_context(patch.object(owned, 'accept_paths', return_value=paths))
        stack.enter_context(patch.object(owned, 'accept_runtime_units', return_value=[]))
        stack.enter_context(patch.object(owned, 'unit_state', side_effect=lambda name: {
            'LoadState': 'loaded' if name == unit else 'not-found', 'ActiveState': 'inactive',
            'FragmentPath': str(template)}))
        return unit, template

    def test_interrupted_setup_stops_only_its_exact_unit_and_keeps_unconfirmed_env(self):
        unit, template = self.interrupt_setup()
        (self.runtime / '.setup-pending').write_bytes(owned.SETUP_MARKER)
        expected = hashlib.sha256(template.read_bytes()).hexdigest()
        with self.assertRaises(ValueError):
            self.seal()
        m = self.load()
        self.assertIsNone(m['mcpRuntimeIdentity'])
        self.assertEqual([row['sha256'] for row in m['sealedPaths'] if row['path'] == str(template)], [expected])
        result = owned.cleanup(self.manifest, m)
        self.assertEqual(result['status'], 'FAIL')
        self.assertEqual(set(result['retainedResources']), {str(self.config), str(self.root)})
        self.assertTrue(any(call.args[0][-2:] == ['stop', unit] for call in self.stops.call_args_list))
        self.assertFalse(template.exists())
        self.assertTrue((self.runtime / 'env').is_file())
        self.assertTrue((self.runtime / '.setup-pending').is_file())

    def test_interrupted_setup_cannot_adopt_a_different_unit_with_the_setup_marker(self):
        _, template = self.interrupt_setup()
        template.write_bytes(owned.SETUP_MARKER + b'foreign-sentinel')
        with self.assertRaises(ValueError):
            self.seal()
        self.assertNotIn(str(template), [row['path'] for row in self.load()['sealedPaths']])
        with self.assertRaisesRegex(ValueError, 'Unit file ownership changed'):
            owned.cleanup(self.manifest, self.load())
        self.stops.assert_not_called()
        self.assertTrue(template.exists())

    def test_interrupted_setup_needs_the_preinstall_absence_record_for_the_template(self):
        _, template = self.interrupt_setup()
        update_manifest(self.manifest, lambda m:m['wslPreflight']['absentPaths'].remove(str(template)))
        with self.assertRaises(ValueError):
            self.seal()
        self.assertNotIn(str(template), [row['path'] for row in self.load()['sealedPaths']])

    def test_interrupted_setup_never_seals_from_a_stale_manifest(self):
        _, template = self.interrupt_setup()
        stale = self.load()
        update_manifest(self.manifest, lambda m:m.update(phaseVersion='changed'))
        before = self.load()
        with self.assertRaises(ValueError):
            owned.seal(self.manifest, stale)
        self.assertEqual(self.load(), before)
        self.assertNotIn(str(template), [row['path'] for row in self.load()['sealedPaths']])

    def test_an_identical_replacement_is_not_adopted_by_another_emergency_seal(self):
        _, template = self.interrupt_setup()
        with self.assertRaises(ValueError):
            self.seal()
        before = self.load()
        replacement = self.root.parent / 'replacement'
        replacement.write_bytes(template.read_bytes())
        replacement.chmod(0o600)
        replacement.replace(template)
        with self.assertRaises(ValueError):
            self.seal()
        self.assertEqual(self.load(), before)
        with self.assertRaisesRegex(ValueError, 'Unit file ownership changed'):
            owned.cleanup(self.manifest, self.load())
        self.stops.assert_not_called()
        self.assertTrue(template.exists())

    def test_runtime_is_checked_again_after_stopping_the_host(self):
        self.stage_runtime('env', 'tmux.conf')
        self.seal()
        def replace(_):
            other = self.root.parent / 'replacement'
            other.write_text('foreign-sentinel')
            other.replace(self.runtime / 'tmux.conf')
            return []
        self.mcp.side_effect = replace
        self.retained_profile()
        self.assertTrue((self.runtime / 'env').is_file())
        self.assertTrue((self.runtime / 'tmux.conf').is_file())

    def test_losing_the_seal_during_cleanup_keeps_the_runtime(self):
        self.stage_runtime('env', 'tmux.conf')
        self.seal()
        def lose_seal(_):
            update_manifest(self.manifest, lambda m:m.pop('mcpRuntimeIdentity'))
            return []
        self.mcp.side_effect = lose_seal
        self.retained_profile()
        self.assertEqual({p.name for p in self.runtime.iterdir()}, {'tmux.conf', 'env'})

    def test_changed_external_profile_is_preserved_with_the_inputs(self):
        path = self.config / 'config.toml'
        path.write_text('foreign-sentinel')
        result = self.cleanup()
        self.assertEqual(result['status'], 'FAIL')
        self.assertEqual(set(result['retainedResources']), {str(self.root), str(self.config)})
        self.assertTrue(self.tool.exists())
        self.assertEqual(path.read_text(), 'foreign-sentinel')

    def test_extra_config_file_prevents_removal_of_its_tree(self):
        extra = self.config / 'foreign-sentinel'
        extra.write_text('keep')
        result = self.cleanup()
        self.assertEqual(result['status'], 'FAIL')
        self.assertIn(str(self.config), result['retainedResources'])
        self.assertEqual(extra.read_text(), 'keep')

    def test_unissued_probe_can_clean_its_known_inputs(self):
        self.sent.unlink()
        self.marker.unlink()
        update_manifest(self.manifest, lambda m:m.update(agentIds=[], chatGeneration=None))
        with patch.object(owned, 'accept_runtime_units', return_value=[]):
            result = owned.cleanup(self.manifest,self.load())
        self.assertEqual(result['status'],'PASS')
        self.assertFalse(self.root.exists())
        self.git.assert_not_called()

    def test_an_unrecognized_project_cannot_trigger_a_worktree_lookup(self):
        extra = self.tool.parent / '.git'
        extra.write_text('foreign-sentinel')
        self.retained()
        self.assertEqual(extra.read_text(), 'foreign-sentinel')

    def test_added_vault_note_is_preserved(self):
        extra = self.vault / 'foreign-sentinel.md'
        extra.write_text('keep')
        self.retained()
        self.assertEqual(extra.read_text(), 'keep')

    def test_copied_root_with_same_marker_is_not_owned(self):
        elsewhere = self.root.parent / 'elsewhere'
        self.root.rename(elsewhere)
        shutil.copytree(elsewhere, self.root)
        self.retained()
        self.assertTrue(self.tool.exists())

    def test_replaced_real_project_with_identical_script_is_preserved(self):
        elsewhere = self.root.parent / 'elsewhere'
        self.tool.parent.rename(elsewhere)
        self.tool.parent.mkdir(mode=0o700)
        self.tool.write_bytes((elsewhere / self.tool.name).read_bytes())
        self.tool.chmod(0o600)
        self.marker.write_bytes(b'17')
        self.retained()
        self.assertTrue(self.tool.exists())

    def test_project_link_is_not_followed(self):
        elsewhere = self.root.parent / 'elsewhere'
        self.tool.parent.rename(elsewhere)
        self.tool.parent.symlink_to(elsewhere)
        self.retained()
        self.assertTrue(self.tool.parent.is_symlink())
        self.assertTrue((elsewhere / self.tool.name).exists())

    def test_script_mutation_is_preserved(self):
        self.tool.write_text('foreign-sentinel')
        self.retained()
        self.assertEqual(self.tool.read_text(),'foreign-sentinel')

    def test_tampered_synthetic_profile_is_preserved(self):
        path = self.root / 'words.py'
        path.write_text('foreign-sentinel')
        self.retained()
        self.assertEqual(path.read_text(),'foreign-sentinel')

    def test_output_link_cannot_serve_as_a_receipt(self):
        target = self.root.parent / 'elsewhere'
        target.write_bytes(b'17')
        self.marker.unlink()
        self.marker.symlink_to(target)
        self.retained()
        self.assertTrue(self.marker.is_symlink())
        self.assertEqual(target.read_bytes(),b'17')

    def test_unknown_instruction_count_is_preserved(self):
        self.sent.write_bytes(b'II')
        self.retained()
        self.assertEqual(self.sent.read_bytes(),b'II')

    def test_malformed_profile_pin_does_not_stop_owned_scope_cleanup(self):
        update_manifest(self.manifest, lambda m:m.update(configText=None))
        result = self.cleanup()
        self.assertEqual(result['status'], 'FAIL')
        self.assertEqual(set(result['retainedResources']), {str(self.root), str(self.config)})
        self.assertTrue(self.tool.exists())

    def test_boolean_generation_cannot_bind_a_scope(self):
        update_manifest(self.manifest, lambda m:m.update(chatGeneration=True))
        with self.assertRaisesRegex(ValueError, 'Unrecorded accept jobs'):
            owned.cleanup(self.manifest, self.load())
        self.stops.assert_not_called()

    def test_only_the_recorded_first_generation_scope_is_owned(self):
        for suffix in ('-2.scope', '.scope'):
            unknown = 'devbox-accept-agent-' + AGENT + suffix
            with self.subTest(unit=unknown), patch.object(owned, 'accept_runtime_units',
                                                       side_effect=[[self.scope, unknown], []]):
                with self.assertRaisesRegex(ValueError, 'Unrecorded accept jobs'):
                    owned.cleanup(self.manifest, self.load())
                self.stops.assert_not_called()

    def test_missing_script_pin_still_allows_independently_owned_socket_cleanup(self):
        update_manifest(self.manifest, lambda m:m.pop('mcpWindowFile'))
        self.retained()

    def test_missing_directory_identity_cannot_authorize_removal(self):
        update_manifest(self.manifest, lambda m:m.pop('mcpInputIdentity'))
        self.retained()

    def test_recheck_catches_a_file_added_after_the_units_stopped(self):
        extra = self.root / 'foreign-sentinel'
        self.remove.side_effect = lambda m: extra.write_bytes(b'keep') and []
        self.retained(early=False)
        self.assertEqual(extra.read_bytes(),b'keep')
        self.assertTrue(self.tool.exists())

    def test_first_failure_is_not_forgotten_if_the_added_file_goes_away(self):
        extra = self.root / 'foreign-sentinel'
        extra.touch()
        self.remove.side_effect = lambda m: extra.unlink() or []
        self.retained()
        self.assertTrue(self.tool.exists())

    def test_replaced_receipt_is_refused_even_if_the_value_matches(self):
        def replace(_):
            other = self.root.parent / 'elsewhere'
            other.write_bytes(b'I')
            other.replace(self.sent)
            return []
        self.remove.side_effect = replace
        self.retained(early=False)
        self.assertTrue(self.sent.exists())
