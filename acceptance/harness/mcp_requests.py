"""Bind the five requests from the synthetic app to a single installed run.

These receipts only authorize the fixture to ask a question. They cannot
substitute for the main-window decisions, output markers or cleanup proof.
"""
import os
from pathlib import Path
import re
import stat


REQUESTS = ('read', 'draft-1', 'call-1', 'call-2', 'draft-3')
OBSERVED = ('resource', 'draftDenied', 'callDenied', 'approved', 'draftAdded')
WAIT = ('result', 'isolated', 'resource', 'returned', 'chat')
READY = ('isolated', 'resource', 'draftDenied', 'returned', 'chat')
PROOF = ('wait', 'go', 'seen')


def identity(st):
    return st.st_dev, st.st_ino


def directory(path):
    st = path.lstat()
    if (not stat.S_ISDIR(st.st_mode) or st.st_uid != os.getuid()
            or path.resolve(strict=True) != path):
        raise ValueError('Unowned request evidence')
    return identity(st)


def record(fd, name):
    before = os.stat(name, dir_fd=fd, follow_symlinks=False)
    if not stat.S_ISREG(before.st_mode):
        raise ValueError('Unexpected record type')
    handle = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=fd)
    try:
        st = os.fstat(handle)
        modes = (0o600, 0o644) if name.endswith('.go') else (0o600,)
        if (not os.path.samestat(before, st) or before.st_ctime_ns != st.st_ctime_ns
                or not stat.S_ISREG(st.st_mode) or st.st_nlink != 1 or st.st_uid != os.getuid()
                or stat.S_IMODE(st.st_mode) not in modes or st.st_size > 32):
            raise ValueError('Unowned request record')
        data = os.read(handle, 33)
        after = os.stat(name, dir_fd=fd, follow_symlinks=False)
        if (len(data) != st.st_size or not os.path.samestat(st, after)
                or st.st_ctime_ns != after.st_ctime_ns):
            raise ValueError('Request record changed while reading')
        return identity(st), data, st.st_ctime_ns
    finally:
        os.close(handle)


class Exercise:
    """Retain the private evidence, including a failed or partial request."""

    def __init__(self, evidence, token):
        if not re.fullmatch('owned-[0-9a-f]{12}', token):
            raise ValueError('Invalid exercise owner')
        self.owner = token.encode('ascii')
        self.base = Path(evidence)
        self.directory = self.base / 'mcp-exercise'
        self.base_id = directory(self.base)
        parent = os.open(self.base, os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY)
        try:
            if identity(os.fstat(parent)) != self.base_id:
                raise ValueError('Replaced run')
            os.mkdir('mcp-exercise', 0o700, dir_fd=parent)
            child = os.open('mcp-exercise', os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY, dir_fd=parent)
            try:
                self.dir_id = identity(os.fstat(child))
                self._check(child)
                flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW
                with os.fdopen(os.open('owner', flags, 0o600, dir_fd=child), 'wb') as stream:
                    stream.write(self.owner)
                    stream.flush()
                    os.fsync(stream.fileno())
                    st = os.fstat(stream.fileno())
                    self.pin = (identity(st), self.owner, st.st_ctime_ns)
                if os.listdir(child) != ['owner'] or record(child, 'owner') != self.pin:
                    raise ValueError('Unexpected records in new exercise')
                self._check(child)
            finally:
                os.close(child)
        finally:
            os.close(parent)

    def _check(self, fd):
        st = os.fstat(fd)
        if (identity(st) != self.dir_id or stat.S_IMODE(st.st_mode) != 0o700
                or directory(self.base) != self.base_id or directory(self.directory) != self.dir_id):
            raise ValueError('Changed exercise directory')

    def verify(self, checks, *, opening=False, reconnecting=False):
        fd = os.open(self.directory, os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY)
        try:
            self._check(fd)
            first = self._records(fd, checks)
            self._check(fd)
            if first != self._records(fd, checks):
                raise ValueError('Exercise changed during verification')
            self._check(fd)
            # Only the helper can see the opening and reconnection phases.
            # A resource request may already be in flight during an open.
            if opening:
                index = 4 if checks['chat'] else 3 if checks['returned'] else 0
                if len(first) > index * len(PROOF) + 1:
                    raise ValueError('Released before the browser was verified')
            if reconnecting and len(first) > 4 * len(PROOF):
                raise ValueError('Requested before the last view was opened')
            return list(REQUESTS[:len(first) // len(PROOF)])
        finally:
            os.close(fd)

    def _records(self, fd, checks):
        if record(fd, 'owner') != self.pin:
            raise ValueError('Changed exercise owner')
        entries = set(os.listdir(fd))
        entries.remove('owner')
        order = [request + '.' + kind for request in REQUESTS for kind in PROOF]
        if entries != set(order[:len(entries)]):
            raise ValueError('Out-of-order request')
        tickets = set()
        rows = []
        previous = self.pin[2]
        for i, name in enumerate(order[:len(entries)]):
            row = record(fd, name)
            if row[2] < previous:
                raise ValueError('Request evidence was reordered')
            previous = row[2]
            if not re.fullmatch(b'[a-f0-9]{32}', row[1]):
                raise ValueError('Invalid request identifier')
            if i % len(PROOF) == 0:
                if row[1] in tickets:
                    raise ValueError('Reused request identifier')
                tickets.add(row[1])
            elif rows[-1][1] != row[1]:
                raise ValueError('Mismatched request identifier')
            rows.append(row)
        for i, (waiting, before, after) in enumerate(zip(WAIT, READY, OBSERVED)):
            if checks[after] and len(rows) < len(PROOF) * (i + 1):
                raise ValueError('Claim without a matching request')
            if not checks[waiting] and len(rows) > len(PROOF) * i:
                raise ValueError('Early request')
            if not checks[before] and len(rows) > len(PROOF) * i + 1:
                raise ValueError('Released before the previous result was verified')
        return rows
