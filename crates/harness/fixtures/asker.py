"""The MCP client of the fake tools, and the four words they all know:

    call: <name> <JSON>     one call of a tool that was given: `결과: <text>`, or `결과: 없음` without that tool
    calls: [[name, arguments], ...]   all out at once, a `결과:` line each in the order the results come
    shell: <command>        runs it unasked and answers what it printed
    tools                   the names of the tools that were given

The server is started the way the real tool starts it, which the check of the caller is proven against: who is its
parent and what is its standard input (the "Way in" table of PR11's tool facts).

    "pipe"    the tool itself, over pipes (Codex)
    "worker"  a child of the tool that runs the same program, over pipes (agy --process-per-session)
    "socket"  the tool itself, over a socket pair (Claude Code, Pi, the synthetic one)
    "child"   a child of the tool that runs the same program, over a socket pair (OpenCode)

omp starts none: it says each call in a line of its own (`Host`). Only Devbox's server is started, by its name.
"""

import json
import os
import pty
import queue
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time

WORDS = ("call", "calls", "shell", "tools")
OURS = "devbox_delegate_"
# What Codex gives a server of its own environment, beside what the entry names.
CODEX_ENV = ("HOME", "LANG", "PATH", "TERM", "TMPDIR")
NONE = "없음"


def start(shape, argv, env=None, cwd=None):
    """The process, where its lines are written and read, and what ends its input."""
    options = {"stderr": subprocess.DEVNULL, "env": env, "cwd": cwd}
    if shape == "pipe":
        process = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, **options)
        return process, process.stdin, process.stdout, process.stdin.close
    ours, theirs = socket.socketpair()
    try:
        with theirs:
            process = subprocess.Popen(argv, stdin=theirs, stdout=theirs, **options)
    except OSError:
        ours.close()
        raise
    return process, ours.makefile("wb"), ours.makefile("rb"), lambda: ours.shutdown(socket.SHUT_WR)


class Server:
    """One started server. It is greeted beside the tool, which does not wait for it."""

    def __init__(self, shape, command, arguments, env, cwd, codex, observe=None):
        self.observe = observe
        argv = [command, *arguments]
        if shape == "worker":
            argv = [sys.executable, os.path.realpath(__file__), "worker", *argv]
            shape = "pipe"
        elif shape == "child":
            argv = [sys.executable, os.path.realpath(__file__), "serve", *argv]
        self.process, self.input, output, self.end = start(shape, argv, env, cwd)
        self.lock = threading.Lock()
        self.waiting, self.number, self.over, self.listed = {}, 0, False, []
        self.ready = threading.Event()
        threading.Thread(target=self.read, args=(output,), daemon=True).start()
        threading.Thread(target=self.greet, args=(shape, codex), daemon=True).start()

    def greet(self, shape, codex):
        answer = queue.Queue()
        version = "2025-06-18" if codex else "2025-11-25"
        about = {"protocolVersion": version, "capabilities": {},
                 "clientInfo": {"name": "fake-tool", "version": "1"}}
        try:
            self.request("initialize", about, answer)
            message = answer.get()[1]
            # The traces show a tools-capable handshake, not which other versions are refused.
            match message.get("result"):
                case {"protocolVersion": str(), "capabilities": {"tools": dict()},
                      "serverInfo": {"name": str(), "version": str()}} if "error" not in message:
                    pass
                case _:
                    return
            agy = shape == "pipe" and not codex
            notice = {"params": {}} if agy else {}
            self.send({"method": "notifications/initialized", **notice})
            params = {"_meta": {"progressToken": 0}} if codex else notice.get("params")
            self.request("tools/list", params, answer)
            message = answer.get()[1]
            if "error" in message or not isinstance(message.get("result"), dict):
                return
            tools = message["result"].get("tools")
            if isinstance(tools, list):
                self.listed = [tool["name"] for tool in tools if isinstance(tool, dict)
                               and isinstance(tool.get("name"), str) and tool["name"]
                               and isinstance(tool.get("inputSchema"), dict)
                               and tool["inputSchema"].get("type") == "object"]
        finally:
            self.ready.set()

    def read(self, output):
        reason = "Connection closed"
        try:
            with output:
                for line in output:
                    message = json.loads(line)
                    if not isinstance(message, dict) or message.get("jsonrpc") != "2.0":
                        raise ValueError
                    if "method" in message:
                        continue
                    number = message.get("id")
                    if type(number) is not int:
                        raise ValueError
                    if self.observe and number > 2:
                        self.observe(number, text_of(message))
                    with self.lock:
                        waiting = self.waiting.pop(number, None)
                    if waiting:
                        waiting.put((number, message))
        except (ValueError, OSError):
            reason = "Invalid MCP reply"
        finally:
            with self.lock:
                self.over, waiting, self.waiting = True, self.waiting, {}
            for number, one in waiting.items():
                one.put((number, {"error": {"message": reason}}))

    def send(self, message):
        with self.lock:
            try:
                self.input.write((json.dumps({"jsonrpc": "2.0", **message}) + "\n").encode())
                self.input.flush()
            except (OSError, ValueError):  # it is gone, which its reader tells
                pass

    def request(self, method, params, into):
        """Puts the answer into `into` once it comes, with the number that is given back here."""
        with self.lock:
            self.number += 1
            number, over = self.number, self.over
            if not over:
                self.waiting[number] = into
        if over:
            into.put((number, {"error": {"message": "Connection closed"}}))
        else:
            fields = {} if params is None else {"params": params}
            self.send({"id": number, "method": method, **fields})
        return number

    def close(self):
        try:
            self.end()
        except OSError:
            pass


