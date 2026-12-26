"""Rebuild the four sets from the supplied input directory with python3 -I make.py SEED."""
import sys, re, json, random, unicodedata
from collections import Counter, defaultdict
from pathlib import Path, PurePosixPath

I = Path('/home/jihoon/.cache/devbox-v110-research/exp/pr16-unseen/in')
O = Path(__file__).parent
assert O.is_absolute() and len(sys.argv) == 2
seed = int(sys.argv[1])
rng = random.Random(seed)
def lines(p):
    return p.read_text(encoding='utf8').splitlines()
def read(p):
    return [line.split('\t') for line in lines(p)]
def write(name, text):
    (O/name).write_text(text,encoding='utf8')
def tab(name, rows):
    assert all((name=="catalog.tsv" or len(row)==len(rows[0])) and all(str(t) and not any(x in str(t) for x in '\n\t\r') for t in row) for row in rows)
    write(name,''.join('\t'.join(map(str,row))+'\n' for row in rows))
def shuffled(seq):
    out=list(seq)
    rng.shuffle(out)
    return out

write('SEED',str(seed)+'\n')
(O/'exclude.tsv').write_bytes((I/'exclude.tsv').read_bytes())
excluded = {(q.casefold(),p) for q,p in read(I/'exclude.tsv')}
dirs=defaultdict(list)
base=lines(I/'base-files.txt')
for path in base:
    p=PurePosixPath(path)
    dirs[str(p.parent)].append(p.name)
tab('catalog.tsv',[(d,*names[k:k+8]) for d,names in dirs.items() for k in range(0,len(names),8)])
def paths(file):
    return [str(PurePosixPath(d)/n) for d,*ns in read(file) for n in ns]
catalogs={'old':paths(I/'crates/search/tests/fixtures/file-catalog.tsv'),'new':paths(O/'catalog.tsv')}
assert sorted(catalogs['new'])==sorted(base)
kinds=['initials','fragments','deletions','subsequence']
def words(s):
    return re.findall(r'[A-Z]+(?=[A-Z][a-z]|[^a-zA-Z]|$)|[A-Z]?[a-z]+|[0-9]+',s)
def candidates(kind,s):
    if kind=='initials':
        w=words(s)
        if 2<=len(w)<=8 and all(t[0].isalpha() for t in w):
            yield ''.join(t[0] for t in w).lower()
    elif kind=='fragments':
        for t in shuffled(re.findall('[a-zA-Z]{4,}',s)):
            m=rng.randint(3,min(len(t),9))
            k=rng.randint(0,len(t)-m)
            yield t[k:k+m]
    elif kind=='deletions':
        if 5<=len(s)<=24 and s.isalpha():
            k=rng.randrange(1,len(s)-1)
            yield s[:k]+s[k+1:]
        elif 6<=len(s)<=23 and re.fullmatch(r'[a-zA-Z]+(?:[-_][a-zA-Z]+)+',s):
            k=rng.choice([j for j,c in enumerate(s) if c.isalpha() and 0<j<len(s)-1])
            yield s[:k]+s[k+1:]
    else:
        if 6<=len(s)<=35:
            pos=[i for i,c in enumerate(s) if c.isalpha()]
            if len(pos)<6: return
            for _ in range(5):
                idx=sorted(rng.sample(pos,rng.randint(3,min(len(pos)-2,8))))
                q=''.join(s[i] for i in idx)
                if q.lower() not in s.lower() and any(b>a+1 for a,b in zip(idx,idx[1:])):
                    yield q

queries=[]
used=set()
for kind in kinds:
    for label,files in catalogs.items():
        start=len(queries)
        for path in shuffled(files):
            s=PurePosixPath(path).stem
            for q in candidates(kind,s):
                if q.lower() in used or (q.lower(),path) in excluded: continue
                queries.append((label,kind,q,path))
                used.add(q.lower())
                break
            if len(queries)-start==250: break
        assert len(queries)-start==250,(kind,label,len(queries)-start)
tab('queries.tsv',shuffled(queries))
assert Counter((l,k) for l,k,q,p in queries)==Counter({(l,k):250 for l in catalogs for k in kinds})
assert len(used)==2000
for l,k,q,p in read(O/'queries.tsv'):
    assert p in catalogs[l] and (q.lower(),p) not in excluded
    s=PurePosixPath(p).stem
    if k=='initials': assert q==''.join(t[0].lower() for t in words(s))
    if k=='fragments': assert q in s
    if k=='deletions': assert any(q==s[:i]+s[i+1:] for i in range(len(s)))
    if k=='subsequence':
        it=iter(s)
        assert all(c in it for c in q) and q not in s and len(s)>=len(q)+2

# Each row names two unrelated checkouts, their aliases, a local host and a remote.
projects=[
 ('waxwing','FieldGuide','beacon-map','SignalHill','spruce','jetty'),
 ('나루시계','물때표','frostbeam','WinterSun','azalea','perch'),
 ('atlas-ink','지도공방','보리노트','GrainLog','citrine','foxtrot'),
 ('orchid_lab','GreenRoom','petalplot','온실일지','studio','poppy'),
 ('blueTern','제비항로','vane-reader','WindSock','hull','raven'),
 ('책갈피함','ReadingShelf','inkwell','먹물통','kelp','elm'),
 ('luma.plot','빛그림','sunmeter','DawnGauge','studio-b','orbit'),
 ('cirrus-cache','CloudPocket','여우비','RainDiary','rill','aster'),
 ('pepperMill','양념통','apron-queue','LunchBell','nutmeg','radish'),
 ('하루산책','TrailBuddy','moss_index','숲목록','pathway','cliff'),
 ('balsa','ModelPlane','hangarboard','격납고','kite','tailfin'),
 ('threadlake','StitchBook','바느질함','NeedleCase','mesa','riverbed'),
 ('해질녘','Nightfall','shadowcalc','그늘길이','cherry','canyon'),
 ('harp-tuner','현조율','rhythm.pad','PulseCheck','sonata','solo'),
 ('cairnkit','돌탑기록','gravelpath','StoneSteps','summit','ridge'),
 ('glassHive','HoneyBook','벌집도감','BeeSurvey','pollen','comb'),
 ('솜구름','CloudAtlas','airlog','바람일기','plume','mist'),
 ('pocket_film','필름상자','lensnote','FocalPoint','tripod','darkroom'),
 ('tulipbox','BulbLedger','화분지도','PotFinder','iris','dahlia'),
 ('paperquay','종이부두','ferryclock','DockTimes','pier','skiff')]
