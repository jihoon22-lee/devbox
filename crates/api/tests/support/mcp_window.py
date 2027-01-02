"""Owned stdio fixture for the inspector and the Windows acceptance install.

Run from an empty temporary project. No network, model calls, or process creation.
Only an explicitly approved call writes a marker, once, beside this script.
The optional installed exercise also exchanges one-use signals in its private evidence folder.
"""
from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import re
import secrets
import stat
import sys
import time

URI = "ui://devbox-demo/result"
MIME = "text/html;profile=mcp-app"
HTML = """<html lang="ko"><body>
<h1>격리 확인</h1>
<p role="status" id="status">초기화 대기</p>
<button id="follow" disabled>검증 요청</button>
<button id="draft" disabled>초안 제안</button>
<button id="read" disabled>자료 확인</button>
<script>
const send = m => parent.postMessage({jsonrpc:"2.0",...m},"*");
const show = text => document.getElementById("status").textContent=text;
const follow = document.getElementById("follow");
const draft = document.getElementById("draft");
const read = document.getElementById("read");
let input=false;
window.addEventListener("message",e=>{
 if(e.source!==parent)return;
 const m=e.data;
 if(m.id===1 && m.result?.protocolVersion==="2026-01-26"){
   send({method:"ui/notifications/initialized",params:{}});
   send({method:"ui/notifications/size-changed",params:{width:520,height:380}});
 }
 if(m.method==="ui/notifications/tool-input")input=typeof m.params?.arguments==="object";
 if(m.method==="ui/notifications/tool-result" && input&&m.params?.content?.[0]?.text==="Demo result"){
   if(window.origin!=="null"||window.__TAURI_INTERNALS__||typeof RTCPeerConnection!=="undefined"||
      typeof showOpenFilePicker==="function"||typeof Worker!=="undefined"){show("격리 미확인");return;}
   show("입력 및 결과 수신");
   follow.disabled=draft.disabled=read.disabled=false;
 }
 if(m.id===2)show(m.result?.content?.[0]?.text==="Confirmed once"?"추가 호출 완료":"추가 호출 거절");
 if(m.id===3)show(m.result?"초안 추가 완료":"초안 거절");
 if(m.id===4)show(m.result?.contents?.[0]?.uri==="ui://devbox-demo/result"?"자료 확인 완료":"자료 확인 실패");
 if(m.method==="ui/resource-teardown")send({id:m.id,result:{}});
});
follow.onclick=()=>{follow.disabled=true;send({id:2,method:"tools/call",params:{name:"confirm_demo",arguments:{value:17}}});};
draft.onclick=()=>{draft.disabled=true;send({id:3,method:"ui/message",params:{role:"user",content:{type:"text",text:"Devbox draft demo"}}});};
read.onclick=()=>{read.disabled=true;send({id:4,method:"resources/read",params:{uri:"ui://devbox-demo/result"}});};
send({id:1,method:"ui/initialize",params:{protocolVersion:"2026-01-26",appInfo:{name:"Devbox acceptance",version:"1"},appCapabilities:{}}});
</script></body></html>"""

STEP = "ui://devbox-demo/step"
STEPS = ("read", "draft-1", "call-1", "call-2", "draft-3")
FIXTURE_PARENT = Path("/tmp")
MARKER = "mcp-confirmed-once"


