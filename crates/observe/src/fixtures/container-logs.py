#!/usr/bin/python3
import os, sys, signal
from pathlib import Path
root=Path(__file__).parent
modes=['history','live','idle','eof','failure','tabs','closed','args']
if sys.argv[1]=='inspect':
    print('%064x' % modes.index(sys.argv[-1]))
    sys.exit(0)
# Publish only a complete PID, even if the stream is closed during startup.
pending=root/f'pid.{os.getpid()}'
pending.write_text(str(os.getpid()))
pending.replace(root/'pid')
assert sys.argv[1:3] == ['logs', '--timestamps'], sys.argv
assert len(sys.argv[-1]) == 64
mode=modes[int(sys.argv[-1],16)]
if mode in ['idle','live']:
    if mode == 'live': os.write(1,b'2026-01-01T00:00:01Z '+b'x'*1000000+b'\n')
    signal.pause()
elif mode == 'closed':
    os.write(1,b'2026-01-01T00:00:01Z a\n2026-01-01T00:00:02Z b\n2026-01-01T00:00:03Z c\n')
    os.close(1)
    os.close(2)
    (root/'closed').touch()
    signal.pause()
elif mode == 'failure': sys.exit(1)
elif mode == 'args': (root/'args').write_text(' '.join(sys.argv[1:-1]))
elif mode == 'tabs':
    os.write(1,b'2026-01-01T00:00:01Z hello\tworld\n2026-01-01T00:00:02Z hello\twide\tworld\n')
    os.write(2,b'2026-01-01T00:00:03Z final\n')
else:
    out=b'2026-01-01T00:00:01Z a\n2026-01-01T00:00:02Z b\n2026-01-01T00:00:03Z c\n2026-01-01T00:00:03Z d\n'
    err=b'2026-01-01T00:00:03Z e\n2026-01-01T00:00:04Z f\n'
    toggle=root/'toggle'
    if toggle.exists():
        os.write(2,err); os.write(1,out); toggle.unlink()
    else:
        os.write(1,out); os.write(2,err); toggle.touch()
