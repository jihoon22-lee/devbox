# A short MCP server with one tool, `ping`, in the place of `devbox agent-tools`: ping.py LOG. It writes down who
# started it and what its standard input is, and every message. `ping` answers "text" (or pong) after "wait" seconds.
import json
import os
import socket
import struct
import sys
import threading
import time

LOG = sys.argv[1]
lock = threading.Lock()


def note(**entry):
    with lock, open(LOG, "a", encoding="utf-8") as file:
        file.write(json.dumps(entry) + "\n")


def link(pid, fd):
    try:
        return os.readlink(f"/proc/{pid}/fd/{fd}")
    except OSError:
        return ""


def parent_of(pid):
    with open(f"/proc/{pid}/stat", encoding="utf-8") as file:
        return int(file.read().rsplit(") ", 1)[1].split()[1])


def writes(pid, pipe):
    """Whether this process holds the writing end of the pipe."""
    try:
        for fd in os.listdir(f"/proc/{pid}/fd"):
            if link(pid, fd) == pipe:
                with open(f"/proc/{pid}/fdinfo/{fd}", encoding="utf-8") as file:
                    if int(file.read().split("flags:")[1].split()[0], 8) & 3:
                        return True
    except OSError:
        pass
    return False


def feeder(stdin):
    """Who holds the other end of the standard input."""
    if stdin.startswith("socket:"):
        with socket.socket(fileno=os.dup(0)) as end:
            return [struct.unpack("3i", end.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[0]]
    others = (int(name) for name in os.listdir("/proc") if name.isdigit() and int(name) != os.getpid())
    return [pid for pid in others if stdin.startswith("pipe:") and writes(pid, stdin)]


def send(message):
    with lock:
        print(json.dumps({"jsonrpc": "2.0", **message}), flush=True)


def answer(message):
    given = message["params"].get("arguments", {})
    time.sleep(given.get("wait", 0))
    send({"id": message["id"], "result": {"content": [{"type": "text", "text": given.get("text", "pong")}]}})


parent = os.getppid()
grandparent = parent_of(parent)
stdin = link(os.getpid(), 0)
note(start={"pid": os.getpid(), "parent": parent, "grandparent": grandparent, "stdin": stdin.split(":")[0],
            "feeder": feeder(stdin), "exe": os.readlink(f"/proc/{parent}/exe"),
            "grandExe": os.readlink(f"/proc/{grandparent}/exe")})
for line in sys.stdin:
    message = json.loads(line)
    note(received=message)
    method = message.get("method")
    if "id" not in message:
        continue
    if method == "initialize":
        send({"id": message["id"], "result": {"protocolVersion": message["params"]["protocolVersion"],
              "capabilities": {"tools": {}}, "serverInfo": {"name": "ping", "version": "1"}}})
    elif method == "tools/list":
        send({"id": message["id"], "result": {"tools": [{"name": sys.argv[2] if len(sys.argv) > 2 else "ping", "inputSchema": {"type": "object"}}]}})
    elif method == "tools/call":
        threading.Thread(target=answer, args=(message,), daemon=True).start()
    else:
        send({"id": message["id"], "error": {"code": -32601, "message": "no such method"}})