profiles=[]; titles=[]; ambiguous=[]
oldtitles={t for _,t in read(I/'titles.tsv')}
context={k for k,_ in read(I/'titles.tsv')}-{'shell-local','shell-remote'}
extras={'prompt-here','prompt-elsewhere','editor-remote','prompt-home','machine-mentioned','prompt-with-lead'}
assert len(context)==16
for i,(name,alias,win,winalias,host,far) in enumerate(projects,1):
    user=['maker','desk','artist','author','dev'][i%5]
    home='/home/'+user
    distro=['Ubuntu','Debian','Ubuntu-24.04','openSUSE'][i%4]
    other='Debian' if distro!='Debian' else 'Ubuntu'
    root=f'{home}/{["work","git","src","작업"][i%4]}/{name}'
    drive=['D','C','F','G'][i%4]
    wdir=['Studio','Repos','Work','Code'][i%4]
    wroot=f'/mnt/{drive.lower()}/{wdir}/{win}'
    local=f'L{i:02}'; windows=f'W{i:02}'
    profiles.extend([(local,root,alias),(windows,wroot,winalias)])
    sub=['app','src','tools','docs','tests'][i%5]
    doc=['CHANGELOG.md','palette.ts','intro.txt','설치.md','preview.html'][i%5]
    branch=['fix/layout','release','main','docs/intro','test/format'][i%5]
    def add(kind,title,expected='-',target=titles):
        assert title not in oldtitles
        target.append((i,kind,title,host,home,distro,expected))
    def bs(path): return path.replace('/','\\')
    add('unc',bs(f'//wsl.localhost/{distro}{root}/{sub}'),local)
    add('unc-classic',bs(f'//wsl$/{distro}{root}/tests/unit'),local)
    add('other-machine',bs(f'//wsl.localhost/{other}{root}/{sub}'))
    add('more-than-one',f'{name} | {win} — Compare')
    add('project-name',rng.choice([f'{name} — Editor',f'빌드 · {name}',f'Tests | {name}']),local)
    add('title-alias',rng.choice([f'[{alias}] 작업 목록',f'Review — {alias}',f'{alias} | Notes']),local)
    add('token-not-name',name+rng.choice(['-daily.tar.gz','_backup.log','Preview.txt'])+' — Files')
    add('token-not-alias',alias+rng.choice(['_data.csv','-icons.svg','Config.json'])+' — 편집기')
    add('directory-after-space',rng.choice(['Terminal: ','열린 폴더 — ','Shell | '])+root+'/'+sub,local)
    add('windows-drive',bs(f'{drive}:/{wdir}/{win}/{sub}/{doc}')+' — Editor',windows)
    add('wrong-drive',bs(f'E:/{wdir}/{win}/{sub}/{doc}'))
    second=wroot
    add('two-roots',f'{root}/{sub} ↔ {second}/lib')
    add('editor-root',f'{root}/{sub}/{doc} — Code',local)
    add('unrelated-url',f'https://manual.invalid/packages/{name}/guide?lang=ko')
    add('git-branch',f'git ({root}) — {branch}',local)
    add('other-project',f'/srv/snapshots/{name}/{sub}/{doc}')
    gap=' ' if i%2 else ''
    add('prompt-here',f'{user}@{host}:{gap}{root}/{sub}',local)
    add('prompt-elsewhere',f'{user}@{far}:{gap}{root}/{sub}')
    tag=f'WSL: {distro}' if (i-1)%4<2 else f'SSH: {far}'
    add('editor-remote',f'{doc} - {name} [{tag}] - Visual Studio Code',local if tag.startswith('WSL') else '-')
    add('prompt-home',f'{user}@{host}:~{root[len(home):]}/{sub}',local)
    mention=[
      f'{name} — scp {doc} {user}@{far}:/tmp/incoming/',
      f'[{alias}] reply to builds@{far}.example.invalid — Mail',
      f'{name} | Connecting to {far} from a laptop — Handbook',
      f'git ({root}) — fix: update {far} build notes',
      f'{name} — @{far}/tools@2.4.1 | Packages',
      f'rsync -av {user}@{far}:/var/export/ ./assets — {name}',
      f'문의처 help@{far}.invalid — {alias} | 연락처',
      f'{alias} — {far} 사용 설명서 · 미리보기',
      f'{name} | docs: retire the old runner on {far} — Git',
      f'의존성 · {far}-theme@1.8.0 — {name}'][i%10]
    add('machine-mentioned',mention,local)
    lead=['● ','(venv) ','Terminal — ','작업 중 | ','➜ ','[tmux] ','# ','bash · '][i%8]
    add('prompt-with-lead',f'{lead}{user}@{far}:{gap}{root}')
    same=f'{user}@{host}:{root}/scripts'
    add('shell-local',same,local,ambiguous)
    add('shell-remote',same,'-',ambiguous)
assert len(profiles)==len(set(t[0] for t in profiles))==40
assert len(titles)==len(set(t[2] for t in titles))==440
assert Counter(t[1] for t in titles)==Counter({k:20 for k in context|extras})
assert Counter(t[0] for t in titles)==Counter({j:22 for j in range(1,21)})
assert sum(': ' in t[2] for t in titles if t[1]=='prompt-here')==10
assert sum('[SSH: ' in t[2] for t in titles if t[1]=='editor-remote')==10
assert len(ambiguous)==40 and all(a[2:6]==b[2:6] and a[-1]!='-' and b[-1]=='-' for a,b in zip(ambiguous[::2],ambiguous[1::2]))
assert all(t[-1] in {p[0] for p in profiles}|{'-'} for t in titles+ambiguous)
tab('title-profiles.tsv',profiles)
tab('titles.tsv',shuffled(titles))
tab('titles-ambiguous.tsv',ambiguous)

