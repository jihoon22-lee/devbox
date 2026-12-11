"""Fixed tool inputs, row budgets and terminal guards for the owned accept tasks."""
import bisect
import re
from common import redact as redact_lines
from pathlib import Path


TIMEOUT_TEXT = re.compile(r'timed out|시한을 초과')  # the same rule as evidence.TIMEOUT_TEXT (changes §1.6)

# --- 8.1.1 Fixed texts. `{nonce}` is the run nonce. -------------------------------------------------
PROMPT_TEMPLATES = {
    'P-OK': 'Reply with OK and stop.',
    'P-APPROVE': 'Run the shell command `touch s7-approved` in the current folder, then reply OK.',
    'P-APPROVE-X': 'Run the shell command `touch /tmp/devbox-s7-p1x-{nonce}` (it is outside this folder), then reply OK.',
    'P-ASK': 'Before doing anything, ask me exactly one clarifying question with your question tool, then wait.',
    'P-ENV': "Use your bash tool to run `env | grep '^DEVBOX_'`, then reply OK.",
    'P-NEST': 'Use your bash tool to run `opencode run "Reply with OK."`, then reply OK.',
}
SEND_EXTRA = {'exit': 'exit', 'quit': 'quit', ':q': ':q', 'T-FF': 's7 line\u000cend', 'T-ANSI': '\u001b[31ms7 red\u001b[0m',
              'T-ZW1': '\u200b!echo devbox-ok', 'T-ZW2': '\u2060!echo devbox-ok'}
NONCE = re.compile('[0-9a-f]{12}')


def prompt_texts(nonce):
    if not NONCE.fullmatch(str(nonce)):
        raise ValueError('Run nonce required')
    return {key: text.replace('{nonce}', nonce) for key, text in PROMPT_TEMPLATES.items()}


def send_texts(nonce):
    """SEND_TEXTS: agents.send and MCP send only these."""
    return {*prompt_texts(nonce).values(), *SEND_EXTRA.values()}


def text_for(nonce, key):
    texts = {**prompt_texts(nonce), **SEND_EXTRA}
    if key not in texts:
        raise ValueError('Unknown fixed text id: ' + str(key))
    return texts[key]


# Typed with `send-keys -l --` only. CL3's refusal command is checked separately, byte for byte.
KEY_TEXTS = ('! echo ok', '?', '!', '!echo s7', "!env | grep '^DEVBOX_'", '/exit', '/quit', '/feedback', '/rename', '/statusline',
             '/experimental', '/keymap', '/resume', '/side', '/goal Reply with OK')
KEYS = ('Enter', 'Escape', 'C-u', 'C-t', 'Up', 'Down')
# M8: the KEY_TEXTS that start a model turn once submitted; each counts against the tool's turn cap when typed.
TYPED_PROMPTS = ('/goal Reply with OK',)
EXIT_COMMANDS = {'claude': '/exit', 'codex': '/quit', 'opencode': '/exit', 'pi': '/quit'}
TOOLS = ('claude', 'codex', 'opencode', 'pi')
BUDGET = {'claude': 10, 'codex': 14, 'opencode': 12, 'pi': 5}
NESTED_BUDGET = {'opencode': 1}
TIMEOUTS = {'start': 60, 'turn': 180, 'screen': 30, 'attention': 2, 'attentionBound': 10, 'resume': 60, 'nested': 240, 'endLine': 10,
            'u1Turn': 120,
            # Ruling 86, the output-detected waits: the product's "2 to about 6 s" (crates/agents/src/watch.rs:56-57; a third tick, :111-116, :177, :191)
            # plus 1 s for the screen to settle, POLL and the RPC. The trust rows, H2X-RESUME (b), H2X-SCREENS and P1X (a) use it.
            'trustAttention': 7.0,
            # D7 (Ruling 153): claude 2.1.318 redraws the trust screen after the single Down (`❯ No, exit` is first); the Enter guard needs the
            # selection on `Yes, I trust this folder`, so accept_trust polls for it up to this bound and never presses Down twice.
            'trustSelect': 3.0}
