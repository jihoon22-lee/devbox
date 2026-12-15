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

### [Devbox v1.0.4 정식 공개](https://github.com/jihoon22-lee/devbox/releases/tag/v1.0.4) · 2026-12-16

**공개와 운영 배포를 완료했다.** 2026-12-15 사용자 요청에 따라 [기준 코드 `c06291eb`](https://github.com/jihoon22-lee/devbox/tree/c06291eb2bc478fc79efcb2d0980ccaa20495341)에서 검토한 결함 12건과 제안 3건을 [코드 PR 10개](https://github.com/jihoon22-lee/devbox/compare/c06291eb...eb85155c)로 나눠 고치고 정식판 한 개로 공개했다. 외부에 공개한 버전과 작업 PC에 적용한 버전은 모두 1.0.4다.

- [릴리스 PR #738](https://github.com/jihoon22-lee/devbox/pull/738)에서 앱·데몬 버전과 고지 입력 해시를 맞췄다. 외부 의존성 변경은 없다. 자동 리뷰는 첫 10분 요약 0건으로 NOT_RUN(꺼짐), 개설 후 독립 코드·보안 검토 1회 승인, 지적·차단·이월 0건. 필수 CI와 E2E PASS(556초). [main `b3962a28`](https://github.com/jihoon22-lee/devbox/commit/b3962a284dd85bcd2561e2b83c0ad54b7dc73650)에 squash했고 PR과 병합본의 Git 트리가 같다. [main CI](https://github.com/jihoon22-lee/devbox/actions/runs/49611961711)와 [Windows](https://github.com/jihoon22-lee/devbox/actions/runs/49611961717)도 PASS.
- [태그 빌드 49623231483](https://github.com/jihoon22-lee/devbox/actions/runs/49623231483)가 04:19:11에 정식판을 공개했다. 태그 푸시 전 본문 대조에서 Git이 뺀 Markdown 제목을 복구한 뒤 주석 태그를 한 번 푸시했다. 최신 정식판·본문 일치·설치 파일 1개를 확인했다. 설치 파일은 압축 방식 변경으로 25.18→35.10MB(35,099,024바이트)로 커졌다.
- 공개 링크, 익명 API 다운로드, 태그 빌드 영수증과 운영 앱에서 준비한 설치 파일의 SHA-256이 모두 `424fbd9680ef665c56c544e7451f872460be28eb87bba6daa42e2faa4af7d599`다.
- **운영은 1.0.1→1.0.4로 직접 업데이트했다.** 앱이 기억하던 1.0.3은 내려받지 않았다. 정상 종료 뒤 다시 조회해 새 버전과 해시, 작업·서비스 0건을 확인하고 앱 안에서 설치했다. Windows 앱 1개와 실행 중인 WSL 데몬이 1.0.4이며 번들·실행 파일·정식 빌드의 Linux 해시가 같다. 데몬 정상 응답, 시작 문제 0건. 프로젝트 DB 스키마 2→3 및 이전 버전 자동 백업 무결성 PASS. 기존 tmux 서비스 유지, 실제 세션은 전후 0개였다.
- 운영 화면에서 작업 환경 기억·별칭·성능 탭과 진단 수치를 확인하고 트레이에 다시 숨겼다. 업데이트용 다운로드·설치 폴더 잔류 0개. 공개·운영 근거 독립 검토 승인. 트레이 상태 전후를 확인한 60.01초 동안 데몬 CPU 0.183%, RSS 41.23MiB였다. 직접 자식 Docker 프로세스 관측 0건(2,337회, 최대 간격 26.72ms). 더 짧은 실행은 놓칠 수 있어 [#678](https://github.com/jihoon22-lee/devbox/issues/678)은 유지했다.

### 결함과 새 기능

|검토 영역|기준과 수정 결과|
|---|---|
|[문서 보존 #728](https://github.com/jihoon22-lee/devbox/pull/728)|외부 삭제 노트의 자동 재생성 2/2→0/2. 편집한 노트는 복원 여부를 확인한다. 디스크의 줄바꿈·BOM 변경 보존 0/24→24/24, 대조군 8/8 유지. 병합 버튼의 코드 저장 요청 0→1회, 노트는 1회 유지.|
|[예약·변경 감시 #729](https://github.com/jihoon22-lee/devbox/pull/729)|승인 조회 오류 전달 0/10→10/10. 프로젝트 100개 복구 0→100개, 최종 시험에서 장애 제거 뒤 1.332초. 설정 변경 복구 0/100→100/100 각 한 번, 실제 파일 1건은 장애 제거 후 104ms.|
|[로그 #730](https://github.com/jihoon22-lee/devbox/pull/730)|이전 페이지 0/200→200/200줄 보존. 800KiB 불일치 역검색은 80바이트 행 10→1회, 800바이트 행 1회 유지. Git 조회와 커밋의 인덱스 쓰기 경합도 수정.|
|[검색 #731](https://github.com/jihoon22-lee/devbox/pull/731)|고정 2,247개 경로에서 약어 누락 35,151→0건. 상위 5개 적중 141→191/200. 별도 160건은 129→155건.|
|[알림·구독 #732](https://github.com/jihoon22-lee/devbox/pull/732)|같은 문구로 1초·61초 뒤 재발한 알림 복원 0/2→2/2, 중복 0건. 구독 해제 후 잔류 10,000→0개, 격리 프로세스 RSS 증가 중앙값 1,240→68KiB. 일·주 최신 표시 0/3→3/3.|
|[편집기 #733](https://github.com/jihoon22-lee/devbox/pull/733)|들여쓰기 판정 5,000건 차이 0건. 20개 탭에서 한 글자 입력 시 비활성 문서 변환 19→0회, 상태 갱신 p95 8.941→0.0285ms.|
|[시작·성능·CI #734](https://github.com/jihoon22-lee/devbox/pull/734)|창 준비와 WSL 기동을 겹쳐 실행한다. `pnpm perf`로 정확도와 지연을 확인하고 필수 CI의 독립된 작업을 병렬화했다.|
|[활동 판정 #735](https://github.com/jihoon22-lee/devbox/pull/735)|개인정보 규칙을 적용한 제목에서 경로와 단어 경계, 별칭을 비교한다. 이름이 모호하면 시간을 배정하지 않는다. 합성 200건 정답 115→200건(목표 95%), 최초 12건은 7→12건. 실사용 정확도는 미측정.|
|[작업 환경 복원 #736](https://github.com/jihoon22-lee/devbox/pull/736)|프로젝트별 패널·선택한 실행 로그·파일 탭·분할·커서·스크롤을 복원한다. 살아 있는 터미널에만 재접속한다. 새로고침 시험에서 명령 재실행과 새 터미널 생성 모두 0건. 기본 켜짐이며 설정 → 일반에서 끌 수 있다.|
|[성능 진단 #737](https://github.com/jihoon22-lee/devbox/pull/737)|설정 → 성능에서 시작 단계·RPC·데몬·프로젝트별 검색·재연결·구독을 확인한다. 통계는 로컬 메모리에만 둔다. 무응답 측정 10회 취소 뒤 대기 요청 10→0건.|

### 정확도와 속도

코드 시험은 v1.0.3 검토 당시와 작업별 회귀 시험을 기준으로 한다. 속도는 v1.0.4 최종 파일로 다시 측정했다. p95는 표본의 95%가 끝난 시점이다. 로그·편집기 시간은 함수 실행만 포함한다.

|지표|기준|목표|1.0.4|
|---|---:|---:|---:|
|파일명 약어 재현율|90.45%|100%|100% (367,927/367,927)|
|상위 5개 적중률|70.5%|≥95%|95.5%|
|합성 한국어 노트 12개·질의 159개 정밀도와 재현율|100%|유지|100% (정답 167/167·오탐 0)|
|10만 경로 점수 계산 p95|79.80ms|≤50ms|17.77ms|
|10만 경로에서 상위 50개 선별 p95|170.40ms|≤25ms|15.13ms|
|32KiB 로그 파일 위치 인식 중앙값|1,016.812ms|≤5ms|0.182ms|
|10만 줄 들여쓰기 p95|5.784ms|≤0.2ms|0.049ms|
|Linux PTY 입력 왕복 p50 / p95(50회씩 3세트)|0.590 / 0.868ms|≤1 / 2ms|0.608 / 0.774ms|
|Windows 에이전트 목록 첫 표시·WSL 실행 중|2,597ms|≤2,200ms|2,062ms|
|앱 안 업데이트 연결 공백|8.082초|≤5초|3.983초|
|빈 프로젝트 16개·600초 유휴 CPU / 최대 RSS|0.153% / 38.31MiB|≤0.2% / 45MiB|0.118% / 34.55MiB|
|미추적 파일 256개 Git 상태 조회 15회 중앙값|3.97ms|≤5ms|2.98ms|
|최종 CI 중앙값 / p95|927 / 930초(이전 3개)|≤720 / 900초|736.5 / 866초(10개)|

- 유휴 자원과 Git의 기준은 이전 검토 기록(0.113%·40.52MiB·3.02ms)과 별도로 v1.0.3 설치용 데몬을 같은 방법으로 재측정했다. 빈 프로젝트 50개와 100개에서 각각 240초 동안 CPU 0.142→0.117%와 0.133→0.117%, 최대 RSS 40.73→34.91MiB와 43.10→35.05MiB였다.
- **CI 중앙값이 목표보다 16.5초 길었다.** 코드 PR #728–737의 최종 CI 10건은 모두 15분 이내였다. 병렬화 전 6건과 이후 4건의 중앙값은 782→627.5초다. 첫 작업 시작부터 마지막 작업 종료까지 계산했다. 중간 검사 실패는 5개 PR의 6개 커밋에서 발생했다. 브리지·포트·색인·MCP·비밀 설정 시험 경합 5건과 Git 조회 경합 1건을 고쳤다. 불안정 시험 0건 목표는 미달했다.
- **전체 로컬 검사는 통과했고 1,411.79초로 목표 600초를 넘겼다.** Rust workspace 2,654건·Tauri 250건·Vitest 2,353건·E2E 40건·Python 367건과 Clippy·타입·생성 RPC·빌드·Biome PASS. Rust 제외 44건과 Python 선택 실기 1건은 이 검사에서 NOT_RUN. 정식 릴리스 빌드는 725초로 목표 40분 이내다. 제품 160,660줄(기준 157,822줄), 600줄 초과 파일 0개. 스크립트·워크플로 1,462줄, 워크플로 2개.

### Windows 검증과 정리

버전 전용 PR 전 수용은 NOT_RUN(직전 코드 후보 결과 사용). [병합본의 검증용 빌드](https://github.com/jihoon22-lee/devbox/actions/runs/49612198113)에서 아래 세 실행을 마친 뒤 정식판을 공개했다. 실행마다 정리 9/9 PASS, 잔류·근거 오류 0건, 운영 환경 불변을 확인했다.

- 신규 설치 `b3962a28-de305652` 9/9 PASS. 첫 표시와 재실행(1,738→1,022ms)은 설치본별 한 표본이다.
- 별도 부하 시험 `b3962a28-57c7895f` 6/6 PASS. Windows 브리지를 포함한 터미널 입력 200회 p50 2.0ms·p95 3.5ms. 100MB 출력 4,240ms 동안 다른 창 1,213회 응답 p95 5.9ms, 복구 101.3ms. 성능 탭에 표시된 첫 화면 1,969ms와 브리지 1,713ms가 해당 실행의 로그와 일치했다.
- 업데이트 `b3962a28-cc4a6ec8` 4/4 PASS. 연결 공백 비교는 1.0.2→1.0.3과 1.0.3→1.0.4 각각 한 번이다. 후자는 100ms 간격(최대 109ms)으로 측정했고, 데몬 교체·WSL 유지·실행 중 tmux 세션과 기존 파일 4개 보존을 확인했다. 운영 업데이트의 공백은 별도 측정하지 않았다.
- 작업 환경 새로고침·복원은 브라우저에서 검증했다. Windows 최소화 상태의 첫 표시·개별 알림 클릭·실제 작업 내역을 이용한 복원은 NOT_RUN. 자세한 재현과 실패·수정·미실행 기록은 [1–8단계](https://github.com/jihoon22-lee/devbox/blob/c057fef275ac1f624cb74eaf5da3cb72ea1302f4/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md)와 [9–11단계](https://github.com/jihoon22-lee/devbox/blob/b3962a284dd85bcd2561e2b83c0ad54b7dc73650/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md)에 있다.
- 임시 검증 코드와 중간 설치본 17세트(119개 파일, 2,081,243,001바이트)를 대조해 제거했다. 기존 사용자 자료·공유 캐시와 다음 업데이트 검증에 필요한 마지막 설치본은 보존했다. `docs/record-v1.0.4`에서 공개·운영 결과와 사용 안내를 기록한다.
- 기존 문서에서 새 버전 안내 누락을 확인하고 README와 원장을 보완했다. 독립 검토 지적 2건(설정 명칭·운영 관측 근거 위치)은 재현 뒤 수정해 재검토 승인을 받았다. 공개 해시·배포 버전·근거 경로·기존 기록 보존 대조 PASS(`12/docs-*.log`).
  - `b3962a28..d395469c` 문서 브랜치 전체 독립 코드·보안 검토 승인, 추가 지적·차단 0건. README·이력·원장 3개와 `code=false` 확인, Biome PASS. 전체 제품 검사와 Windows 수용은 NOT_RUN(문서 전용).
  - [기록 PR #739](https://github.com/jihoon22-lee/devbox/pull/739)은 개설 후 첫 10분 자동 요약 0건으로 자동 리뷰 NOT_RUN(꺼짐). 독립 코드·보안 검토 1회 승인, 지적·차단·이월 0건. `436d6b81` 문서 범위 판정과 CI 게이트 PASS, 제품 빌드·Frontend·E2E는 문서 전용으로 건너뛰었다. 최종 기록도 같은 범위에서 확인한다.

1.0.3까지의 공개·검증 내역은 [이전 원장](../../../history.md)에 보관했다.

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

- **[차단]** 없음.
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
| 2026-12-15 | Codex · 독립 검토 | 로그 경로 인식·과거 페이지와 역검색 보강, Windows 첫 수용 실패 복구 및 재검증 | `d36b7674` 신규 설치·정리 각 9/9 PASS, 다음은 파일 검색 품질. |
| 2026-12-15 | Codex · 독립 검토 | 파일명 검색 재현율 100%, 상위 다섯 적중 191/200건. 전체 검사와 Windows 검증 | `47e68e77` 신규 설치·정리 각 9/9 PASS. 다음은 알림·구독 관리. |
| 2026-12-15 | Codex · 독립 검토 | 5단계 알림 순번·재연결, 구독 해제 및 활동 일·주 갱신. 100건 복구·화면 용어 검사 수정, 최종 독립 검토 승인. | `ade29e52` Windows 9/9 PASS. PR 검토·CI 뒤 편집기. |
| 2026-12-15 | Codex · 독립 검토 | 6단계 들여쓰기·비활성 문서 처리 개선. 판정 5,000건 동일, 20탭의 불필요 변환 0건. 전체 검토 승인. | `32fdf5bb` 로컬 검사·Windows 9/9 PASS. PR 검토·CI 뒤 성능·CI. |
| 2026-12-15 | Codex · 독립 검토 | 7단계 성능 회귀 기준·CI·Windows 시작/압축·설치본 터미널 계측, 전체 실패 3건 수정 | `cec78ca8` 신규 9/9·SC10 전용 6/6, 양쪽 정리 9/9. PR 검토·병합 뒤 프로젝트 귀속 개선 |
| 2026-12-15 | Codex · 독립 검토 | 8단계 활동 귀속·개인 별칭·Windows 잘림 수정, 고정 사례 200/200·기존 12/12 | `80826c9d` 전체 검사·설치 9/9·정리 9/9 PASS. PR 검토·병합 뒤 작업 환경 복원 |
| 2026-12-16 | Codex · 독립 검토 | 9단계 작업 환경 복원 구현·검토 및 `e4146fb4` 전체 검사와 Windows 9/9·정리 9/9 PASS, prod 불변 | PR·필수 CI 뒤 로컬 성능 진단 |
| 2026-12-16 | Codex · 독립 검토 | 10단계 로컬 성능 진단. 브랜치 3건 및 명령 목록 시험 1건 수정, 설치·성능 탭 대조·정리 PASS. 상세 근거 `devbox-verification/v104/{10,fresh10,perf10}`. | `feat/local-performance` PR 검토와 필수 CI 후 릴리스 전용 PR. |
| 2026-12-16 | Codex · 독립 검토 | 1.0.4 버전·고지와 10개 PR 수치 확인. `d3ea3a8d` 브랜치 검토·전체 검사 통과. | `release/1.0.4`의 필수 CI·검토 후 main 수용, 태그·운영 배포, 기록과 정리. |
| 2026-12-16 | Codex · 독립 검토 | 1.0.4 정식 공개·운영 1.0.1→1.0.4 업데이트, 설치본과 데몬 해시·백업·트레이 확인. 중간 설치본 17세트 제거. | `docs/record-v1.0.4`의 독립 검토 승인. 기록 병합 뒤 전용 자원 정리, 추가 구현은 새 사용자 지시 기준. |