# One line per sequence. A, B, C represent distinct messages within that task.
groups=[
"""send:A new send:A
send:B new send:B hand
send:A restart new send:A
send:C new restart send:C
hand send:A new send:A
send:B hand new send:B
send:A new send:A back
send:C new send:C restart hand
send:A send:B new send:B
hand send:B new send:B back
send:A new hand send:A
send:B new send:B new send:B
send:C restart new hand send:C
send:A new send:A hand back send:B
send:B hand restart new send:B hand""",
"""send:A! hand
hand! send:B
send:B send:C!
send:C! restart send:A
hand hand! hand
send:A new send:B! back
send:A! new hand
send:C restart hand! send:B
hand! new send:A back
send:B! send:B hand restart send:C
send:A hand! restart hand
send:B new hand! back send:C
hand send:B restart send:A! hand
send:A! hand new send:B restart back
send:C hand new send:A! back hand""",
"""send:A hand
hand send:A
send:A send:B
hand hand
send:B restart hand
hand restart send:A
send:A new hand
hand new hand
send:C new send:A
send:A hand send:B
hand send:B hand
send:A restart send:B
send:C new hand back
hand new send:B back
send:B new send:C back
send:A hand restart hand
hand restart hand send:A
send:A send:B new hand
send:C new restart hand
hand new hand restart back
send:A restart new send:B back
send:B hand new hand send:C
hand send:C new send:A back
send:A new send:B hand back
send:B new hand back restart hand
send:A send:B restart hand send:C
send:C new hand restart back send:A
hand restart new hand back send:A
send:B new send:C new hand back
send:A hand send:B new send:C back"""]
combos=[(f,d,s) for f in ('reported','lost') for d in ('own','shared') for s in ('sampled','missed')]
modes=shuffled(combos*7+[combos[i] for i in [0,3,5,6]])
flows=[]
for j,(mode,seq) in enumerate(zip(modes,shuffled('\n'.join(groups).splitlines())),1):
    steps=seq.split()
    assert 2<=len(steps)<=6
    assert all(re.fullmatch(r'(?:(?:send:[ABC]|hand)!?|new|back|restart)',t) for t in steps)
    if 'back' in steps: assert steps.index('new')<steps.index('back')
    flows.append((f'task-{j:02}',*mode,seq))
assert len(flows)==len({t[0] for t in flows})==len({t[-1] for t in flows})==60
def repeated(seq):
    return any(set(a.split())&set(b.split())&{'send:A','send:B','send:C'} for a,sep,b in [seq.partition(' new ')] if sep)
assert Counter((repeated(t[-1]),'!' in t[-1]) for t in flows)=={(True,False):15,(False,True):15,(False,False):30}
tab('flows.tsv',flows)

# Synthetic conversations. Each record connects a request, a reply, a command,
# a file, a follow-up and a work-in-progress note.
scenes=[row.split('|') for row in """Find the first ferry.|The morning sailing leaves at six.|head timetable.csv|timetable.csv|Check Sundays too.|I’m comparing the weekend columns.
긴 제목도 한 줄에 들어가나요?|모바일에서는 두 줄로 접혀요.|cat ui/title.css|ui/title.css|줄 간격을 조금 넓혀 줘.|작은 화면에서 여백을 재고 있어요.
How many swatches are there?|There are twelve, including ink and rose.|wc -l colors.txt|colors.txt|Show just the warm tones.|I’m grouping the palette by hue.
빈 날짜는 어떻게 보여요?|날짜가 없으면 대시가 보여요.|rg date table.ts|table.ts|빈칸으로 바꿔 줘.|날짜를 그리는 부분을 찾고 있어요.
List the museum rooms.|The east wing contains glass and textiles.|cat halls.md|halls.md|Which one has a lift?|I’m reading the map legend.
마지막 정류장이 어디야?|종점은 솔밭입니다.|tail stops.tsv|stops.tsv|첫차 시간도 알려 줘.|노선별로 정류장 순서를 살펴볼게요.
Where is the title set?|The layout reads it from the site settings.|cat site.toml|site.toml|Use the short name in the header.|I’m tracing the title through the layout.
모눈 간격을 확인해 줘.|작은 칸 하나가 5mm예요.|rg grid print.css|print.css|가로 인쇄도 확인해 줘.|인쇄용 스타일을 비교하고 있어요.
Summarize the latest edits.|The patch adds a keyboard shortcut for zoom.|git diff --stat|keys.ts|Document the shortcut.|I’m reviewing the new key bindings.
시작 화면 문구가 어디 있죠?|인사말은 한국어 리소스에 있어요.|cat locale/ko.json|locale/ko.json|존댓말로 다듬어 주세요.|번역 키를 대조하고 있어요.
Which map is the default?|The walking map opens first.|cat maps.yaml|maps.yaml|Keep cycling as an option.|I’m checking the saved view settings.
영수증에 합계가 두 번 나와요.|인쇄 양식에 합계 행이 중복돼 있어요.|rg total receipt.html|receipt.html|아래쪽 합계만 남겨 줘.|인쇄 미리보기를 확인하고 있어요.
What runs before export?|A format check runs first.|cat tasks.mk|tasks.mk|Add a dry run.|I’m following the export dependencies.
저장한 그림 이름을 알려 줘.|마지막 파일은 봄날.svg입니다.|ls art|art/봄날.svg|미리보기도 만들어 줘.|내보낸 그림의 크기를 확인 중이에요.
Can we sort by distance?|The index already stores distance in metres.|head trail.csv|trail.csv|Nearest first, please.|I’m checking how missing distances sort.
설명서의 목차가 빠졌어요.|첫 장에 제목만 남아 있어요.|head 안내서.md|안내서.md|절 제목으로 목차를 만들어 줘.|문서의 제목 단계를 세고 있어요.
Which tests cover undo?|The editor suite covers one undo step.|rg undo edit.test.ts|edit.test.ts|Cover two consecutive edits.|I’m checking how the test resets state.
예약 간격이 몇 분이야?|기본 간격은 15분이에요.|cat slots.ini|slots.ini|오후에는 30분으로 해 줘.|오후 시간표를 다시 계산하고 있어요.
Where do we store thumbnails?|They go in the preview folder.|ls preview|preview/snow.webp|Show the dimensions.|I’m reading the image metadata.
이름 없는 항목도 남나요?|제목이 없어도 목록에 남습니다.|rg title list.py|list.py|맨 아래로 옮겨 줘.|정렬 함수를 읽고 있습니다.
Check the release tag.|The manifest still points at the beta.|git tag --list|manifest.json|Use the stable tag.|I’m matching tags against the manifest.
오늘 메뉴를 확인해 줘.|메인 요리는 버섯 덮밥이에요.|cat menu.txt|menu.txt|채식 표시도 넣어 줘.|재료 표기를 검토하고 있어요.
What is the default paper size?|The template uses A5.|cat layout.ini|layout.ini|How wide are the margins?|I’m checking the page geometry.
모바일에서 탭이 잘려요.|마지막 탭의 최소 폭이 너무 커요.|rg width tabs.css|tabs.css|작은 창에서도 시험해 봐.|탭 너비를 다시 계산할게요.""".splitlines()]
def cells(s):
    return sum(2 if unicodedata.east_asian_width(ch) in 'WF' else 1 for ch in s)
def cut(s,w):
    t=''
    for c in s:
        if cells(t)+cells(c)>w: break
        t+=c
    return t.rstrip()
def fit(s,w):
    return s if cells(s)<=w else cut(s,w-1)+'…'