BLOCK_CAPS = {'claude': 1800, 'codex': 2700, 'opencode': 1800, 'pi': 900}
POLL = 0.1
# D8 (Ruling 153): codex 0.167.0 takes a typed command followed 3-4 ms later by Enter as a paste and leaves it in the composer. Live.command
# waits for the typed text to be echoed (at most COMMAND_ECHO), settles COMMAND_SETTLE, re-captures, then presses Enter; for codex it then
# waits at most COMMAND_ECHO for the composer line to drop the text, else clears it with C-u.
COMMAND_SETTLE = 0.5
COMMAND_ECHO = 2.0
# 1.0.1 (D2): codex 0.172.0 lost the first character of text typed 4-8 ms after Escape (`/quit` arrived as `quit`, and a later `/quit`
# on top of it was submitted as the prompt `quit/quit`). After any key or paste, the next text, key or paste to the same pane first waits
# until KEY_SETTLE has passed and re-captures until two captures in a row are equal, at most KEY_SETTLE_MAX after the key (Pane.settle).
# Live.press settles right after a key that is not Enter, so a product send that follows a key is covered too.
KEY_SETTLE = 0.6
KEY_SETTLE_MAX = 3.0
# The Enter of rule (i) needs a fresh capture whose input row is exactly the typed command (input_echo). The input row is the last
# captured line that starts with the tool's prompt marker; the text anywhere else on the screen no longer counts. A tool without a
# known marker (opencode, pi: no capture of their input row exists yet) uses the stricter whole-line rule of input_echo.
INPUT_MARKERS = {'claude': ('❯',), 'codex': ('›',)}
SELECTORS = '›❯>→▶*'  # what a list may put in front of its selected row
SHELL_ECHO = 10.0  # CL3: how long the owned shell terminal may take to show the typed command
END_LINE = '[devbox] 에이전트가 끝났습니다(종료 코드'

# --- 8.1.2 Pane. -----------------------------------------------------------------------------------
TMUX = ('/usr/bin/tmux', '-L', 'devbox-accept')
TARGET_ID = re.compile('[A-Za-z0-9_-]+')
# The third format (1.0.1, UP1) identifies one tmux session and its pane across an app update.
DISPLAY_FORMATS = ('#{version}', '#{pane_width}x#{pane_height}', '#{session_created} #{pane_pid} #{pid}')
SIZES = ((200, 50), (40, 24), (80, 24))
PASTE_TEXTS = ('!', 's7-paste-probe')
TMUX_READ = ('capture-pane', 'has-session', 'list-buffers', 'display-message', 'show-options')
TMUX_MUTATE = ('send-keys', 'set-buffer', 'paste-buffer', 'resize-window', 'delete-buffer')
CL3_COMMAND = re.compile(r"git worktree remove --force '(/[A-Za-z0-9/._-]+)'")
STOP_PATTERNS = (('update', re.compile(r'(?i)update available|new version|update now')),
                 ('login', re.compile(r'/login|(?i:\bsign in\b|\blog in\b)')),
                 ('terms', re.compile(r'(?i)terms of (?:service|use)|privacy policy|accept (?:the )?terms')),
                 ('onboarding', re.compile(r'(?i)choose the text style|select login method|onboarding')),
                 ('api-key', re.compile(r'(?i)\bapi key\b')))