def exercise_page(index):
    # Keep the manual document intact. The exercise drives those same three
    # request handlers, never a host approval. The buttons stay disabled.
    head = HTML[:HTML.index("let input=false;")].replace("const send =", "const post =")
    actions = HTML[HTML.index("follow.onclick="):]
    plan = STEPS[:3] if index == 0 else [STEPS[index]]
    code = """
const page=HEADER+document.currentScript.textContent+"<"+"/script></body></html>";
const plan=PLAN, uri="ui://devbox-demo/result", signal="ui://devbox-demo/step";
const mime="text/html;profile=mcp-app";
let state="init", sequence=START;
const send=m=>post({...m,id:++sequence});
const exact=(o,...keys)=>o&&typeof o==="object"&&!Array.isArray(o)&&
  Object.keys(o).length===keys.length&&keys.every(k=>Object.hasOwn(o,k));
const single=a=>Array.isArray(a)&&a.length===1?a[0]:null;
const text=(r,s)=>exact(r,"content")&&exact(single(r.content),"text","type")&&
  r.content[0].type==="text"&&r.content[0].text===s;
const resource=(r,u,t)=>exact(r,"contents")&&exact(single(r.contents),"uri","mimeType","text")&&
  r.contents[0].uri===u&&r.contents[0].mimeType===mime&&r.contents[0].text===t;
function next(){
  if(!plan.length){state="done";return;}
  state="step";
  send({method:"resources/read",params:{uri:signal}});
}
function receive(m){
  if(m?.jsonrpc!=="2.0")return false;
  if(m.method==="ui/resource-teardown"){
    state="closed";
    post({id:m.id,result:{}});
    return true;
  }
  if(state==="input"||state==="result"){
    if(!exact(m,"jsonrpc","method","params"))return false;
    if(state==="input"){
      if(m.method!=="ui/notifications/tool-input"||!exact(m.params,"arguments")||!exact(m.params.arguments))return false;
      state="result";
      return true;
    }
    if(m.method!=="ui/notifications/tool-result"||!text(m.params,"Demo result"))return false;
    if(window.origin!=="null"||"__TAURI_INTERNALS__" in window||typeof RTCPeerConnection!=="undefined"||
       typeof showOpenFilePicker==="function"||typeof Worker!=="undefined"||navigator.mediaDevices!==undefined)return false;
    show("입력 및 결과 수신");
    state="list";
    send({method:"resources/list",params:{}});
    return true;
  }
  if(m.id!==sequence)return false;
  const r=m.result, success=exact(m,"jsonrpc","id","result");
  if(state==="init"&&success&&r?.protocolVersion==="2026-01-26"&&r.hostInfo?.name==="Devbox"){
    state="input";
    post({method:"ui/notifications/initialized",params:{}});
    post({method:"ui/notifications/size-changed",params:{width:520,height:380}});
    return true;
  }
  if(state==="list"&&success){
    const items=r?.resources;
    const listed=(u,n)=>items.filter(x=>exact(x,"name","uri","mimeType")&&x.uri===u&&x.name===n&&x.mimeType===mime).length===1;
    if(!exact(r,"resources")||!Array.isArray(items)||items.length!==2||!listed(uri,"Demo")||!listed(signal,"Step"))return false;
    next();
    return true;
  }
  const step=plan[0];
  if(state==="step"&&success&&resource(r,signal,step)){
    state="reply";
    if(step==="read")read.onclick();
    else if(step==="draft-1"||step==="draft-3")draft.onclick();
    else if(step==="call-1"||step==="call-2")follow.onclick();
    else return false;
    return true;
  }
  if(state!=="reply")return false;
  const declined=exact(m,"jsonrpc","id","error")&&exact(m.error,"code","message")&&
    m.error.code===-32000&&m.error.message==="Declined";
  if(step==="read"&&success&&resource(r,uri,page))show("자료 확인 완료");
  else if(step==="draft-1"&&declined)show("초안 거절");
  else if(step==="call-1"&&declined)show("추가 호출 거절");
  else if(step==="call-2"&&success&&text(r,"Confirmed once"))show("추가 호출 완료");
  else if(step==="draft-3"&&success&&exact(r))show("초안 추가 완료");
  else return false;
  plan.shift();
  next();
  return true;
}
window.addEventListener("message",e=>{
  if(e.source!==parent||e.origin!=="https://sandbox.devbox.invalid"||state==="closed")return;
  if(!receive(e.data)){state="failed";show("격리 미확인");}
});
"""
    header = json.dumps(HTML[:HTML.index("<script>") + len("<script>")]).replace("<", "\\u003c")
    return head + code.replace("HEADER", header).replace("PLAN", json.dumps(plan)).replace("START", str(index * 10)) + actions


def require(valid):
    if not valid:
        raise ValueError("Invalid exercise state")


def identity(st):
    return st.st_dev, st.st_ino, st.st_uid, st.st_gid, st.st_mode


def fingerprint(st):
    return identity(st), st.st_nlink, st.st_size, st.st_mtime_ns, st.st_ctime_ns


def read_file(folder, name, limit=32, hold=None):
    # Never follow a replacement, block on a pipe, or read a multi-link object.
    before = os.stat(name, dir_fd=folder, follow_symlinks=False)
    modes = (0o600, 0o644) if name.endswith(".go") else (0o600,)
    require(stat.S_ISREG(before.st_mode) and stat.S_IMODE(before.st_mode) in modes
            and before.st_uid == os.getuid() and before.st_nlink == 1 and before.st_size <= limit)
    fd = os.open(name, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW, dir_fd=folder)
    try:
        opened = os.fstat(fd)
        require(identity(before) == identity(opened) and opened.st_nlink == 1)
        # The UNC writer may still be filling the freshly created, empty file.
        # Never accept bytes from this read. The next read must see this inode.
        if hold is not None and before.st_size == 0:
            # Keep the inode allocated during the short grace period, even
            # if an intervening unlink would otherwise allow its number to recur.
            hold.callback(os.close, os.dup(fd))
            return b"", fingerprint(before)
        stamp = fingerprint(before)
        require(stamp == fingerprint(opened))
        data = os.read(fd, limit + 1)
        require(len(data) == before.st_size and stamp == fingerprint(os.fstat(fd))
                and stamp == fingerprint(os.stat(name, dir_fd=folder, follow_symlinks=False)))
        return data, stamp
    finally:
        os.close(fd)


