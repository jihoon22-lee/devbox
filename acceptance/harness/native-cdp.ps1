param(
  [ValidateSet('targets','invoke','sc10','draft')][string]$Action,
  [string]$Ownership, [int]$Port=0,
  [ValidateSet('update_status','update_check','update_download','update_install_summary','update_install_confirm')][string]$Command,
  [long]$Generation=-1, [long]$ConfirmationId=-1, [int]$TimeoutMs=15000
)
# Owned accept WebView2 only: exact process, loopback listener and bounded CDP waits. Pure ASCII.
# Updates use the five Settings commands. SC10 uses two owned popouts and the pinned terminal probe.
# DRAFT requires its own fresh approval. Owned teardown proves the port closed.
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=New-Object Text.UTF8Encoding
$m=Get-Content -LiteralPath $Ownership -Raw -Encoding UTF8 | ConvertFrom-Json
if ($m.channel -ne 'accept' -or $m.nativePreflight.acceptAbsent -ne $true -or $m.token -notmatch '^owned-[0-9a-f]{12}$') {throw 'Owned accept preflight required'}
$local=[Environment]::GetFolderPath('LocalApplicationData')
$install=$m.nativePreflight.installPath
if ($install -notmatch ('^'+[regex]::Escape($local)+'\\DevboxAccept-s7-[a-z0-9-]+$')) {throw 'Unexpected owned install path'}
if ($Port -lt 1024 -or $Port -gt 65535) {throw 'Owned debug port out of range'}
if ($TimeoutMs -lt 1000 -or $TimeoutMs -gt 60000) {throw 'Reply timeout out of range'}
$native=Get-Content -LiteralPath (Join-Path (Split-Path $Ownership) ('native-'+$m.token+'.json')) -Raw -Encoding UTF8 | ConvertFrom-Json
$exe=Join-Path $install 'Devbox.exe'
$owners=@($native.processes | Where-Object { $_ -and [int]$_.cdpPort -eq $Port -and $_.executable -ieq $exe } | ForEach-Object {
  $p=Get-Process -Id $_.pid -ErrorAction SilentlyContinue
  if ($p -and $p.Path -ieq $exe -and $p.StartTime.ToUniversalTime().ToString('o') -eq $_.startedUtc) { $p.Id }
})
if ($owners.Count -ne 1) {throw 'The debug port does not belong to exactly one running owned app'}
if ($Action -eq 'draft' -or $m.draftProbe) {
  $review=Get-Content -LiteralPath (Join-Path (Split-Path $Ownership) 'review-approval-used.json') -Raw -Encoding UTF8 | ConvertFrom-Json
  $runs=@($native.processes | Where-Object { $_.cdpPort })
  if ($Action -cne 'draft' -or $Command -or $Generation -ne -1 -or $ConfirmationId -ne -1 -or $TimeoutMs -ne 15000 -or
      $m.sourceSha -isnot [string] -or $m.sourceSha -cnotmatch '\A[0-9a-f]{40}\z' -or
      $m.draftProbe -isnot [bool] -or !$m.draftProbe -or $m.mode -cne 'windows' -or $m.flow -cne 'fresh' -or $m.upgrade -or
      $m.answers.Q0 -isnot [bool] -or !$m.answers.Q0 -or $m.phase -cne 'candidate' -or $m.phaseSha -cne $m.sourceSha -or
      $review.status -cne 'APPROVE' -or $review.binding.flow -cne 'fresh' -or $review.binding.baseline -or
      $review.binding.candidate.sha -cne $m.sourceSha -or $review.binding.cases.Count -ne 6 -or
      ($review.binding.cases -join ',') -cne 'A1,A2,DRAFT,A6,A7,M4' -or
      $native.channel -cne 'accept' -or $native.token -cne $m.token -or $native.sourceSha -cne $m.sourceSha -or
      $native.install -ine $install -or $native.update -or $runs.Count -ne 1 -or $runs[0].pid -ne $owners[0] -or
      $Port -lt 39000 -or $Port -gt 39899 -or @($native.processes | Where-Object {$_.updateFixture}).Count) {
    throw 'Dedicated fresh draft launch required'
  }
}
$listeners=@(Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction SilentlyContinue)
if (-not $listeners.Count) {throw 'The owned debug port is not listening'}
foreach ($listener in $listeners) {
  if ([string]$listener.LocalAddress -ne '127.0.0.1') {throw 'The debug port listens beyond 127.0.0.1'}
  # The listener is the WebView2 browser process: the owned app, or a process it started (at most four levels up).
  $current=[int]$listener.OwningProcess
  $owned=$false
  for ($level=0; $level -lt 4 -and $current -gt 0; $level++) {
    if ($current -eq $owners[0]) { $owned=$true; break }
    $row=Get-CimInstance Win32_Process -Filter ('ProcessId='+$current) -ErrorAction SilentlyContinue
    if (-not $row) { break }
    $current=[int]$row.ParentProcessId
  }
  if (-not $owned) {throw 'The debug port listener does not descend from the owned app'}
}
function Limit-Wait([int]$limit) {
  if (!$noteClock) {return $limit}
  $left=20000-$noteClock.ElapsedMilliseconds
  if ($left -le 0) {$failure.reason='timeout'; throw 'Owned note unavailable'}
  return [Math]::Min($limit,[int]$left)
}
function Await($task,[int]$milliseconds,[string]$what) {
  if ($noteClock) {$milliseconds=Limit-Wait $milliseconds}
  try { $done=$task.Wait($milliseconds) } catch { throw ($what+' failed: '+$_.Exception.GetBaseException().Message) }
  if (-not $done) {throw ($what+' timed out')}
}
function Confirm-Listener {
  if ($Action -notin @('sc10','draft')) {return}
  if ($Action -eq 'draft') {$failure.reason='listener'}
  # A measurement uses several sockets. Refuse a PID change or port takeover between them.
  $app=Get-Process -Id $owners[0] -ErrorAction Stop
  $same=@($native.processes | Where-Object { $_.pid -eq $app.Id -and $_.startedUtc -eq $app.StartTime.ToUniversalTime().ToString('o') })
  if ($same.Count -ne 1 -or $app.Path -ine $exe) {throw 'Owned measurement process changed'}
  $currentListeners=@(Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction Stop)
  if ($currentListeners.Count -ne 1 -or $currentListeners[0].LocalAddress -ne '127.0.0.1' -or
      $currentListeners[0].OwningProcess -ne $listeners[0].OwningProcess) {throw 'Owned measurement port changed'}
}
function Read-Pages {
  Confirm-Listener
  if ($Action -eq 'draft') {$failure.reason='pages'}
  $request=[Net.HttpWebRequest]::Create('http://127.0.0.1:'+$Port+'/json/list')
  $request.Method='GET'
  if ($noteClock) {$request.Timeout=$request.ReadWriteTimeout=Limit-Wait 5000}
  else {$request.Timeout=5000; $request.ReadWriteTimeout=5000}
  $request.Proxy=$null
  if ($Action -eq 'draft') {$request.AllowAutoRedirect=$false}
  $response=$request.GetResponse()
  try {
    $reader=New-Object IO.StreamReader($response.GetResponseStream(),[Text.Encoding]::UTF8)
    $block=New-Object char[] 262145
    $count=$reader.ReadBlock($block,0,$block.Length)
    if ($count -gt 262144) {throw 'Debug target list too large'}
    $listText=[string]::new($block,0,$count)
  } finally { $response.Close() }
  $pages=@($listText | ConvertFrom-Json | ForEach-Object { $_ } | Where-Object { $_ -and $_.type -eq 'page' })
  return $pages
}
function Invoke-Page($page,$expression) {
  Confirm-Listener
  if ($Action -eq 'draft') {$failure.reason='socketAddress'}
  $socketUrl=[string]$page.webSocketDebuggerUrl
  if ($socketUrl -notmatch ('^ws://127\.0\.0\.1:'+$Port+'/devtools/page/[A-Za-z0-9-]+$')) {throw 'The page debugger address is not on the owned port'}
  if ($Action -eq 'draft') {$failure.reason='socketConnect'}
  $message=@{id=1;method='Runtime.evaluate';params=@{expression=$expression;awaitPromise=$true;returnByValue=$true}} | ConvertTo-Json -Depth 5 -Compress
  $socket=New-Object Net.WebSockets.ClientWebSocket
  if ($Action -eq 'draft') {$socket.Options.Proxy=$null}
  $cancel=New-Object Threading.CancellationTokenSource
  $cancel.CancelAfter($TimeoutMs+15000)
  $reply=$null
  try {
    Await ($socket.ConnectAsync([Uri]$socketUrl,$cancel.Token)) 5000 'Debug socket connect'
    if ($Action -eq 'draft') {$failure.reason='socketSend'}
    $bytes=[Text.Encoding]::UTF8.GetBytes($message)
    Await ($socket.SendAsync([ArraySegment[byte]]::new($bytes),[Net.WebSockets.WebSocketMessageType]::Text,$true,$cancel.Token)) 5000 'Debug socket send'
    if ($Action -eq 'draft') {$failure.reason='socketReply'}
    $deadline=[DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    $buffer=New-Object byte[] 65536
    while (-not $reply) {
      $frame=New-Object IO.MemoryStream
      do {
        $left=[int]($deadline-[DateTime]::UtcNow).TotalMilliseconds
        if ($left -le 0) {throw 'Debug socket reply timed out'}
        $receive=$socket.ReceiveAsync([ArraySegment[byte]]::new($buffer),$cancel.Token)
        Await $receive $left 'Debug socket reply'
        $part=$receive.Result
        if ($part.MessageType -eq [Net.WebSockets.WebSocketMessageType]::Close) {throw 'Debug socket closed before the reply'}
        $frame.Write($buffer,0,$part.Count)
        if ($frame.Length -gt 4194304) {throw 'Debug socket reply too large'}
      } while (-not $part.EndOfMessage)
      $parsed=[Text.Encoding]::UTF8.GetString($frame.ToArray()) | ConvertFrom-Json
      if ($parsed.id -eq 1) { $reply=$parsed }
    }
  } finally {
    $cancel.Cancel()
    $socket.Abort(); $socket.Dispose(); $cancel.Dispose()
  }
  if ($Action -eq 'draft') {
    if ($reply.error) {$failure.reason='protocol'; throw 'Draft protocol failed'}
    if ($reply.result.exceptionDetails) {$failure.reason='evaluation'; throw 'Draft evaluation failed'}
    $failure.reason='invalidReply'
    if ($reply.result.result.value -isnot [string]) {throw 'Draft reply must be a string'}
  }
  if ($reply.error) {throw ('Debug protocol error: '+[string]$reply.error.message)}
  if ($reply.result.exceptionDetails) {
    if ($Action -eq 'sc10') {
      $detail=[string]$reply.result.exceptionDetails.exception.description
      if ($detail -cmatch 'Could not clean [12] owned terminals; IDs: (t[0-9a-f]{32}(?:,t[0-9a-f]{32})?)(?:\r?\n|$)') {
        foreach ($terminal in ($Matches[1] -split ',')) {
          if (!$cleanupIds.Contains($terminal)) {$cleanupIds.Add($terminal)}
        }
      }
      throw 'Terminal measurement failed'
    }
    throw ('Page evaluation failed: '+[string]$reply.result.exceptionDetails.text)
  }
  $value=[string]$reply.result.result.value
  $limit=if ($Action -eq 'sc10') {4194304} else {65536}
  if (-not $value -or $value.Length -gt $limit) {throw 'Page reply missing or too large'}
  return $value
}
if ($Action -eq 'draft') {
  # Fixed step and origin, validated hex source and integers only. No page data is interpolated.
  $draftBinding=$m.sourceSha+':'+$Port+':'+$owners[0]
  $draftScript=@'
(async (step,origin,binding)=>{
  // Never return an exception or a DOM value. Only a failed check chooses a fixed code.
  let reason="script";
  const fail=code=>{reason=code;throw Error("guard")};
  const check=(ok,code)=>{if(!ok)fail(code)};
  function stored(store,key){
    try {return window[store].getItem(key)} catch {fail("storage")}
  }
  try {
  const t=window.__TAURI_INTERNALS__;
  const capture=["empty","first","replace","preserved","clear"].includes(step);
  const note=["notePages","noteReady","shortcut","noteStayed"].includes(step);
  const noteLabel="popout-note-73372d64726166742e6d64";
  const label=capture?"popout-capture-main":note?noteLabel:"main";
  const marker=Object.getOwnPropertyDescriptor(window,"__s7DraftInput"), watch=marker?.value;
  const withNote=note || step==="mainAgents" || step==="mainTools";
  const end=performance.now()+10000;
  function guard(){
    check(!window.closed && window===window.top,"window");
    check(performance.now()<end,"timeout");
    check(location.origin===origin,"origin");
    check(t?.metadata?.currentWindow?.label===label,"windowLabel");
    check(t?.metadata?.currentWebview?.label===label,"webviewLabel");
    check(typeof watch==="function" && typeof watch.peers==="function" && !marker.configurable &&
          !marker.writable && Object.isFrozen(watch) && window.__s7DraftInput===watch,"state");
    const status=watch(binding,label);
    if(status!=="checked")fail(["activation","interrupted","storage"].includes(status)?status:"state");
    // A pre-existing lookalike function cannot vouch for the document-start marker.
    check(stored("localStorage","s7.draft.interrupted")===null,"interrupted");
    check(stored("localStorage","s7.draft.ready."+(capture?"c":note?"n":"m"))==="1","storage");
    const path=location.href.slice(origin.length);
    check(capture?path==="/popout/capture":note?path==="/popout/note/s7-draft.md":
      path==="/agents"||path==="/agents?view=list"||(step==="mainTools"&&path==="/tools"),"route");
  }
  async function verifyPeers(){
    guard();
    const ok=await watch.peers(binding,label,withNote);
    guard();
    check(ok===true,"interrupted");
  }
  if(step==="notePeers"){await verifyPeers();return "checked"}
  if(step==="notePages"){
    const blank=location.href==="about:blank";
    check(location.origin===(blank?"null":origin),"origin");
    check(blank || location.href===origin+"/popout/note/s7-draft.md","route");
    if(blank || (!marker && document.readyState==="loading" && !document.documentElement)){
      check(!window.closed && window===window.top && !window.opener && !window.length && !marker &&
        !document.referrer && !document.body?.childNodes.length && !document.head?.childNodes.length,"window");
      if(t?.metadata)check(t.metadata.currentWindow?.label===label && t.metadata.currentWebview?.label===label,"windowLabel");
      check(navigator.userActivation?.hasBeenActive===false &&
        ["keydown","keyup","keypress","pointerdown","pointerup","pointercancel","mousedown","mouseup","click","auxclick","dblclick",
         "contextmenu","touchstart","touchend","touchcancel","input","beforeinput","compositionstart","dragstart","drop"]
        .every(name=>performance.eventCounts?.get(name)===0),"activation");
      if(!blank)check(stored("localStorage","s7.draft.interrupted")===null && stored("localStorage","s7.draft.ready.n")===null,"interrupted");
      return blank?"blank":"loading";
    }
    await verifyPeers();
    if(document.readyState==="loading")return "loading";
    check(document.readyState==="interactive"||document.readyState==="complete","state");
    return "checked";
  }
  guard();
  check(await t.invoke("plugin:app|identifier").catch(()=>fail("identifier"))==="io.github.jihoon22lee.devbox.accept","identifier");
  guard();
  check(await t.invoke("plugin:window|is_visible",{label}).catch(()=>fail("visibility"))===!capture,"visibility");
  await verifyPeers();
  if(["start","empty","noteReady"].includes(step)){
    check(!("__s7Draft" in window),"state");
    Object.defineProperty(window,"__s7Draft",{value:{}});
  }
  const s=window.__s7Draft;
  check(s,"state");
  async function waitFor(test){
    for(let i=0;i<100;i++){
      guard();
      const ok=await test();
      guard();
      if(ok)return ok;
      await new Promise(resolve=>setTimeout(resolve,100));
    }
    fail("timeout");
  }
  const dialogs=()=>document.querySelectorAll('[role="dialog"],[role="alertdialog"],[role="menu"]');
  if(capture){
    const key="devbox.capture.draft";
    const before="s7-draft-first", after="s7-draft-second";
    const selector='main[data-capture-ready] textarea[aria-label="\ucea1\ucc98\ud560 \ub0b4\uc6a9"]';
    if(step==="empty")await waitFor(()=>document.querySelector(selector));
    const fields=document.querySelectorAll(selector), field=fields[0];
    check(fields.length===1 && !field.disabled,"field");
    check(!dialogs().length,"dialog");
    if(step==="empty")s.field=field;
    function exact(text){
      guard();
      check(field===s.field && field.isConnected && field.value===text,"field");
      check(stored("sessionStorage",key)===(text||null),"storage");
    }
    function change(oldText,text){
      exact(oldText);
      // Let the installed React handler update the session, storage and native revision.
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,"value").set.call(field,text);
      field.dispatchEvent(new Event("input",{bubbles:true}));
      exact(text);
    }
    if(step==="empty")exact("");
    if(step==="first")change("",before);
    if(step==="replace")change(before,after);
    if(step==="preserved")exact(after);
    if(step==="clear")change(after,"");
  } else if(note){
    const editor=()=>document.querySelector('article [data-keyscope="editor"] [role="textbox"][contenteditable="true"][aria-readonly="false"]');
    const ready=()=>!dialogs().length && document.querySelector('article h2[title="s7-draft.md"]') &&
      document.querySelector('article [role="status"][data-state="Clean"]') &&
      editor()?.textContent==="s7-draft-fixture";
    if(step==="noteReady"){await waitFor(ready);s.editor=editor()}
    check(ready() && s.editor===editor() && !s.editor.closest("[inert]"),"editor");
    if(step==="shortcut"){
      check(!s.sent,"shortcut");
      s.editor.focus({preventScroll:true});
      guard();
      check(document.activeElement===s.editor && s.editor===editor() && ready(),"editor");
      s.sent=true;
      const key=new KeyboardEvent("keydown",{key:"6",code:"Digit6",ctrlKey:true,bubbles:true,cancelable:true});
      check(!s.editor.dispatchEvent(key) && key.defaultPrevented,"shortcut");
    }
    if(step==="noteStayed")check(s.sent,"shortcut");
  } else {
    async function revision(n){
      await waitFor(async()=>{
        let draft;
        try { draft=await t.invoke("capture_has_draft") }
        catch { check(n===0,"captureRead"); return false }
        check(Number.isSafeInteger(draft?.lease) && draft.lease>0,"lease");
        if(n===0)s.lease=draft.lease;
        check(draft.lease===s.lease,"lease");
        check(Number.isSafeInteger(draft.revision) && (draft.revision===n || draft.revision===s.revision),"revision");
        check(draft.hasDraft===(draft.revision===1||draft.revision===2),"draftFlag");
        if(draft.revision!==n)return false;
        s.revision=n;
        return true;
      });
    }
    function prompt(changed){
      const all=dialogs(), d=all[0];
      if(all.length!==1 || !d.matches('[role="dialog"][data-dialog-content][data-state="open"]') ||
         d.querySelector("h2")?.textContent!=="devbox \uc885\ub8cc")return;
      const text=d.querySelector("[data-dialog-body]")?.textContent||"";
      if(!text.includes("\ube60\ub978 \ucea1\ucc98\uc5d0 \uc800\uc7a5\ud558\uc9c0 \uc54a\uc740 \ucd08\uc548\uc774 \uc788\uc2b5\ub2c8\ub2e4. \uc885\ub8cc\ud558\uba74 \uc0ac\ub77c\uc9d1\ub2c8\ub2e4.") ||
         text.includes("\ube60\ub978 \ucea1\ucc98 \ub0b4\uc6a9\uc774 \ubc14\ub00c\uc5c8\uc2b5\ub2c8\ub2e4. \ub2e4\uc2dc \ud655\uc778\ud558\uc138\uc694.")!==changed)return;
      const buttons=[...d.querySelectorAll("button")];
      const labels=["\ucde8\uc18c","\ucea1\ucc98 \uc5f4\uae30","\ubc84\ub9ac\uace0 \uc885\ub8cc"];
      if(buttons.length!==3 || buttons.some((b,i)=>b.disabled || b.textContent!==labels[i] ||
         b.closest('[hidden],[inert],[aria-hidden="true"]') || !b.getClientRects().length))return;
      return {cancel:buttons[0],discard:buttons[2]};
    }
    if(step==="start"){
      check(!dialogs().length,"dialog");
      await revision(0);
    } else if(step==="prompt"){
      await revision(1); await verifyPeers();
      check(!dialogs().length,"dialog");
      await t.invoke("plugin:event|emit_to",{target:{kind:"AnyLabel",label:"main"},event:"devbox://quit",payload:null})
        .catch(()=>fail("prompt"));
      s.original=await waitFor(()=>prompt(false));
    } else if(step==="reconfirmed"){
      await revision(2); await verifyPeers();
      check(!s.clicked && prompt(false)?.discard===s.original.discard,"prompt");
      s.clicked=true; s.original.discard.click();
      await waitFor(()=>prompt(true));
    } else if(step==="cancelled"){
      await revision(2); await verifyPeers();
      check(s.clicked && prompt(true)?.cancel===s.original.cancel,"prompt");
      s.original.cancel.click();
      await waitFor(()=>!dialogs().length);
      await revision(2);
    } else if(step==="cleared"){
      await revision(3);
      check(!dialogs().length,"dialog");
    } else if(step==="noteOpened"){
      await revision(3); await verifyPeers();
      check(!dialogs().length,"dialog");
      check(await t.invoke("popout_create",{kind:"note",id:"s7-draft.md"}).catch(()=>fail("note"))===noteLabel,"note");
    } else if(step==="mainAgents"){
      // Opening a note can take time. The shortcut must still start on the agents list.
      await revision(3);
      check(location.pathname==="/agents" && !dialogs().length &&
        document.querySelector('nav button[aria-label="\uc5d0\uc774\uc804\ud2b8"][aria-pressed="true"]'),"route");
      s.agentsBeforeShortcut=true;
    } else if(step==="mainTools"){
      check(s.agentsBeforeShortcut,"state");
      await waitFor(()=>location.pathname==="/tools" && !dialogs().length &&
        document.querySelector('nav button[aria-label="\ub3c4\uad6c"][aria-pressed="true"]'));
      await revision(3);
    } else throw Error("step");
  }
  await verifyPeers();
  return "checked";
  } catch {return reason}
})
'@
  $pageReasons=@('window','origin','windowLabel','webviewLabel','activation','interrupted','route','identifier','visibility','state','dialog',
                 'field','storage','timeout','captureRead','lease','revision','draftFlag','prompt','editor','shortcut','note','script')
  function Confirm-DraftTarget($page) {
    $failure.reason='targetIdentity'
    if ($page.id -isnot [string] -or $page.id -cnotmatch '\A[A-Za-z0-9-]+\z') {throw 'Invalid draft target'}
    $failure.reason='socketAddress'
    $expected='ws://127.0.0.1:'+$Port+'/devtools/page/'+$page.id
    if (!$expected.Equals($page.webSocketDebuggerUrl)) {throw 'Invalid draft socket'}
  }
  function Invoke-DraftStep($page,$step) {
    if ($step -cne 'notePeers') {$failure.step=$step}
    $failure.reason='targetIdentity'
    if ($step -cnotin @('start','empty','first','prompt','replace','reconfirmed','preserved','cancelled','clear','cleared',
                        'noteOpened','notePages','notePeers','noteReady','mainAgents','shortcut','mainTools','noteStayed') -or
        $draftOrigin -cnotin @('http://tauri.localhost','https://tauri.localhost')) {throw 'Invalid draft step'}
    Confirm-DraftTarget $page
    $expression=$draftScript+'("'+$step+'","'+$draftOrigin+'","'+$draftBinding+'")'
    $answer=Invoke-Page $page $expression
    if ([string]::Equals($answer,'checked',[StringComparison]::Ordinal)) {return}
    if ($step -ceq 'notePages' -and $answer -cmatch '\A(blank|loading)\z') {return $answer}
    $failure.reason='invalidReply'
    foreach ($code in $pageReasons) {
      if ([string]::Equals($answer,$code,[StringComparison]::Ordinal)) {$failure.reason=$code; break}
    }
    throw 'Unconfirmed draft step'
  }
  $checks=@{empty=$false;prompt=$false;reconfirmed=$false;preserved=$false;cancelled=$false;cleared=$false;
            noteOpened=$false;mainAgents=$false;shortcut=$false;mainTools=$false;noteStayed=$false}
  $result=@{appPid=$owners[0];port=$Port;checks=$checks}
  $failure=@{step='pages';reason='pages'}
  try {
    $targets=@(Read-Pages)
    if ($targets.Count -ne 2) {
      if ($targets.Count -eq 0) {$failure.reason='noPages'}
      elseif ($targets.Count -eq 1) {$failure.reason='singlePage'}
      else {$failure.reason='extraPages'}
      throw 'Fresh main and capture required'
    }
    $failure.reason='mainRoute'
    $draftMain=@($targets | Where-Object {$_.url -cmatch '^https?://tauri\.localhost/agents(?:\?view=list)?$'})
    if ($draftMain.Count -ne 1) {
      # Classify rejected targets only. Never select a page by these partial matches.
      if (@($targets | Where-Object {$_.url -cnotmatch '^https?://tauri\.localhost/'}).Count) {$failure.reason='origin'}
      elseif (!$draftMain.Count -and ($targets.url -cmatch '^https?://tauri\.localhost/agents[?#]')) {$failure.reason='mainSearch'}
      throw 'Fresh main required'
    }
    $draftOrigin=([Uri]$draftMain[0].url).GetLeftPart([System.UriPartial]::Authority)
    $failure.reason='captureRoute'
    $capture=@($targets | Where-Object {$_.url -ceq ($draftOrigin+'/popout/capture')})
    if ($capture.Count -ne 1) {
      $prefix='^'+[regex]::Escape($draftOrigin)+'/'
      if (@($targets | Where-Object {$_.url -cnotmatch $prefix}).Count) {$failure.reason='origin'}
      elseif (@($targets | Where-Object {$_.url -cmatch ($prefix+'popout/capture[?#]')}).Count) {$failure.reason='captureSearch'}
      throw 'Fresh capture required'
    }
    $failure.reason='targetIdentity'
    if ($capture[0].id -eq $draftMain[0].id) {throw 'Distinct capture required'}
    Invoke-DraftStep $draftMain[0] 'start'
    Invoke-DraftStep $capture[0] 'empty'; $checks.empty=$true
    Invoke-DraftStep $capture[0] 'first'
    Invoke-DraftStep $draftMain[0] 'prompt'; $checks.prompt=$true
    Invoke-DraftStep $capture[0] 'replace'
    Invoke-DraftStep $draftMain[0] 'reconfirmed'; $checks.reconfirmed=$true
    Invoke-DraftStep $capture[0] 'preserved'; $checks.preserved=$true
    Invoke-DraftStep $draftMain[0] 'cancelled'; $checks.cancelled=$true
    Invoke-DraftStep $capture[0] 'clear'
    Invoke-DraftStep $draftMain[0] 'cleared'; $checks.cleared=$true
    Invoke-DraftStep $draftMain[0] 'noteOpened'
    $failure.step='notePages'
    $noteClock=[Diagnostics.Stopwatch]::StartNew(); $noteId=$null; $loading=$false
    do {
      $null=Limit-Wait 1
      $targets=@(Read-Pages); $failure.reason='pageCount'
      if ($targets.Count -gt 3 -or ($noteId -and $targets.Count -ne 3)) {throw 'Draft page count changed'}
      foreach ($page in $targets) {Confirm-DraftTarget $page}
      $failure.reason='targetIdentity'
      foreach ($peer in @($draftMain[0],$capture[0])) {
        if (@($targets | Where-Object {$peer.id.Equals($_.id) -and $peer.url.Equals($_.url)}).Count -ne 1) {throw 'Draft peer changed'}
      }
      if ($targets.Count -eq 3) {
        $note=@($targets | Where-Object {$_.id -notin @($draftMain[0].id,$capture[0].id)})
        if ($note.Count -ne 1 -or ($noteId -and $note[0].id -cne $noteId)) {throw 'Note changed'}
        $noteId=$note[0].id; $failure.reason='noteRoute'
        if (($draftOrigin+'/popout/note/s7-draft.md').Equals($note[0].url)) {
          $null=Limit-Wait 1
          $pending=Invoke-DraftStep $note[0] 'notePages'
          $null=Limit-Wait 1
          if (!$pending) {break}
          if ($pending -ceq 'loading') {$loading=$true}
          elseif ($loading) {$failure.reason='state'; throw 'Note document changed'}
        } elseif ($loading -or !'about:blank'.Equals($note[0].url)) {throw 'Unexpected note route'}
      }
      # The initial document cannot vouch for input in the other two windows.
      Invoke-DraftStep $draftMain[0] 'notePeers'
      Start-Sleep -Milliseconds (Limit-Wait 150)
    } while ($true)
    $noteClock=$null
    Invoke-DraftStep $note[0] 'noteReady'; $checks.noteOpened=$true
    Invoke-DraftStep $draftMain[0] 'mainAgents'; $checks.mainAgents=$true
    Invoke-DraftStep $note[0] 'shortcut'; $checks.shortcut=$true
    Invoke-DraftStep $draftMain[0] 'mainTools'; $checks.mainTools=$true
    Invoke-DraftStep $note[0] 'noteStayed'
    Confirm-Listener; $checks.noteStayed=$true
  } catch {
    # No more input on failure. The ordinary owned teardown closes all three pages and proves the port gone.
    $result.failure=$failure
  }
  $result | ConvertTo-Json -Depth 4 -Compress
  exit
}
$pages=@(Read-Pages)
$rows=@($pages | ForEach-Object { @{id=[string]$_.id;url=([string]$_.url).Split('?')[0];title=[string]$_.title} })
# The quick capture window is /popout/capture; every other pop-out has /popout/ too. The main window is the one page left.
$main=@($pages | Where-Object { ([string]$_.url) -notmatch '/popout/' })
if ($Action -eq 'targets') {
  @{port=$Port;appPid=$owners[0];pages=$rows;mainPages=$main.Count} | ConvertTo-Json -Depth 5 -Compress
  exit
}
if ($main.Count -ne 1) {throw ('Exactly one main window page is required; found '+$main.Count+' of '+$pages.Count)}
function Measure-Window($page,$label,$body) {
  if ($label -cnotin @('main','popout-agent-736331302d61','popout-agent-736331302d62')) {throw 'Not a measurement window'}
  $script='(async()=>{const t=window.__TAURI_INTERNALS__;if(t?.metadata?.currentWindow?.label!=="'+$label+'")throw Error("window");'+
    'const q=window.devboxSC10;const value=await(async()=>{'+$body+'})();return JSON.stringify({value})})()'
  $answer=Invoke-Page $page $script
  return ($answer | ConvertFrom-Json).value
}
if ($Action -eq 'sc10') {
  if ($Command -or $Generation -ne -1 -or $ConfirmationId -ne -1 -or @($native.processes | Where-Object {$_.updateFixture}).Count) {
    throw 'Separate performance launch required'
  }
  if ($main[0].url -notmatch '^https?://tauri\.localhost/') {throw 'Unexpected accept main origin'}
  $fixture=Join-Path (Split-Path $Ownership) 'terminal-probe.js'
  $info=Get-Item -LiteralPath $fixture -Force
  if ($info.Length -gt 131072 -or ($info.Attributes -band [IO.FileAttributes]::ReparsePoint)) {throw 'Invalid probe file'}
  $data=[IO.File]::ReadAllBytes($fixture)
  $hash=[Security.Cryptography.SHA256]::Create()
  try {$actual=([BitConverter]::ToString($hash.ComputeHash($data))).Replace('-','').ToLowerInvariant()} finally {$hash.Dispose()}
  if ($actual -cne '0db863fe839b52e2dbcc261f67cfb014555a152d305f29fedc9b35c07364cf5d') {throw 'Probe digest mismatch'}
  $probe=[Text.Encoding]::UTF8.GetString($data)
  $labelA='popout-agent-736331302d61'
  $labelB='popout-agent-736331302d62'
  $cleanupIds=New-Object 'System.Collections.Generic.List[string]'
  $open='const labels=[];for(const id of ["sc10-a","sc10-b"]){labels.push(await t.invoke("popout_create",{kind:"agent",id}))}return labels'
  $labels=@(Measure-Window $main[0] 'main' $open)
  if (($labels -join ',') -cne ($labelA+','+$labelB)) {throw 'Unexpected popout labels'}
  $end=[DateTime]::UtcNow.AddSeconds(20)
  do {
    $targets=@(Read-Pages)
    $a=@($targets | Where-Object {$_.url -cmatch '^https?://tauri\.localhost/popout/agent/sc10-a(?:[?#]|$)'})
    $b=@($targets | Where-Object {$_.url -cmatch '^https?://tauri\.localhost/popout/agent/sc10-b(?:[?#]|$)'})
    if ($a.Count -eq 1 -and $b.Count -eq 1) {break}
    if ([DateTime]::UtcNow -ge $end) {throw 'Two owned popouts required'}
    Start-Sleep -Milliseconds 150
  } while ($true)
  if ($a[0].id -eq $b[0].id) {throw 'Distinct popouts required'}
  $init=$probe+"`n"+'window.devboxSC10=devboxSC10;for(let i=0;i<100;i++){try{devboxSC10.findClient();return true}catch{await new Promise(r=>setTimeout(r,100))}}throw Error("not ready");'
  $null=Measure-Window $a[0] $labelA $init
  $null=Measure-Window $b[0] $labelB $init
  $report=@{}
  $echo=$null
  $flood=$null
  $pings=@()
  $failureAt=$null
  $cleaned=$false
  try {
    $phase='echo'
    $reply=Measure-Window $a[0] $labelA 'try{return await q.echo(200)}catch(e){return q.echoFailure(e)}'
    if ($reply -is [string]) {
      # Only the pinned probe's bounded failure record may leave the renderer.
      if ($reply -cmatch '\Asc10-v1/(warmup|sample)/([1-9][0-9]{0,2})/(timer|ended|endedBeforeWrite|writeRejected)/(-|0|[1-9][0-9]{0,4})/([01])/([01])\z') {
        $ordinal=[int]$Matches[2]
        $before=$Matches[3] -ceq 'endedBeforeWrite'
        $elapsed=if ($Matches[4] -ceq '-') {$null} else {[int]$Matches[4]}
        $other=$Matches[5] -ceq '1'
        if ($ordinal -le 200 -and ($Matches[1] -ceq 'sample' -or $ordinal -le 10) -and
            (($before -and $null -eq $elapsed -and !$other) -or (!$before -and $null -ne $elapsed -and $elapsed -le 60000))) {
          $report.echoFailure=@{phase=$Matches[1];ordinal=$ordinal;reason=$Matches[3];elapsedMs=$elapsed;
            otherData=$other;closeFailed=($Matches[6] -ceq '1')}
        }
      }
      throw 'Incomplete echo'
    }
    $echo=$reply
    $phase='arm'
    $null=Measure-Window $a[0] $labelA 'await q.beginFlood();return true'
    $phase='ping'
    $null=Measure-Window $b[0] $labelB 'window.sc10Pings=q.pingUntilStopped();return true'
    $phase='flood'
    $flood=Measure-Window $a[0] $labelA 'q.startFlood();return await q.finishFlood()'
    $phase='collect'
    $pings=@(Measure-Window $b[0] $labelB 'q.stopPings();return await window.sc10Pings')
  } catch {
    $failureAt=$phase
  } finally {
    $stopPingsFailed=$true
    try {
      $stopped=Measure-Window $b[0] $labelB 'q.stopPings();return true'
      if ($stopped -isnot [bool] -or !$stopped) {throw 'Missing ping stop confirmation'}
      $stopPingsFailed=$false
    } catch {if (!$failureAt) {$failureAt='stop-pings'}}
    try {
      $null=Measure-Window $a[0] $labelA 'await q.cleanup();return true'
      $cleaned=$true
    } catch {if (!$failureAt) {$failureAt='cleanup'}}
  }
  # Separate UI evidence: no clicks while echo, flood or pings are being timed.
  $view=$null
  if ($cleaned -and -not $failureAt) {
    try {
      $view=Measure-Window $main[0] 'main' ($probe+"`n"+'return await devboxSC10.performanceView()')
    } catch {$view=@{failed=$true}}
  }
  $report+=@{appPid=$owners[0];port=$Port;labels=$labels;echo=$echo;flood=$flood;pings=$pings;performanceView=$view;
    stopPingsFailed=$stopPingsFailed;cleaned=$cleaned;failureAt=$failureAt;cleanupIds=$cleanupIds.ToArray()}
  $report | ConvertTo-Json -Depth 8 -Compress
  exit
}
$arguments='{}'
if ($Command -eq 'update_download' -or $Command -eq 'update_install_summary') {
  if ($Generation -lt 0) {throw 'Generation required'}
  $arguments='{generation:'+$Generation+'}'
} elseif ($Command -eq 'update_install_confirm') {
  if ($Generation -lt 0 -or $ConfirmationId -le 0) {throw 'Generation and confirmation id required'}
  $arguments='{generation:'+$Generation+',confirmationId:'+$ConfirmationId+'}'
} elseif ($Generation -ne -1 -or $ConfirmationId -ne -1) {throw 'This command takes no argument'}
# The page answers with one JSON string: {ok, label, value} or {ok:false, label, error}. A rejected invoke is an answer
# (the product's own error code), not a helper failure.
$expression='(async () => { const t = window.__TAURI_INTERNALS__; if (!t || typeof t.invoke !== "function") { return JSON.stringify({ok:false,label:null,error:"no-tauri"}); } '+
  'const m = t.metadata; const label = (m && m.currentWindow && m.currentWindow.label) || null; '+
  'try { const value = await t.invoke("'+$Command+'", '+$arguments+'); return JSON.stringify({ok:true,label:label,value:value}); } '+
  'catch (e) { return JSON.stringify({ok:false,label:label,error:String(e)}); } })()'
$clock=[Diagnostics.Stopwatch]::StartNew()
$value=Invoke-Page $main[0] $expression
@{port=$Port;appPid=$owners[0];target=@{id=[string]$main[0].id;url=([string]$main[0].url).Split('?')[0]};command=$Command;
  reply=($value | ConvertFrom-Json);ms=[int]$clock.ElapsedMilliseconds} | ConvertTo-Json -Depth 8 -Compress
