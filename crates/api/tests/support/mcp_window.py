"""Owned stdio fixture for the inspector and the Windows acceptance install.

Run from an empty temporary project. No network, model calls, or process creation.
Only an explicitly approved call writes a marker, once, beside this script.
"""
from pathlib import Path
import json
import sys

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

def tool(name, ui):
    return {"name": name, "description": "Local fixture", "inputSchema": {"type": "object"},
            "_meta": {"ui": ui}}

def response(method, params):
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

for line in sys.stdin:
    message = json.loads(line)
    if "id" not in message:
        continue
    answer = response(message["method"], message.get("params", {}))
    output = {"jsonrpc": "2.0", "id": message["id"]}
    if answer is None:
        output["error"] = {"code": -32601, "message": "Method not found"}
    else:
        output["result"] = answer
    print(json.dumps(output), flush=True)