class Injected:
    """The server of one conversation, `None` until one is given."""

    def __init__(self, shape, codex=False):
        self.shape, self.codex, self.server = shape, codex, None

    def take(self, servers, cwd=None, base=None, observe=None):
        """`servers` is {name: {"command", "args", "env"}}, what the tool was just opened with: without ours it has
        none, also when it had one before. `base` are the only variables it hands on."""
        self.close()
        for name, entry in servers.items():
            if name.startswith(OURS):
                kept = os.environ if base is None else {key: os.environ[key] for key in base if key in os.environ}
                env = {**kept, **(entry.get("env") or {})}
                self.server = Server(self.shape, entry["command"], entry.get("args", []), env, cwd, self.codex, observe)

    def names(self):
        server = self.server
        if server is None:
            return []
        server.ready.wait()
        return server.listed

    def begin(self, name, arguments, into):
        return self.server.request("tools/call", {"name": name, "arguments": arguments}, into)

    def cancel(self, numbers):
        server = self.server
        if server:
            for number in numbers:
                with server.lock:
                    waiting = server.waiting.pop(number, None)
                if waiting:
                    waiting.put((number, None))
                if not self.codex:
                    server.send({"method": "notifications/cancelled", "params": {"requestId": number}})

    def close(self):
        if self.server:
            self.server.close()
            self.server = None


class Host:
    """The tools omp is given by `set_host_tools`. `send` writes a line of the tool."""

    PREFIX = "devbox_"

    def __init__(self, send):
        self.send, self.tools, self.waiting, self.number = send, [], {}, 0
        self.lock = threading.Lock()

    def names(self):
        return [name.removeprefix(self.PREFIX) for name in self.tools]

    def begin(self, name, arguments, into):
        with self.lock:
            self.number += 1
            number, call = f"host-{self.number}", f"call_{self.number}_0"
            self.waiting[number] = into
        tool = self.PREFIX + name if self.PREFIX + name in self.tools else name
        self.send({"type": "host_tool_call", "id": number, "toolCallId": call,
                   "toolName": tool, "arguments": arguments})
        return number

    def result(self, line):
        """A `host_tool_result`. One that was called back is dropped."""
        with self.lock:
            into = self.waiting.pop(line.get("id"), None)
        if into:
            # Check the recorded position (omp-basic-1:60), without assuming how omp handles other shapes.
            result = line.get("result")
            if isinstance(result, dict) and "isError" not in result:
                result = {**result, "isError": line.get("isError", False)}
            else:
                result = None
            into.put((line["id"], {"result": result}))

    def cancel(self, numbers):
        for number in numbers:
            with self.lock:
                known = self.waiting.pop(number, None)
            if known:
                known.put((number, None))
                self.send({"type": "host_tool_cancel", "id": f"cancel-{number}", "targetId": number})


def text_of(message):
    if isinstance(message.get("error"), dict):
        return message["error"].get("message", "Invalid MCP reply")
    result = message.get("result")
    if isinstance(result, dict) and isinstance(result.get("isError", False), bool):
        parts = result.get("content")
        if isinstance(parts, list) and parts and all(
                isinstance(part, dict) and part.get("type") == "text" and isinstance(part.get("text"), str)
                for part in parts):
            return "".join(part["text"] for part in parts)
    return "Invalid tool result"


# The fakes can exit without unwinding their turns. Cover the race with spawning a new session.
shell_lock = threading.RLock()
shells = set()
closing = False


def kill_shell(command):
    if command.poll() is None:
        try:
            os.killpg(command.pid, 9)
        except ProcessLookupError:
            pass
    command.wait()


def stop_shells():
    global closing
    with shell_lock:
        closing = True
        for command in shells:
            kill_shell(command)