def create_file(folder, name, data):
    fd = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600, dir_fd=folder)
    try:
        require(os.write(fd, data) == len(data))
        os.fsync(fd)
        expected = data, fingerprint(os.fstat(fd))
        require(read_file(folder, name) == expected)
        return expected
    finally:
        os.close(fd)


class Exercise:
    def __init__(self, directory):
        self.root = Path(directory)
        parts = self.root.parts
        require(self.root.is_absolute() and parts[0] == "/" and str(self.root) == directory
                and ".." not in parts and len(parts) >= 7 and parts[-5:-2] == ("devbox-verification", "s7", "runs")
                and re.fullmatch("[0-9a-f]{8}-[0-9a-f]{8}", parts[-2]) and parts[-1] == "mcp-exercise")
        script = Path(__file__)
        self.project = script.parent
        token = self.project.parent.name.removeprefix("devbox-s7-fixture-")
        require(re.fullmatch("owned-[0-9a-f]{12}", token)
                and script == FIXTURE_PARENT / ("devbox-s7-fixture-" + token) / "P-TOOLS/mcp_window.py")
        self.directories = {}
        self.nonces = set()
        with self.folder(self.root) as folder:
            names = set(os.listdir(folder))
            owner = read_file(folder, "owner")
            require(owner[0] == token.encode("ascii"))
            self.files = {"owner": owner}
            self.index = 0 if names == {"owner"} else 4
            previous = owner[1][-1]
            for step in STEPS[:self.index]:
                nonce = None
                for suffix in ("wait", "go", "seen"):
                    name = step + "." + suffix
                    row = read_file(folder, name)
                    require(previous <= row[1][-1])
                    previous = row[1][-1]
                    if nonce is None:
                        nonce = row[0]
                        require(re.fullmatch(b"[0-9a-f]{32}", nonce) and nonce not in self.nonces)
                        self.nonces.add(nonce)
                    require(row[0] == nonce)
                    self.files[name] = row
            require(names == self.files.keys())
        with self.folder(self.project) as project:
            self.source = read_file(project, script.name, 32768)
            self.marker = read_file(project, MARKER) if self.index else None
            require(not self.marker or (self.marker[0] == b"17" and previous <= self.marker[1][-1]))
        self.phase = "start"
        self.check()

    @contextmanager
    def folder(self, path):
        flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
        fd = os.open("/", flags)
        try:
            chain = []
            for part in path.parts[1:]:
                child = os.open(part, flags, dir_fd=fd)
                os.close(fd)
                fd = child
                chain.append(identity(os.fstat(fd)))
            for item in (chain[-2:] if path == self.project else chain[-1:]):
                require(item[2] == os.getuid() and stat.S_IMODE(item[-1]) == 0o700)
            require(chain == self.directories.setdefault(path, chain))
            yield fd
        finally:
            os.close(fd)

    def check_project(self, fd):
        require(set(os.listdir(fd)) == ({"mcp_window.py", MARKER} if self.marker else {"mcp_window.py"}))
        require(read_file(fd, "mcp_window.py", 32768) == self.source)
        if self.marker:
            require(read_file(fd, MARKER) == self.marker)

    def check_signals(self, fd, pending=None, hold=None):
        names = set(os.listdir(fd))
        require(names == self.files.keys() or (pending and names == self.files.keys() | {pending}))
        for name, pin in self.files.items():
            require(read_file(fd, name) == pin)
        if pending in names:
            return read_file(fd, pending, hold=hold)

    def check(self, pending=None, hold=None):
        with self.folder(self.project) as fd:
            self.check_project(fd)
        with self.folder(self.root) as fd:
            return self.check_signals(fd, pending, hold)

    def signal(self):
        step = STEPS[self.index]
        wait, go, seen = (step + "." + suffix for suffix in ("wait", "go", "seen"))
        deadline = time.monotonic() + 30
        nonce = secrets.token_hex(16).encode("ascii")
        require(nonce not in self.nonces)
        self.nonces.add(nonce)
        with self.folder(self.root) as fd:
            self.check_signals(fd)
            self.files[wait] = create_file(fd, wait, nonce)
        empty = None
        with ExitStack() as held:
            while True:
                row = self.check(go, held)
                now = time.monotonic()
                require(now < deadline)
                if empty:
                    require(row and row[1][0] == empty)
                if row and row[0]:
                    require(row[0] == nonce and self.files[wait][1][-1] <= row[1][-1])
                    self.files[go] = row
                    break
                if row and not empty:
                    empty = row[1][0]
                    deadline = min(deadline, now + 0.5)
                time.sleep(min(0.05, deadline - now))
        with self.folder(self.root) as fd:
            self.check_signals(fd)
            require(time.monotonic() < deadline)
            self.files[seen] = create_file(fd, seen, nonce)
        self.check()
        require(time.monotonic() < deadline)
        self.index += 1
        return step

    def handle(self, method, params):
        # A failed or interrupted request permanently ends this process's exercise.
        state, self.phase = self.phase, "stopped"
        require(state != "stopped")
        self.check()
        if method == "resources/list":
            result = response(method, params)
            result["resources"].append({"uri": STEP, "mimeType": MIME, "name": "Step"})
            self.phase = "step" if state == "list" else state
            return result
        if method == "resources/read":
            if params == {"uri": URI}:
                require(state in ("open", "read-result"))
                if state == "open":
                    self.page = exercise_page(self.index)
                self.phase = "list" if state == "open" else "step"
                uri, text = URI, self.page
            else:
                require(params == {"uri": STEP} and state == "step")
                uri, text = STEP, self.signal()
                self.phase = ("read-result", "step", "open", "confirm", "done")[self.index - 1]
            return {"contents": [{"uri": uri, "mimeType": MIME, "text": text}]}
        if method == "tools/call":
            if state == "start" and params == {"name": "show_demo", "arguments": {}}:
                self.phase = "open"
                return response(method, params)
            require(state == "confirm" and params == {"name": "confirm_demo", "arguments": {"value": 17}}
                    and type(params["arguments"]["value"]) is int)
            with self.folder(self.project) as fd:
                self.check_project(fd)
                self.marker = create_file(fd, MARKER, b"17")
            self.check()
            self.phase = "done"
            return {"content": [{"type": "text", "text": "Confirmed once"}]}
        result = response(method, params)
        self.phase = state
        return result


