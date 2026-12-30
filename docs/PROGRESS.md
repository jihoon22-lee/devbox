# 진행 원장

devbox의 진행 상태를 적는 **유일한 원장**이다. 계획 문서의 체크박스와 상태 줄은 보조다. 세션을 시작하고 끝낼 때 [CONVENTIONS §11](../CONVENTIONS.md#11-기록과-인계)대로 이 파일을 읽고 고친다.

## 0. 읽는 법
- 이 파일은 지금 상태만 적고 **200줄을 넘기지 않는다**(사용자 결정 4, S8-2). 줄이기 전 전문(S0–S8-0의 결정 표·과제 기록·계획 대비 편차·세션 기록)과 끝난 계획은 [docs/history.md](history.md)의 고정 링크로 본다. 지난 결과·근거 경로·Ruling은 거기서 찾는다.
- 구성: 0 읽는 법 · 1 현재 위치 · 2 열린 결정 · 3 1.0.0 공개 게이트 · 4 열린 후속 · 5 유효한 결정 · 6 근거 보관 · 7 최근 세션.
- 이 파일은 PR과 함께 main에 들어간다. 작업 중인 브랜치가 있으면 **그 브랜치의 이 파일이 더 최신**이다(CONVENTIONS §11 세션 시작 2).
- 판정은 PASS·FAIL·NOT_RUN이다. 실행하지 않은 확인은 PASS로 쓰지 않는다. 결과는 그 결과를 낸 source SHA의 것이다.
- 날짜는 `YYYY-MM-DD`, 시각은 KST다. 근거 경로 `devbox-verification/…`은 이 PC에만 있다(§6).
- **세션 규칙:** 세션이 끝날 때 §7에 한 줄을 더하고 최근 10줄만 남긴다. 밀려난 줄은 이 파일의 git 이력에 남는다. 이 규칙이 "오래된 줄은 지우지 않는다"를 대신한다(근거: 결정 4).

## 1. 현재 위치
### v1.1.0 공개 이후 최적화
- 노트 전환 후 검색 결과와 선택 유지 · 접힌 제목과 본문에 걸친 검색 결과가 원문·읽기·탭 전환 뒤에도 보이도록 복원했다. 일반 선택과 편집 후에는 사용자가 정한 접힘을 유지한다. Chromium에서 선택한 본문 표시 0/20→20/20, 파일 변화 0건. 늦은 편집권·디스크 조회가 최신 저장이나 복구본을 덮지 않도록 하고 이름 변경 뒤 충돌 비교를 복원했다. 전환 후 메모리 증가 16.1%와 32KiB 첫 읽기 109.1ms는 목표 미달. 별도 브라우저 8시간 시험은 WSL 메모리 압력으로 369/480회 중단. 이전 Windows 첫 표시와 셸·에이전트 전환은 목표 초과. Windows 실제 한글 입력기·내레이터·시스템 배율 수동 확인 미실행. #801 최종 문서 반영 후 필수 CI 확인. 근거는 `devbox-verification/stability-110/12/`에 있다.
### [Devbox v1.1.0 정식 공개](https://github.com/jihoon22-lee/devbox/releases/tag/v1.1.0) · 2026-12-27
- 프로젝트 없이 셸과 에이전트 작업을 열고 탭을 나눠 쓴다. 여섯 도구와 대화하고 작업을 맡긴다. 개인 작업·서비스·예약을 관리하고 Markdown 노트를 표와 보드로 본다.
- 공개 · main `1980f1ac`의 주석 태그 `v1.1.0`을 2026-12-27 13:27 KST에 정식으로 공개했다. [태그 빌드 52055109482](https://github.com/jihoon22-lee/devbox/actions/runs/52055109482)는 16분이 걸렸다(목표 40분). 익명으로 받은 `devbox-1.1.0-setup.exe`의 SHA-256(`8f4a263b…`)이 태그 빌드의 영수증과 같고 최신 정식판으로 표시된다. 릴리스 노트는 태그 메시지와 같다.
- 공개 전 확인 · 같은 커밋의 [설치본 빌드 52050391429](https://github.com/jihoon22-lee/devbox/actions/runs/52050391429)를 `accept` 채널에서 세 번 따로 시험했고 모두 PASS다. 1.0.5 → 1.1.0 업데이트 `1980f1ac-e54c5235` 4건, 새 설치 `1980f1ac-595ba34a` 9건, 터미널 왕복 `1980f1ac-6f768119` 6건(SC10 p50 3.2 ms·p95 21.5 ms, 목표 25 ms)이다. 매번 정리를 마쳤고 운영 지문은 그대로였다.
- 운영 · 이 PC 한 대에서 설정 → 정보의 업데이트로 1.0.5 → 1.1.0을 설치했다. 13:35:52에 한 번 요청했고 13:36:55에 앱과 데몬이 1.1.0으로 도는 것을 확인했다. 실행 파일은 공개한 설치본과 태그 빌드의 것과 같다. 프로젝트, 에이전트 작업 기록, 노트, 유휴 셸과 tmux 서버가 그대로였고 시작 문제와 오류 기록은 0건이다. 설정은 기본 `tmux.conf`만 새 판으로 바뀌었다. 이 PC에는 실행과 예약 기록이 없어 그 변환은 합성 자료로만 확인했다. 업데이트 전 사본은 `~/devbox-backup-1.0.5-20261227-1332`에 있고 사용자가 지울 때까지 둔다. 수용과 운영은 이 PC의 결과다.
- [PR18 #787](https://github.com/jihoon22-lee/devbox/pull/787) · [개발·검증 원장 전문](https://github.com/jihoon22-lee/devbox/blob/1980f1ac474a75cae1319488e58b09e828f4516e/docs/PROGRESS.md#1-현재-위치) · [실행 계획](https://github.com/jihoon22-lee/devbox/blob/1980f1ac474a75cae1319488e58b09e828f4516e/docs/superpowers/plans/2026-12-23-devbox-v1.1.0/00-roadmap.md) · [PR17 측정과 실기](https://github.com/jihoon22-lee/devbox/pull/786)

#### v1.1.0 공개 당시의 한계와 미실행 항목
- **대화와 도구**
  - PR03 · NOT_RUN 설치본에서 새 작업 창과 [이 폴더 보기]를 직접 누르기.
  - PR05·17 · 10초씩 두 번 기다려도 도구가 끝나지 않으면 새로 열지 않고 지시를 보류한다.
  - PR06·10 · 두 창에서 같은 초안을 동시에 보내거나 예약하면 중복될 수 있다. 예약을 함께 고치면 마지막 글이 남는다.
  - PR06 · 분리 창에는 [실행 보기]가 없다. 다시 불러온 뒤 한 줄이 사라진 적이 있다. 원인은 모른다.
  - PR07–09 · 대화에 필요한 최소 버전은 Claude Code 2.1.357, Antigravity 1.6.3, OpenCode 2.6.3, Pi 1.10.0, omp 19.8.0이다.
  - PR07 · 다른 실행기를 거치는 프로필은 터미널로만 쓴다. Claude Code는 답변 뒤 명령의 추가 출력을 주지 않는다.
  - PR07 · NOT_RUN 실제 Claude Code의 기동 시간·메모리, 구독·권한·장시간 요청·압축·확장별 확인([목록](https://github.com/jihoon22-lee/devbox/blob/1980f1ac474a75cae1319488e58b09e828f4516e/docs/superpowers/plans/2026-12-23-devbox-v1.1.0/tasks/pr07-ag-02.md#실제-도구와-로그인으로만-확인할-것)).
  - PR08·09 · Antigravity와 일부 omp 폴더에서는 설정을 뺄 수 없다. 두 도구와 OpenCode는 답변 중 새 설정을 묻기 전에 실행할 수 있다.
  - PR08·09 · Antigravity·OpenCode·Pi·omp는 기록으로 전달을 확인하지 못한다. 직접 다시 보내면 중복될 수 있다.
  - PR08 · Antigravity·OpenCode는 스스로 시작한 답변이 20초간 조용하면 끝으로 본다. OpenCode는 첫 대화를 열 때 나머지를 최대 100초간 대기시킨다.
  - PR08·09 · NOT_RUN 요금·한도·로그인 오류별 표시, 직접 등록한 실제 ACP 도구와 대화, omp 19.4.3 미만의 시작 전 확인.
  - PR09 · Pi는 묻지 않고 실행한다. omp는 파일·웹 읽기와 미리 허용한 도구에는 묻지 않는다. 비밀번호 답도 모델에 간다.
  - PR09 · 공유한 `omp daemon`을 끝내면 다른 대화의 서비스도 끝날 수 있다. 직접 등록한 도구는 재개 기능이 있어야 이어 간다.
  - PR07·10 · 한 대화를 외부에서 함께 열면 기록을 잃을 수 있다. Antigravity는 읽기만 해도 답변을 멈춘 것으로 기록한다.
  - PR10 · 그림은 8개·합계 10 MiB, 지시와 인용은 합계 64 KiB까지다. 그림 속 글과 직접 쓴 의견은 가리지 않는다.
  - PR10 · 터미널로 옮기면 권한이 다를 수 있고 그림은 빠진다. 응답 전에 창이나 데몬이 닫히면 취소된 예약 글을 잃을 수 있다.
  - PR10 · 올리기 전에 창을 닫으면 파일을 다시 고른다. 같은 계정의 프로그램은 Codex 그림을 읽을 수 있다. 지운 시작 결과는 최대 10분간 메모리에 남는다.
  - PR10·17 · NOT_RUN 실제 10 MiB 그림 수신·거절과 다시 보기, Claude Code의 그림·복사한 `@경로` 읽기, Codex 데몬 공유 시 종료 영향.
  - PR10·17 · NOT_RUN Claude Code 터미널 전환과 Codex·Antigravity·Pi·omp의 전환(동의 범위 밖). OpenCode 전환 뒤 답변은 FAIL(§2 ③).
  - PR10·17 · 실제 가져오기는 Codex만 확인했다. Claude Code 연결·OpenCode·Antigravity 가져오기는 NOT_RUN이다. Pi·omp는 미지원이다.
  - PR11 · 도구 내부 작업과 자체 허용 규칙은 위임 한도와 권한 비교에서 빠진다. 폴더 밖 접근과 지시 속 비밀 전송을 막지 못한다. 같은 폴더를 함께 고치면 변경이 섞일 수 있다.
  - PR11 · 위임을 끄거나 세션을 끝내도 맡긴 작업은 돈다. 터미널로 옮긴 작업은 맡긴 쪽에서 멈출 수 없다.
  - PR11 · omp가 인자 있는 위임 요청에 승인을 물을 수 있다. Antigravity는 서버 복구 중 첫 호출이 실패할 수 있다.
  - PR11 · 터미널에서 다른 대화로 바꾸고 이어서 처음 위임한 기록만 지우면 앞 작업에서 세 번 더 맡길 수 있다.
  - PR11·17 · FAIL 실제 위임에서 Codex는 맡은 쪽의 답만 확인했다. Antigravity와 Pi는 전달을 확인하지 못했다.
  - PR11·17 · NOT_RUN Claude Code·OpenCode·omp 실제 위임, 위임 도구 찾기·결과 대기·소식·중단·서버 연결과 긴 답 읽기 확인.
  - PR11 · NOT_RUN 설치본의 위임 상태·요청·알림, 창 닫기와 중단, 다시 연결한 뒤 소식·다른 작업·MCP 설정 보존.
  - PR16 · FAIL 입력 대기 정밀도 97.7%·재현율 95.0%, 줄 있는 Codex 입력칸의 재현율 92.86%가 목표 98%에 못 미쳤다. 확인 창 전체를 인용해도 대기로 볼 수 있다.
  - PR16·17 · NOT_RUN 실제 Codex의 긴 글·여러 줄·좁거나 줄 없는 입력칸·질문, 멈춘 전송 예약과 원본 보존, Codex·omp 외 네 도구의 중단.
  - PR17 · 서버가 3초 안에 연 브라우저도 함께 끝날 수 있다. 상태·오류 출력만 있는 작업은 쉬는 것으로 볼 수 있다.
  - PR17 · 상태 표시가 첫 256바이트 밖에 있으면 자동 종료되지 않을 수 있다. 제공자 내부 호출 수는 미확인, 이전 프로세스별 종료 확인은 NOT_RUN이다.
- **터미널과 배치**
  - PR02 · NOT_RUN 설치본에서 [전체]·[미연결]과 새 셸 폴더 선택, Windows 화면에서 새 셸이 열리는 시간.
  - PR03 · 작업 폴더를 지우기 직전 들어온 프로그램과 편집기·Windows·셸 뒤의 프로그램은 놓칠 수 있다. 셸은 앞에서 도는 프로그램의 폴더만 본다.
  - PR03·11 · Git 정보나 첫 커밋이 없으면 작업을 끝내지 못할 수 있다(#760). 비교·리베이스가 동명 태그를 쓸 수 있다(#658).
  - PR04 · 아래 셸이 준비되기 전에 이미 선택한 칸을 누르면 첫 글자를 쳐야 활성으로 센다.
  - PR04 · NOT_RUN 실제 셸의 Ctrl+Tab·Ctrl+Alt+화살표, 탭·코드 끌기와 탐색기 파일 거절(#757), 오른쪽 단추 순서.
  - PR04–06·10 · NOT_RUN 두 창에서 같은 글 쓰기, 가린 창의 승인, 최소화·트레이 복귀 뒤 읽던 자리와 예약, 분리 창 닫기와 터미널 초점.
  - PR16 · 컴퓨터 이름과 창 제목이 같으면 원격 작업을 가리지 못한다. 설치본의 활동 귀속·외부 편집기·분리 창 편집권 이동은 NOT_RUN이다.
- **실행과 예약**
  - PR12 · 컨테이너의 표준 오류도 로그에 넣는다. 실제 Docker와 완전히 가린 창의 조회 횟수(A8)는 NOT_RUN이다.
  - PR13 · 개인 정의는 합계 200개까지다. 개인 작업·서비스에만 의존한다. 직접 실행하면 저장한 경로에 지금 있는 폴더를 쓴다.
  - PR13 · 개인 예약은 명령이 부르는 파일의 내용·비밀 값·셸 환경·PC 시간대 변경을 확인하지 않는다. 이미 도는 선행 서비스는 그대로 쓴다.
  - PR13 · 너무 큰 예약은 한 번에 확인할 수 없어 거절한다. 실행 인수를 읽을 수 있는 프로그램에 명령과 일반 환경 변수가 보인다.
  - PR13·17 · NOT_RUN 실제 systemd 사용자 관리자의 예약 실행, WSL 절전과 놓친 예약 문구, 개인 예약·1.0.5 알림 누르기.
  - PR16 · 끝난 실행과 로그는 기간이 지나도 지우지 않는다. 로그 하나가 64 MiB를 넘으면 앞부터 덜어 낸다.
- **노트와 데이터베이스**
  - PR14·15 · 줄바꿈이 섞인 파일은 저장할 때 한 가지로 맞춘다. 복잡하거나 본문 200행·2,000칸을 넘는 Markdown 표는 원문으로 고친다.
  - PR15 · 페이지마다 정의는 하나다. 같은 보관함에 폴더를 복사하면 ID가 겹친다. 읽지 못한 값은 원문을 확인한다.
  - PR15 · 본문에서 필터 변경은 되돌릴 수 있지만 행 속성 변경은 그대로다. 속성을 지워도 행 노트의 값은 남는다.
  - PR14·15·17 · NOT_RUN 설치본의 노트·카드 끌기, 두 창의 같은 카드, 분리 창 행 노트, 표·본문·메뉴·창 사이 초점과 날짜 칸 달력.
  - PR14·15 · NOT_RUN 실제 한글 조합 중 칸·필터·새 행 입력과 Enter·Tab·Esc, 표 갱신과 칸 이동.
  - PR16 · 사용 중 색인이 손상되면 다음 시작 때 다시 만들기까지 검색 결과가 빠질 수 있다.
- **성능**
  - PR16 · 빠른 열기 상위 다섯에 든 검색어는 192/200개로 목표 195개에 못 미쳤다. 과거 이탈 4건과 새 자료의 이탈 2건이 남았다.
  - PR16·17 · 10만 파일 점수 계산과 상위 50개 찾기는 PR16 동시 부하에서 FAIL, PR17 단독 측정에서 PASS다. 한가한 PC의 전후 비교와 큰 노트의 검색 위치 표시 시간은 NOT_RUN이다.
  - PR06·10·11 · NOT_RUN WebView2 시간, 한가한 PC에서 지난 대화 검색·화면 비교, 위임 전후 답변 표시와 1만 행 열기 비교.
  - PR17 · FAIL 탭 전환 p95는 셸 143 ms, 에이전트 터미널 181 ms, 블록이 많은 터미널 203 ms다(목표 100 ms).
  - PR17 · FAIL 1 MiB 답 표시 p95는 혼합 1,440 ms·목록 114 ms·코드 451 ms다. 100 KiB·1 MiB 답 복귀는 810·1,967 ms다(목표 100 ms).
  - PR17 · FAIL 설치 앱 첫 화면 20회에서 p50은 2.6초, p95는 3.5초로 p95 목표 2.2초와 SC2 3초를 모두 넘었다. 필수 CI는 15분 32초로 목표 15분을 넘었다. 구판과 짝지은 비교는 NOT_RUN이다.
  - PR14·17 · NOT_RUN 1 MiB 목록·혼합·문단의 변경 전후 비교와 2 MiB 노트 읽기·원문 비교. 읽기를 여는 데 5.4초가 걸렸다.
  - PR17 · NOT_RUN 로컬 전체 검사 10분, WSL 정지 상태에서 기동 10초, 전역 단축키로 명령 팔레트 열기 300 ms.
- **검증 방법**
  - PR03·05·12·13·18 · 1.0.5는 변환한 DB를 열 수 없다. [백업으로 돌아가면](guide.md#105로-돌아가기) 이후 기록이 빠져 예약이 또 돌 수 있다.
  - PR16 · 전용 백업 폴더에 같은 이름으로 바꿔 넣은 파일은 다음 백업 때 덮어쓸 수 있다.
  - PR05·13·16·18 · 복구는 WSL의 실제 1.0.5 데몬과 합성 자료, 배치는 모의 저장소로 확인했다. 설치본 역설치와 다른 PC로 DB 옮기기는 NOT_RUN이다.
  - PR04·06·10·14–17 · NOT_RUN 실제 한글 입력기·한자·메뉴 키·Shift+F10, 배율 100–200%, 고대비와 내레이터.
  - PR05·06·10·16·17 · NOT_RUN Windows 알림으로 승인·완료 열기, 큰 글·그림 끌기와 붙여 넣기, 여러 행 복사.
  - PR16·17 · NOT_RUN 대화 화면 조정 뒤 재촬영, 앱 프로세스 종료 뒤 대화 복구, 재연결 중 보내기·승인, 빠른 캡처 초안이 있는 업데이트.
  - PR13·16·17 · NOT_RUN 실제 WSL 연결 장애와 배포판 전환, 정전·디스크 가득 참·ARM64.
  - PR11 · NOT_RUN 병합 뒤 여섯 도구의 위임, Git 2.56, 사용자 systemd 시험 13건, 위임 서버가 끊긴 Codex를 앱에서 다시 열기.
  - PR13·17 · NOT_RUN CI의 실행 DB 이전 시간과 다른 tmux 판에서의 최종 확인.
  - PR02–18 · 자동 리뷰는 꺼져 있어 NOT_RUN이다. PR18의 Windows 수용은 직전 코드 후보 결과를 써서 NOT_RUN이다.

[v1.0.5 정식 공개](https://github.com/jihoon22-lee/devbox/releases/tag/v1.0.5) · 2026-12-21 · [수용과 운영 배포 기록](https://github.com/jihoon22-lee/devbox/blob/96ade0880b611f515b72c5291c966069a778ac53/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md#1-현재-위치)

## 2. 열린 결정

사용자만 정할 수 있는 것이다. 답이 오면 여기서 지우고 §3·§4에 반영한다. 승인 원문과 닫힌 결정은 이전 전문 §2([docs/history.md](history.md))에 있다.

- **① WSL→Windows interop(W1):** 2026-11-06까지(마지막 확인 17:36 KST) `cmd.exe /c ver`가 `UtilAcceptVsock:273: accept4 failed 110`으로 실패했다(VM 전체, 2026-10-21 S2 설치 수용 때와 같은 증상). 멈춘 WSL `Relay` 프로세스가 VMBus relid를 다 쓴 탓이었고, 2026-11-07 사용자가 그 프로세스를 sudo로 끝내 WSL 재시작 없이 돌아왔다(`devbox-verification/s8/interop-diagnosis-2026-11-07-recovery.md`). 메모리 조각화로 다시 끊길 수 있어 Windows 배치마다 VMBus 채널 수와 멈춘 `Relay`를 확인한다. 사용자 지시(2026-11-02): WSL 재시작을 요청하지 않는다(Q0 철회). `70b1b4f6`에서 한 Windows 확인은 §3 1·I1에 있다. W1 (다)(빌드 서버) 자료가 나오면 Fix C의 "사용자 확인 뒤 남은 프로세스 끝내기"를 사용자가 정한다(Ruling 47).
- **③ S7-14 Q6** · [PR17의 실제 호출](https://github.com/jihoon22-lee/devbox/pull/786)에서 OpenCode는 기본 모델의 API 키가 만료돼 터미널 전환 뒤 답변과 이후 첫 지시 한 번이 실패했다. Pi도 평소 모델의 키가 만료됐고 다른 모델을 골라 답을 받았다. 두 도구 모두 자동 종료 뒤 같은 대화를 다시 열었다. 에이전트 작업에는 [셸의 API 키 변수](../README.md#에이전트-도구)를 넘기지 않는다. 계정과 기본 모델은 사용자가 정한다.
- **S5 수용 3·6(2026-10-21, S5-9 수용에만 걸림):** 외부 서비스의 웹훅 수신(LAN 노출·포트 전달·방화벽)과 빠진 도구의 실제 설치(`sudo apt`·`npm -g`·`winget`). 기본안만 확인하고 실제 실행은 사용자 승인 뒤에만 한다(07b).
- **규모 관찰(SC8)** · 제품 코드 20만 줄 관찰 기준을 넘었다. 공개본 341,412줄에서 통합 소스 `237df67a8`의 357,872줄로 늘었다. Rust 227,617줄, 화면 130,255줄이다. 이후에는 초안 충돌 처리와 입력 전송 확인에서 같은 조건을 반복하는 곳부터 정리한다. 창 간 복구와 종료 경합 시험은 유지한다.

## 3. 1.0.0 공개 게이트

`v1.0.0`은 2026-11-25에 공개됐다. 아래는 공개 시점의 판정이고, NOT_RUN·FAIL 행은 릴리스 노트에 확인하지 못했거나 목표에 못 미친 것으로 적었다. S8-5에서 사용자에게 제시했다(계획 10 S8-5). 사용자는 2026-11-25에 [ADR 0018](adr/0018-v1-release-gate-and-scope.md)의 조건으로 공개를 승인했다: 코드 후보 `cc704e6f`의 결과를 인정하고, 버전만 바뀐 SHA의 설치 스모크가 통과하면 태그를 만든다. 기록된 판정만 옮기고 올리지 않는다. 사용자는 목록을 모두 직접 실행하지 않고도 승인할 수 있고, 사용자 몫은 결과가 없으면 NOT_RUN이다([07c S6-6c](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/07c-s6-release.md#s6-6c-공개-직전-단-한-번의-명시-승인)). 실측이 미달이면 원인·최소 수정/재측정 또는 명시적 미달·다음 patch 계획을 적고, 근거 없는 목표 완화·측정 생략은 하지 않는다([07c §14 SC 원장](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/07c-s6-release.md#sc별-판정-원장)). `40d97a83-…`·`400a737f-…`·`19cff21e-…`·`70b1b4f6-…`·`cc704e6f-…`는 수용 harness 실행 ID다(§6).

| 항목 | 판정 | 근거 또는 이유 |
|---|---|---|
| 1 새 설치 첫 화면 | PASS | 태그 커밋 `a09a9966`(2026-11-25, `a09a9966-09253907`): A1·A2(첫 데이터 4,988 ms)·A6·M4 PASS. 코드 후보 `cc704e6f`(2026-11-25, `cc704e6f-a17b22a5`): A1(설치)·A2(실행, 첫 데이터 5,111 ms)·A6(제거)·M4(prod 불변) PASS. 화면의 버전 표시는 보지 않았다(화면 helper 없음). 이전 source: `70b1b4f6` A1(설치)·A2(실행, 첫 데이터 6.5 s) PASS(`70b1b4f6-e228bf7f`, 재실행 `70b1b4f6-f5d3dcf8`)와 첫 화면·버전 표시 1.0.0 PASS(사용자 확인, 2026-11-07), S6-6b A2 PASS(launch, `19cff21e-d2254acc`). S7-14·S8-3에서는 interop 고장으로 하지 못했다 |
| 2 agent 전 과정 | FAIL(H2X-FEEDBACK b) · 그 밖 NOT_RUN(부분) | `cc704e6f-282b323d`(2026-11-25, 실제 claude 2.1.331·codex 0.172.0, WSL 직접 시험): H1X-TRUST·H2X-TRUST PASS. H1·H2는 잰 부분 (a) 턴 종료 2초 안·(b) 재개 뒤 idle·(c) 목록의 토큰 합계·(d) 점검 행이 모두 참이고, Windows 알림 부분을 볼 수단이 없어 행은 NOT_RUN이다. H-01·H-02는 `cc704e6f-eac35cbd`(2026-11-10)에서도 PASS였다(`70b1b4f6`의 FAIL을 S8-5b-5·5b가 고쳤다). CS4·SV1·NT1·CL1·CL2 PASS. H2X-FEEDBACK FAIL(b): idle 작업의 `/feedback` 목록이 10초 동안 '입력 대기'로 바뀌지 않았다([#657](https://github.com/jihoon22-lee/devbox/issues/657)). 그 화면으로 보내는 지시는 거절된다(시험 `89232a2c`). H2X-RESUME·H2X-RESUME1S·H2X-SCREENS는 제품 근거를 얻지 못해 NOT_RUN이다([#657](https://github.com/jihoon22-lee/devbox/issues/657), Codex 0.172.0). 이 실행은 driver exit 1이다. claude 셸 모드·도움말·승인 행, H2X-SHELLMARK(검토자가 화면 확인 없는 Enter로 거부), opencode·pi(§2 ③)는 실행하지 않았다. 폴더 신뢰 수락은 사용자 승인(2026-11-08, Ruling 149) 범위이고 그 항목은 `~/.claude.json`·`~/.codex/config.toml`에 남는다 |
| 3 service/log | PASS | S7-14 SV1(`[[service]]` 시작 → 로그 → 정지, 데몬 RPC): `40d97a83-a4e9f78c`, 최종 head 재확인 `400a737f-11d1bb99`. rc.2 source의 WSL accept 결과이고 Windows 화면 확인은 아니다 |
| 4 note 작성 | PASS | S7-14 NT1(`devbox note add` → 검색): 같은 두 실행. 범위는 3과 같다 |
| 5 v0.9 제거 뒤 정상 | NOT_RUN | 사용자 몫. S7-16에 부탁했고 S8-0 기록 때까지 받은 결과가 없다. 공개 때까지 받은 결과가 없다(07c, Ruling 97) |
| 6 Windows 배율 150%/200% 가독성 | NOT_RUN | 사용자 몫(5와 같다) |
| 7 키보드만으로 palette → 작업 → 확인 → 오류 재시도 | NOT_RUN | 사용자 몫(5와 같다) |
| 8 API 응답 일일 기록 append | NOT_RUN | 사용자 몫(5와 같다) |
| 9 editor JSON 선택 → 변환 도구 | NOT_RUN | 사용자 몫(5와 같다) |
| 10 R1: 30분 idle 연결·세션 유지 | NOT_RUN | 사용자 몫(5와 같다) |
| 11 R2: WSL shutdown 뒤 reconnect·소요 시간 | NOT_RUN | 사용자 지시(WSL 재시작을 요청하지 않는다)에 따라 요청하지 않았다(Ruling 97) |
| 12 방해 금지 알림 센터 기록·해제 뒤 popup/taskbar | NOT_RUN | 사용자 몫(5와 같다) |
| 13 비내부 WSL 배포판 2개 이상 선택 화면 | NOT_RUN | S7-14 DS1을 interop 고장으로 실행하지 못했다. 배포판이 하나뿐이면 해당 없음(07c) |
| I1 Windows 사본 reader가 고아 자손을 놓침 **[차단]** | PASS((가)(나)) | 태그 커밋 `a09a9966`(`a09a9966-09253907`): W1 (가)(나)·(사) cold 3.6 s PASS. 코드 후보 `cc704e6f`(2026-11-25, `cc704e6f-a17b22a5`): W1 (가) 고아가 도는 20.5초 동안 attempt가 `committed`로 남고 영수증 뒤 `closed`, (나) 아주 짧은 실행이 정상으로 닫힘, (사) cold `assigned` 4.0 s(한도 35 s) PASS. (라) 실제 Windows `#[ignore]` 시험은 `70b1b4f6`에서 PASS였고(2026-11-07) 이 후보에서는 다시 돌리지 않았다. (다)(마)(바)(아)(자)는 이 후보에서 NOT_RUN이다((마)(바)는 `70b1b4f6` PASS, (다)는 Q4 미승인, (아)는 harness 결함 D3). 결함은 S6-6b G1(`19cff21e`)이 CONFIRMED했고 S7-10이 고쳤다(`681a7b82`·`64d14394`·`68bb9e82`). 남은 위험: 같은 로그온 세션에서 holder만 강제 종료되고 bootstrap도 끝났는데 고아가 돌면 reader가 일찍 닫힌다 |
| S8-4b-10 업데이트 중 WSL 유지 (Windows) | NOT_RUN | accept 채널에서 tmux 작업이 도는 동안 fixture 업데이트를 실행해, 배포판이 멈추지 않는지(tmux 세션 유지)와 연결 공백 시간을 잰다(계획 10 S8-4b-10, 코드 `70310423`). `70b1b4f6`에서는 harness에 fixture 업데이트 실행이 없어 하지 않았다(2026-11-07). S8-5 0의 SHA에서도 못 하면 공개 질문에 NOT_RUN으로 낸다. 2026-11-25에도 하지 못했다: fixture 업데이트는 accept 빌드에 들어 있지만(`build.rs` `devbox_update_fixture`) 띄우고 [업데이트]를 누르는 검토된 harness 경로가 없다. [ADR 0018](adr/0018-v1-release-gate-and-scope.md) 결정 3: 1.0.0은 미확인으로 공개하고 1.0.1 전에 실행한다. 1.0.1 태그 게이트의 `update` 실행(2026-11-26, `9183f529-16949c91`, §1. 이 표의 판정은 1.0.0 공개 시점 그대로다): 실행기가 유지 연결(`wsl.exe … sleep 900`)을 띄웠고, 같은 tmux 서버의 터미널이 그대로 running, 연결 공백 14.533 s. 시험 도구가 WSL 안에서 돌고 prod 앱도 연결해 있었으므로 유지 연결만으로 배포판이 멈추지 않는지는 확인하지 못했다(NOT_RUN) |
| S8-5b 빠른 캡처·종료·화면 (Windows) | NOT_RUN | S8-5b의 Windows 쪽은 실제 Windows에서 돌리지 않았다(Linux 단위 시험, 브라우저 개발 모드 화면 확인, MSVC 대상 형 검사만 했다). S8-5b-22: native 명령 `capture_draft`·`capture_has_draft`·`capture_open`의 실제 호출, 종료 확인 창의 [캡처 열기]로 빠른 캡처 창 열기, 트레이 [종료]의 종료 확인 흐름(S8-5b-23 포함), 빠른 캡처 초안이 있을 때 실제 업데이트 설치 거절(`CommitFence`), 빠른 캡처 창을 다시 읽어도 남는 sessionStorage 초안, 잇단 초안 보고의 순서, 캡처 창이 없어질 때 초안 표시 지우기, WebView2의 클릭 `detail` 값(두 번 누르기·터치·키). 화면 확인 뒤 수정: 좁은 상태 표시줄의 native 업데이트 칸, 실제 Windows 고대비 테마(Chromium forced colors 흉내만 했다), UI 배율 popper 수정의 WebView2 표시와 실제 모니터 배율. 외부 편집기(VS Code·Cursor)로 여는 동작(S8-5b-15·18)도 열어 보지 않았다. S8-5에서도 하지 못했다(공개 시점 NOT_RUN, [#665](https://github.com/jihoon22-lee/devbox/issues/665)) |
| SC1 흔적 없는 전용 Windows 계정에서 setup → 첫 데이터, 사용자 행동은 배포판 확인 1번 이하 | NOT_RUN | 전용 계정·독립 환경이 없다(S6-6b `19cff21e-d2254acc` `acceptance.json` notRun). 기존 사용자 자료를 지워 흉내 내지 않는다 |
| SC2 단축키 → palette ≤300 ms, cold → 첫 데이터 WSL running ≤3 s·stopped ≤10 s | FAIL(미달) | cold → 첫 데이터 raw 9036 ms(`19cff21e-85014e8e`)·6093 ms(`19cff21e-d2254acc`)·6.5 s(`70b1b4f6-e228bf7f` A2)·5529 ms(`70b1b4f6-f5d3dcf8`)·5111 ms(`cc704e6f-a17b22a5`)·4988 ms(`a09a9966-09253907`): 각 1표본, WSL running, 설치 뒤 첫 데몬 시작 포함, gated 측정 아님. 단축키 → palette(A3)·stopped·S7-14 R 재측정은 NOT_RUN |
| SC3 제목+도구+시작 1번으로 작업 준비·실행, 실제 hook waiting/turn-end → 목록·Windows 알림 ≤2 s | NOT_RUN | Windows 알림 ≤2 s와 실제 hook waiting(P1 승인 화면)은 재지 않았다. 실제 hook 턴 종료 → `agents.list` idle 2초 안은 `70b1b4f6`의 2026-11-08 WSL 직접 시험에서 H1(claude)·H2(codex) (a) PASS다(§3 2, 데몬 목록 기준이고 앱 화면·Windows 알림은 아니다). H3·H4(opencode·pi)는 §2 ③으로 NOT_RUN이다. H1X/H2X-TRUST PASS는 신뢰 화면 행(기준 7.0 s)이다. S1의 fixture·E2E 시간은 대신하지 않는다(07c §14) |
| SC4 창 닫기·데몬 재시작·업데이트 뒤 WSL 작업 유지 | NOT_RUN | S6-6b NOT_RUN(사유 `19cff21e-d2254acc` `acceptance.json` notRun). 1.0.1 태그 게이트의 `update` 실행(2026-11-26, `9183f529-16949c91`, §1. 이 표의 판정은 1.0.0 공개 시점 그대로다)에서 업데이트로 데몬이 바뀐 뒤에도 같은 tmux 서버의 터미널이 running으로 남았다(한 번, 위 S8-4b-10의 한계). 창 닫기 뒤와 업데이트 밖의 데몬 재시작 뒤의 유지는 재지 않았다. 이전 source: S1 수용 "업데이트 뒤 세션 유지" PASS(`c28e4cab`) |
| SC5 생성된 오류 코드 전수의 문구 = 원인 + 다음 행동(internal은 진단 ID) | NOT_RUN | S6-6b 설치 수용 범위 밖이라 실행하지 않았다. 알려진 빈 곳은 [#657](https://github.com/jihoon22-lee/devbox/issues/657)(`[agent] copy`)·[#660](https://github.com/jihoon22-lee/devbox/issues/660)(Fix D §6 화면, RunTab "undefined") |
| SC6 UI 변경 → browser ≤2 s, 데몬 변경 → 재연결 ≤15 s | NOT_RUN | 계측만 있다(S6-4b `496b1c78`·`7d638599`). 실측은 S6-6b 범위 밖이었다 |
| SC7 PR CI ≤15분, 로컬 전체 ≤10분, release ≤40분, `.github`+`scripts` ≤2,000줄·workflow ≤3 | FAIL(미달) | PR CI의 Rust (Windows) job이 #648 27m24s·#649 17m47s·#651 첫 head `40d97a83` 34m57s로 15분을 넘었다. #651 최종 head `400a737f` 14m50s·main `842fa82e` 21m57s(job별 raw, 판정 아님). Rust (Windows)는 linux-bin 뒤에 시작하므로(최종 head linux-bin 11m05s) 최종 head의 windows run은 약 26분이다. 로컬 전체·release ≤40분은 그때 판정하지 않았다(`pnpm check`: S7-13 1,508.6 s는 10분의 2.5배, S8-3 `70cd633f` PASS 1,267.4 s는 2.1배, 둘 다 10분 초과이고 판정 아님. rc.2 release run `41604456654` job별 11s·13m30s·7m21s·14s). 1,982/2,000줄·workflow 2는 한도 안. 2026-11-25: PR #656 최종 head의 Windows 경로는 약 50분(linux-bin 14m07s 뒤 Rust (Windows) 35m38s)으로 미달이고, `v1.0.0` release run `45576473947`은 약 20분으로 release ≤40분 PASS다 |
| SC8 제품 코드 ≤20만 줄(`bash scripts/loc.sh 200000`, 관찰 트리거) | PASS | `bash scripts/loc.sh 200000` @`cc704e6f`(2026-11-25): rust 95,223 + ts 50,388 = 145,611줄, 테스트를 뺀 600줄 초과 파일 0. 관찰 트리거이고 게이트가 아니다 |
| SC9 작업 없는 데몬 RSS ≤60 MB·CPU ≤0.5% | NOT_RUN | S6-6b: idle 데몬 표본이 harness 밖. 이전 source: S2 Task16 PASS(CPU 0.233331%, peak RSS 39,899,136 B, 61표본 60 s) |
| SC10 bridge → daemon → PTY → tmux echo p50 ≤10 ms·p95 ≤25 ms, 100 MB 출력 중 ping p95 ≤100 ms, 종료 뒤 입력 ≤1 s | NOT_RUN | S6-6b: terminal probe build를 옮기지 않았다. 이전 source: S1 설치본 수용 PASS(100 MB 출력 5.2 s, 1 byte 왕복 p95 2.5 ms, `c28e4cab`) |

그 밖에 공개 판단에 함께 낸 것(판정 그대로):
- S6 묶음(`19cff21e`): A6 FAIL(silent uninstall 직후 uninstall 등록 key를 확인해 실패, 실행 뒤에는 없어 비동기 제거로 판단), A3·A5 NOT_RUN. S7-14의 재실행은 interop 고장으로 NOT_RUN. `70b1b4f6` 재실행(2026-11-07·08, `70b1b4f6-e228bf7f`·`70b1b4f6-f5d3dcf8`): A1·A2·A4·A6·M4·C1·N1-ACCEPT·W1 (마)(바)(사) PASS, G1·G2·W1-H(아)·CS3는 harness 결함으로 NOT_RUN(harness), W1 (다)는 Q4 아니오(Windows에 빌드 도구를 설치하지 않음)로 NOT_RUN.
- S2–S5 설치 수용의 과거 결과(S2 1–11 NOT_RUN·12 FAIL·prod NOT_PROVEN, S3 4/6/7/8·autosave 1초, S4 실제 LSP 2/3/4/7, S5 5/6·외부 LAN·실제 도구 설치 NOT_RUN)는 S6-6b가 다시 실행하지 못해 그대로다. S6 최종 source 확인 중 HTTP → 노트·editor handoff·OAuth 승인·다중 worktree 복사 분리·dependent/sibling·updater all-window도 NOT_RUN이다(`19cff21e-d2254acc` `acceptance.json` notRun, 07c §14).
- RC1·rc.2의 Windows 설치·실행 수용은 NOT_RUN이고 RC → 1.0.0 수동 설치는 시험하지 않았다.
- release publisher의 stable 경로는 `v1.0.0`에서 처음 실제로 실행됐고 SUCCESS였다(run `45576473947`, 2026-11-25). main은 #656(`a09a9966`)부터 `1.0.0`이고 정식 버전의 prod 앱은 앱 업데이트가 켜진다(RC M4). 공개 버전 사이의 실제 업데이트는 다음 patch 때까지 NOT_RUN이다([#668](https://github.com/jihoon22-lee/devbox/issues/668)).
- 고지의 [1.0.0 전에 판단] 두 건은 닫혔다. 글꼴: `app/src/assets/fonts/D2Coding.woff2`(git blob `2f38577f23892226f450ead99fca0432f881e11a`, 1,490,832 B)는 저작권자 저장소 `naver/d2codingfont`의 커밋 `b0dc372e`("Release 1.4.0", `fonts.css`가 가리키는 커밋)에 든 `site/fonts/D2Coding-Regular.woff2`와 바이트가 같고, `LICENSE-D2Coding.txt`(blob `50a6c23e…`)는 그 커밋의 `OFL.txt`와 같다(`gh api repos/naver/d2codingfont/git/trees/b0dc372e…?recursive=1`, 2026-11-04). 저작권자의 자체 배포본이라 OFL Reserved Font Name 조건 3은 걸리지 않는다. 링크되는 코드: S8-2c(`9c2bf391`, 보강 `04f7d54f`)가 Rust 표준 라이브러리 1.98.1, std가 `x86_64-unknown-linux-musl`·`x86_64-pc-windows-msvc`에 링크하는 crate(in-tree `compiler_builtins` 0.1.160 포함), musl 1.2.5 `COPYRIGHT`, Microsoft WebView2 로더(SDK 1.0.3800.47, `.lib`는 NuGet 패키지와 바이트 동일)의 라이선스를 고지에 더했다. 원문은 표준 라이브러리 저작권 문서(`COPYRIGHT-library-in-tree.txt`, toolchain의 HTML을 일반 텍스트로 옮김)를 빼고 출처와 바이트가 같고(S8-2c 과제 검토 `a09401a4…`; `compiler_builtins` 원문 2개는 재검토 `acacc677…`) 사용자가 2026-11-04에 "예, S8에 포함 (권장)"으로 승인했다. 정적 Visual C++ 런타임의 Microsoft 조건은 확인하지 못했다([#663](https://github.com/jihoon22-lee/devbox/issues/663)). 브랜치 전체 검토 I-1에 따라 설치 파일(`devbox-<버전>-setup.exe`와 설치 폴더의 `uninstall.exe`)에 든 NSIS 3.11(`COPYING`, Modern UI 2·NSISdl 라이선스)과 Tauri의 `nsis_tauri_utils` 0.5.3(MIT·Apache-2.0) 원문도 더했다(`566dc77b`·`9f9a7e3d`, 2026-11-04 사용자 결정의 원칙에 따른 판단, SDD 원장 Ruling 114).
- S8-3 때 코드 head `04f7d54f`의 전체 `pnpm check`는 **FAIL**이다(exit 1, 826.4 s, 2026-11-05 07:31–07:45 KST). Playwright만 1개 실패·22개 통과했고 나머지 단계는 모두 통과했다. 실패한 시험은 `e2e/terminal.spec.ts:51` "split panes persist and closing a pane keeps its session available"로, Devbox가 둘째 칸을 붙이는 동안 fixture의 tmux 서버가 비정상 종료했다. 원인은 tmux 버그 LP #2169164(제어 모드 클라이언트가 연결되는 중 `control_write()`에서 서버 SIGSEGV)이고 이 PC의 tmux `3.6a-2ubuntu0.1`이 해당 판이다(근거: controller SDD 원장의 S8-3 재실행 원인 항목. 실패 trace는 재실행이 덮어써 보존하지 못했다). Devbox 회귀가 아니다: `70cd633f`는 같은 tmux로 23/23이었고 그 뒤에는 xtask·고지·Markdown만 바뀌었다. 같은 SHA의 E2E 재실행(`bash scripts/verify-entry.sh e2e`, 132.6 s, `memory_enforced=true`)은 23/23 PASS지만 전체 검사를 PASS로 바꾸지 않는다. 826.4 s는 실패한 실행이라 SC7 측정이 아니다. 그 뒤 `bb33fdc2`·`2cebe463`은 어느 검사 단계도 읽지 않는 Markdown만 바꿨고, `2cebe463`의 전체 `pnpm check`는 PASS다(exit 0, 806.6 s, 2026-11-05 15:00–15:13 KST, `memory_enforced=true`, Playwright 23/23, tmux는 그대로 `3.6a-2ubuntu0.1`). 그 뒤 `566dc77b`이 고지 생성기와 고지를 바꿨고, S8-4 최종 검사 `5c84129a`는 PASS다(753.2 s, 줄이기 전 §1). README 요구 사항에 고친 tmux 판(3.7 이상, Ubuntu 22.04 `3.2a-4ubuntu0.3`·24.04 `3.4-1ubuntu0.2`·26.04 `3.6a-2ubuntu0.2` 이상)을 적었다.

## 4. 열린 후속

열린 후속은 GitHub 이슈로 관리한다(사용자 결정 2026-11-25, [ADR 0018](adr/0018-v1-release-gate-and-scope.md) 결정 5). 여기에는 [차단] 항목과 이슈 링크만 둔다. v1.1.0의 [남은 한계와 미실행 항목](#남은-한계와-미실행-항목)은 §1에 있다. 2026-11-25에 옮기기 전의 전문은 `a09a9966`의 이 파일 §4에 있고, 그 전의 출처·근거·검토 판정은 [docs/history.md](history.md)가 가리킨다.

- [#657](https://github.com/jihoon22-lee/devbox/issues/657) · [#658](https://github.com/jihoon22-lee/devbox/issues/658) · [#659](https://github.com/jihoon22-lee/devbox/issues/659) · [#663](https://github.com/jihoon22-lee/devbox/issues/663)
- [#667](https://github.com/jihoon22-lee/devbox/issues/667) · [#678](https://github.com/jihoon22-lee/devbox/issues/678) · [#683](https://github.com/jihoon22-lee/devbox/issues/683) · [#760](https://github.com/jihoon22-lee/devbox/issues/760) · [#784](https://github.com/jihoon22-lee/devbox/issues/784)

## 5. 유효한 결정

- 사용자 결정 1–6(2026-10-27): [계획 10 §1](https://github.com/jihoon22-lee/devbox/blob/a09a9966602249e41bc25df8a094666746718241/docs/superpowers/plans/2026-10-08-devbox-v1/10-s7-s8-release.md#1-사용자-결정-2026-10-27)
- PR 리뷰(결정 5)·릴리스(main에서, 2026-10-26)·브랜치와 커밋: [CONVENTIONS §8](../CONVENTIONS.md#8-git)
- 검증·자원 제한·target 정리(결정 6)·Windows 수용(2026-10-13·14): [CONVENTIONS §5](../CONVENTIONS.md#5-검증)
- 인계·먼저 물을 것·과제 검토 기준: [CONVENTIONS §11](../CONVENTIONS.md#11-기록과-인계) · [AGENTS](../AGENTS.md)
- [v1.1.0 사용자 결정과 기본값](https://github.com/jihoon22-lee/devbox/blob/1980f1ac474a75cae1319488e58b09e828f4516e/docs/superpowers/plans/2026-12-23-devbox-v1.1.0/00-roadmap.md#사용자-결정과-기본값)(2026-12-23) · 대화 화면을 앞당기고 개발 중 시험용 설치본은 내지 않기로 했다. 대화와 작업 위임, 노트와 데이터베이스의 현재 동작은 [설계 §8](01-design.md#8-화면)에 있다. 2026-12-24에 받은 공개와 이 PC 운영 배포 승인은 수용과 검사 뒤 v1.1.0에만 적용한다([원문 기록](https://github.com/jihoon22-lee/devbox/blob/1980f1ac474a75cae1319488e58b09e828f4516e/docs/PROGRESS.md#1-현재-위치)).
- 설계 결정 D1–D16과 설계 질문 Q1–Q4: [01-design §0](01-design.md#0-결정-요약) · 성공 기준 SC1–SC10: [01-design §1](01-design.md#1-목표와-성공-기준)
- 2026-10-08–11-03 결정 표의 원문(rc.2 공개와 S8 의존성 포함 승인 포함): 이전 전문 §2([docs/history.md](history.md))
- ADR: [목록](adr/README.md) · [0016 개인용 보안 범위](adr/0016-personal-security-scope.md) · [0017 v1 구조](adr/0017-rebuild-single-app-wsl-daemon.md) · [0018 1.0.0 공개 기준과 그 뒤의 범위·과정](adr/0018-v1-release-gate-and-scope.md)(사용자 결정 2026-11-25: 후보 근거 인정·harness 저장소 편입·업데이터 미확인 공개·F·G 동결·기록 간소화, `v1.0.0` 태그·Release 승인은 해당 버전 한 번)

## 6. 근거 보관

기록이 가리키는 근거는 **이 PC에만 있다**. 저장소와 GitHub에는 없고 Git common-dir `/home/jihoon/projects/devbox/.git` 아래에 둔다.

- 1.1.0 작업 근거는 `devbox-verification/v110/`에 있다. `rulings/`는 PR별 결정, `accept/`는 수용 입력, `pr17/`–`pr19/`는 측정·검토·공개 기록, `prod-tool/`은 운영 업데이트의 단계별 기록이다.
- 1.0.5 작업 근거는 `devbox-verification/v105/` 아래 `baseline/`(2026-12-19 리뷰의 합성 시험·측정값), `01`부터 작업별 검증 로그와 수용 입력에 있다. 설치본 원본과 수용 실행 근거는 `s7/windows-run-<버전>-<sha8>-<run>/`과 `s7/runs/<실행>/`에 둔다.
- `devbox-verification/`: 실행 근거. S7은 `s7/`(`harness/`, `runs/<실행>/`, `release-v1.0.0-rc.2/`, `windows-run-rc2*/`, `windows-run-1.0.0-70b1b4f6/`(`70b1b4f6` 산출물, harness가 읽는다), `tmp-archive-2026-11-03/`). S8은 `s8/`(`windows-run-1.0.0-<SHA>/` 산출물 대조, `final-review/` 최종 교차 검토의 지침·보고·`final-report.md`·`SHA256SUMS`, `sdd-10-s7-s8-release/` S7·S8 SDD 원장, `rc3-review/` rc.3 세 단계 검토의 지침·원 보고(`w1`–`w3/<ID>/r1.md`·`r2.md`)·단계별 통합 보고와 범위 초안(`known/`)·화면 캡처(`shots/`), `harness-1.0.0/` 1.0.0 후보의 harness 수정·검토·실행 triage(직접 시험은 `wsl-fresh/`), `windows-run-1.0.0-70b1b4f6-logs/`·`w1-ra-*-70b1b4f6.log`·`interop-diagnosis-2026-11-0*.md`(S8-5 사전 확인)). 수용 harness의 원본은 2026-11-25부터 저장소 `acceptance/harness/`이고(편입 시점 `b027af18` 기준 실행한 사본과 바이트 동일), 실행 사본과 실행 상태 파일은 `s7/harness/`에 남는다. 2026-11-25 실행 근거는 `s7/runs/cc704e6f-a17b22a5`·`cc704e6f-282b323d`(후보 산출물 `s7/windows-run-1.0.0-rc.3-cc704e6f/`), 로그와 실행 입력 검토 기록은 `s8/harness-1.0.0/`(`run-fresh-cc704e6f.log`, `run-wsl-fresh-cc704e6f-2026-11-25.log`, `review-s8-5-fresh-cc704e6f.md`, `review-s8-5-wsl-fresh-cc704e6f.md`)다. `v1.0.0` 태그 커밋의 근거: `s7/runs/a09a9966-09253907`(후보 산출물 `s7/windows-run-1.0.0-a09a9966/`), `s8/harness-1.0.0/`의 `run-fresh-a09a9966.log`·`review-s8-5-fresh-a09a9966.md`·`harness-1.0.0-a09a9966.diff`(실행 사본 `evidence.py`의 후보 폴더 상수와 그 주석, 두 줄), 태그 노트 `s8/sdd-10-s7-s8-release/v1.0.0-tag-notes.md`.
- 1.0.1(2026-11-25–26): `devbox-verification/s9-1.0.1/`(장부 `progress.md`, 실사용·측정·검토 기록, 게이트 실행 밖 관찰 `gate-monitor/`). 실행 근거는 `s7/runs/<sha8>-<hex8>/`, 후보 산출물은 `s7/windows-run-<버전>-<sha8>/`(이름의 버전은 표지일 뿐이다. 1.0.1 코드 후보들은 버전 1.0.0이라 `1.0.0`, 릴리스 squash 스모크는 `1.0.1`). `s9-1.0.1/`의 태그 메시지 `v1.0.1-tag-message.txt`(= 초안 `v1.0.1-tag-notes-draft.md`), 공개 확인 `verify-release.py`와 그 출력 `verify-release-v1.0.1.txt`, 태그 실행의 prod 영수증 사본 `tagrun-45780306208-prod-receipt.json`(영수증이 든 Actions 산출물 `devbox-setup`은 2026-12-10에 만료된다).
- 1.0.4(2026-12-15–16)의 시험·성능·CI·중간 빌드 해시 근거는 `devbox-verification/v104/`의 `baseline`, `01`–`12`, `ci-*.json`, `verified-candidate-receipts.json`에 있다. 최종 승인 입력과 판정은 `releasefresh`, `releaseperf`, `releaseupdate`, 실행 원본은 `s7/runs/<실행>`이다. 정식 태그와 공개 다운로드 대조·운영 앱 검증은 `v104/11/{tag.md,release-verification.json,prod-*.json}`에 있다. 운영 트레이 관측 수치는 `v104/12/prod-idle.json`, 전후 상태는 `v104/11/prod-windows-idle-{before,after}.json`에 있다. 다음 버전 업데이트 기준은 `s7/windows-run-1.0.4-b3962a28-49612198113/`이다.
- `devbox-archive/`의 압축 보관. 기록의 `devbox-verification/...` 경로는 보관 안의 같은 상대 경로다.
  - `local-verification-20261021.tar.gz`와 `local-verification-20261021.manifest.json`(2026-10-21 정리).
  - `local-verification-20261025.tar.gz`(S3–S5, SHA-256 `cb08876abd0a863c653263369a03eeb65d0548673999cae2b8c72cc03bfc1dbf`)와 manifest. 정리 근거는 압축 밖 `cleanup-20261025/`.
  - `cleanup-20261026/local-verification-20261026.tar.gz`(S6·RC, SHA-256 `a292415367811796f7f16efcf5ce2b02eb69be4e2e76b08ca0d1e67ea8afecea`)와 manifest·`deletions.json`·`archive.py`. S6 worktree 원장은 `wt-s6-sdd/sdd/`, RC는 `wt-rc1-sdd/sdd/`, 임시 파일은 `tmp-s4acc/`·`tmp-s6post/`.
- 과제 작업 공간(SDD)과 Ruling 근거: S7·S8은 `devbox-verification/s8/sdd-10-s7-s8-release/`(장부 `progress.md`, 지시문·보고·검토, Ruling 195까지·태그 노트 초안 `s8-3-tag-notes-draft.md`(1.0.0)·`rc3-tag-notes-draft.md`(rc.3))다. S8-4 정리 때(2026-11-05) `v1/s8-release` worktree의 `.superpowers/sdd/10-s7-s8-release/`에서 옮겼다(S7-15 선례). 이 위치와 S8-4 결과는 #653의 검증 SHA를 바꾸지 않으려고 다음 브랜치(`fix/v1-final-review`)의 문서 커밋으로 넘긴 기록이다(Ruling 91, CONVENTIONS §8 최종 SHA 원칙).
- 다음 세션은 manifest와 보관 파일을 확인하고 필요한 근거만 읽는다.

## 7. 최근 세션

최근 10줄만 둔다(§0). 그 전 줄은 이전 전문 §6([docs/history.md](history.md))에 있다. 줄 안의 § 번호는 그 줄을 쓸 때의 구성이다.

| 날짜 | 하네스 | 한 일 | 남긴 상태(브랜치·커밋·다음 단계) |
|---|---|---|---|
| 2026-12-28 | Codex · 하위 에이전트 구현·독립 검토 | 대화 초안과 예약 지시 보호 | `fix/chat-draft-safety` · `c323b34d4` 전체 검사 FAIL(`681db4ffe`, 88분 15초, Vitest 8건·CLI 검색·위임 E2E). 수정 후 직접 검사 PASS(초안 111건·#791 반영 62건·검색·위임 E2E 2건). 브랜치 검토 지적 4건 수정·재검토. 관련 378건·직접 영향·변경 범위 타입·Biome CI PASS. Chromium 두 창과 WSL 합성 데몬의 접수 확인 순서·재개 각각 100회 중복 0건. PR에서 검토 뒤 종료 순서·동시 편집 보강, 639건·Rust 63건·두 창 5종 × 100회 PASS. CI 실패(0268df555, 이어서 하기 격리). 수정·검토 뒤 41건과 CI 통과. CI 실패(ee0c657e5, 터미널 이동). 설정·종료 확인이 함께 바뀌면 이전 설정부터 거절한다. 수정·검토 뒤 Rust 58건·CLI 7건·clippy·CI PASS. CI 실패(a3c559620, 등록 도구·브라우저 시험 두 번째 그룹에서 패키지 설치 시간 초과). 첫 지시 수락을 기다리도록 시험 수정·검토 후 CLI 13건·clippy·CI PASS. 빌드 `52248087450` A1·A2·chatView·A6·A7·M4와 정리 9건 PASS, 운영본 불변. [#792](https://github.com/jihoon22-lee/devbox/pull/792) 자동 리뷰 NOT_RUN(꺼짐), 독립 코드·보안 검토 1회, 비차단 4건 수정·재검토, 이월 0건. 실제 Windows IME·내레이터와 외부 모델은 NOT_RUN. |
| 2026-12-28 | Codex · 하위 에이전트 구현·독립 검토 | 재시도·작업 위임과 종료 시 파일 보존 | `fix/mutation-and-delegation-guards` · `45261d281` 전체 독립 검토 지적 9건 수정. `d6e68adc6` 전체 검사 FAIL(84분 47초, Vitest 6건·CLI 1건), 이후 직접 영향 Rust 52건·CLI 9건·화면 145건 등 PASS. Chromium 296건 PASS·17건 제외. PR 검토의 위임·터미널·상위 저장소·저장 검색 지적을 수정했다. 실제 WSL 프로세스 교체와 요청 4,097개 후 저장 1건. 후속 위임·종료 239건과 화면 203건 PASS. CLI Hello 2건과 준비 기한 2건 FAIL 뒤 준비 신호 확인을 수정해 CLI 79건 PASS. `pnpm gen`·영향 타입·Clippy·Biome CI PASS. 소스 필수 검사 4개 PASS(약 11분). Windows `52274459192` A1·A2·chatView·A6·A7·M4와 정리 9건 PASS. 운영본 불변·남은 시험 자원 0건. Windows 수용 PASS(`45261d28-915dc2dd`). [#793](https://github.com/jihoon22-lee/devbox/pull/793) 자동 리뷰 NOT_RUN(꺼짐), 독립 코드·보안 검토 1회, 4건 수정·재검토, 이월 0건. 실제 외부 모델은 NOT_RUN. |
| 2026-12-28 | Codex · 하위 에이전트 구현·독립 검토 | 종료 알림 복구와 진단 수집 | `fix/execution-recovery` · `2b37f4802` 브랜치 전체 독립 검토 지적 2건 수정·재검토. 알림 유실 1,000건 미복구·중복·예약 재실행 0건, 진단 1만 회 순환 PASS. 정상 종료의 부하 시험 p95 51.36ms로 목표 초과. 전체 검사 PASS(`e512702a1`, 81분 51초, 로컬 10분 초과). Rust 6,759건·화면 9,904건·브라우저 296건 PASS, Rust 81건·브라우저 17건 별도 제외. 후속 통합에서 시험 필터 2개를 바로잡고 예약 복구 15건·관측 2건·CLI 41건과 RPC 생성물·Biome CI 확인. Windows 52275278478의 소켓 대기 초과와 제거 직후 최종 확인 실패 각 1회, 별도 잔여 확인과 세 번째 설치 통과. 첫 CI에서 개인 서비스 포트 관측 실패 후 준비 신호와 수신 포트 검사를 분리, 실제 실행 ID와 포트 대조 5/5. #794 자동 리뷰 NOT_RUN(꺼짐), 별도 검토 1회 지적 3건·수정 검토 경합 1건 반영, 이월 없음. 실행 68건·진단 35건·데몬 6건과 Clippy·Biome CI 통과. 새 소스 CI 52290907564·Windows 52290907692 통과. 최종 설치본 52290898021 `2b37f480-1b444c76` A1·A2·runView·A6·A7·M4와 정리 9건 PASS, 운영본 불변·잔여물 0건. #794 문서 갱신 후 최종 필수 CI 대기. 실제 PC 강제 종료는 미실행. |
| 2026-12-29 | Codex · 하위 에이전트 구현·독립 검토 | 긴 대화 이어받기와 화면 갱신 | `fix/chat-response-performance` · `703542ce2` 독립 검토에서 찾은 링크 정의·선택과 초점·공통 본문 비교·순서 목록 표시를 수정하고 재검토했다. 한글 목록 300회 분할 후 유지량 142.42→13.42MB, 해제 후 최대 0.04MB. 통합 후보에서 1MiB 복귀 p95 2,048.6→89.7ms, 응답 348바이트. 네 대화 영문·한글 조합 모의 입력 28.5·24.8ms. 부하 중 1MiB 혼합·코드·문단은 100ms 초과, 평문 후속 변경 뒤 저부하 70.7ms. 전체 검사 PASS(`b8b8a7e37`, 73분 25초, 로컬 10분 초과). Rust 6,791건·Vitest 10,056건·브라우저 297건 통과, Rust 82건·브라우저 17건 제외. Windows 52305897848 `b8b8a7e3-e8288275` A1·A2·chatView·A6·A7·M4와 정리 9건 통과, 운영본 지문 일치·잔여물 0건. #795 자동 리뷰 NOT_RUN(꺼짐). 독립 검토 1회 지적 1건과 추가 재현한 확대 시 읽던 줄 이탈을 `97c7ce62d`에서 수정·재검토했다. 이월 없음. 영향 검사 각 57건, Chromium 28/28(최대 0.5px), 수정본 필수 CI와 Windows 52315821939 `97c7ce62-cd5dd803` 6건·정리 9건 통과. 후속 통합 자료에서 복귀 p95 100KiB 118.1ms·1MiB 101.6ms로 목표 초과, 영문·한글 조합 모의 입력 33.6·45.6ms. 이후 문서 반영 `2f74c0f7a`의 나머지 Rust 검사는 컴파일 881초·20분 제한 취소로 FAIL. 같은 SHA 재실행 없음. `703542ce2`에서 중간 크기 답변의 끝부분을 나눴다. Chromium 교차 실험 100KiB 82.8→66.6ms, 1MiB 90.1→81.3ms, 배율 5종·부문 249건·검토 보완 통과. 수정본 CI 11분 13초 이내, Windows 52325941789 `703542ce-6da6ee8c` 6건·정리 9건 통과. 운영본 지문 일치·잔여물 없음. #795 기록 갱신 뒤 최종 필수 CI 대기. Windows 실제 한글 입력기·내레이터, 대화 화면의 Windows 프로세스 재시작은 미실행. |
| 2026-12-29 | Codex · 하위 에이전트 구현·독립 검토 | 대용량 노트 읽기와 편집 | `fix/large-note-performance` · `a680e6858` 전체 브랜치 독립 검토 반영. 전체 검사 PASS(`8b8ef6a8e`, 73분 37초, 로컬 10분 초과). Rust 6,800건·Vitest 10,198건·브라우저 297건 통과, Rust 82건·브라우저 17건 제외. Windows 8b8ef6a8-01250d1f 통과. #796 자동 리뷰 꺼짐. PR 독립 검토 1회에서 선택 원문과 줄바꿈 2건 수정, 잔여 지적 없음. 수정 뒤 단위 198건·브라우저 11건과 실제 화면 12건, 타입·Biome CI·필수 CI 통과. 세 크기별 첫 읽기·반복 전환 각 90회 원문과 복원 일치. Windows 52377289399 `a680e685-8af4ffad` A1·A2·noteView·A6·A7·M4와 정리 9건 통과, 운영본 지문 일치. 2MiB 반복 PSS 증가 15.9%로 목표 10% 초과. Windows 실제 한글 입력기·내레이터·OS 배율은 유보. #796 검토 기록 반영 뒤 최종 필수 CI 대기. |
| 2026-12-29 | Codex · 하위 에이전트 구현·독립 검토 | 누적 이력 조회와 저장 용량 확인 | `fix/history-query-cost` · `c59b8a33a` 브랜치 전체 독립 검토에서 발견한 CPU 측정과 용량 집계의 중첩을 해소했다. 취소 중 다음 창의 조회와 재측정, DB 변환 실패 후 재시작·복구를 확인했다. 파일 DB에서 완료 10만 건 복구 후보 조회 p95 0.73ms, 지시 1만 건 대기 집계 0.043ms. 전체 검사 PASS(`c59b8a33a`, 100분 43초, 로컬 10분 초과). Rust 6,809건·Vitest 10,230건·브라우저 297건 통과, Rust 85건·브라우저 17건 제외. Windows 52402105199 `c59b8a33-99425381` A1·A2·runView·A6·A7·M4와 정리 9건 통과, 운영본 지문 일치·잔여물 0건. #797 자동 리뷰 NOT_RUN(꺼짐), PR 독립 검토 1회에서 수정 지적·이월 0건. 첫 필수 CI 모두 통과. 보존 정책은 #784에서 추적한다. 백업 뒤에 끝난 예약은 과거 사본 복원 시 재실행될 수 있다. Windows 설치본의 용량 패널 수동 확인은 미실행이다. 검토 기록 반영 후 최종 필수 CI 대기. |
| 2026-12-29 | Codex · 하위 에이전트 구현·독립 검토 | 파일 검색과 입력 대기 판정 | `fix/search-and-waiting` · `a26bbf205` 브랜치 전체 독립 검토의 지적 3건을 해소했다. 상위 5개 적중은 195/200·1,497/2,000건, 입력 대기 360건은 오탐과 누락이 없었다. 통합 후보의 10만 경로 재검색 p95는 49.8·59.3ms였다. 두 창에 저장 이벤트를 다르게 전달한 600회 모두 지시 중복·유실이 없었다. 잠금을 얻기 전 1회 일시적 불일치도 기록했다. 4차 연속 시험은 848회 뒤 내부 오류로 중단했다. Windows 첫 시도는 기동 확인과 종료가 실패해 소유 도우미로 회수했다. 로컬 전체 검사 FAIL(`39dcf8e6c`, 82분 4초, 10분 초과). Rust 6,870건·Vitest 10,257건·브라우저 298건 통과, Rust 85건·브라우저 17건 제외. CLI 게이트웨이 시험의 unwrap 5곳만 수정한 뒤 해당 시험, 서식과 워크스페이스 clippy, Biome CI 통과. Windows 52436065734 `ec2dc869-168f4aa0` A1·A2·A6·A7·M4와 정리 9건 통과, 운영본 지문 일치·잔여물 0건. #798 자동 리뷰 꺼짐, PR 독립 검토 1회 지적 3건을 수정하고 이월 없음. Codex·Claude·OpenCode 전송 보류 등 92+22건 통과(3건 제외). 첫 CI에서 설정 목록 재조회 수 시험 실패 후 재연결과 주기 조회를 분리해 관련 111건 통과. 두 번째 CI에서 응답 유실 뒤 답변 표시 실패. 요청 초점 직후 Tab 이동을 고쳐 관련 368건·브라우저 8건 통과. 통합본의 다른 창 즉시 조회 시험 FAIL. 후속 600회 중 4회 일시적 차이, 잠금 뒤 모두 일치. 52461422823 `a26bbf20-500b2634` 설치·정리 통과. 첫 검색 p95 190.7·247.7ms로 목표 초과. 실제 Windows 한글 입력기·내레이터 NOT_RUN. #798 최종 필수 CI 대기. |
| 2026-12-29 | Codex · 하위 에이전트 구현·독립 검토 | 터미널 연결과 탭 전환 | `fix/terminal-tab-latency` · `beb599475` DB 행만 남은 터미널 재생성과 입력 이양 때 붙여넣기가 잘리는 문제를 브랜치 전체 독립 검토에서 찾아 고쳤다. 두 창의 안내·조합 각 100회와 tmux 3.2a·3.6의 128KiB 이양을 확인했다. 디버그 데몬 즉시 이양 7/45→45/45건 정확. 관련 Rust 154건(하위 실행 포함), Vitest 616건, Chromium 13건과 Clippy·타입·Biome CI 통과. 로컬 전체 검사 FAIL(`2692e3c71`, 132분 39초, 10분 초과). Rust 6,887건·Vitest 10,371건·브라우저 298건 통과, Rust 85건·브라우저 17건 제외. Mermaid와 모의 tmux 시험을 수정한 뒤 Vitest 53건과 Rust 107건, 타입·서식·Clippy·Biome CI 통과. Windows 52513668988 `6b69e774-77ba3b3e` A1·A2·A6·A7·M4와 정리 9건 통과, 운영본 지문 일치·잔여물 0건. #799 자동 리뷰 NOT_RUN(꺼짐), 독립 코드·보안 검토 1회. 미확인 터미널 입력의 경고 누락과 이전 브리지의 지연 입력·응답 혼입 2건 수정, 이월 0건. 끊긴 창의 연결 재조회 추가. CI 2회 실패(고지문 지문, 노트 취소 호출), 각 원인 수정. 캡처 단축키 시험의 거짓 통과도 보강. 별도 검토와 최종 영향 범위 Vitest 761건·타입·Biome CI 통과. Windows SC10 FAIL(beb59947-80864adf, 입력 p95 51.2ms, 100MB 출력 중 ping p95 81.2ms, 입력 복귀 98.9ms). 설치본 52527806660 beb59947-911f192c 고지문 포함 6건·정리 9건 통과. 운영본 지문 일치·잔여물 0건. Windows SC10 FAIL(beb59947-80864adf, 입력 p95 51.2ms, 100MB 출력 중 ping p95 81.2ms, 입력 복귀 98.9ms). 이전 Windows SC10 세 건은 입력 지연 기준을 넘었다. 부하 중 일부 탭의 p95 100ms 초과. 2MiB 노트 90회 전환 뒤 위치 검증은 메모리 압박으로 중단. 실제 한글 IME 미실행. 최종 기록 반영 뒤 필수 CI 대기. |
| 2026-12-30 | Codex · 하위 에이전트 구현·독립 검토 | Windows 기동과 첫 화면 | `fix/launch-latency` · `7c59e0cda` PR 전 브랜치 전체 독립 검토 완료. 알림 이름·읽음과 구독 복원, 분리 창 편집기 준비 전 인계, 지연된 표·그림과 커서 문제를 수정하고 마지막 시험 변경까지 대조했다. Chromium 두 창의 편집기 미준비·정상 인계 6건을 확인했다. Windows 7/8묶음 통과. firstView FAIL(`7c59e0cd-741551bf`). SC10 입력 p95 8.1ms, 유휴 CPU 0.125%, 모든 묶음 정리 완료. 로컬 전체 검사 FAIL(`1f67704d6`, 89분 41초, 10분 초과, Vitest 14건 실패). Rust 6,939건, Vitest 10,785건, 브라우저 298건 통과. Rust 85건과 브라우저 17건 제외. 실패와 관련된 시험만 고쳤다. 14개 파일의 187건, 변경 범위 타입 검사와 전체 Biome CI 통과. Windows 52664143515 `7c59e0cd-4a097c72` A1·A2·A8·A6·A7·M4와 정리 9건 통과. 운영본 지문 일치, 잔여물 0건. 자동 리뷰 NOT_RUN(꺼짐, 개설 후 10분 내 요약 없음). PR #800 독립 검토 1회에서 수정 지적과 이월 모두 0건. 셸·에이전트 터미널 전환 100ms 초과. Windows 실제 한글 입력기·내레이터·시스템 배율별 수동 확인 미실행. #800에서 검토 뒤 기록만 바꿔 마지막 필수 CI 확인. |
| 2026-12-31 | Codex · 하위 에이전트 구현·독립 검토 | 노트 전환 후 검색 결과와 선택 유지 | `fix/note-view-continuity` · `237df67a8` PR 전 전체 브랜치 독립 검토 완료. `15f4f9c16` 검색·선택 571건, 실제 네 경로와 2MiB 읽기·위치 각 90/90회, 전체 검사 PASS(87분 2초, 목표 초과), Windows 두 묶음 통과. 최초 CI의 저장·실행 취소 시험 실패 뒤 `8ad3e5893`에서 응답 지연을 재현·수정하고 406건과 브라우저 4건 확인. `237df67a8`에서 복구본·비교 보완 뒤 관련 558건, 브라우저 5건, 타입·Biome CI와 필수 CI(34분 56초) 통과. 설치 전 WSL 통신 확인 한 번 실패 후 연결 확인. 새 Windows 52842820415 `237df67a-2d5ff0b8`과 `237df67a-6865a3de`의 초안·분리 노트와 읽기, 정리 각 9건 통과. 잔여물 0건, 운영본 지문 일치. #801 자동 리뷰 꺼짐(NOT_RUN). 개설 뒤 독립 검토 1회에서 지적 2건을 모두 반영하고 이월 0건. 전환 후 메모리 증가 16.1%와 32KiB 첫 읽기 109.1ms는 목표 미달. 별도 브라우저 8시간 시험은 WSL 메모리 압력으로 369/480회 중단. 이전 Windows 첫 표시와 셸·에이전트 전환은 목표 초과. Windows 실제 한글 입력기·내레이터·시스템 배율 수동 확인 미실행. #801 최종 문서 반영 후 필수 CI 확인. |