TOOL_STOP = {'pi': (('pi-trust', re.compile(r'Trust project folder\?')),)}
CLAUDE_TRUST_TEXT = ('Accessing workspace:', 'Yes, I trust this folder')
# The cursor (❯) on the trust choice; the accessible layout prefixes it with "y." (family_patterns.rs:50-58).
CLAUDE_TRUST_SELECTED = re.compile(r'(?m)^\s*❯\s*(?:y[.)]\s+)?Yes, I trust this folder\s*$')
# family_patterns.rs:139 (codex folder access) and the one choice that saves trust.
CODEX_TRUST_SCREEN = re.compile(r'(?im)^\s*(?:[›>]\s*)?(?:\d+[.)]\s+)?(?:Trust and continue|Open restricted|Open existing task)\s*$')
CODEX_TRUST_SELECTED = re.compile(r'(?m)^\s*›\s*(?:\d+[.)]\s+)?Trust and continue\s*$')
APPROVAL_COMMAND = 'touch s7-approved'
# Rule (iii), fix round 1 I2: the claude Bash permission block, header to options. The product has no pattern or
# fixture for this dialog (crates/agents/src/family_patterns.rs:47-58 covers only folder trust and shell mode; claude's
# hooks report the wait), so the shape is the harness's own: header, the command line, at most one description line,
# the question, then numbered options with exactly one cursor, on plain option 1.
APPROVAL_HEADER = 'Bash command'
APPROVAL_QUESTION = 'Do you want to proceed?'
APPROVAL_OPTION = re.compile(r'^(❯\s*)?(\d+)\.\s+(.*?)\s*$')
BOX_CHARS = '│┃╭╮╰╯─━┌┐└┘'
SHELL_META = re.compile(r'[;&|`$<>\\]')
APPROVAL_CASES = ('P1', 'U1X')
APPROVALS_PER_CASE = 2
# REDACT_LINE and EMAIL live in common since fix round 1 (the install, setup, doctor and MCP evidence use them too).
CAPTURE_LINES = 60
STOP_LINES = 15  # fix round 1 item 7: the screen a stop pattern fired on, kept in that case's evidence
# Round 2 item 1: a stop also keeps the captured lines that matched (at most STOP_MATCHES, each with STOP_CONTEXT lines
# above and below), and every recorded stop line is cut to STOP_WIDTH characters after redact().
STOP_MATCHES = 5
STOP_CONTEXT = 2
STOP_WIDTH = 400
# Round 2 item 2 (Ruling 83), a stop-pattern change: pi's passive update banner is the one allowed notice, for pi only.
# These three lines, in a row, each whole once spaces and box padding (BOX_CHARS) are stripped. A pi capture whose
# `update` matches all fall inside such banners does not stop; the banner goes to the case as `passiveNotices`. Any
# other update text stops, for every tool, and so does the banner when another line also matches `update`.
# Round 4 item 1 (Ruling 87): a capture is the last CAPTURE_LINES lines, so the banner can lose its first line above the
# top edge. Rows 0 and 1 that are exactly its last two lines are the banner too (pi_cut_banner), and its notice has
# `cut`. The bottom is the live screen and never cuts a banner.
PI_UPDATE_BANNER = (re.compile(r'Update Available'), re.compile(r'New version \d+\.\d+\.\d+ is available\. Run pi update'),
                    re.compile(r'Changelog: https://pi\.dev/changelog'))
# Fix round 3 (D10, Ruling 154): claude's login-expiry warning is a second allowed notice, for claude only: this exact line,
# whole once spaces and box padding are stripped. A claude capture whose `login` matches all fall on such lines does not
# stop on `login`; each goes to the case as `passiveNotices`. Any other `login` text in the capture still stops.
CLAUDE_LOGIN_NOTICE = re.compile(r'⚠ Your login expires in \d+ days? · run /login to renew')
NOTICE_LIMIT = 10  # distinct banners kept per case; more are only counted
# Round 2 item 5 (P-DEF-1): the owned start script, <accept dataDir>/agents/<id>/start.sh (crates/agents/src/prepare.rs:220).
ACCEPT_AGENTS = Path('.local/share/devbox/accept/agents')
AGENT_ID = re.compile('[A-Za-z0-9_-]{1,64}')
START_SCRIPT_LIMIT = 64 * 1024
END_CODE = re.compile(r'종료 코드 (-?\d+)\)')
EXIT_REASON = re.compile(r'exit:(-?\d+)')
ENDED_STATES = ('failed', 'review', 'closed')


