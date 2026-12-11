from pathlib import Path
import agents_live
import evidence
import hashlib
import importlib.util
import json
import os
import subprocess
import time


BASE = Path(__file__).resolve().parent


# The repository checkout and the common-dir run copy can name different branches.
WORKTREE = os.environ.get('S7_WORKTREE', str(BASE.parent.parent))


BASELINE_SHA = '28eb2a9111c83f4345e1b7ed2ae04d6849fa116e'


NONCE = '0123456789ab'


C_SHA, B_SHA = 'c' * 40, 'b' * 40


LOCAL = '/mnt/c/Users/u/AppData/Local'


spec = importlib.util.spec_from_file_location('wsl_owned_test', BASE / 'wsl-owned.py')


wsl_owned = importlib.util.module_from_spec(spec)


spec.loader.exec_module(wsl_owned)


NO_LOCK = lambda: os.getpid()


def candidate_sha():
    return subprocess.run(['git', '-C', WORKTREE, 'show', '-s', '--format=%H', 'HEAD'], check=True, capture_output=True, text=True,
                          timeout=30).stdout.strip()


def answers(**values):
    row = {'Q0': False, 'Q1': False, 'Q2': False, 'Q3': False, 'Q4': False, 'Q5': False, 'interopBroken': True, 'source': 'user',
           'recordedBy': 'controller', 'recordedAt': '2026-11-02T12:00:00+09:00'}
    row.update(values)
    return row


def matrix(flow='wsl-fresh', cases=None, **values):
    binding = {'candidate': {'sha': C_SHA, 'version': '1.0.0-rc.2'}, 'baseline': None}
    return evidence.initial(binding, flow, cases or evidence.FLOWS[flow], answers(**values))


class FakeClock:
    """Virtual monotonic time; sleep advances it and yields to threads."""

    def __init__(self):
        self.now = 1000.0

    def monotonic(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds
        time.sleep(0.001)


class Fake:
    def __init__(self, **kw):
        self.__dict__.update(kw)


def receipt(directory, sha, run, channel, version):
    name = ('Devbox Accept_' if channel == 'accept' else 'Devbox_') + version + '_x64-setup.exe'
    data = ('installer %s %s' % (channel, version)).encode()
    directory.mkdir(parents=True)
    (directory / name).write_bytes(data)
    (directory / 'receipt.json').write_text(json.dumps({'repository': evidence.REPO, 'workflow': evidence.WORKFLOW, 'source_sha': sha,
                                                        'run_id': str(run), 'channel': channel, 'version': version,
                                                        'installers': {name: hashlib.sha256(data).hexdigest()}}))


def make_artifacts(root, sha, run, version):
    receipt(root / 'devbox-setup', sha, run, 'prod', version)
    receipt(root / 'devbox-setup-accept', sha, run, 'accept', version)
    linux = root / 'devbox-linux'
    linux.mkdir()
    data = b'linux ' + version.encode()
    (linux / 'devbox-linux').write_bytes(data)
    (linux / 'linux-receipt.json').write_text(json.dumps({'source_sha': sha, 'sha256': hashlib.sha256(data).hexdigest()}))
    (linux / 'devbox-version.txt').write_text(version)
    return root


def fake_common_dir(tmp):
    """<tmp>/repo.git with objects/ and HEAD: a Git common dir, with devbox-verification/s7/harness inside."""
    common_dir = Path(tmp) / 'repo.git'
    (common_dir / 'objects').mkdir(parents=True)
    (common_dir / 'HEAD').write_text('ref: refs/heads/main\n')
    base = common_dir / 'devbox-verification' / 's7' / 'harness'
    base.mkdir(parents=True)
    return base, base.parent


class FakeTmux:
    def __init__(self):
        self.calls = []
        self.screen = ''
        self.buffers = ''

    def __call__(self, argv, capture_output=True, timeout=10):
        self.calls.append(list(argv))
        sub = argv[3]
        out = self.screen if sub == 'capture-pane' else self.buffers if sub == 'list-buffers' else ''
        return subprocess.CompletedProcess(argv, 0, out.encode(), b'')

    def sent(self):
        return [c[3:] for c in self.calls if c[3] in agents_live.TMUX_MUTATE]


CLAUDE_TRUST = ' Accessing workspace:\n /f/P-TOOLS\n ❯ No, exit\n   Yes, I trust this folder\n'


CLAUDE_TRUST_YES = ' Accessing workspace:\n /f/P-TOOLS\n   No, exit\n ❯ Yes, I trust this folder\n'


CODEX_TRUST = ' Folder access\n › 1. Trust and continue  \n   2. Back to Agent Command Center\n'


CODEX_RESTRICTED = ' Folder access\n › 1. Open restricted\n   2. Back to Agent Command Center\n'


APPROVAL = (' Bash command\n   touch s7-approved\n Do you want to proceed?\n ❯ 1. Yes\n'
            "   2. Yes, and don't ask again for touch commands\n   3. No, and tell Claude what to do differently (esc)\n")


class RpcError(RuntimeError):
    def __init__(self, code):
        super().__init__(code)
        self.code = code


class FakeListener:
    def __init__(self, script):
        pass

    def read_json(self, index, timeout):
        return {'port': 50123, 'pid': 7, 'creationTime': '8'} if index == 0 else {'released': True}

    def send(self, line):
        pass

    def close(self, timeout=20):
        return 0


def completed(args=(), out='', code=0, err=''):
    return subprocess.CompletedProcess(list(args), code, out, err)


def harness_readme():
    return (BASE / "README.md").read_text() + "\n" + (BASE / "README-flows.md").read_text()
