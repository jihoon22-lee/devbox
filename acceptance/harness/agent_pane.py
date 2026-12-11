"""Guarded access to an owned tmux pane and read-only trust observations."""
import hashlib
import json
import os
import shlex
import subprocess
import time
from agent_inputs import (
    APPROVALS_PER_CASE, APPROVAL_CASES, CAPTURE_LINES, CL3_COMMAND, CLAUDE_TRUST_SELECTED,
    CLAUDE_TRUST_TEXT, CODEX_TRUST_SCREEN, CODEX_TRUST_SELECTED, DISPLAY_FORMATS, KEYS, KEY_SETTLE,
    KEY_SETTLE_MAX, KEY_TEXTS, NOTICE_LIMIT, PASTE_TEXTS, POLL, Refused, SIZES, STOP_LINES, StopPrompt,
    TARGET_ID, TMUX, approval_shown, bounded, input_echo, shell_echo, stop_check, stop_matches,
)
from common import CommandFailed, redact_text
from pathlib import Path


class Pane:
    """/usr/bin/tmux -L devbox-accept only, on recorded targets only (changes §8.1.2)."""

    def __init__(self, load, answers, nonce, run=subprocess.run, clock=time):
        self.load, self.answers, self.nonce, self.run, self.clock = load, answers, nonce, run, clock
        self.case = None
        self.seq = 0
        self.mutated = {}
        self.captured = {}
        self.last = {}
        self.trusted = {'claude': set(), 'codex': set()}
        self.approvals = {}
        self.buffers = []
        self.resized = set()
        self.stopped = None
        self.log = []
        # pi's passive update banners: {'case', 'lines', 'seen'} once per case and banner (Ruling 83), with 'cut' for one
        # cut at the capture's top edge (Ruling 87)
        self.notices = []
        self.notices_dropped = {}
        # D2: `keyed` holds the time of a key or paste the pane has not settled after; `tools` the tool of each pane's last
        # capture; `before` the capture a text was typed onto; `settles` one row per settle, for the case evidence.
        self.keyed, self.tools, self.before, self.settles = {}, {}, {}, []

    def begin(self, case):
        self.case = case

    def notice(self, lines, cut=False):
        kept = bounded(lines)
        for row in self.notices:
            if row['case'] == self.case and row['lines'] == kept:  # a cut banner's two lines never equal a whole one's three
                row['seen'] += 1
                return
        if sum(1 for row in self.notices if row['case'] == self.case) >= NOTICE_LIMIT:
            self.notices_dropped[self.case] = self.notices_dropped.get(self.case, 0) + 1
            return
        self.notices.append({'case': self.case, 'lines': kept, 'seen': 1, **({'cut': True} if cut else {})})

    def targets(self):
        m = self.load()
        ids = set(m.get('terminalIds', []))
        for agent in (m.get('agents') or {}).values():
            ids.update(agent.get('terminalIds', []))
        return ids

    def target(self, tid):
        if not isinstance(tid, str) or not TARGET_ID.fullmatch(tid) or tid not in self.targets():
            raise Refused('tmux target must be a recorded agent terminal or terminal.create id')
        return '=' + tid + ':'

    def _tmux(self, args, check=True):
        result = self.run([*TMUX, *args], capture_output=True, timeout=10)
        entry = {'t': round(self.clock.monotonic(), 3), 'case': self.case, 'cmd': args[0], 'exit': result.returncode}
        if result.returncode:
            entry['stderr'] = redact_text(result.stderr, 300)  # item 6: also for the unchecked queries; Live.finish keeps it
        self.log.append(entry)
        if check and result.returncode:
            raise CommandFailed(['tmux', args[0]], result.returncode, result.stderr)
        return result

    def capture(self, tid, tool=None):
        target = self.target(tid)
        out = self._tmux(['capture-pane', '-p', '-J', '-S', '-%d' % CAPTURE_LINES, '-t', target]).stdout
        lines = (out.decode('utf-8', 'replace') if isinstance(out, bytes) else out).splitlines()[-CAPTURE_LINES:]
        self.seq += 1
        self.captured[tid] = (self.seq, lines)
        if tool:
            self.tools[tid] = tool
        why, hits, notices = stop_check(lines, tool)
        for banner, cut in notices:
            self.notice(banner, cut)
        if why:
            self.stopped = why
            raise StopPrompt('Unexpected tool screen (%s); no further key is sent' % why, why, bounded(lines[-STOP_LINES:]),
                             stop_matches(lines, hits), len(hits))
        return lines

    def has_session(self, tid):
        return self._tmux(['has-session', '-t', self.target(tid)], check=False).returncode == 0

    def list_buffers(self):
        out = self._tmux(['list-buffers', '-F', '#{buffer_name}'], check=False).stdout
        return (out.decode() if isinstance(out, bytes) else out).split()

    def display(self, fmt, tid=None):
        if fmt not in DISPLAY_FORMATS:
            raise Refused('display-message format not allowed')
        args = ['display-message', '-p'] + (['-t', self.target(tid)] if tid else []) + [fmt]
        out = self._tmux(args).stdout
        return (out.decode() if isinstance(out, bytes) else out).strip()

    def show_extended_keys(self):
        out = self._tmux(['show-options', '-s', 'extended-keys'], check=False).stdout
        return (out.decode() if isinstance(out, bytes) else out).strip()

    def _mutate(self, tid, what, args):
        if self.stopped:
            raise Refused('Keys stopped after an unexpected tool screen (%s)' % self.stopped)
        self._tmux(args)
        self.seq += 1
        self.mutated[tid] = self.seq
        self.last[tid] = what
        if what[0] in ('key', 'paste'):
            self.keyed[tid] = self.clock.monotonic()

    def settle(self, tid, tool=None):
        """D2: after a key or a paste, wait until KEY_SETTLE has passed since it, then re-capture until two captures in a row
        are equal or KEY_SETTLE_MAX has passed. Returns the last capture, or None when no key is waiting. A stop screen
        raises as in capture(), and then no further key is sent."""
        sent = self.keyed.get(tid)
        if sent is None:
            return None
        tool = tool or self.tools.get(tid)
        wait = sent + KEY_SETTLE - self.clock.monotonic()
        if wait > 0:
            self.clock.sleep(wait)
        previous, stable = self.capture(tid, tool), False
        while not stable and self.clock.monotonic() < sent + KEY_SETTLE_MAX:
            self.clock.sleep(POLL)
            lines = self.capture(tid, tool)
            stable, previous = lines == previous, lines
        del self.keyed[tid]
        last = self.last.get(tid) or ('', '')
        self.settles.append({'case': self.case, 'after': last[1] if last[0] == 'key' else last[0],
                             'waited': round(self.clock.monotonic() - sent, 3), 'stable': stable})
        return previous

    def _settled(self, tid):
        """Before a text, a key or a paste: settle the pane after the key or paste that came before it."""
        if tid in self.keyed and not self.stopped:
            self.settle(tid)

    def type_text(self, tid, text, cl3_folder=None):
        target = self.target(tid)
        if text in KEY_TEXTS:
            what = ('text', text)
        else:
            match = CL3_COMMAND.fullmatch(text) if isinstance(text, str) else None
            if self.case != 'CL3' or not match or cl3_folder is None or match.group(1) != cl3_folder or cl3_folder not in self.load().get('agentWorktrees', []):
                raise Refused('Only KEY_TEXTS, or in CL3 the exact refusal command for the recorded owned folder')
            what = ('cl3', text)
        self._settled(tid)
        self.before[tid] = self.captured[tid][1] if self._fresh(tid) else None
        self._mutate(tid, what, ['send-keys', '-t', target, '-l', '--', text])

    def _fresh(self, tid):
        seen = self.captured.get(tid)
        return seen is not None and seen[0] > self.mutated.get(tid, -1)

    def enter_allowed(self, tid, rule, project=None):
        last = self.last.get(tid)
        if rule == 'command':
            # D2: the command's Enter needs a capture taken after the text was typed, whose input row is exactly the text.
            if not last or not self._fresh(tid):
                return False
            lines = self.captured[tid][1]
            if last[0] == 'cl3':
                return shell_echo(lines, last[1])
            return last[0] == 'text' and last[1][:1] in ('/', '!') and input_echo(lines, self.tools.get(tid), last[1], self.before.get(tid))[0]
        if not self._fresh(tid):
            return False
        text = '\n'.join(self.captured[tid][1])
        if rule == 'trust-claude':
            return (self.answers.get('Q1') is True and all(s in text for s in CLAUDE_TRUST_TEXT) and bool(CLAUDE_TRUST_SELECTED.search(text))
                    and project is not None and project not in self.trusted['claude'])
        if rule == 'trust-codex':
            selected = [line for line in text.splitlines() if line.lstrip().startswith('›')]
            return (self.answers.get('Q2') is True and 'Folder access' in text and bool(CODEX_TRUST_SCREEN.search(text))
                    and bool(CODEX_TRUST_SELECTED.search(text)) and not any('Open restricted' in s or 'Back' in s or 'Open existing' in s for s in selected)
                    and project is not None and project not in self.trusted['codex'])
        if rule == 'approve':
            return (self.case in APPROVAL_CASES and self.answers.get('Q5') is True and approval_shown(self.captured[tid][1])
                    and self.approvals.get(self.case, 0) < APPROVALS_PER_CASE)
        return False

    def key(self, tid, key, rule=None, project=None):
        target = self.target(tid)
        if key not in KEYS:
            raise Refused('Key not allowed: ' + str(key))
        # D2: the caller's own capture must be newer than the last text, key or paste, as before. The pane then settles after
        # a key or paste that came before, and the rule is checked on the newest capture.
        fresh = self._fresh(tid)
        self._settled(tid)
        if key == 'Enter':
            if not fresh or not self.enter_allowed(tid, rule, project):
                raise Refused('Enter refused: no rule (i)-(iii) holds for ' + str(rule))
            if rule in ('trust-claude', 'trust-codex'):
                self.trusted[rule.split('-')[1]].add(project)
            if rule == 'approve':
                self.approvals[self.case] = self.approvals.get(self.case, 0) + 1
        self._mutate(tid, ('key', key), ['send-keys', '-t', target, key])

    def paste(self, tid, text):
        target = self.target(tid)
        if text not in PASTE_TEXTS:
            raise Refused('Paste text not allowed')
        self._settled(tid)
        name = 's7-%s-%d' % (self.nonce, len(self.buffers) + 1)
        self.buffers.append(name)
        self._mutate(tid, ('paste', text), ['set-buffer', '-b', name, '--', text])
        self._mutate(tid, ('paste', text), ['paste-buffer', '-p', '-d', '-b', name, '-t', target])

    def resize(self, tid, width, height):
        target = self.target(tid)
        if (width, height) not in SIZES:
            raise Refused('Window size not allowed')
        self._mutate(tid, ('resize', (width, height)), ['resize-window', '-t', target, '-x', str(width), '-y', str(height)])
        if (width, height) == (80, 24):
            self.resized.discard(tid)
        else:
            self.resized.add(tid)

    def restore(self):
        """Resized windows back to 80x24; leftover s7-* buffers deleted (works after a stop too)."""
        done = []
        for tid in sorted(self.resized):
            try:
                self._tmux(['resize-window', '-t', self.target(tid), '-x', '80', '-y', '24'])
                done.append({'restored': tid})
            except Exception as error:
                done.append({'restore': tid, 'error': str(error)[:200]})
        self.resized.clear()
        prefix = 's7-%s-' % self.nonce
        for name in self.list_buffers():
            if name.startswith(prefix):
                self._tmux(['delete-buffer', '-b', name], check=False)
                done.append({'deleted': name})
        return done


