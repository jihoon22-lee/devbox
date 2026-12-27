(async (step,origin,binding)=>{
  // Only chatReturn includes the validated task ID for the native ownership check. Failures use fixed codes.
  let reason="script";
  const fail=code=>{reason=code;throw Error("guard")};
  const check=(ok,code)=>{if(!ok)fail(code)};
  function stored(store,key){
    try {return window[store].getItem(key)} catch {fail("storage")}
  }
  try {
  const t=window.__TAURI_INTERNALS__;
  const chat=["chatStart","chatReserve","chatEnd","chatReturn"].includes(step);
  const table=["note100","note125","note150"].includes(step);
  const view=chat||table||step==="runView";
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
    if(view){
      check(stored("localStorage","s7.draft.ready.n")===null,"window");
      const home=path==="/agents"||path==="/agents?view=list";
      check(home || (chat && /^\/agents\?(?:view=list&)?id=a[0-9a-f]{32}(?:&view=list)?$/.test(path)) ||
        (table && ["/notes","/notes?path=s7-table.md","/settings","/settings?tab=general"].includes(path)) ||
        (step==="runView" && path==="/runs"),"route");
      return;
    }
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
  if(["start","empty","noteReady","chatStart","note100","runView"].includes(step)){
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
  if(view){
    const one=(selector,root=document)=>root.querySelector(selector);
    const text=(selector,name,root=document)=>[...root.querySelectorAll(selector)].find(el=>el.textContent.trim()===name);
    const visible=el=>el?.isConnected && !el.disabled && !el.closest('[inert],[hidden],[aria-hidden="true"],[aria-disabled="true"]') &&
      el.getClientRects().length;
    async function act(find,action=el=>el.click()){
      const el=await waitFor(()=>{const current=find();return visible(current)&&current});
      await verifyPeers();
      check(find()===el && visible(el),"state");
      action(el);
    }
    const button=(name,root)=>()=>text("button",name,root);
    const section=name=>act(()=>one('nav button[aria-label="'+name+'"]'));
    const key=(el,key,code=key)=>el.dispatchEvent(new KeyboardEvent("keydown",{key,code,bubbles:true,cancelable:true}));
    const fill=(el,value)=>{
      el.focus();
      Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el),"value").set.call(el,value);
      el.dispatchEvent(new Event("input",{bubbles:true}));
    };
    if(table){
      const scale={note100:100,note125:125,note150:150}[step];
      check((s.scale||0)===({100:0,125:100,150:125})[scale] && !dialogs().length,"state");
      if(scale!==100){
        await section("설정");
        await act(()=>one('section[aria-label="일반 설정"] input[type="number"][max="150"]'),el=>{
          fill(el,String(scale));
          el.blur();
        });
      }
      await waitFor(()=>document.documentElement.style.zoom===String(scale/100));
      await section("노트");
      await act(()=>one('button[data-note="s7-table.md"]'));
      const pane=await waitFor(()=>one('[data-pane-target*="s7-table.md"]'));
      const cell=()=>text('[role="gridcell"]',"2026-12-26",pane);
      await act(cell);
      await act(cell,el=>key(el,"Enter"));
      const date=await waitFor(()=>one('[data-editing] input[type="text"]',pane));
      check(date===document.activeElement && date.value==="2026-12-26" && one('button[aria-label="달력 열기"]',pane),"field");
      await act(()=>one('[data-editing] input[type="text"]',pane),el=>key(el,"Escape"));
      await waitFor(()=>!one("[data-editing]",pane));
      const editor=()=>one('[role="textbox"][contenteditable="true"][aria-readonly="false"]',pane);
      // Escape once more on the cell to leave the database block through the editor's key handler.
      await act(cell,el=>key(el,"Escape"));
      await waitFor(()=>editor() && document.activeElement===editor());
      check(editor().textContent.includes("s7-body"),"editor");
      await act(cell);
      check(document.activeElement===cell(),"editor");
      const menu=()=>one('button[aria-label="전체 메뉴"]',pane)||button("전체 메뉴",pane)();
      await act(menu,el=>key(el,"Enter"));
      await act(()=>one('[role="menu"]'),el=>key(el,"Escape"));
      await waitFor(()=>!dialogs().length && document.activeElement===menu());
      s.scale=scale;
    } else if(step==="runView"){
      check(!dialogs().length,"dialog");
      await section("실행");
      const mine=await waitFor(()=>one('[data-run-row="personal/task/s7-same"]'));
      const theirs=await waitFor(()=>one('[data-run-row^="project:"][data-run-row$="/task/s7-same"]'));
      for(const [row,owner] of [[mine,"개인"],[theirs,"P-TOOLS"]]){
        const source=row===mine?"이 PC":"프로젝트 파일";
        check(visible(row) && row.textContent.includes(owner+" · "+source) &&
          one('button[aria-label="s7-same · '+owner+' 시작"]',row),"state");
      }
      const schedule=await waitFor(()=>one('[data-run-row="personal/schedule/s7-skip"]'));
      check(schedule.textContent.includes("사용 안 함"),"state");
      await act(()=>one('button[aria-label="s7-skip 더 보기"]',schedule),el=>key(el,"Enter"));
      await act(()=>text('[role="menuitem"]',"예약 사용…"));
      const review=await waitFor(()=>one('[role="dialog"]'));
      await waitFor(()=>review.textContent.includes("s7-same") && text("dt","놓친 예약",review)?.nextElementSibling?.textContent.startsWith("건너뛰기"));
      await act(button("닫기",review));
      await waitFor(()=>!dialogs().length);
      await verifyPeers();
      check(!one('[data-run-row] [aria-current="true"]'),"state");
      await t.invoke("plugin:event|emit_to",{target:{kind:"AnyLabel",label:"main"},event:"devbox://navigate",
        payload:{sequence:1,to:"/runs",search:{owner:"personal",task:"s7-same"}}}).catch(()=>fail("route"));
      await waitFor(()=>one('[data-run-row="personal/task/s7-same"] [aria-current="true"]') &&
        !one('[data-run-row^="project:"] [aria-current="true"]'));
    } else if(step==="chatStart"){
      check(!dialogs().length && stored("localStorage","devbox.lastProfile")===null,"state");
      localStorage.setItem("devbox.lastProfile","s7-chat");
      check(stored("localStorage","devbox.lastProfile")==="s7-chat","storage");
      window.dispatchEvent(new KeyboardEvent("keydown",{key:"N",code:"KeyN",ctrlKey:true,shiftKey:true,bubbles:true,cancelable:true}));
      const form=await waitFor(()=>one('[role="dialog"]'));
      const tool=()=>one('[role="combobox"][aria-label="도구"]',form);
      const radio=name=>()=>text("label",name,form)?.querySelector('input[type="radio"]');
      await waitFor(()=>tool()?.title==="s7 chat");
      // A radio's native click produces trusted input/change. Use the controlled field's
      // setter and a plain event so only the synthetic change reaches React.
      await act(radio("프로젝트"),el=>{
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"checked").set.call(el,true);
        el.dispatchEvent(new Event("click",{bubbles:true}));
      });
      const project=()=>one('[role="combobox"][aria-label="프로젝트"]',form);
      if(project()?.title!=="P-TOOLS"){
        await act(project,el=>key(el,"Enter"));
        await act(()=>text('[role="option"]',"P-TOOLS"),el=>key(el,"Enter"));
      }
      await waitFor(()=>project()?.title==="P-TOOLS" && radio("대화")()?.checked);
      const prompt=()=>one('textarea[id$="-prompt"]',form);
      check(prompt()?.value==="","field");
      await act(prompt,el=>fill(el,"s7-instruction"));
      await act(button("시작",form),el=>{
        check(project()?.title==="P-TOOLS" && radio("프로젝트")()?.checked && tool()?.title==="s7 chat" &&
          radio("대화")()?.checked && prompt()?.value==="s7-instruction","state");
        el.click();
      });
      s.log=await waitFor(()=>one('[role="log"][aria-label="대화"]'));
      s.task=s.log.closest("[data-chat]")?.dataset.chat;
      check(/^a[0-9a-f]{32}$/.test(s.task),"state");
      await waitFor(()=>s.log.textContent.includes("s7-never-run") && button("거절",s.log)());
    } else {
      check(s.log===one('[role="log"][aria-label="대화"]') && s.log.isConnected,"state");
      const pane=s.log.closest("[data-chat]");
      check(pane?.dataset.chat===s.task,"state");
      const queue=()=>one("[data-queue]",pane);
      const paused=()=>queue()?.textContent.includes("보낼 지시를 멈췄습니다") && queue().textContent.includes("전송 예약 1개");
      if(step==="chatReserve"){
        const editor=()=>one('[contenteditable="true"][aria-label="에이전트에게 보낼 지시"]');
        await act(editor,el=>{
          check(!s.reserved,"state");
          el.focus();
          guard();
          check(document.activeElement===el,"field");
          // CodeMirror handles a synthetic paste. execCommand produces a trusted input event.
          const clipboardData=new DataTransfer();
          clipboardData.setData("text/plain","s7-held");
          el.dispatchEvent(new ClipboardEvent("paste",{clipboardData,bubbles:true,cancelable:true}));
        });
        await waitFor(()=>editor().textContent==="s7-held");
        await act(()=>[...document.querySelectorAll('button[type="submit"]')].find(el=>/^전송 예약 (Ctrl|Enter)/.test(el.textContent.trim())),
          el=>{check(editor().textContent==="s7-held" && el.textContent.startsWith("전송 예약 "),"field");el.click()});
        await waitFor(()=>queue()?.textContent.includes("전송 예약 1개"));
        // Only low panes display the fold button, even when data-folded is set.
        const fold=button("전송 예약 1개",queue());
        if(queue().hasAttribute("data-folded") && visible(fold()))await act(fold);
        await act(button("예약 멈추기",queue()));
        await waitFor(paused);
        s.reserved=true;
      } else {
        check(s.reserved && paused(),"state");
        const rows=()=>[...s.log.querySelectorAll('article[data-row][aria-label="s7 chat"]')];
        const drawn=el=>visible(el) && el.checkVisibility({checkOpacity:true,checkVisibilityCSS:true}) &&
          el.getBoundingClientRect().height>0 && el.getBoundingClientRect().width>0;
        function reading(){
          const answers=rows();
          if(answers.length!==6 || !drawn(s.log) || s.log.dataset.following!=="false" ||
             s.log.scrollTop<=0 || s.log.scrollTop+s.log.clientHeight>=s.log.scrollHeight)return;
          let previous=-1;
          for(const [i,row] of answers.entries()){
            const body=one("[data-row-text]",row), id=Number(row.dataset.row);
            if(!Number.isSafeInteger(id) || id<=previous || !drawn(row) || !drawn(body) ||
               body.innerText.trim().split(/\s+/)[0]!=="s7-answer-0"+i)return;
            previous=id;
          }
          const anchor=answers[2], box=s.log.getBoundingClientRect(), rect=anchor.getBoundingClientRect();
          if(rect.top<=box.top || rect.top>=box.bottom || rect.bottom<=box.top)return;
          const hit=document.elementFromPoint(rect.left+rect.width/2,rect.top+Math.min(rect.height,box.bottom-rect.top)/2);
          if(!anchor.contains(hit))return;
          return {row:anchor.dataset.row,offset:rect.top-box.top};
        }
        const layout=()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
        if(step==="chatEnd"){
          check(s.position===undefined,"state");
          await act(button("거절",s.log));
          // The list is virtual. Move away from the tail before requiring all six rows.
          await waitFor(()=>rows().some(row=>row.textContent.includes("s7-answer-05")) && s.log.scrollTop>0);
          await verifyPeers();
          s.log.dispatchEvent(new WheelEvent("wheel",{deltaY:-1,bubbles:true}));
          s.log.scrollTop=(s.log.scrollHeight-s.log.clientHeight)/2;
          const anchor=await waitFor(()=>rows().find(row=>row.textContent.includes("s7-answer-02") && drawn(row)));
          await layout();
          guard();
          s.log.scrollTop+=anchor.getBoundingClientRect().top-s.log.getBoundingClientRect().top-24;
          await new Promise(resolve=>setTimeout(resolve,300));
          s.position=await waitFor(reading);
        } else {
          await waitFor(reading);
        }
        await layout();
        const position=reading();
        check(position && s.position && position.row===s.position.row && Math.abs(position.offset-s.position.offset)<=1 &&
          s.log.closest("[data-chat]")===pane && pane.dataset.chat===s.task && paused(),"state");
      }
    }
  } else if(capture){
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
  return step==="chatReturn"?"checked/"+s.task:"checked";
  } catch {return reason}
})
