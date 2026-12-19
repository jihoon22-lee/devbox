"""Shared observations and helpers for the owned daemon acceptance rows."""
import hashlib
import re
import subprocess
import threading
from common import redact_text, run_checked
from fixture import GIT_ENV, systemd_env


DAEMON_UNIT = 'devbox-accept@accept.service'
SKIPPED = '건너뜀(변경 없음)'  # crates/cli/src/setup.rs:336
POLL = {'info': 30, 'logs': 10, 'notes': 30, 'release': 30, 'start': 30, 'prepare': 60}
LIVE = ('starting', 'running', 'restarting')
RUN_ID = re.compile('[0-9a-f]{32}')


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def unit_ids(run=subprocess.run):
    """Read-only: MainPID and InvocationID of the owned daemon unit."""
    result = run(['systemctl', '--user', 'show', '-p', 'MainPID', '-p', 'InvocationID', '-p', 'ActiveState', DAEMON_UNIT],
                 capture_output=True, text=True, timeout=20, env=systemd_env())
    fields = dict(line.split('=', 1) for line in result.stdout.splitlines() if '=' in line)
    failed = {'error': 'systemctl exit %d: %s' % (result.returncode, redact_text(result.stderr, 400))} if result.returncode else {}
    return {'MainPID': fields.get('MainPID'), 'InvocationID': fields.get('InvocationID'), 'ActiveState': fields.get('ActiveState'), **failed}


def run_unit_state(run_id, run=subprocess.run):
    unit = 'devbox-accept-run-' + run_id + '.service'
    result = run(['systemctl', '--user', 'show', '-p', 'ActiveState', '-p', 'LoadState', unit], capture_output=True, text=True, timeout=20, env=systemd_env())
    fields = dict(line.split('=', 1) for line in result.stdout.splitlines() if '=' in line)
    return {**fields, 'error': 'systemctl exit %d: %s' % (result.returncode, redact_text(result.stderr, 400))} if result.returncode else fields


def git_owned(path, *args, run=None):
    """git in an owned fixture repo or task worktree: global/system config hidden, no hooks, no signing. A failure
    raises common.CommandFailed with the bounded, redacted stderr (fix round 1 item 6)."""
    return run_checked(['git', '-C', str(path), '-c', 'commit.gpgSign=false', '-c', 'core.hooksPath=/dev/null', *args], timeout=30, run=run,
                       text=True, env=GIT_ENV)


def error_code(error):
    return getattr(error, 'code', None)


class Background:
    """One owned call on a daemon thread (runtime.start awaits readiness)."""

    def __init__(self, function):
        self.result = self.error = None
        self.done = threading.Event()
        threading.Thread(target=self._run, args=(function,), daemon=True).start()

    def _run(self, function):
        try:
            self.result = function()
        except Exception as error:
            self.error = '%s: %s' % (type(error).__name__, str(error)[:600])
        finally:
            self.done.set()


def error_code_of(error):
    return (error or {}).get('code') if isinstance(error, dict) else None


# The app's rendering of agents.worktree_has_submodules (app/src/rpc/agentMessages.ts, with shellQuote from
# app/src/rpc/messageDetail.ts:14), as Settings -> Agents shows it: the title, then the action naming the folder.
SUBMODULE_TITLE = '하위 모듈이 있는 작업 폴더는 devbox가 지우지 않습니다.'
SUBMODULE_ACTION = ('작업 폴더를 지우면 Git이 무시하는 파일도 함께 삭제됩니다. 필요한 파일은 미리 작업 폴더 밖에 보관하세요. '
                    '하위 모듈의 변경은 커밋하고 커밋은 push한 뒤 프로젝트 폴더의 터미널에서 git worktree remove --force {path}로 직접 지우세요.')


def submodule_message(path):
    quoted = "'" + path.replace("'", "'\\''") + "'" if isinstance(path, str) and path else '<폴더>'
    return SUBMODULE_TITLE + ' ' + SUBMODULE_ACTION.format(path=quoted)