# --- 8.1.4 trust_probe. ----------------------------------------------------------------------------
def trust_probe(home=None):
    """The only place tool-config paths appear (validate check). Read 'rb', parsed in memory; only a bool
    or a hash leaves. These files are never written, copied or printed."""
    home = Path(home) if home else Path.home()

    def claude_trusted(path):
        try:
            with open(home / '.claude.json', 'rb') as stream:
                projects = json.loads(stream.read()).get('projects') or {}
        except (FileNotFoundError, ValueError, AttributeError):
            return None
        entry = projects.get(str(path)) if isinstance(projects, dict) else None
        return None if not isinstance(entry, dict) else bool(entry.get('hasTrustDialogAccepted'))

    def codex_config_sha256():
        try:
            with open(home / '.codex/config.toml', 'rb') as stream:
                return hashlib.sha256(stream.read()).hexdigest()
        except FileNotFoundError:
            return None

    return claude_trusted, codex_config_sha256


# --- Row support. ----------------------------------------------------------------------------------
def tokens_total(tokens):
    return None if not isinstance(tokens, dict) else sum(int(tokens.get(k) or 0) for k in ('input', 'output', 'cacheRead', 'cacheWrite'))


def digest_lines(lines):
    return hashlib.sha256('\n'.join(lines).encode()).hexdigest()[:16]