class Work:
    """One of the words, done beside the tool, which goes on reading its lines. `text` is its answer once `done`
    is set. `terminal`: a command reads a terminal and not /dev/null (Antigravity). `apart`: another program stands
    between the tool's child and the command (OpenCode)."""

    def __init__(self, given, verb, rest, cwd=None, terminal=False, apart=False, ready=None):
        self.ready = ready or os.getenv("DEVBOX_FAKE_TURN_READY")
        self.given, self.cwd, self.terminal, self.apart = given, cwd, terminal, apart
        self.text, self.done = "", threading.Event()
        self.lock, self.stopped, self.out, self.command = threading.Lock(), False, [], None
        threading.Thread(target=self.run, args=(verb, rest), daemon=True).start()

    def run(self, verb, rest):
        try:
            self.text = getattr(self, f"word_{verb}")(rest)
        except (OSError, ValueError, KeyError, TypeError, AttributeError):
            self.text = "결과: Invalid tool request"
        finally:
            self.done.set()

    def cancel(self):
        """The turn was stopped."""
        with self.lock:
            self.stopped = True
            self.given.cancel(self.out)
            if self.command:
                kill_shell(self.command)

    def ask(self, calls):
        """A line for each, in the order their results come; those of no tool that was given come first."""
        if self.ready:
            deadline = time.monotonic() + 30
            while not os.path.exists(self.ready):
                if self.stopped or time.monotonic() >= deadline:
                    return "Turn was not observed"
                time.sleep(0.01)
        names, into, said, out = self.given.names(), queue.Queue(), [], 0
        for name, arguments in calls:
            with self.lock:
                if self.stopped:
                    return ""
                if name in names:
                    self.out.append(self.given.begin(name, arguments, into))
                    out += 1
                else:
                    said.append(f"결과: {NONE}")
        for _ in range(out):
            number, message = into.get()
            with self.lock:
                self.out.remove(number)
                if self.stopped:
                    return ""
            said.append(f"결과: {text_of(message)}")
        return "\n".join(said)

    def word_call(self, rest):
        name, _, arguments = rest.partition(" ")
        return self.ask([(name, json.loads(arguments or "{}"))])

    def word_calls(self, rest):
        return self.ask(json.loads(rest))

    def word_tools(self, _):
        return f"결과: {', '.join(self.given.names()) or NONE}"

    def word_shell(self, command):
        argv = ["bash", "-c", command]
        if self.apart:
            # A program of the tool that runs the same file starts another one, which starts the command.
            argv = [sys.executable, os.path.realpath(__file__), "shell", command]
        ends = pty.openpty() if self.terminal else ()
        try:
            with tempfile.TemporaryFile() as output:
                with self.lock, shell_lock:
                    if self.stopped or closing:
                        return ""
                    self.command = subprocess.Popen(
                        argv, cwd=self.cwd, stdin=ends[1] if ends else subprocess.DEVNULL, stdout=output,
                        stderr=subprocess.STDOUT, start_new_session=True)
                    shells.add(self.command)
                try:
                    self.command.wait()
                finally:
                    with shell_lock:
                        shells.discard(self.command)
                output.seek(0)
                return output.read().decode(errors="replace")
        finally:
            for end in ends:
                os.close(end)


def from_extension(path):
    """Recognize just Devbox's generated function, without executing arbitrary JS (s_pi.py)."""
    with open(path, encoding="utf-8") as file:
        match = re.fullmatch(r"\s*export\s+default\s+function\s*\(\s*pi\s*\)\s*\{\s*"
                             r"pi\.registerMcpServer\((.*)\)\s*;?\s*\}\s*", file.read(), re.S)
    if not match:
        return {}
    try:
        # The generated object may have bare keys. Leave all JSON strings intact.
        values = re.sub(r'"(?:[^"\\]|\\.)*"|(\w+)(?=\s*:)',
                        lambda m: json.dumps(m[1]) if m[1] else m[0], match[1])
        name, entry = json.loads("[" + values + "]")
    except ValueError:
        return {}
    if (isinstance(name, str) and isinstance(entry, dict) and entry.get("exposure") == "direct"
            and isinstance(entry.get("command"), str) and isinstance(entry.get("args"), list)
            and all(isinstance(arg, str) for arg in entry["args"])):
        return {name: entry}
    return {}


def serve(shape, argv):
    """The intermediate process starts the server and carries the lines both ways."""
    process, to, back, end = start(shape, argv)

    def carry(source, target):
        for line in source:
            target.write(line)
            target.flush()

    returned = threading.Thread(target=carry, args=(back, sys.stdout.buffer), daemon=True)
    returned.start()
    carry(sys.stdin.buffer, to)
    end()
    returned.join(5)
    process.wait(5)


if __name__ == "__main__":
    if sys.argv[1] == "serve":
        serve("socket", sys.argv[2:])
    elif sys.argv[1] == "worker":
        serve("pipe", sys.argv[2:])
    else:
        # "shell": `sh` stays as the parent of the command, as another program does in OpenCode.
        sys.exit(subprocess.run(["sh", "-c", 'bash -c "$1"; exit $?', "sh", sys.argv[2]]).returncode)