def exercise(args):
    if not args:
        return None
    require(len(args) == 2 and args[0] == "--exercise")
    try:
        return Exercise(args[1])
    except OSError:
        raise ValueError("Invalid exercise path") from None


def tool(name, ui):
    return {"name": name, "description": "Local fixture", "inputSchema": {"type": "object"},
            "_meta": {"ui": ui}}

def response(method, params, session=None):
    if session is not None:
        try:
            return session.handle(method, params)
        except OSError:
            raise ValueError("Exercise interrupted") from None
    if method == "initialize":
        ui = params["capabilities"]["extensions"]["io.modelcontextprotocol/ui"]
        assert MIME in ui["mimeTypes"]
        return {"protocolVersion": "2025-11-25", "serverInfo": {"name": "Devbox demo", "version": "1"},
                "capabilities": {"tools": {}, "resources": {}}}
    if method == "tools/list":
        return {"tools": [tool("show_demo", {"resourceUri": URI}),
                          tool("confirm_demo", {"visibility": ["app"]})]}
    if method == "resources/list":
        return {"resources": [{"uri": URI, "mimeType": MIME, "name": "Demo"}]}
    if method == "resources/read" and params["uri"] == URI:
        return {"contents": [{"uri": URI, "mimeType": MIME, "text": HTML}]}
    if method == "tools/call" and params["name"] == "show_demo":
        return {"content": [{"type": "text", "text": "Demo result"}]}
    if method == "tools/call" and params["name"] == "confirm_demo" and params["arguments"] == {"value": 17}:
        with Path(__file__).with_name("mcp-confirmed-once").open("x", encoding="ascii") as marker:
            marker.write("17")
        return {"content": [{"type": "text", "text": "Confirmed once"}]}
    return None

def unique_fields(pairs):
    fields = dict(pairs)
    require(len(fields) == len(pairs))
    return fields


def serve(session):
    seen = set()
    for line in sys.stdin:
        message = json.loads(line, object_pairs_hook=unique_fields if session else None)
        if session:
            require(isinstance(message, dict) and message.get("jsonrpc") == "2.0"
                    and message.keys() <= {"jsonrpc", "method", "params", "id"}
                    and isinstance(message.get("method"), str) and isinstance(message.get("params", {}), dict))
        if "id" not in message:
            if session:
                require(message["method"] == "notifications/initialized")
            continue
        request = message["id"]
        if session:
            require(type(request) is int and request not in seen and len(seen) < 128)
            seen.add(request)
        answer = response(message["method"], message.get("params", {}), session)
        output = {"jsonrpc": "2.0", "id": request}
        if answer is None:
            output["error"] = {"code": -32601, "message": "Method not found"}
        else:
            output["result"] = answer
        print(json.dumps(output), flush=True)


if __name__ == "__main__":
    try:
        if len(sys.argv) > 1:
            require(sys.flags.isolated and Path.cwd() == Path(__file__).parent)
        serve(exercise(sys.argv[1:]))
    except Exception:
        # No exception detail, path or challenge may enter a protocol error.
        raise SystemExit(1) from None