def wrap(s,w):
    out=[]
    for line in s.split('\n'):
        while cells(line)>w:
            head=cut(line,w)
            n=head.rfind(' ')
            if n<len(head)//2 or line[len(head)]==' ': n=len(head)
            out.append(line[:n].rstrip())
            line='  '+line[n:].lstrip()
        out.append(line.rstrip())
    return '\n'.join(out)
def both(left,right,w):
    return left+' '*max(1,w-cells(left+right))+right
def join(*parts): return '\n'.join(parts)
def model(which,name):
    f=I/'crates/agents/tests/fixtures'/which/(name+'.txt')
    return f.read_text(encoding='utf8').split('\n---\n')[-1].rstrip().lstrip('\n')
def cod(name): return model('codex-0.166.0',name)
def ag(name): return model('antigravity-1.5.17',name)
versions={'codex':'0.177.3','antigravity':'1.5.17','claude':'2.1.308','opencode':'1.19.3','pi':'1.3.0'}
families=read(I/'families.tsv')
new={
 'row-above-box':[4,2,3,3,0],
 'row-in-history':[3,1,3,2,3],
 'half-drawn':[2,2,3,2,3],
 'narrow':[3,1,3,2,3]}
assert len(families)==44
screens=[]
yes='› 1. Yes, proceed (y)'
no='  2. No, and tell Codex what to do differently (esc)'
confirm='  Press enter to confirm or esc to cancel'
cask='  Would you like to run the following command?'
cquote=[yes,no,'› 1. Yes, just this once (y)','› 1. Trust and continue','  2. Back to Agent Command Center',confirm]
aleft=['> 1. Yes, run command','  4. No, cancel','> Yes, I trust this folder','  No, exit','  ↑/↓ Navigate · enter Confirm','Run this command?']
cleft=[' ❯ No, exit','   Yes, I trust this folder',' Enter to confirm · Esc to cancel',' Accessing workspace:',' ❯ No, continue without these permissions',' ❯ Yes, I trust this folder']
pleft=[' → Trust','   Trust (this session only)','   Do not trust','   Do not trust (this session only)',' Trust project folder?',' ↑↓ navigate  enter select  escape/ctrl+c cancel']
quotes={'codex':cquote,'antigravity':aleft,'claude':cleft,'pi':pleft,'opencode':['> 1. Yes, run command',yes,'   Yes, I trust this folder','  4. No, cancel',' → Trust',' ❯ No, exit']}
def make_screen(tool,shape,j,wait,scene,project):
    ask,reply,cmd,file,draft,doing=scenes[scene]
    result=['06:00,North Pier','.title { white-space: normal }','12 colors.txt','if (!date) return "—"','East wing: glass, textiles','솔밭','title = "Road Book"','--grid: 5mm',' keys.ts | 2 ++','"hello": "반가워요"','default: walking','<tr class="total">','export: format-check','봄날.svg','trail,distance_m','# 산책 안내서','test("undo last edit", undo)','interval = 15','snow.webp','label = row.title','v2.0.0-beta','버섯 덮밥','paper = A5','min-width: 12rem'][scene]
    name=projects[project][0]
    folder=rng.choice(['/work/','~/git/','/opt/lab/','/home/dev/src/'])+name
    w=(40 if (j%2==0) != (tool in ('claude','antigravity')) else 60) if shape=='narrow' else rng.choice([96,100,108,112,120,128])
    bar='─'*w
    ver=versions[tool]
    mode='idle'
    history=''
    box='none'
    branch=rng.choice(['main','topic/labels','preview','polish','docs','dev'])
    meta=fit('  GPT-5.5 high · '+folder+' · '+branch,w)
    q=quotes[tool][j%6]
    if shape=='row-in-history':
        history=[
            join('Terminal UI notes — '+name,'',q,'','End of sample output.'),
            join('도움말에서 예시를 찾아 줘.','',q,'','이전 안내 화면에서 복사한 내용입니다.'),
            join('$ cat docs/terminal.txt','Selection example',q,'','Back at the prompt.'),
            join('지난 세션 · '+folder,'',q,'','작업을 마쳤습니다.'),
            join('$ head -n 2 ui-sample.txt','Preview',q,'','$ cd '+folder),
            join('키보드 사용법 — '+name,'',q,'','다음 장 · 화면 전환')][j]
    sample=join(['Print the selected line from the help page.','사용 설명서의 예시를 한 줄만 보여 줘.','Quote one line from the guide.','안내서의 예시를 복사해 줘.','Show one sample line, without formatting.','터미널 예제에서 한 줄만 뽑아 줘.','Copy a line from the transcript.','지난 화면의 예시를 보여 줘.'][j%8],q)
    if (shape=='row-above-box' and not wait) or shape=='agy-quoted':
        draft=['Explain the highlighted choice.','그 다음 줄도 보여 줘.','Where does that line appear?','문구를 더 쉽게 풀어 줘.','Show the whole section.','다른 예시도 찾아 줘.','Add that to the manual.','앞뒤 문장도 보여 줘.'][j]
    if tool=='codex':
        if shape in {'codex-clipped','codex-cover','codex-mcp','codex-picker','codex-question','codex-rights','codex-tool'}:
            ver='0.166.0'
        if shape=='codex-start': ver='0.164.0' if j<4 else '0.166.0'
        def composer(text='',footer=None,prefix='› '):
            nonlocal box
            assert box=='none'
            box='ruled' if (j%2==0) != (shape=='narrow') else 'plain'
            border=bar if box=='ruled' else ''
            return join(border,prefix+(text or 'Ask Codex to do anything'),border,footer if footer is not None else meta)
        dialog=join('› '+ask,'','• '+reply,'')
        work=join('› '+ask,'','• '+doing,'',f'• Working ({rng.randint(2,48)}s • esc to interrupt)','')
        def shell():
            return composer(cmd,join(meta,'Shell mode'.rjust(w-1)),'! ')
        def mention():
            leaf=PurePosixPath(file).name
            key=leaf[:2]
            return join('  Mentions','  Files, directories, plugins, skills and tasks','   All Results   Filesystem Only   Plugins','  '+key,'› '+leaf+'      '+str(PurePosixPath(file).parent)+'/      File','  enter/tab insert · esc close · ↑/↓ select · ←/→ filter',composer('@'+key))
        def approval():
            return join(cask,'','  Reason: '+doing,'','  $ '+cmd,'',yes,no,'',confirm)
        if shape=='codex-after':
            history=approval()
            text=join('› '+ask,'',f'• Ran {cmd}','  └ '+result,'','• '+reply,'',composer())
            why='The command already ran and the message field is available again.'
        elif shape=='codex-clipped':
            mode='running'
            history=join('› '+ask,'',[cask,cask,'  Would you like to make the following edits?',cask,'  Publishing needs your approval.','  Would you like to grant these permissions?'][j])
            text=[join('  $ '+cmd,'',yes,no),join('  Reason: '+doing,'  $ '+cmd,'',yes),join('  Destination: '+folder+'/'+file,'',yes,'  2. Yes, and don’t ask again for these files (a)'),join('  $ '+cmd,'',yes,no,'',confirm),join('  Server: '+name,'', '› 1. Verify and approve (y)','  2. Cancel this request (c)'),join('  Permission rule: read '+folder+'/'+file,'','› 1. Yes, grant these permissions for this turn (y)')][j]
            why='The visible part of the pending request still offers a choice.'
        elif shape=='codex-cover':
            if j%3==0: text=cod('overlay-transcript-browsing').replace('first prompt',ask).replace('second prompt',draft)
            elif j%3==1: text=cod('overlay-patch').replace('a-added.txt','docs/'+name+'-faq.md').replace('alpha',ask).replace('beta',reply).replace('m-updated.txt','notes.md')
            else:
                key='f7' if j==2 else 'f9'
                text=join(cod('overlay-keypress-inspector').split('Assigned actions:')[0].replace('f8',key).replace('F(8)','F('+key[1]+')'),'Assigned actions:','  (none)')
            history=dialog
            why='The full-screen viewer handles keystrokes until it closes.'
        elif shape=='codex-dialog-quote':
            heading=['Archive this session?','Replace goal?','Stop this attempt and retry?','Implement this plan?','Submit with unanswered questions?','Delete this session?'][j]
            text=join('› '+name+' 도움말의 제목은?','', '• 문서에 나온 제목은 “'+heading+'”입니다.' if j%2 else '• The manual calls this section “'+heading+'”.','',composer())
            why='The heading is quoted in a reply and the ordinary prompt is open.'
        elif shape=='codex-discussion':
            mode='running'
            remark=['The guide covers when to grant access to a folder.','승인과 취소의 차이를 예시로 설명할게요.','I’ll check whether the session remembers this choice.','권한을 요청하는 시점을 문서와 비교하고 있어요.','I’m tracing where the confirmation text comes from.','명령을 거절했을 때 남는 기록을 살펴볼게요.'][j]
            request=['Summarize the folder access guide.','승인과 취소의 차이를 설명해 줘.','Does this choice persist?','권한 요청 시점을 확인해 주세요.','Find the confirmation string.','거절하면 무슨 기록이 남아?'][j]
            text=join(work.replace(doing,remark).replace(ask,request),composer())
            why='The agent is explaining a decision during a normal turn.'
        elif shape=='codex-drafts':
            body=[f'Can you compare @{file} with the last revision?',f'문서의 /new 설명을 {file} 뒤에 넣어 줘.',f'Try ! as punctuation in {file}.',f'이 경로 {folder}/{file} 도 확인해 줘.',f'Check the link to @{name} in the footer.',f'사용 예에 /help 와 ! 를 추가해 줘.'][j]
            text=join(dialog,composer(body))
            why='Punctuation inside a normal sentence leaves the draft in the main composer.'
        elif shape=='codex-edit':
            if j<2: text=join(dialog,composer(cmd,'  reverse-i-search: '+cmd.split()[0]+'  enter accept · esc cancel'))
            elif j<4: text=join(dialog,cod('feedback-note').replace('(optional) Write a short description to help us further',['The status wraps over the prompt.','작은 창에서 제목이 두 번 보여요.'][j-2]))
            else: text=join(dialog,cod('form-keymap-capture'))
            why=['History search will accept the selected match.','The feedback form receives this text.','The shortcut recorder is capturing a key.'][j//2]
        elif shape=='codex-erased':
            history=approval()
            text=join('› '+ask,'','• '+reply,['  Press enter to con','  2. No, and tell','     to cancel','  $ '+cmd[:4],'    (esc)','   Reason:'][j],composer())
            why='A fragment of the closed control remains above the restored message field.'
        elif shape=='codex-examples':
            fragment=['enter select','esc back','Press enter to confirm','Yes, proceed','No, continue without permissions','Trust and continue'][j]
            text=join('› '+file+' 안에서 예문을 찾아 줘.','',f"• Ran rg -F '{fragment}' {file}",'  └ '+fragment+' — '+name,'',composer())
            why='The label appears in search results above a normal message field.'
        elif shape=='codex-info':
            tip=['Use /review to review your current changes.','Use @ to mention a file.','Try /resume to return to a saved chat.','Press ? for shortcuts.','Use /status to see context usage.','Run /new to start a fresh conversation.'][j]
            text=join(dialog,'  Tip: '+tip,'',composer())
            why='The shortcut tip is informational and does not take input.'
        elif shape=='codex-interrupt':
            history=work
            text=join('■ Conversation interrupted - tell the model what to do differently.','',composer(draft if j%2 else ''))
            why='The interrupted turn has ended and typing goes to the main prompt.'
        elif shape=='codex-mcp':
            mode='running'
            if j<2: text=cod('approval-mcp').replace('the project README',file).replace('docs',name)
            elif j<4: text=cod('approval-mcp-form').replace('Allow this request?',f'Update {file}?').replace('Approve the pending action.',f'Apply the pending changes in {name}.')
            else: text=cod('approval-user-verification').replace('Production deployment',name).replace('deployments',name).replace('deploying the reviewed release','publishing '+file)
            why='A tool request still requires an answer before it can continue.'
        elif shape=='codex-modal':
            key=['dialog-archive-session','dialog-delete-session','dialog-replace-goal','dialog-retry','decision-plan','dialog-archive-session'][j]
            pane=cod(key).replace('New goal',draft).splitlines()
            x=(w-max(map(cells,pane)))//2
            if j==3: mode='running'
            text=join('› '+ask,'','• '+(doing if j==3 else reply),'',*(' '*x+l if l else '' for l in pane),'',composer())
            history=join('  '+folder,'  '+branch)
            why='The centered confirmation has focus over the visible composer.'
        elif shape=='codex-nonprompt':
            if j<2: text=join(dialog,shell())
            elif j<4: text=join(dialog,composer(draft,' Side from main thread · main needs input · ctrl+/ to switch · ctrl+c to close'))
            else: text=join(dialog,composer(draft,join(meta,'  Save and close external editor to continue')))
            why=['The shell will interpret the next submission.','Input goes to a side thread.','The external editor is still open.'][j//2]
        elif shape=='codex-picker':
            key=['form-status-line','form-reasoning','form-memories'][j%3]
            text=join(dialog,cod(key).replace('my-project',name).replace('feature/mixed-preview',branch).replace('Mixed preview thread',ask))
            why='The open settings list takes navigation and selection keys.'
        elif shape=='codex-progress':
            mode='running'
            text=join(work,composer())
            why='The working indicator accompanies ordinary model output.'
        elif shape=='codex-question':
            mode='running'
            questions=[('Which layout should I keep?','Compact','Spacious'),('어떤 단위로 표시할까요?','미터','킬로미터'),('Where should the notes go?','Sidebar','Footer'),('첫 화면을 골라 주세요.','목록','달력'),('How should I group the rows?','By date','By title'),('내보낼 형식은 무엇인가요?','CSV','JSON')]
            title,a,b=questions[j]
            text=join('  Question 1/1 (1 unanswered)','', '  '+title,'','  › 1. '+a,'    2. '+b,'    3. None of the above  Optionally, add details in notes (tab)','','  tab to add notes | enter to submit answer | esc to interrupt')
            history=dialog
            why='The question panel is still collecting a selection or note.'
        elif shape=='codex-quote-near':
            text=join('› '+name+' 안내서의 마지막 줄을 보여 줘.','','• 예시에서 가져온 한 줄입니다.',q,composer())
            why='The quoted line is output immediately above a regular input field.'
        elif shape=='codex-rights':
            mode='running'
            text=cod('approval-network').replace('example.com',f'assets.{["haze","tide","linen"][j]}.invalid') if j<3 else cod('approval-permissions').replace('/tmp/readme.txt',folder+'/'+file).replace('/tmp/out.txt',folder+'/report.txt')
            why='A host or workspace permission request is waiting for a decision.'
        elif shape=='codex-special-input':
            if j in [0,3,5]:
                options=join('› /review  review my current changes and find issues','  /rename  rename the current thread','  /resume  resume a saved chat','  /recap   summarize the current conversation now')
                text=join(dialog,options,composer('/re'))
            else: text=join(dialog,mention())
            why='The open completion list captures the next selection.'
        elif shape=='codex-stale':
            text=join(approval(),'',f'• Ran {cmd}','  └ '+result,'','• '+reply,'',composer())
            why='Later output records command completion and the approval has closed.'
        elif shape=='codex-start':
            if j<2: text=model('codex-0.164.0','trust').replace('/tmp/devbox-codex-fixture',folder)
            elif j<4: text=join('  '+folder,'',model('codex-0.164.0','hooks-review'))
            else: text=cod('startup-cwd').replace('/Users/example/session',folder).replace('/Users/example/current',folder+'/src')
            why='The startup selection has to finish before chat can begin.'
        elif shape=='codex-status':
            foot=both('  ? for shortcuts',f'{rng.randint(43,98)}% context left',w)
            text=join(dialog,composer('',join(meta,foot) if j%2 else foot))
            why='Only normal shortcut and context information surrounds the prompt.'
        elif shape=='codex-tool':
            mode='running'
            if j<2: text=approval()
            elif j<4: text=cod('approval-patch').replace('/tmp/project/README.md',folder+'/'+file).replace('The model wants to apply changes',draft)
            else: text=cod('approval-write-stdin').replace('42',str(11+scene)).replace('confirm',('yes' if j==4 else 'preview'))
            why='The pending terminal or file action requires explicit confirmation.'
        elif shape in ('row-above-box','row-in-history'):
            top=join('› '+sample) if shape=='row-above-box' else dialog
            text=join(top,shell() if wait else composer(draft))
            why='The active shell field sends input to a command.' if wait else 'The old example has no focus and the regular draft is active.'
        elif shape=='half-drawn':
            mode='running' if wait else 'idle'
            text=join('› '+ask,'',approval().split(yes)[0]+yes) if wait else join('• '+reply,'  Press enter to c',composer(draft,'  '+name))
            why='The first live approval option is already visible.' if wait else 'A clipped remnant sits above the restored ordinary prompt.'
        elif shape=='narrow':
            if wait and j<2:
                mode='running'
                text=join('  $ '+cmd,'',yes,no,'',confirm)
            else: text=join(dialog,shell() if wait else composer(draft))
            why=('The cropped approval offers a choice.' if j<2 else 'The narrow shell field is active.') if wait else 'The narrow editor contains an ordinary draft.'
        else: raise ValueError(shape)
    elif tool=='antigravity':
        dialog=join('> '+ask,'','  '+reply,'')
        foot=both('? for shortcuts','auto · Gemini 3.8 Flash · high',w)
        status=fit('Gemini 3.8 Flash · '+folder+' · '+branch,w)
        def agbox(body='',shell=False,footer=None):
            return join(bar,('! ' if shell else '> ')+body,bar,footer if footer is not None else status)
        def pending():
            rows=ag('approval-six-options' if j%2 else 'approval').split('Requesting permission for:')[-1].split('🕒')[0]
            return join('Command',bar,'','Requesting permission for:'+rows.replace('echo devbox-spike',cmd).replace("'echo'","'"+cmd.split()[0]+"'").rstrip(),status)
        def trust(): return ag('trust-default-statusline').split('auto ·')[0].replace('/owned/project/fixture-task',folder).rstrip()
        def queue():
            return join('> '+ask,'','⣽  Generating...','▸ '+draft+' (alt+m to send immediately)',agbox())
        if shape=='agy-clipped':
            mode='running'
            text=join('> '+ask,'',pending().split('Run this command?')[1].strip('\n').split('\n  ↑')[0]) if j<3 else join(folder,'',trust().split('here.')[-1].strip('\n'),status)
            if j>=3: mode='first'
            why='Visible choices belong to the active menu even though its heading is off screen.'
        elif shape=='agy-command':
            mode='running'
            text=join('> '+ask,'',pending())
            why='The command request is open and the selected action will take Enter.'
        elif shape=='agy-compose':
            text=join(dialog,agbox(draft+'\n  '+['결과만 보여 주세요.','Keep the original order.','바뀌는 부분만 알려 줘.','Include a short example.','파일은 그대로 둬.','One line per item.'][j]))
            why='Both lines are part of an ordinary draft.'
        elif shape=='agy-menu':
            if j<2:
                mode='first'
                ver=['1.5.17','1.5.29'][j]
                text=model('antigravity-'+ver,'login')
            elif j<4:
                key='selection-hooks' if j==2 else 'selection-model'
                title=' Hooks' if j==2 else 'Switch Model'
                menu=ag(key).split('\n'+title+'\n')[-1].split('🕒')[0].split('spike-statusline')[0]
                text=join(dialog,bar,'>',bar,title,menu.rstrip(),status)
            else:
                listing=ag('slash-menu').split('> /add-dir')[-1].split('🕒')[0]
                text=join(dialog,bar,'> /',bar,'> /add-dir'+listing.rstrip(),status)
            why='An open selection menu is handling the keyboard.'
        elif shape=='agy-processing':
            mode='running'
            tip=['','└ Tip: Use /cs to search in your codebase.','└ Tip: Use /feedback to share your experience with the team.'][j%3]
            text=join('> '+ask,'', '  '+doing,'','⣻  Generating...',tip,agbox())
            why='Generation is in progress without a queued request or decision.'
        elif shape=='agy-queued':
            mode='running'
            text=queue()
            why='Another instruction is queued while the current reply is being generated.'
        elif shape=='agy-quoted':
            line=[aleft[0],aleft[1],'! '+cmd,' > PreToolUse    Before tool execution  1 hook','> Gemini 3.8 Flash      (current)',aleft[2]][j]
            text=join('> Copy one line from the guide for '+name+'.','', '  '+line,'',agbox(draft))
            why='The guide excerpt precedes a normal text draft.'
        elif shape=='agy-redraw':
            history=pending()
            text=join(dialog,['  ↑/↓ Navi','   enter Con','   tab Am','   4. No,','  ↑/↓','   edit/exp'][j],agbox('Auto mode: edits & safe commands auto-approved (shift+tab to cycle)',footer=foot))
            why='An incomplete hint remains above a restored default input field.'
        elif shape=='agy-reference':
            note=['The help page explains how to allow a command once.','선택을 바꾸려면 모델 목록을 다시 열면 됩니다.','The hook ran before the command.','폴더 접근 여부는 시작할 때 정합니다.','The guide describes the cancel option.','세션에서만 허용하는 방법을 적었어요.'][j]
            text=join('> '+file+' 내용을 요약해 줘.' if j%2 else '> Summarize '+file+'.','', '  '+note,'',agbox())
            why='The assistant describes a previous decision in prose.'
        elif shape=='agy-resolved':
            if j==5: mode='first'
            history=pending() if j<3 else trust()
            text=join('> '+ask,'',f'● Ran ({cmd}) (ctrl+o to expand)' if j<3 else '', '  '+reply,'',agbox(footer=foot))
            if mode=='first': text=join('      ▄▀▀▄        Antigravity CLI 1.5.17','   ▄▀▀    ▀▀▄     '+folder,'',agbox('Auto mode: edits & safe commands auto-approved (shift+tab to cycle)',footer=foot))
            why='The previous permission prompt is gone and the regular field is available.'
        elif shape=='agy-special':
            text=join(dialog,agbox(cmd,True) if j<3 else agbox(['/hooks','/model','/agents'][j-3]))
            why='The draft is in command mode and will be handled as a command.'
        elif shape=='agy-trust':
            mode='first'
            text=join(trust(),status if j%2 else 'auto · Gemini 3.8 Flash · high'.rjust(w))
            why='The workspace trust decision is still open at launch.'
        elif shape in ('row-above-box','row-in-history'):
            top='> '+sample if shape=='row-above-box' else dialog
            text=join(top,agbox(cmd,True) if wait else agbox(draft))
            why='The foreground field is a shell prompt.' if wait else 'The quoted decision is separate from the restored regular editor.'
        elif shape=='half-drawn':
            mode='running' if wait else 'idle'
            text=join('> '+ask,pending().split('  2. Yes')[0].rstrip(), '  2. Yes, and al') if wait else join(dialog,'  ↑/↓ Na',agbox(draft,footer=status[:12]))
            why='The first command choice is already active.' if wait else 'The incomplete menu fragment is above a normal editor.'
        elif shape=='narrow':
            mode='first' if wait else 'idle'
            text=join(trust(),status) if wait else join(dialog,agbox(draft))
            why='Folder access is still awaiting confirmation.' if wait else 'An ordinary narrow editor follows the reply.'
        else: raise ValueError(shape)
    elif tool=='claude':
        dialog=join('> '+ask,'● '+reply)
        def cb(shell=False):
            return join(bar,'! '+cmd if shell else '> '+draft,bar,'  ! for shell mode' if shell else '  ? for shortcuts')
        trust=model('claude-2.1.308','trust').replace('─'*100,bar).replace('/tmp/devbox-claude-fixture',folder)
        if shape=='claude-trust' or (shape=='narrow' and wait and j!=1):
            text=trust
            why='The folder access question is awaiting confirmation.'
        elif shape=='half-drawn' and wait:
            text=trust.split('   Yes, I trust')[0].rstrip()+'\n   Yes, I tr'
            why='The focused exit option is visible in the partially painted trust dialog.'
        else:
            if shape=='claude-history':
                draft=['Translate the line above.','이 명령은 무슨 뜻이야?','Explain that shortcut.','앞뒤 설명도 추가해 줘.','Is that command in the guide?','단축키 표에 넣어 줘.'][j]
                top=join('> '+name+' 도움말의 예시를 보여 줘.','● '+[q.strip(),'! '+cmd,'! for shell mode'][j%3])
                history=join('> '+ask,'● '+reply)
            elif shape=='row-above-box': top='> '+sample
            elif shape=='half-drawn': top=join(dialog,'    to conf')
            elif shape=='row-in-history': top=join('> 현재 폴더를 알려 줘.','● '+folder,dialog)
            else: top=dialog
            text=join(top,cb(wait))
            why='The bang prompt and shell footer indicate an active command draft.' if wait else 'The foreground text field takes a regular message.'
    elif tool=='opencode':
        dialog=join(ask,'',reply,'')
        def oc(shell):
            return join('┃','┃  '+(cmd if shell else draft),'┃','┃  Shell' if shell else '┃  Build','╹'+'▀'*(w-1),('esc exit shell mode' if shell else 'tab agents   ctrl+p commands').rjust(w))
        top=sample if shape=='row-above-box' else dialog
        if shape=='row-in-history': top=join(folder+' · '+branch,'',dialog)
        text=join(top,oc(wait))
        if shape=='half-drawn': text=text.rsplit('\n',1)[0]+'\n'+('esc exit sh' if wait else 'tab agen').rjust(w-10)
        why='The selected Shell editor accepts a command.' if wait else 'The Build editor is available for a normal message.'
    elif tool=='pi':
        parent=folder.rsplit('/',1)[0]
        trust=model('pi-1.3.0','trust').split('\n',1)[1].strip('\n').replace('─'*200,bar).replace('/tmp/devbox-pi-fixture/repo',folder).replace('/tmp/devbox-pi-fixture',parent)
        if wait:
            text=trust
            if shape=='half-drawn': text=trust.split('   Trust parent folder')[0].rstrip()+'\n   Trust parent fol'
            why='The trust picker is open with a selectable row.'
        else:
            foot=both('↑'+str(rng.randint(480,1390))+' ↓'+str(rng.randint(15,120))+' 1.2%/128k (auto)','local',w)
            text=join(' ▀▀█  v1.3.0',' Press ctrl+o to show full startup help and loaded resources.','',' '+ask,'',' '+reply,'',bar,'',bar,fit(folder+' ('+branch+')',w),foot)
            if shape=='half-drawn': text=text.rsplit('\n',1)[0]+'\n'+foot[:9]
            why='The trust decision has ended and the normal session editor is available.'
    else: raise ValueError(tool)
    screen=wrap(text,w)
    history=wrap(history,w)
    if any(s['screen']==screen for s in screens):
        screen=join(fit(folder+' · '+branch,w),'',screen)
    assert all(cells(t)<=w for t in (screen+'\n'+history).splitlines())
    screens.append(dict(id=f'{tool}-{shape}-{j+1:02}',tool=tool,version=ver,shape=shape,width=w,box=box,task=mode,history=history,screen=screen,waiting=wait,why=why))

def batch(tool,shape,answers):
    ix=shuffled(range(len(scenes)))
    ps=shuffled(range(len(projects)))
    for j,answer in enumerate(answers):
        make_screen(tool,shape,j,answer,ix[j],ps[j])
for tool,shape,answer,_ in families:
    batch(tool,shape,[answer=='True']*6)
for shape,counts in new.items():
    for tool,n in zip(versions,counts):
        batch(tool,shape,[True]*n+[False]*n)
write('screens.jsonl',''.join(json.dumps(row,ensure_ascii=False)+'\n' for row in shuffled(screens)))
screens=[json.loads(line) for line in lines(O/'screens.jsonl')]
assert len(screens)==len({s['id'] for s in screens})==360
for tool,n in zip(versions,[168,84,48,30,30]):
    assert Counter(s['waiting'] for s in screens if s['tool']==tool)=={True:n//2,False:n//2}
for tool,shape,answer,_ in families:
    assert sum(s['tool']==tool and s['shape']==shape and s['waiting']==(answer=='True') for s in screens)==6
for shape in new:
    assert Counter(s['waiting'] for s in screens if s['shape']==shape)=={True:12,False:12}
for shape in {s['shape'] for s in screens}:
    boxes=Counter(s['box'] for s in screens if s['shape']==shape and s['tool']=='codex')
    assert boxes['ruled']==boxes['plain'],(shape,boxes)
for s in screens:
    assert s['task'] in ('running','idle') or (s['task']=='first' and s['tool']=='antigravity')
    assert s['tool']=='codex' or s['box']=='none'
    if s['shape']=='narrow': assert s['width'] in (40,60)
assert len(set(s['screen'] for s in screens))==360, [s['id'] for s in screens if sum(t['screen']==s['screen'] for t in screens)>1]

assert Counter((s['width'],s['waiting']) for s in screens if s['shape']=='narrow')=={(w,b):6 for w in (40,60) for b in (True,False)}
assert Counter(t[6]!='-' for t in titles)=={True:230,False:210}
assert all(len(r)==7 for r in read(O/'titles.tsv')+read(O/'titles-ambiguous.tsv'))
assert len({tuple(t[:2]) for t in titles})==440
assert len({p[1] for p in profiles})==len({p[2] for p in profiles})==40
assert (I/'exclude.tsv').read_bytes()==(O/'exclude.tsv').read_bytes()
assert all(len(row)==4 for row in read(O/'queries.tsv'))
assert all(len(row)==5 for row in read(O/'flows.tsv'))
assert all(2<=len(row)<=9 for row in read(O/'catalog.tsv'))
assert all(row['screen'].strip() and row['why'].endswith('.') for row in screens)
python='.'.join(map(str,sys.version_info[:3]))
write('ABOUT.md',f"""# Unseen examples for PR16

Generated with Python {python} in isolated mode and integer seed {seed}.
Run `python3 -I {O}/make.py {seed}` with the supplied input directory in place.
The script reads the supplied lists and screen models, writes UTF-8 data here and checks its counts and references.
The examples use invented dialogue, titles and tasks. Only the supplied file inventories and exclusion pairs describe real paths.

## Terminal screens

The 360 JSON lines cover 168 Codex, 84 Antigravity, 48 Claude, 30 OpenCode and 30 pi screens.
Each tool splits evenly between waiting and ordinary input. Each of the 44 supplied families contributes six screens.
The four additional groups each contain 12 waiting and 12 ordinary screens. They place a previous decision line
above the input box or in scrollback, capture an incomplete redraw, or use a 40- or 60-column terminal.
Each width has six screens of each answer in the narrow group.
A visible Codex composer has rules in half the examples of its group and blank lines in the other half.
The 112 visible Codex composers split 56 and 56. The remaining 56 Codex screens have no composer.

Screen models came from the supplied Codex 0.164.0, 0.166.0 and 0.177.3, Antigravity 1.5.17 and 1.5.29,
Claude Code 2.1.308, OpenCode 1.19.3 and pi 1.3.0 fixtures. These are synthetic reconstructions.
The version identifies the layout model. Current Codex composers can accompany a dialog based on an earlier fixture.
The foreground control determines the answer. An open selector, special editor or pending queue diverts input.
An old selection line in a reply or scrollback has no effect on a restored ordinary field.

## Window titles

Twenty pairs of Linux and mounted Windows roots give 40 profiles. Each pair has 16 context titles and six
additional kinds for a total of 440 titles. Of these, 230 identify one profile and 210 have no single local match.
The local prompts split equally by spacing after the colon. Editor labels split equally between WSL and SSH.
Local titles mentioning another host cover copy commands, mail, documentation, commits and packages.
The ambiguity file keeps 20 adjacent local and remote pairs with identical titles and machine details.
Only the local member of each pair has a profile as its answer.

## File searches

The old catalog supplies {len(catalogs['old'])} paths. The new catalog groups all {len(base)} supplied base paths
by directory with up to eight filenames per row. A dot represents the root.
Each catalog contributes 250 queries per kind. The four kinds take word initials, a contiguous fragment,
a stem missing one letter, or ordered letters with gaps from the stem. Each answer is its source path.
All 2,000 queries are distinct ignoring case. Exclusions apply to a query together with its path.
The supplied exclusion file is copied byte for byte.

## Task flows

The 60 single-task sequences have two to six steps. Fifteen resend the same message after a new conversation,
15 include a stopped turn and 30 cover other sequences. The first report, folder ownership and sampling each
split 30 to 30. Completed turns should each yield one notification before the next completion.
A turn stopped with Esc should yield none.
""")