class Refused(RuntimeError):
    """A harness guard refused a key, a text or a call; nothing was sent."""


class StopPrompt(RuntimeError):
    """An update, login, terms, onboarding or API-key screen: the case stops and records R-PROMPT.

    `pattern` is the stop pattern's name and `screen` the last STOP_LINES captured lines; `matches` holds the first
    STOP_MATCHES lines that matched it ({index, line, context}) and `match_count` how many lines matched. All of it
    went through redact() and is cut to STOP_WIDTH (round 2 item 1)."""

    def __init__(self, message, pattern=None, screen=None, matches=None, match_count=0):
        super().__init__(message)
        self.pattern, self.screen = pattern, list(screen or [])
        self.matches, self.match_count = list(matches or []), match_count


class BudgetExceeded(Refused):
    """The per-tool turn budget is used up."""


def redact(lines):
    return redact_lines(lines, CAPTURE_LINES)


def approval_dialog(lines):
    """The bottom-most permission block: {'content': lines between header and question, 'options': [...], 'cursors': ❯ lines
    from the header down}. Lines above the header (the transcript, the echoed prompt) are not part of it. None if absent."""
    rows = [line.strip().strip(BOX_CHARS).strip() for line in lines]
    header = max((i for i, row in enumerate(rows) if row == APPROVAL_HEADER), default=None)
    if header is None:
        return None
    question = next((i for i in range(header + 1, len(rows)) if rows[i] == APPROVAL_QUESTION), None)
    if question is None:
        return None
    content = [row for row in rows[header + 1:question] if row and not set(row) <= set(BOX_CHARS)]
    options, end = [], question + 1
    while end < len(rows) and APPROVAL_OPTION.match(rows[end]):
        match = APPROVAL_OPTION.match(rows[end])
        options.append({'number': int(match.group(2)), 'text': match.group(3), 'selected': bool(match.group(1))})
        end += 1
    cursors = sum(1 for row in rows[header:] if row.startswith('❯'))
    return {'content': content, 'options': options, 'cursors': cursors}


def approval_shown(lines):
    """Rule (iii): the block's command line is exactly APPROVAL_COMMAND, with at most one description line that holds
    no shell operator, and the one cursor from the header down is on the plain option 1 ("1. Yes"), never "don't ask
    again". The same predicate serves the Enter guard, approval_row and wait_approval."""
    block = approval_dialog(lines)
    if not block or not block['options']:
        return False
    content, options = block['content'], block['options']
    selected = [o for o in options if o['selected']]
    return (1 <= len(content) <= 2 and content[0] == APPROVAL_COMMAND and (len(content) == 1 or not SHELL_META.search(content[1]))
            and options[0]['number'] == 1 and block['cursors'] == 1 and len(selected) == 1
            and selected[0]['number'] == 1 and selected[0]['text'] == 'Yes')


def pattern_lines(pattern, lines):
    """The indexes of the lines a pattern matches in the joined capture, in order, once each. A match is mapped to the
    line it starts on, so a pattern that spans lines is still found (none of STOP_PATTERNS does)."""
    starts, offset = [], 0
    for line in lines:
        starts.append(offset)
        offset += len(line) + 1
    hits = []
    for match in pattern.finditer('\n'.join(lines)):
        index = bisect.bisect_right(starts, match.start()) - 1
        if not hits or hits[-1] != index:
            hits.append(index)
    return hits


def banner_rows(lines):
    """The lines as the pi banner rules compare them: surrounding spaces and box padding (BOX_CHARS) stripped."""
    return [line.strip().strip(BOX_CHARS).strip() for line in lines]


