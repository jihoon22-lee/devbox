import driver_support
from pathlib import Path
from unittest.mock import patch
import driver
import evidence
import json
import shutil
import tempfile
import unittest
import validate
from test_s7_support import BASE, B_SHA, C_SHA, LOCAL, answers, make_artifacts


class V101Artifacts(unittest.TestCase):
    """D1: the artifact folder and the branch of each side are run arguments, checked strictly and bound by the approval."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.s7 = self.tmp / 's7'
        for name, sha, run in (('cand-art', C_SHA, 7), ('base-art', B_SHA, 5)):
            make_artifacts(self.s7 / name / 'artifacts', sha, run, '1.0.1')
        self.binding = self.tmp / 'source-binding.json'
        self.binding.write_text(json.dumps({'schema': 2, 'candidate': {'sha': C_SHA, 'version': '1.0.1', 'files': {}},
                                            'baseline': {'sha': B_SHA, 'version': '1.0.1', 'files': {}}}))
        self.answers = self.tmp / 'answers.json'
        self.answers.write_text(json.dumps(answers()))
        self.review = self.tmp / 'review-approval.json'

    def argv(self, flow='update', **changes):
        values = {'--flow': flow, '--candidate-sha': C_SHA, '--candidate-run': '7', '--candidate-artifacts': 'cand-art', '--baseline-sha': B_SHA,
                  '--baseline-run': '5', '--baseline-artifacts': 'base-art', '--baseline-branch': 'main', '--windows-local': LOCAL,
                  '--distro': 'Ubuntu', '--answers': str(self.answers), '--review': str(self.review)}
        values.update(changes)
        return [word for key, value in values.items() if value is not None for word in (key, value)]

    def gates(self, argv):
        with patch.object(driver_support, 'BINDING_FILE', self.binding):
            return driver.gates(driver.parse(argv), root=self.s7)

    def approve(self, argv):
        """Write the approval a reviewer would write for argv: the values computed as README section 2.3 prints them."""
        args = driver.parse(argv)
        sides = driver.sides_of(args)
        for row in sides.values():
            row['artifactSha256'] = evidence.artifact_digest(evidence.artifact_dir(self.s7, row['artifacts']))
        binding = evidence.approval_binding(self.binding.read_bytes(), args.flow, args.cases, self.answers.read_bytes(), sides['candidate'],
                                            sides.get('baseline'), LOCAL, update_shape=args.update_shape, distro=args.distro)
        self.review.write_text(json.dumps({'status': 'APPROVE', 'helperSha256': evidence.helper_hashes(BASE), 'binding': binding}))
        return binding

    def test_binding_pins_the_distro(self):
        binding = self.approve(self.argv())
        self.assertEqual(binding['distro'], 'Ubuntu')
        self.gates(self.argv())
        with self.assertRaisesRegex(ValueError, '^binding:'):
            self.gates(self.argv(**{'--distro': 'Ubuntu-24.04'}))
        wsl = self.argv('wsl-upgrade', **{'--baseline-branch': None})  # a WSL-only flow starts no Windows program: the distro is dropped and bound as null
        self.assertIsNone(self.approve(wsl)['distro'])
        side = binding['candidate']
        for flow, shape, distro in (('fresh', None, None), ('wsl-fresh', None, 'Ubuntu'), ('update', 'same-version', None)):
            with self.assertRaises(ValueError, msg=(flow, distro)):
                evidence.approval_binding(b'{}', flow, [], b'{}', side, None, LOCAL, update_shape=shape, distro=distro)

    def test_no_helper_names_an_artifact_folder(self):
        self.assertFalse(hasattr(evidence, 'ARTIFACT_DIRS'))
        for name, text in validate.helpers().items():
            self.assertNotIn('windows-run-', text, name)

    def test_folder_name_is_one_plain_component(self):
        for bad in ('', '.', '..', 'a/b', 'a\\b', '/abs', 'runs', 'harness', '-x', 'x.', 'a b', 'a..b', 'x' * 129, None, 7):
            with self.assertRaises(ValueError, msg=repr(bad)):
                evidence.artifact_dir_name(bad)
        self.assertEqual(evidence.artifact_dir_name('windows-run-1.0.1-0a1b2c3d'), 'windows-run-1.0.1-0a1b2c3d')

    def test_folder_must_be_a_real_directory_under_the_root(self):
        self.assertEqual(evidence.artifact_dir(self.s7, 'cand-art'), self.s7 / 'cand-art' / 'artifacts')
        with self.assertRaises(ValueError):
            evidence.artifact_dir(self.s7, 'absent')
        (self.s7 / 'link').symlink_to(self.s7 / 'cand-art')
        with self.assertRaises(ValueError):
            evidence.artifact_dir(self.s7, 'link')
        (self.s7 / 'bare').mkdir()
        with self.assertRaises(ValueError):
            evidence.artifact_dir(self.s7, 'bare')  # no artifacts/ inside
        (self.s7 / 'inner').mkdir()
        (self.s7 / 'inner' / 'artifacts').symlink_to(self.s7 / 'cand-art' / 'artifacts')
        with self.assertRaises(ValueError):
            evidence.artifact_dir(self.s7, 'inner')
        (self.s7 / 'file').write_text('x')
        with self.assertRaises(ValueError):
            evidence.artifact_dir(self.s7, 'file')

    def test_arguments(self):
        args = driver.parse(self.argv())
        self.assertEqual((args.candidate_artifacts, args.baseline_artifacts, args.candidate_branch, args.baseline_branch, args.update_shape),
                         ('cand-art', 'base-art', 'main', 'main', 'same-version'))
        self.assertEqual(driver.sides_of(args)['baseline'], {'sha': B_SHA, 'runId': 5, 'branch': 'main', 'artifacts': 'base-art'})
        upgrade = driver.parse(self.argv('upgrade', **{'--baseline-branch': None}))
        self.assertEqual(upgrade.baseline_branch, evidence.BRANCHES['baseline'])  # the upgrade flows keep their rc.1 default
        bad = [self.argv(**{'--candidate-artifacts': None}), self.argv(**{'--baseline-artifacts': None}),
               self.argv(**{'--baseline-branch': None}),  # the update flow's baseline branch is never guessed
               self.argv(**{'--candidate-artifacts': '../x'}), self.argv(**{'--baseline-artifacts': 'cand-art'}),
               self.argv(**{'--candidate-artifacts': 'runs'}), self.argv(**{'--candidate-branch': 'a b'}), self.argv(**{'--baseline-branch': '../x'}),
               self.argv('fresh', **{'--baseline-sha': None, '--baseline-run': None, '--baseline-branch': None}),  # a baseline folder without a baseline
               self.argv('fresh', **{'--baseline-sha': None, '--baseline-run': None, '--baseline-artifacts': None}),  # a baseline branch without a baseline
               self.argv('upgrade', **{'--update-shape': 'same-version'}), self.argv(**{'--update-shape': 'other'})]
        for argv in bad:
            with self.assertRaises(SystemExit, msg=repr(argv)):
                with patch('sys.stderr'):
                    driver.parse(argv)
        fresh = driver.parse(self.argv('fresh', **{'--baseline-sha': None, '--baseline-run': None, '--baseline-artifacts': None, '--baseline-branch': None}))
        self.assertEqual((fresh.baseline_branch, fresh.update_shape, sorted(driver.sides_of(fresh))), (None, None, ['candidate']))

    def test_binding_pins_the_folder_the_branch_and_the_shape(self):
        argv = self.argv()
        binding = self.approve(argv)
        self.assertEqual(binding['candidate'], {'sha': C_SHA, 'runId': 7, 'branch': 'main', 'artifacts': 'cand-art',
                                                'artifactSha256': evidence.artifact_digest(self.s7 / 'cand-art' / 'artifacts')})
        self.assertEqual((binding['baseline']['artifacts'], binding['baseline']['branch'], binding['updateShape']), ('base-art', 'main', 'same-version'))
        ctx = self.gates(argv)
        self.assertEqual(ctx['sides']['candidate']['dir'], str(self.s7 / 'cand-art' / 'artifacts'))
        # The same bytes under another folder name, another branch or another shape are another binding.
        shutil.copytree(self.s7 / 'cand-art', self.s7 / 'cand-copy')
        for change in ({'--candidate-artifacts': 'cand-copy'}, {'--candidate-branch': 'release/1.0.1'}, {'--baseline-branch': 'release/1.0.0'}):
            with self.assertRaisesRegex(ValueError, '^binding:', msg=repr(change)):
                self.gates(self.argv(**change))
        with self.assertRaisesRegex(ValueError, 'existing real directory'):
            self.gates(self.argv(**{'--candidate-artifacts': 'gone'}))
        wsl = self.argv('wsl-upgrade', **{'--distro': None, '--baseline-branch': None})
        self.assertNotIn('updateShape', self.approve(wsl))
        with self.assertRaises(ValueError):
            evidence.approval_binding(b'{}', 'upgrade', [], b'{}', binding['candidate'], binding['baseline'], LOCAL, update_shape='same-version', distro='Ubuntu')
        with self.assertRaises(ValueError):
            evidence.approval_binding(b'{}', 'update', [], b'{}', binding['candidate'], binding['baseline'], LOCAL, distro='Ubuntu')

    def test_update_shape_is_refused_before_the_lock(self):
        self.approve(self.argv())
        self.binding.write_text(json.dumps({'schema': 2, 'candidate': {'sha': C_SHA, 'version': '1.0.1', 'files': {}},
                                            'baseline': {'sha': B_SHA, 'version': '1.0.0', 'files': {}}}))
        with self.assertRaisesRegex(ValueError, r'same-version needs equal bound versions.*execute\.rs:221-227'):
            self.gates(self.argv())
        with self.assertRaisesRegex(ValueError, '^binding:'):
            self.gates(self.argv(**{'--update-shape': 'next-version'}))  # allowed to be asked for, and it is another binding