def front_folder(line):
    """The folder of `export PATH='<dir>':"$PATH"` (crates/agents/src/start.rs:71), or None for any other shape."""
    prefix, suffix = 'export PATH=', ':"$PATH"'
    if not (line.startswith(prefix) and line.endswith(suffix)):
        return None
    try:
        words = shlex.split(line[len(prefix):-len(suffix)])
    except ValueError:
        return None
    return words[0] if len(words) == 1 else None


def start_script_binary(text):
    """Round 2 item 5, pure: from a start script's text only its `export PATH=` lines, the program its tool line (the
    line before `code=$?`, crates/agents/src/start.rs:125-132) runs, and the realpath of <PATH-front folder>/<program>
    when that program is a bare name. The shapes (start.rs:62-73): the folder in front with the tool by name, or a shared
    folder last with the tool as '<dir>/<name>'; either may run under `systemd-run ... --`. Nothing is executed."""
    lines = text.splitlines()
    path_lines = [line for line in lines if line.startswith('export PATH=')]
    program = None
    end = next((i for i, line in enumerate(lines) if line.strip() == 'code=$?'), None)
    if end:
        try:
            words = shlex.split(lines[end - 1])
        except ValueError:
            words = []
        if words[:1] == ['systemd-run']:
            words = words[words.index('--') + 1:] if '--' in words else []
        program = words[0] if words else None
    front = None
    for line in path_lines:
        front = front_folder(line) or front
    resolved = os.path.realpath(os.path.join(front, program)) if program and '/' not in program and front else None
    return {'pathLines': path_lines, 'program': program, 'resolved': resolved}


class RowFailed(RuntimeError):
    """A pass criterion that ran was contradicted."""