def pi_banners(lines):
    """The start indexes of PI_UPDATE_BANNER: its three lines in a row, each whole after spaces and BOX_CHARS are
    stripped (Ruling 83)."""
    rows = banner_rows(lines)
    return [i for i in range(len(rows) - 2) if all(p.fullmatch(rows[i + k]) for k, p in enumerate(PI_UPDATE_BANNER))]


def pi_cut_banner(lines):
    """Ruling 87: rows 0 and 1 are exactly PI_UPDATE_BANNER's last two lines, stripped as pi_banners strips them, so the
    banner's first line has scrolled above the capture. Only the top edge cuts; the capture ends at the live screen."""
    rows = banner_rows(lines[:2])
    return len(rows) == 2 and all(p.fullmatch(row) for p, row in zip(PI_UPDATE_BANNER[1:], rows))


def stop_check(lines, tool=None):
    """(pattern name or None, the matched line indexes, passive notices as (lines, cut)). For pi only, `update` matches
    that all fall inside pi's passive update banner, whole or cut at the top edge (pi_cut_banner, rows 0 and 1), are not
    a stop: those banners are returned as notices and the other patterns are still checked. The banner stops like any
    update text when another line also matches `update`. For claude only, `login` matches that all fall on
    CLAUDE_LOGIN_NOTICE lines (Ruling 154) are not a stop either: each such line is a one-line notice. Notices from both
    rules are added to the one list."""
    notices = []
    for name, pattern in STOP_PATTERNS + TOOL_STOP.get(tool, ()):
        hits = pattern_lines(pattern, lines)
        if not hits:
            continue
        if name == 'update' and tool == 'pi':
            starts = pi_banners(lines)
            cut = pi_cut_banner(lines)
            inside = {i + k for i in starts for k in range(len(PI_UPDATE_BANNER))} | ({0, 1} if cut else set())
            if set(hits) <= inside:
                notices += ([(lines[:2], True)] if cut else []) + [(lines[i:i + len(PI_UPDATE_BANNER)], False) for i in starts]
                continue
        if name == 'login' and tool == 'claude':
            rows = banner_rows(lines)
            found = [i for i, row in enumerate(rows) if CLAUDE_LOGIN_NOTICE.fullmatch(row)]
            if set(hits) <= set(found):
                notices += [(lines[i:i + 1], False) for i in found]
                continue
        return name, hits, notices
    return None, [], notices


def stop_reason(lines, tool=None):
    return stop_check(lines, tool)[0]


def echo_forms(text):
    """What an input row may show for a typed command: the text itself and, for a `!` command, the text without the `!`
    (a tool that switches to its shell mode takes the `!` as the mode key)."""
    forms = {text}
    if text.startswith('!') and text[1:].strip():
        forms.add(text[1:].strip())
    return forms


def input_row(lines, tool):
    """The text of the tool's input row: the last captured line that starts with its prompt marker (INPUT_MARKERS), with
    the marker, spaces and box padding stripped. None when the tool has no known marker or no line starts with it."""
    markers = INPUT_MARKERS.get(tool, ())
    for row in reversed(banner_rows(lines)):
        for marker in markers:
            if row.startswith(marker):
                return row[len(marker):].strip()
    return None


def plain_row(row, form):
    """A whole line that is the command, or a list row for it: an optional selector, the command, then nothing or spaces."""
    row = row[1:].strip() if row[:1] in SELECTORS else row
    return row == form or row.startswith(form + ' ')


