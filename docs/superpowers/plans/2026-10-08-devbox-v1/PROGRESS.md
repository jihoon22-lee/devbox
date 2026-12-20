# 진행 원장

devbox의 진행 상태를 적는 **유일한 원장**이다. 계획 문서의 체크박스와 상태 줄은 보조다. 세션을 시작하고 끝낼 때 [CONVENTIONS §11](../../../../CONVENTIONS.md#11-기록과-인계)대로 이 파일을 읽고 고친다.

## 0. 읽는 법

- 이 파일은 지금 상태만 적고 **200줄을 넘기지 않는다**(사용자 결정 4, S8-2). 줄이기 전 전문(S0–S8-0의 결정 표·과제 기록·계획 대비 편차·세션 기록)과 끝난 계획은 [docs/history.md](../../../history.md)의 고정 링크로 본다. 지난 결과·근거 경로·Ruling은 거기서 찾는다.
- 구성: 0 읽는 법 · 1 현재 위치 · 2 열린 결정 · 3 1.0.0 공개 게이트 · 4 열린 후속 · 5 유효한 결정 · 6 근거 보관 · 7 최근 세션.
- 이 파일은 PR과 함께 main에 들어간다. 작업 중인 브랜치가 있으면 **그 브랜치의 이 파일이 더 최신**이다(CONVENTIONS §11 세션 시작 2).
- 판정은 PASS·FAIL·NOT_RUN이다. 실행하지 않은 확인은 PASS로 쓰지 않는다. 결과는 그 결과를 낸 source SHA의 것이다.
- 날짜는 `YYYY-MM-DD`, 시각은 KST다. 근거 경로 `devbox-verification/…`은 이 PC에만 있다(§6).
- **세션 규칙:** 세션이 끝날 때 §7에 한 줄을 더하고 최근 10줄만 남긴다. 밀려난 줄은 이 파일의 git 이력에 남는다. 이 규칙이 "오래된 줄은 지우지 않는다"를 대신한다(근거: 결정 4).

## 1. 현재 위치

### [Devbox v1.0.5 정식 공개](https://github.com/jihoon22-lee/devbox/releases/tag/v1.0.5) · 2026-12-21

**정식판을 공개하고 이 PC 한 대에 운영 배포를 완료했다.** 2026-12-19 사용자 요청에 따라 [기준 코드 `6973664a`](https://github.com/jihoon22-lee/devbox/tree/6973664a0eb6d7ea2d60a205fa1226c7e7085aa6)의 최초 지적 15건을 [개선 PR 10개](https://github.com/jihoon22-lee/devbox/compare/6973664a...80129695)에서 고쳤다. 정식 공개·운영 배포와 이번 작업의 흔적 정리까지 승인받았다. 새 기능 제안은 구현하지 않았다.

- [버전 PR #750](https://github.com/jihoon22-lee/devbox/pull/750)의 `ca864b25`에서 버전 원본 4곳과 Cargo 잠금 파일 2곳의 자체 패키지를 1.0.5로 맞췄다. 이 PR에서 외부 의존성은 그대로이며 제3자 고지는 입력 해시만 바뀌었다. 과제 검토와 PR 전 브랜치 전체 검토 승인. 첫 10분간 요약이 없어 자동 검토 NOT_RUN(꺼짐). 개설 후 독립 코드·보안 검토 1회, 지적·차단·이월 0건. [필수 CI·E2E](https://github.com/jihoon22-lee/devbox/actions/runs/50657467838)와 [Windows](https://github.com/jihoon22-lee/devbox/actions/runs/50657467842) PASS(최종 커밋 검사 762초). `785955df`와 [main 병합본 `34ec44e9`](https://github.com/jihoon22-lee/devbox/commit/34ec44e9ce140a83f637061a2f0ede4a5745ee25)의 Git 트리가 같다.
- 버전 PR 전 Windows 수용은 NOT_RUN(직전 코드 후보 결과 사용). [ADR 0018](../../../adr/0018-v1-release-gate-and-scope.md)에 따라 [`bffa6a67` 설치본](https://github.com/jihoon22-lee/devbox/actions/runs/50651412365)의 `bffa6a67-51c2bc1b` 신규 설치·정리 각 9/9 PASS, 잔여 0개·운영 불변을 확인했다. 성능 시험을 한 `6b421fed`와의 차이는 문서와 브라우저 시험 2개 파일뿐이다.
- main `34ec44e9`의 주석 태그 `v1.0.5`(`0fa74d44`)로 [정식 빌드 50664196525](https://github.com/jihoon22-lee/devbox/actions/runs/50664196525)를 실행했다. 03:50:29에 공개했고 빌드에는 808초가 걸렸다. 로그인 없이 최신 정식판으로 조회했다.
- [설치 파일](https://github.com/jihoon22-lee/devbox/releases/download/v1.0.5/devbox-1.0.5-setup.exe)(총 35,441,605바이트)의 SHA-256은 `09e3e4b407eebd6652044db8d084d7c01b5984a9731f66954ae800e3a5cf1910`이다. 공개 링크와 익명 Release API에서 받은 파일의 해시가 태그 빌드 영수증과 일치했다.

### 운영 업데이트

- 이 PC의 앱 내 업데이트로 1.0.4→1.0.5를 설치했다. 04:14:15에 설치를 한 번 요청하고 04:15:52 KST에 최종 상태를 확인했다. 두 시각 사이에는 점검 중단과 재확인이 포함돼 있어 설치 시간이나 연결 공백을 측정하는 데 쓰지 않았다.
- 비공개 확인 도구는 셸·대상 창·입력 포커스·유휴 상태를 확정하기 어려울 때 여섯 번 멈췄다. 앱 전용 셸에서 작업이 실행 중이지 않은지, 창과 포커스가 어디에 있는지, 입력이 멈췄는지 확인하고 판정 조건을 보완했다. 설치 프로그램을 다시 요청하지 않았다. 실사용 자료를 직접 열람하지 않았다.
- 실행 중인 Windows 앱과 WSL 데몬은 모두 1.0.5다. 앱의 해시는 정식 설치 파일에 포함된 실행 파일과 일치했고 데몬의 해시는 태그 빌드 영수증과 일치했다. 창과 트레이 아이콘은 각각 1개였다. 실행 중인 작업·서비스, 열린 에이전트와 시작 오류는 모두 0건이었다.
- 설정 → 정보 탭에서 버전을 마지막으로 확인한 뒤 창을 다시 트레이로 숨겼다. 처음의 최대화 상태와 선택 탭은 복원하지 않았다. 기존 tmux 서버와 유휴 셸 1개의 프로세스는 그대로 유지됐다. 처음에 연결돼 있던 앱 클라이언트는 마지막 확인 때 분리돼 있었다. 이 결과는 확인한 PC 한 대에만 해당한다.

### 정식 공개 전 설치와 데이터 변환

main의 [Windows 검증 빌드 50658947575](https://github.com/jihoon22-lee/devbox/actions/runs/50658947575)로 `accept` 채널에서 신규 설치·터미널·업데이트를 확인했다. 완료한 세 실행의 검사 19/19, 정리 27/27(각 9/9) PASS. 매번 잔여 0개와 운영 환경 불변을 확인했다. 첫 사전 점검 실패는 별도로 남긴다.

- 신규 설치 `34ec44e9-bb0d673d` 9/9 PASS. 첫 데이터 표시 2,072ms(1회).
- 터미널 첫 시도 `34ec44e9-d083099a` FAIL. 설치 전 `native-preflight`에서 WSL 연결 시간 초과(`UtilAcceptVsock` 110)로 중단했다. A1·A2·SC10·A7은 NOT_RUN, A6·M4는 FAIL. 잔여 0개, 운영 환경 불변.
- 연결 확인 뒤 같은 설치본으로 다시 실행한 `34ec44e9-aedb1125` 6/6 PASS. SC10 입력 왕복 200회 p50·p95 1.90·3.90ms, 대량 출력 중 다른 창 응답 p95 8.70ms, 복구 100ms. 화면 표시 시간은 제외했다.
- 1.0.4→1.0.5 업데이트 `34ec44e9-620c33d0` 4/4 PASS. 데몬이 교체되는 동안 연결 공백 4.132초, 시험 파일 4개와 tmux 세션 유지.
- 별도 WSL 합성 자료에서 예약 정보(`runtime` 4→5) 변환과 노트 검색 색인(1→2) 재구축 PASS. 프로젝트·저장한 검색·예약 이력 각 1건을 보존했다. 기존 노트 검색 결과 1건을 유지했고 혼합 문구 검색도 1건 적중했다. 재실행 후 백업 1개와 기록이 그대로였다. 운영 자료는 직접 읽지 않았다.
- 1.0.4는 변환된 데이터베이스를 열지 못했고 데이터베이스·색인·백업을 바꾸지 않았다. 별도 위치에서 변환 전 백업(`devbox-pre-1.0.5.db`)의 사본과 새 색인으로 1.0.4의 노트 검색을 확인했다. 1.0.4 재설치만으로는 복구할 수 없으며 이전 백업에는 변환 이후의 변경이 없다.

### 개선 PR별 결과

작업별 검토에서 보완한 53건에는 최초 지적과 중간 수정본에서 발견한 문제가 포함된다. 아래 수치는 각 시험의 관측값이다.

|작업|확인한 변화|
|---|---|
|[작업 폴더 #740](https://github.com/jihoon22-lee/devbox/pull/740)|정리 중 외부 편집 보존 0→12/12. 마지막 확인과 삭제 사이의 외부 쓰기까지 보장하지 않는다.|
|[문서 복구 #741](https://github.com/jihoon22-lee/devbox/pull/741)|다른 창에서 편집권을 다시 얻을 때 수동 저장·자동 기록 뒤 보관 초안 손실 각각 55→0/100.|
|[종료와 분리 창 #742](https://github.com/jihoon22-lee/devbox/pull/742)|캡처 재편집 뒤 이전 승인으로 종료 요청 100→0/100. Windows에서 재확인·분리 창 단축키 전달 등 11항목 확인. Linux 연동에서 API 저장 응답 유실 뒤 미승인 종료 허용 200→0/200, 재시도 중 중복 생성 80→0/80.|
|[빠른 열기 #743](https://github.com/jihoon22-lee/devbox/pull/743)|첫 문서 요청 0→100/100. 고정 질의에서 화면 상위 다섯 적중 87→192/200, Linux 데몬과 화면 연동에서 문서 열기 0→309/309. 추가 합성 질의는 1,387→1,479/2,000으로 늘었으나 기존 정답 7건이 상위 다섯에서 이탈했다.|
|[완료와 승인 안내 #744](https://github.com/jihoon22-lee/devbox/pull/744)|합성 Codex 턴 완료 42→80/80, 재판독 중복 0/160. 예약 승인 안내 4조건 각 100/100, 미승인 실행 0/600. 미해결 2,149개를 한꺼번에 조회한 뒤 재시작하면 1건이 반복됐다.|
|[터미널 #745](https://github.com/jihoon22-lee/devbox/pull/745)|크기 변경 실패 뒤 끊긴 연결로 보낸 입력 100→0/100. 중간본에서 늦게 처리된 붙여넣기를 새 연결에 보낸 경우 300→0/300. Chromium 합성 한글 입력 뒤 Enter로 마지막 글자를 빼고 제출한 경우 35→0/40.|
|[실행과 로그 #746](https://github.com/jihoon22-lee/devbox/pull/746)|재진입 뒤 잘못된 프로세스 표시 2→0/2. 로그 파일 교체 때 552행 중 중복 238→0건. Chromium에서 1만 행 재생 후 마지막 행 표시 p95 1,121.9→22.9ms(목표 150ms).|
|[노트 #747](https://github.com/jihoon22-lee/devbox/pull/747)|한글 뒤 영문·숫자가 붙은 제목·본문 적중 각각 0→12/12. 한글 159개 질의의 정답 167건 유지. 변경 없는 노트의 새 창 요청 p95 5,040.55→0.17ms(30회, 모의 데몬, 창 그리기 제외). 기존 창에 다시 넘긴 뒤 편집기 소실 50→0/50.|
|[명령 목록과 일일 기록 #748](https://github.com/jihoon22-lee/devbox/pull/748)|프로젝트 전환 시 시작 구성 선택을 해제한다. 입력 상태가 달랐던 9세트를 제외하고 재측정한 작업 500·1,000개 갱신 p95 중앙값 0.348·0.684ms(각 30회×3, 발행 1회, 그리기 제외). 파일 번호가 재사용될 때 보류한 응답을 다른 노트에 저장한 경우 3→0/3.|
|[시작·메모리·검증 #749](https://github.com/jihoon22-lee/devbox/pull/749)|WSL 경로 확인의 외부 명령을 줄이고 Linux 데몬의 큰 페이지 요청을 제한했다. 전체 검사 15개를 유지하며 독립 검사를 병렬화했다. PR 검토 뒤 브라우저 시험 워커 2개의 Git 인덱스를 분리했다.|

### 성능과 첫 실패 이력

- 코드 후보 `6b421fed`에서 1.0.4와 같은 절차로 재측정했다. 10만 파일 점수 계산·상위 50개 선별 p95 중앙값 37.890→21.224ms·25.580→15.977ms, Linux PTY 왕복 p50·p95 중앙값 1.294→0.592ms·3.973→0.757ms. 세 시험 모두 6/6회 목표 충족. 변경 4,096개 Git 조회 p50 7.508→4.433ms. 프로젝트 16개 유휴 600초 단독 측정 CPU 0.1383→0.1117%, 최대 RSS 54.38→35.74MiB. 부하와 캐시 상태가 달라 차이 전체를 코드 변경 효과로 보지 않는다.
- 같은 후보에서 WSL 실행 중 Windows 신규 설치 후 첫 표시 20/20회 2.2초 이내(p95 2,141ms). SC10 `6b421fed-ec33e387` 6/6 PASS. 입력 왕복 200회 p50·p95 2.0·2.8ms, 100MB 출력 중 다른 창 응답 p95 9.9ms, 복구 80ms. 키보드와 화면 출력 지연은 제외했다.
- **개선 단계의 격리 수용 기록**은 이전 판 대조와 설치 전 중단까지 총 57회다. WSL 단독 시험 1회는 2건 PASS, M4는 NOT_RUN이다. Windows에서는 56회 중 41회를 완료했고 15회는 실패하거나 중단됐다. 03 초안 시험 중단 2회, 05 일반 수용 3회(1회는 전 항목 NOT_RUN), 06 SC10 후보 8회와 1.0.4 대조 1회, 09 종료 실패 1회다. 06 후보 7회는 수집 중단, 완주 1회는 p95 53.8ms로 25ms 초과. 원인 미확정. 05·09 종료 실패로 남은 시험 자원은 별도 대조 후 정리했다. 10개 PR의 최종 일반 설치·정리는 각각 9/9 PASS, 잔여 0개·운영 불변.
- **로컬 전체 검사 첫 실패**는 02 전송·브라우저, 03 타입·빌드, 07 Clippy, 08 일일 기록 동시 저장이다. 08은 출력 단절로 중지한 뒤 남은 명령을 재개했다. 보완 뒤 영향 검사 PASS. `6b421fed`와 `ca864b25`의 전체 검사는 각각 1,086.3·1,083.2초 PASS이나 1차 900초와 최종 600초 목표 미달(1.0.4는 1,411.8초). 버전 변경 뒤 Python 400건·Tauri 267건·Rust 2,853건·Vitest 3,172건·E2E 40건과 Clippy·타입·생성 일치·빌드 PASS. Python 1건·Rust 44건 제외.
- #740–749의 최종 필수 CI·E2E는 10/10 PASS. 두 버전의 제품 PR을 10개씩 비교한 결과, 최종 커밋의 첫 작업 시작부터 마지막 완료까지 중앙값 736.5→569.5초, p95 866→711초(대기 제외). 중간 CI에서 #742 포트 경합, #743 로그 종료, #747 완료 판정 시험이 실패했다. 병합 뒤 main의 CI 8/10, Windows 10/10 PASS. [#743의 출력 누락](https://github.com/jihoon22-lee/devbox/actions/runs/50553196592/job/155986709014)과 [#747의 보류 응답 재시도](https://github.com/jihoon22-lee/devbox/actions/runs/50623454156/job/156206146219)는 각각 #744·#748에서 보완했다. 최초 CI의 쓰기 순서와 파일 번호는 미확인이다.

### 남은 한계와 다음 후보

- 최초 검토에서 정한 기준 11개는 각 단계의 재검증에서 모두 충족했다. 세부 기능 대조 지표는 180/182개가 목표를 충족했다. 미달 2개는 이전 대화를 관찰하지 못하고 시작 시각을 2099년으로 고정한 합성 시험에서 과거 완료를 새 지시로 잘못 연결한 경우다. 해당 조건을 고정하면 4/4건, 시작 연도와 파일 관찰 여부를 바꾼 별도 시험에서는 1/4건을 오판했다. 추가 정확도 시험과 시간 목표는 따로 평가했다.
- 실제 Codex 계정과 Windows 알림 배너, Windows에서 한글 입력기·클립보드 사용, API 응답 유실 주입과 노트 창 재선택 경합은 NOT_RUN.
- 대기 화면과 활동 귀속은 고정 시험 149/149·200/200 PASS. 독립 합성에서는 대기 정밀도 94.964%(264건 중 오탐 7건), 활동 귀속 재현율 88.89%(360건 중 누락 20건)로 각각 95% 미달이다. 로컬과 원격의 제목이 같은 20쌍은 전부 미분류해 원격 오귀속은 0건이다.
- 시간 목표는 로컬 전체 검사(1,083.2초)와 다른 검사가 겹친 명령 500개 갱신에서 미달했다. 명령 갱신은 3세트 중 1세트에서 p95 3.658ms로 3ms를 넘었다.
- **후속 후보**는 완료 회차 구분, 대기·활동 판정, 빠른 열기 이탈, 검사 시간과 동시 부하, #748의 CI 실행 환경 경고(13개 작업 중 10개)다. **새 기능 제안**은 작업 복구함, 에이전트 작업 인계 요약, 개인용 성능 진단 확장이다. 직접 연 터미널의 프로젝트 연결, API 응답 가림 처리 최적화(실험만 진행), 첫 화면 JavaScript 분리도 후보다. 별도 사용자 지시와 승인된 계획이 있을 때만 착수한다.
- 작업별 검토·미실행·수정 이력은 [#750 시점 원장](https://github.com/jihoon22-lee/devbox/blob/34ec44e9ce140a83f637061a2f0ede4a5745ee25/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md)과 [이전 기록](../../../history.md)에 남겼다. 1.0.4의 공개·운영 내역은 [#739 시점 원장](https://github.com/jihoon22-lee/devbox/blob/6973664a0eb6d7ea2d60a205fa1226c7e7085aa6/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md)에 있다.

### 기록과 정리

- 공개·수용·운영 근거는 이 PC의 `devbox-verification/v105/` 아래 `acceptance-audit-pretag.json`, `11/{sc10-preflight-failed,migration-verified,release-verification,ops-live}.json`과 `12/record-input.json`에 있다.
- `docs/record-v1.0.5`에서 이번 공개와 운영 결과를 기록한다. Windows 수용: NOT_RUN(문서 전용). 이 문서 PR 병합 뒤 이번 작업이 만든 임시 자원만 최종 정리한다.
  - PR 전 검토 지적 2건을 반영해 작업 폴더 보호 범위를 감지한 변경으로 한정하고 WSL 단독 시험과 Windows 수용 횟수를 구분했다. `34ec44e9..43dd5918` 브랜치 전체 독립 코드·보안 검토 승인. README·이력·원장 3개의 변경과 `code=false`를 확인했고 Biome PASS.
  - [기록 PR #751](https://github.com/jihoon22-lee/devbox/pull/751)은 개설 후 10분간 자동 요약이 없어 자동 검토 NOT_RUN(꺼짐). 개설 후 독립 코드·보안 검토 1회 승인. 브랜치 검토 기록 누락 지적 1건을 이 원장에 반영했다. 추가 지적·차단·이월 0건. `43dd5918` 문서 범위 직접 검증과 CI 게이트 PASS. 최종 기록 커밋의 CI 결과는 같은 PR 본문에 남긴다. 두 커밋 모두 제품 빌드·Frontend·E2E와 Windows 수용은 NOT_RUN(문서 전용).

## 2. 열린 결정

사용자만 정할 수 있는 것이다. 답이 오면 여기서 지우고 §3·§4에 반영한다. 승인 원문과 닫힌 결정은 이전 전문 §2([docs/history.md](../../../history.md))에 있다.

- **① WSL→Windows interop(W1):** 2026-11-06까지(마지막 확인 17:36 KST) `cmd.exe /c ver`가 `UtilAcceptVsock:273: accept4 failed 110`으로 실패했다(VM 전체, 2026-10-21 S2 설치 수용 때와 같은 증상). 멈춘 WSL `Relay` 프로세스가 VMBus relid를 다 쓴 탓이었고, 2026-11-07 사용자가 그 프로세스를 sudo로 끝내 WSL 재시작 없이 돌아왔다(`devbox-verification/s8/interop-diagnosis-2026-11-07-recovery.md`). 메모리 조각화로 다시 끊길 수 있어 Windows 배치마다 VMBus 채널 수와 멈춘 `Relay`를 확인한다. 사용자 지시(2026-11-02): WSL 재시작을 요청하지 않는다(Q0 철회). `70b1b4f6`에서 한 Windows 확인은 §3 1·I1에 있다. W1 (다)(빌드 서버) 자료가 나오면 Fix C의 "사용자 확인 뒤 남은 프로세스 끝내기"를 사용자가 정한다(Ruling 47).
- **③ S7-14 Q6:** opencode는 "This API key has expired…", pi는 모델 "Muse Spark 1.3 Free"의 "Model is unavailable"로 멈췄다(도구 자신의 인증·모델 오류). 에이전트 작업은 셸의 API 키 변수를 받지 않는다([README "에이전트 도구"](../../../../README.md#에이전트-도구)). 사용자가 본인 터미널에서 같은 프롬프트로 재현하는지 확인하기 전에는 원인을 단정하지 않는다(Ruling 87 보정).
- **S5 수용 3·6(2026-10-21, S5-9 수용에만 걸림):** 외부 서비스의 웹훅 수신(LAN 노출·포트 전달·방화벽)과 빠진 도구의 실제 설치(`sudo apt`·`npm -g`·`winget`). 기본안만 확인하고 실제 실행은 사용자 승인 뒤에만 한다(07b).

## 3. 1.0.0 공개 게이트

`v1.0.0`은 2026-11-25에 공개됐다(§1). 아래는 공개 시점의 판정이고, NOT_RUN·FAIL 행은 릴리스 노트에 확인하지 못했거나 목표에 못 미친 것으로 적었다. S8-5에서 사용자에게 제시했다(계획 10 S8-5). 사용자는 2026-11-25에 [ADR 0018](../../../adr/0018-v1-release-gate-and-scope.md)의 조건으로 공개를 승인했다: 코드 후보 `cc704e6f`의 결과를 인정하고, 버전만 바뀐 SHA의 설치 스모크가 통과하면 태그를 만든다. 기록된 판정만 옮기고 올리지 않는다. 사용자는 목록을 모두 직접 실행하지 않고도 승인할 수 있고, 사용자 몫은 결과가 없으면 NOT_RUN이다([07c S6-6c](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/07c-s6-release.md#s6-6c-공개-직전-단-한-번의-명시-승인)). 실측이 미달이면 원인·최소 수정/재측정 또는 명시적 미달·다음 patch 계획을 적고, 근거 없는 목표 완화·측정 생략은 하지 않는다([07c §14 SC 원장](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/07c-s6-release.md#sc별-판정-원장)). `40d97a83-…`·`400a737f-…`·`19cff21e-…`·`70b1b4f6-…`·`cc704e6f-…`는 수용 harness 실행 ID다(§6).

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
| S8-4b-10 업데이트 중 WSL 유지 (Windows) | NOT_RUN | accept 채널에서 tmux 작업이 도는 동안 fixture 업데이트를 실행해, 배포판이 멈추지 않는지(tmux 세션 유지)와 연결 공백 시간을 잰다(계획 10 S8-4b-10, 코드 `70310423`). `70b1b4f6`에서는 harness에 fixture 업데이트 실행이 없어 하지 않았다(2026-11-07). S8-5 0의 SHA에서도 못 하면 공개 질문에 NOT_RUN으로 낸다. 2026-11-25에도 하지 못했다: fixture 업데이트는 accept 빌드에 들어 있지만(`build.rs` `devbox_update_fixture`) 띄우고 [업데이트]를 누르는 검토된 harness 경로가 없다. [ADR 0018](../../../adr/0018-v1-release-gate-and-scope.md) 결정 3: 1.0.0은 미확인으로 공개하고 1.0.1 전에 실행한다. 1.0.1 태그 게이트의 `update` 실행(2026-11-26, `9183f529-16949c91`, §1. 이 표의 판정은 1.0.0 공개 시점 그대로다): 실행기가 유지 연결(`wsl.exe … sleep 900`)을 띄웠고, 같은 tmux 서버의 터미널이 그대로 running, 연결 공백 14.533 s. 시험 도구가 WSL 안에서 돌고 prod 앱도 연결해 있었으므로 유지 연결만으로 배포판이 멈추지 않는지는 확인하지 못했다(NOT_RUN) |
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

열린 후속은 GitHub 이슈로 관리한다(사용자 결정 2026-11-25, [ADR 0018](../../../adr/0018-v1-release-gate-and-scope.md) 결정 5). 여기에는 [차단] 항목과 이슈 링크만 둔다. 2026-11-25에 옮기기 전의 전문은 `a09a9966`의 이 파일 §4에 있고, 그 전의 출처·근거·검토 판정은 [docs/history.md](../../../history.md)가 가리킨다.

- [#657](https://github.com/jihoon22-lee/devbox/issues/657) · [#658](https://github.com/jihoon22-lee/devbox/issues/658) · [#659](https://github.com/jihoon22-lee/devbox/issues/659) · [#663](https://github.com/jihoon22-lee/devbox/issues/663)
- [#667](https://github.com/jihoon22-lee/devbox/issues/667) · [#678](https://github.com/jihoon22-lee/devbox/issues/678) · [#683](https://github.com/jihoon22-lee/devbox/issues/683)

## 5. 유효한 결정

- 사용자 결정 1–6(2026-10-27): [계획 10 §1](https://github.com/jihoon22-lee/devbox/blob/a09a9966602249e41bc25df8a094666746718241/docs/superpowers/plans/2026-10-08-devbox-v1/10-s7-s8-release.md#1-사용자-결정-2026-10-27)
- PR 리뷰(결정 5)·릴리스(main에서, 2026-10-26)·브랜치와 커밋: [CONVENTIONS §8](../../../../CONVENTIONS.md#8-git)
- 검증·자원 제한·target 정리(결정 6)·Windows 수용(2026-10-13·14): [CONVENTIONS §5](../../../../CONVENTIONS.md#5-검증)
- 인계·먼저 물을 것·과제 검토 기준: [CONVENTIONS §11](../../../../CONVENTIONS.md#11-기록과-인계) · [AGENTS](../../../../AGENTS.md)
- 설계 결정 D1–D16과 설계 질문 Q1–Q4: [01-design §0](01-design.md#0-결정-요약) · 성공 기준 SC1–SC10: [01-design §1](01-design.md#1-목표와-성공-기준)
- 2026-10-08–11-03 결정 표의 원문(rc.2 공개와 S8 의존성 포함 승인 포함): 이전 전문 §2([docs/history.md](../../../history.md))
- ADR: [목록](../../../adr/README.md) · [0016 개인용 보안 범위](../../../adr/0016-personal-security-scope.md) · [0017 v1 구조](../../../adr/0017-rebuild-single-app-wsl-daemon.md) · [0018 1.0.0 공개 기준과 그 뒤의 범위·과정](../../../adr/0018-v1-release-gate-and-scope.md)(사용자 결정 2026-11-25: 후보 근거 인정·harness 저장소 편입·업데이터 미확인 공개·F·G 동결·기록 간소화, `v1.0.0` 태그·Release 승인은 이번 한 번)

## 6. 근거 보관

기록이 가리키는 근거는 **이 PC에만 있다**. 저장소와 GitHub에는 없고 Git common-dir `/home/jihoon/projects/devbox/.git` 아래에 둔다.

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

최근 10줄만 둔다(§0). 그 전 줄은 이전 전문 §6([docs/history.md](../../../history.md))에 있다. 줄 안의 § 번호는 그 줄을 쓸 때의 구성이다.

| 날짜 | 하네스 | 한 일 | 남긴 상태(브랜치·커밋·다음 단계) |
|---|---|---|---|
| 2026-12-20 | Codex · 독립 검토 | 안정화 05 PR 보완 · 고유 턴과 창 간 알림 저장, 구형 수신 순번 | `14adf7e9` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 같은 PR의 최종 필수 검사 확인 뒤 06 터미널 복구 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 06 터미널 크기 변경 실패 복구와 붙여넣기 보호 | `568f49d9` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 별도 SC10 FAIL 원인 구분은 10에서 계속한다. PR 뒤 07 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 07 로그 회전·실시간 처리와 재진입 갱신, 정리 대상 재검사 | `ae3f332d` Windows 수용과 정리 각 9/9 PASS. 운영 불변. PR 후 08 혼합 검색과 편집권 인계 통합. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 08 혼합 문구 검색과 노트 분리 창 편집권 인계 | `aafbdfca` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 첫 CI 실패와 독립 검토 두 건을 고쳤다. 필수 검사 뒤 09 명령 목록 갱신과 선택 보존을 통합한다. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 09 명령 목록 갱신과 선택 보존 | `28397a11` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 필수 검사와 검토 뒤 10의 통합 성능·정확도를 검증한다. |
| 2026-12-21 | Codex · 독립 검토 | 안정화 09 PR 보완 · 프로젝트 선택과 명령 갱신 측정 정정 | `46a18ae9` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 같은 PR의 최종 필수 검사를 확인한 뒤 10의 통합 성능·정확도를 검증한다. |
| 2026-12-21 | Codex · 독립 검토 | 안정화 10 검증 시간과 메모리 절감, 별도 정확도·성능 재측정 | `6b421fed` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 필수 검사와 PR 검토를 마치면 버전과 고지를 1.0.5로 갱신한다. |
| 2026-12-21 | Codex · 독립 검토 | 안정화 10 PR 보완 · 브라우저 시험 워커의 Git 환경 분리 | `bffa6a67` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 같은 PR의 최종 필수 검사를 확인한 뒤 버전·고지 변경과 정식 릴리스를 진행한다. |
| 2026-12-21 | Codex · 독립 검토 | v1.0.5 버전 변경과 고지 | `ca864b25` 과제·브랜치 검토 및 전체 검사 통과. 필수 검사·PR 검토 뒤 병합 예정. 공개·운영은 v1.0.4. |
| 2026-12-21 | Codex | v1.0.5 정식 공개·운영 배포와 결과 기록 | `34ec44e9` 설치·터미널·업데이트 19/19, 정리 27/27 PASS. 운영 PC 한 대에서 앱·데몬 1.0.5 확인. `docs/record-v1.0.5` 문서 PR 병합 뒤 최종 정리 예정. |