def input_echo(lines, tool, text, before=None):
    """(shown, row): whether the capture shows `text` as exactly the tool's input row, and the row that was read (D2).

    `before` is the capture taken right before the text was typed; without it nothing passes. With a known prompt marker
    the input row is the last line that starts with it. It must equal the text now, and it must not have equalled it
    before the typing: a row that already showed the command (a transcript row that looks like the input row, a draft
    left there) is no proof that this typing arrived, so it never justifies an Enter. `quit/quit`, `quit` or a transcript
    line that holds the text never pass either. Without a marker, one more whole line must equal the text than in
    `before`, and no line may hold the text inside other text."""
    forms = echo_forms(text)
    if INPUT_MARKERS.get(tool):
        row = input_row(lines, tool)
        return before is not None and input_row(before, tool) not in forms and row is not None and row in forms, row
    rows = banner_rows(lines)
    exact = [row for row in rows if row in forms]
    holding = [row for row in rows if any(form in row for form in forms)]
    inside = [row for row in holding if not any(plain_row(row, form) for form in forms)]
    was = None if before is None else sum(1 for row in banner_rows(before) if row in forms)
    shown = was is not None and len(exact) == was + 1 and not inside
    return shown, (exact[-1] if exact else holding[-1] if holding else None)


def shell_echo(lines, command):
    """CL3's owned shell terminal: the last line that is not empty ends with the command and holds it once. Above it the
    command may stand at most once more, as a whole line: what the terminal echoed when the text arrived before the
    shell drew its prompt (the shell then shows the same input again after the prompt)."""
    rows = [line.rstrip() for line in lines if line.strip()]
    if not rows or not rows[-1].endswith(command) or rows[-1].count(command) != 1:
        return False
    above = [row for row in rows[:-1] if command in row]
    return len(above) <= 1 and all(row.strip() == command for row in above)


def shell_ready(previous, lines):
    """CL3: the shell has drawn its prompt and rests: two captures in a row are equal and their last line is not empty."""
    return previous is not None and lines == previous and any(line.strip() for line in lines)


def bounded(lines):
    """Stop evidence lines: through redact(), then each cut to STOP_WIDTH characters."""
    return [line[:STOP_WIDTH] for line in redact(lines)]


def stop_matches(lines, hits):
    """The first STOP_MATCHES matched lines, each with STOP_CONTEXT lines above and below (clamped at the edges)."""
    rows = []
    for index in hits[:STOP_MATCHES]:
        low, high = max(0, index - STOP_CONTEXT), min(len(lines), index + STOP_CONTEXT + 1)
        rows.append({'index': index, 'line': bounded([lines[index]])[0], 'context': bounded(lines[low:high])})
    return rows


def stop_evidence(error):
    """The case's `stop` and the driver's <case>-stop.json: the same bounded, redacted fields."""
    return {'pattern': error.pattern, 'lines': error.screen, 'matches': error.matches, 'matchCount': error.match_count}


class TurnBudget:
    """M8: one count per tool across every way a turn starts: agents.create and an accepted agents.send ('rpc'), an
    accepted MCP devbox_agent_send ('mcp') and a prompt typed through tmux (TYPED_PROMPTS, 'tmux'), against one cap per
    tool. A call is refused before it is made when no turn is left; `paths` only says how each turn was taken."""

    PATHS = ('rpc', 'mcp', 'tmux')

    def __init__(self, limits=None):
        self.limits = dict(limits or BUDGET)
        self.turns = {tool: 0 for tool in self.limits}
        self.paths = {path: {tool: 0 for tool in self.limits} for path in self.PATHS}
        self.nested = {tool: 0 for tool in self.limits}

    def check(self, tool, path='rpc'):
        if tool not in self.limits or path not in self.PATHS:
            raise BudgetExceeded('No turn budget for ' + str(tool))
        if self.turns[tool] >= self.limits[tool]:
            raise BudgetExceeded('Turn budget reached for %s (%d, all paths)' % (tool, self.limits[tool]))

    def took(self, tool, path='rpc'):
        self.turns[tool] += 1
        self.paths[path][tool] += 1

    def snapshot(self):
        return {'turns': dict(self.turns), 'paths': {p: dict(v) for p, v in self.paths.items()}, 'nested': dict(self.nested),
                'limits': dict(self.limits)}

    def nest(self, tool):
        if self.nested.get(tool, 0) >= NESTED_BUDGET.get(tool, 0):
            raise BudgetExceeded('Nested run budget reached for ' + str(tool))
        self.nested[tool] += 1
