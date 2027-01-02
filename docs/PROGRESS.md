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

### [v1.2.0 개발](superpowers/plans/2027-01-01-devbox-v1.2.0/00-roadmap.md) · release/1.2.0

2027-01-02 · [PR #805](https://github.com/jihoon22-lee/devbox/pull/805)의 [제품 `821fbb33c`](https://github.com/jihoon22-lee/devbox/commit/821fbb33c97fc4047fbef81ea35b65037a5618ff)에서 필수 CI 4개가 통과했다. Windows 새 설치와 업데이트는 확인했고 첫 표시와 터미널 입력은 목표를 안정적으로 충족하지 못했다. 2027-01-01에 승인한 A·B·C 29개 요구가 범위이며 기준 main은 `30e20712f`다.

**다음 단계** · 검증 문서를 포함한 PR의 필수 CI를 확인한 뒤 main에 squash한다. 병합한 SHA로 새 설치와 1.1.1에서의 업데이트를 다시 확인한다. 정리와 운영본 대조 결과까지 PR과 수용 자료에 남긴다. 두 스모크는 아직 NOT_RUN이다. 태그 전송·공개·운영 업데이트에는 각각 별도 승인이 필요하다.

#### 검토와 수정
- [과제별 기록과 이전 Windows 판정](history.md#v120-개발과-첫-수용)에 S00–S20z의 변경과 근거를 보존했다. 과제별 검토와 별도로 PR 전 전체 브랜치(`30e20712f…246c76217`)를 하위 에이전트 셋과 나눠 검토했다. S20a–j에서 실행·승인과 검사 근거, 재전송·자료 복구, 자원 잠금과 격리 창 정리를 보완했다.
- S20k–s · Windows 종료 순서 시험 FAIL, 입력 보호로 격리 화면 2회 NOT_RUN, 선택 조회 FAIL을 거쳐 수용 도구를 고쳤다. 나중에 잔여물이 없음을 확인했지만 두 회차의 A6·M4 FAIL은 유지했다. `12feb617d`에서 첫 표시 p95 7,268ms와 SC10 p95 48.3·72.9ms FAIL 뒤 시작 시 작업 상세를 늦게 불러오도록 바꿨다.
- S20t · [이전 후보 `f5ebc15da`](https://github.com/jihoon22-lee/devbox/actions/runs/53244913856)의 Windows 8회 중 7회 PASS. 격리 화면·업데이트·새 설치·초안·대화와 SC10(입력 p95 4.7ms) PASS. 첫 표시 p95는 2,302ms FAIL 뒤 1,708ms PASS. 이전 WSL 비교에서 2MiB 노트 반복 전환과 메모리 증가 목표를 두 버전 모두 초과했다(1.2.0 노트 후보 `4a542c714`).
- S20u–w · [첫 CI 53252971529](https://github.com/jihoon22-lee/devbox/actions/runs/53252971529) FAIL. 화면의 대기·조회·입력 4건, Windows 사본의 시험 DB 재개방 2건, CLI 대화 알림·폴더 신뢰 3건을 재현해 수정했다. 직접 영향 시험 32·40·25건 PASS. 첫 E2E 4묶음과 [Windows 53252971598](https://github.com/jihoon22-lee/devbox/actions/runs/53252971598)는 PASS였다.
- PR 개설 후 10분 안에 자동 리뷰 요약이 없어 NOT_RUN(꺼짐). 독립 코드·보안 검토 1회에서 나온 3건을 모두 재현·수정하고 과제별 별도 검토를 마쳤다. 이월 0건.
- S20x–y · 선행 실행만 실패하면 원인과 로그를 남기고 검사 실패에 따른 자동 지시를 보류한다. 승인한 검사와 실제 요청·대상·정의·시도·출처를 대조한다. 대기 중 승인·설정·비밀 값이 바뀌면 사본 예약과 후속 실행을 막는다. 워크플로 30건과 데몬·프로젝트·실행·비밀 저장소 143건 PASS. 모의 DPAPI 자식의 준비 지연 1건 FAIL 뒤 시작 신호 대기만 10초로 맞춰 재확인했다.
- S20z · 종료·업데이트 중 새 편집창의 입력 보존, 취소·재조회·데몬 교체 관련 실패 12건을 고쳤다. 화면 24개 파일 407건과 CLI 3건, 아래 WSL 18건 PASS. 경고가 난 화면 두 파일은 갱신을 기다리도록 보완해 같은 65건을 경고 없이 재확인했다.

#### 검증 분담

- 로컬은 변경·직접 영향 검사와 Biome CI를 맡았다. 전체 Clippy·워크스페이스 시험·빌드·전체 E2E·배포 빌드는 각 0회(NOT_RUN). CPU 2개·nice +10, Cargo jobs·스레드·워커 각 1, 메모리 6/8GiB·swap 1GiB로 제한했다. S00 Python 시험 7건은 cgroup 미적용. 무거운 검사 동시 실행 0건(컴파일러 중지 중 래퍼만 겹친 1건 제외).
- Cargo 진입 107회 중 컴파일 104회, 캐시만 2회, 인자 오류 1회. 실패 재현·재시도와 자원 압력 중단 3회를 포함해 CPU 합계 26,611초, 경과 합계 29,675초, 메모리 최고 6,145MiB·swap 표본 최고 452.1MiB였다. 브랜치 수용까지 자원 압력으로 시작을 보류한 기록은 63회(S20z까지 56회, 이후 7회), 재개 대기는 25회다. Cargo 진입 전 보류 9회는 107회에서 제외했다. 이전 전체 검사와 범위가 달라 단축률은 산출하지 않았다.
- GitHub Actions [CI 53262318119](https://github.com/jihoon22-lee/devbox/actions/runs/53262318119)의 Frontend (pnpm)·Rust (Cargo workspace)·ci-ok와 [Windows 53262318059](https://github.com/jihoon22-lee/devbox/actions/runs/53262318059)의 Rust (Windows) PASS. 시험 로그 합계로 Rust 7,468건·Vitest 11,269건·E2E 310건 PASS, Rust 85건과 측정용 E2E 17건 제외. Rust는 별도 systemd 검사와 겹치는 이름이 있다. 일부 화면 시험에 React `act` 경고가 남았다. Windows 워크플로에서 Linux musl 355건 PASS·5건 제외, Windows 274건 PASS.
- CLI 통합 시험 대상 116→112개. 기존 ACP 28건·위임 16건은 누락·중복 0건, 위임 3건 추가. [29개 요구](superpowers/plans/2027-01-01-devbox-v1.2.0/04-evidence.md)의 참조 경로 210건(중복 제외 187개 파일)을 대조했다. RPC 317개 중 기존 259개를 모두 유지한다.
- 전용 WSL 데몬과 Chromium에서 18건 PASS. 두 저장소의 병렬 작업·승인·재기동 뒤 중복 방지, 미루기와 대화 복구, 변경 겹침·기여 기록, A2UI 초안, 모의 A2A 응답 유실·AG-UI 재개를 확인했다. 새 편집창은 Tauri 종료 신호를 모의로 보내 취소 후 입력 보존을 확인했다. 시험 데몬을 실제로 재시작한 뒤에도 허용 전의 지시와 시각이 남았고 지시는 발송되지 않았다.

#### Windows 수용 · `821fbb33c`

[53262363272의 1.2.0 설치본](https://github.com/jihoon22-lee/devbox/actions/runs/53262363272)과 [52974635727의 1.1.1 설치본](https://github.com/jihoon22-lee/devbox/actions/runs/52974635727)을 대조했다. 수용 도구 실행 사본의 시험 646건과 실제 설치본 쌍 검증 PASS. 전용 `accept` 채널 13회 중 PASS 6회·FAIL 6회·NOT_RUN 1회다. 정리 118건 PASS, 남은 자원 0개, 운영본 지문 불변. 1.2.0 회차 번호 앞에는 `821fbb33-`이 붙는다.

- 격리 MCP Apps `1874a983` PASS. 격리 화면·임시 프로필 각 3개와 종료까지 15항목을 확인했다. 격리 문서가 합성 요청 5건을 보냈다. 시험 도구로 Devbox 주 창의 확인창을 조작했다. 거절한 요청은 실행되지 않았고 승인한 추가 호출은 한 번만 실행됐다. 초안은 지정한 대화에서만 바뀌었다.
- 1.1.1 → 1.2.0 업데이트 `e335bc54` PASS. 앱·데몬 교체, 연결 공백 11.301초, tmux 유지. 새 설치 `94382252`는 설치·기동 뒤 도우미 확인 전에 WSL의 Windows 호출이 끊겨 A8 NOT_RUN. `42c7c70b` PASS, 숨김·최소화 중 브리지 전송량 모두 0.
- 합성 초안 보호 11항목 `63dc4bf2`와 대화·트레이 복귀 `47626a6f` PASS. Windows에서 앱 재기동 뒤 같은 대화 복구, 새 편집창 종료 보호, 실제 키보드·한글 입력기, 격리 창 안의 단추 클릭은 NOT_RUN이다. 내부 단추는 별도 Chromium에서 확인했다. 실계정·유료 모델 호출·외부 서비스 쓰기도 NOT_RUN이다.

SC10은 회차마다 화면 그리기를 제외한 1바이트 왕복 200회를 측정했다. 목표는 입력 p50 10ms·p95 25ms, 100MB 출력 중 응답 p95 100ms, 출력 뒤 입력 회복 1초 이내다.

| 회차 | 입력 p50 / p95 (ms) | 25ms 초과 | 출력 중 응답 p95 (ms) | 입력 회복 (ms) | 판정 |
|---|---|---|---|---|---|
| `4600b50f` | 8.7 / 47.2 | 31회 | 87.4 | 145.3 | FAIL |
| `3bde590c` | 9.8 / 61 | 48회 | 72.1 | 81.8 | FAIL |
| `c59a5dc7` | 11.7 / 53.2 | 38회 | 80.1 | 99.9 | FAIL |
| `7acd544c` | 4 / 16.4 | 5회 | 31.2 | 104.3 | PASS |

앱을 완전히 종료하고 다시 연 뒤 에이전트 목록이 처음 보이기까지 걸린 시간을 회차마다 20회 측정했다. 목표는 p95 2,200ms 이내다.

| 회차 | 첫 표시 p50 / p95 (ms) | 2,200ms 초과 | 판정 |
|---|---|---|---|
| 1.1.1 `aadf7d9b-9b3f2f4f` | 2,112 / 3,625 | 9회 | FAIL |
| `980afb24` | 2,676 / 4,903 | 17회 | FAIL |
| `7dc11152` | 1,995 / 2,739 | 7회 | FAIL |
| `7922de23` | 1,599 / 2,922 | 4회 | FAIL |

- 1.1.1의 SC10 입력 p95도 57.2·23.5·8.4·50ms로 두 번은 통과하고 두 번은 실패했다. 1.2.0에서 100MB를 출력하는 동안 WSL CPU 대기 비율(PSI some avg10) 최고치는 각각 32.92·13.48·7.03·3.99%였다. 측정 시점과 부하가 달라 버전 변경의 영향만 따로 판정하기 어렵다.
- WSL 추가 진단에서 첫 1.2.0 측정은 에코 구간에서 표본 없이 FAIL. 같은 개발 게이트웨이·Chromium과 각 버전의 CI 데몬으로 200회씩 마친 네 쌍의 입력 p95는 1.1.1→1.2.0 순으로 18.1→32.4, 17→35.7, 1.3→1.2, 3.8→4.6ms였다. Windows 브리지와 Tauri를 거치지 않아 SC10을 대신할 수 없다.

### [Devbox v1.1.1 정식 공개](https://github.com/jihoon22-lee/devbox/releases/tag/v1.1.1) · 2027-01-01

- 2027-01-01 00:48 KST에 main `aadf7d9b`의 주석 태그 `v1.1.1`을 정식으로 공개했다. [태그 빌드 52991317116](https://github.com/jihoon22-lee/devbox/actions/runs/52991317116)는 첫 시도에 15분 56초가 걸렸다. 공개 본문은 태그 메시지와 같다. 두 경로에서 로그인 없이 받은 `devbox-1.1.1-setup.exe`의 SHA-256(`98d41066…`)은 빌드 기록과 일치했다. 내장 앱과 데몬도 확인했다.
- [릴리스 PR #803](https://github.com/jihoon22-lee/devbox/pull/803) 병합 후 같은 커밋의 [Windows 설치본 52974635727](https://github.com/jihoon22-lee/devbox/actions/runs/52974635727)으로 새 설치 `aadf7d9b-da46004f` 9건, 업데이트 `aadf7d9b-ddebca34` 4건이 PASS다. 별도 성능 시험 결과는 아래에 남긴다. 수용을 마칠 때마다 시험 자원을 정리했고 운영 지문이 유지됐다.
- **복구 주의** · 1.1.1이 대기 중인 지시를 찾는 색인을 추가하면 1.1.0은 이 DB를 열 수 없다. [복구 안내](rollback.md)에 따라 이전 사본과 그 뒤의 완료 이력을 함께 확인한다. 사본으로 돌아가면 이미 끝난 예약이 다시 실행될 수 있다.

### 이 PC의 운영 업데이트

- 01:24:45에 앱의 설정 → 정보에서 1.1.0 → 1.1.1 설치 요청을 한 번 접수했다. 01:27:28에 새 앱과 데몬이 모두 1.1.1로 실행되고 연결된 것을 확인했다. 두 실행 파일의 SHA-256은 공개본과 일치했다. WSL과 Windows 사이의 통신이 끊겨 상태 확인만 다시 했다. 두 시각 사이에는 확인이 지연된 시간도 포함된다.
- 운영 업데이트 전에 설정·노트·DB와 기존 자동 백업을 홈 폴더에 따로 보관하고 사본의 무결성을 확인했다. 변환 직전의 자동 DB 사본과 새 색인을 확인했다. 프로젝트·대화·지시의 저장 기록, 설정, 노트, tmux 서버와 셸은 유지됐다. 시작 문제와 새 오류 기록은 없었다.
- **예약 확인은 일부만 마쳤다.** 설치 전부터 접근할 수 없는 프로젝트 한 곳을 제외하고 개인 예약과 나머지 프로젝트의 예약 수가 일치했다. 이 PC에는 실행·예약 이력이 없어 기존 행의 변환은 합성 자료로 확인했다. 앱이 다시 시작된 뒤에는 복원된 탭을 조작하지 않았다. 정보 탭 재확인과 트레이로 숨기기는 NOT_RUN이다.

### 안정화 결과

- [#790](https://github.com/jihoon22-lee/devbox/pull/790)부터 [#803](https://github.com/jihoon22-lee/devbox/pull/803)까지 최종 필수 검사 56건이 같은 SHA에서 재실행 없이 통과했다. 필수 CI는 최장 14분 19초가 걸렸다. CLI 시험을 두 그룹으로 나눈 뒤에는 그룹당 컴파일을 포함해 최장 9분 6초가 걸렸다. PR을 열었을 때의 커밋에서 CI가 바로 통과한 경우는 10/14건, 최초 로컬 전체 검사에서 바로 통과한 경우는 5/14건이다.
- 변경별 후보에서 초안·문서 복구·중복 접수 보호 조건 27개를 확인했다. 합성 시험에서 중복과 유실은 없었다. 저장소를 동기화하기 전에 전송 안내가 남은 경우가 100회 중 한 번 있었다. 두 창이 처음 잠금을 얻은 뒤 모두 정리됐다. 종료 알림을 1,000건씩 두 번 누락시켜도 모두 복구했고, 진단 수집은 1만 건 순환 시험을 통과했다.
- 긴 대화 복귀와 노트, 검색의 [측정 조건과 한계](https://github.com/jihoon22-lee/devbox/pull/803)는 후보별로 구분한다. WSL Chromium 단독 비교에서 1MiB 대화 복귀 p95는 1,615.3ms에서 99.3ms로 줄었다. 새 글을 포함한 응답은 1,170,009바이트에서 348바이트로 줄었다. 빠른 열기 상위 5개 적중은 기존 자료 195/200건, 확장 자료 1,497/2,000건이었다.

### 남은 한계와 미실행 항목

- Windows 재기동 `aadf7d9b-9b3f2f4f`의 첫 데이터 표시는 20회 모두 완료했지만 p50 2,112ms·p95 3,625ms로 FAIL이다. 9회가 2,200ms를 넘었다. WSL 브리지 준비 p95는 1,022ms로 목표 1,700ms 이내다.
- Windows 터미널 입력 왕복은 별도 시험 `aadf7d9b-335fd75b`에서 p95 57.2ms로 FAIL이다. 두 버전의 Windows 수용 설치본을 순서를 바꿔 가며 세 번씩 측정했을 때는 1.1.0과 1.1.1 모두 한 번씩 25ms를 넘었다. 각 600회 입력에서 세 묶음의 p95 중앙값은 15.2ms와 23.5ms다. 부하 차이 때문에 판을 바꾼 영향만 따로 판정하기 어렵다.
- WSL Chromium의 단독 측정에서 7종 탭 중 5종이 p95 100ms를 충족했다. 셸 150.8ms, 에이전트 터미널 197.1ms는 초과했다. 네 대화를 출력하며 입력할 때도 부하가 높으면 영문·한글 모의 입력이 50ms를 넘었다.
- 2MiB 노트는 90회 모두 원문과 마지막 절을 확인했다. 다시 읽기 p95는 116.1ms였다. 처음 읽기 약 2.8초와 반복 전환 후 메모리 증가 10.8%는 목표 2초와 10%를 초과했다. 렌더러 최대 PSS는 약 601MB였다. 같은 노트로 돌아올 때 로컬 그림이 바뀌었는지 확인하는 동안 이전 그림이 잠시 보일 수 있다.
- 데몬은 프로젝트 16개와 대화 4개의 합성 운용 8시간 동안 960회를 마쳤다. 별도 브라우저 장기 시험은 WSL 메모리 압박으로 중단했다. 실제 Windows 한글 입력기와 내레이터, 시스템 고대비와 배율 변경, 알림과 전역 단축키 시간, WSL 종료 후 기동, 외부 모델 호출은 NOT_RUN이다.
- 로컬 전체 검사 10분 목표는 달성하지 못했다. 릴리스 PR의 최초 전체 검사는 FAIL이었다. 실패하거나 시작하지 못한 항목은 따로 검사해 통과했다. tmux의 첫 명령 표시 실패 원인은 확정하지 못했다. 상세 결과와 제외 항목은 [#803](https://github.com/jihoon22-lee/devbox/pull/803)에 남겼다.
- [#760](https://github.com/jihoon22-lee/devbox/issues/760)의 파일을 남기는 작업 종료와 변경 상태를 확인할 수 없을 때 삭제를 거절하는 동작은 [#793](https://github.com/jihoon22-lee/devbox/pull/793)에서 수정했다. 실행 이력과 로그 사용량을 확인할 수 있다. 자동 삭제는 하지 않으며 보존 정책은 [#784](https://github.com/jihoon22-lee/devbox/issues/784)에서 추적한다.

### 이전 공개 기록

- [v1.1.0 정식 공개](https://github.com/jihoon22-lee/devbox/releases/tag/v1.1.0) · 2026-12-27 · [당시의 수용·운영 기록과 미실행 항목](https://github.com/jihoon22-lee/devbox/blob/aadf7d9ba70770cf9e9ad3c365d8fd5f8afb80a4/docs/PROGRESS.md#1-현재-위치) · [이전 원장과 계획](history.md)
- [v1.0.5 정식 공개](https://github.com/jihoon22-lee/devbox/releases/tag/v1.0.5) · 2026-12-21 · [수용과 운영 배포 기록](https://github.com/jihoon22-lee/devbox/blob/96ade0880b611f515b72c5291c966069a778ac53/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md#1-현재-위치)

## 2. 열린 결정

사용자만 정할 수 있는 것이다. 답이 오면 여기서 지우고 §3·§4에 반영한다. 승인 원문과 닫힌 결정은 이전 전문 §2([docs/history.md](history.md))에 있다.

- **① WSL→Windows interop(W1):** 2026-11-06까지(마지막 확인 17:36 KST) `cmd.exe /c ver`가 `UtilAcceptVsock:273: accept4 failed 110`으로 실패했다(VM 전체, 2026-10-21 S2 설치 수용 때와 같은 증상). 멈춘 WSL `Relay` 프로세스가 VMBus relid를 다 쓴 탓이었고, 2026-11-07 사용자가 그 프로세스를 sudo로 끝내 WSL 재시작 없이 돌아왔다(`devbox-verification/s8/interop-diagnosis-2026-11-07-recovery.md`). 메모리 조각화로 다시 끊길 수 있어 Windows 배치마다 VMBus 채널 수와 멈춘 `Relay`를 확인한다. 사용자 지시(2026-11-02): WSL 재시작을 요청하지 않는다(Q0 철회). `70b1b4f6`에서 한 Windows 확인은 §3 1·I1에 있다. W1 (다)(빌드 서버) 자료가 나오면 Fix C의 "사용자 확인 뒤 남은 프로세스 끝내기"를 사용자가 정한다(Ruling 47).
- **③ S7-14 Q6** · [PR17의 실제 호출](https://github.com/jihoon22-lee/devbox/pull/786)에서 OpenCode는 기본 모델의 API 키가 만료돼 터미널 전환 뒤 답변과 이후 첫 지시 한 번이 실패했다. Pi도 평소 모델의 키가 만료됐고 다른 모델을 골라 답을 받았다. 두 도구 모두 자동 종료 뒤 같은 대화를 다시 열었다. 에이전트 작업에는 [셸의 API 키 변수](../README.md#에이전트-도구)를 넘기지 않는다. 계정과 기본 모델은 사용자가 정한다.
- **S5 수용 3·6(2026-10-21, S5-9 수용에만 걸림):** 외부 서비스의 웹훅 수신(LAN 노출·포트 전달·방화벽)과 빠진 도구의 실제 설치(`sudo apt`·`npm -g`·`winget`). 기본안만 확인하고 실제 실행은 사용자 승인 뒤에만 한다(07b).
- **규모 관찰(SC8)** · 제품 코드 20만 줄 관찰 기준을 넘었다. 같은 집계기로 1.1.1 `aadf7d9ba`는 358,489줄, 1.2.0 `821fbb33c`는 416,372줄(Rust 266,281·TypeScript 150,091)이다. 증가분 57,883줄 중 에이전트 처리·화면과 외부 연결의 비중이 크다. 600줄 초과 제품 파일은 0개다(`s20z-growth.json`). 초안 충돌 처리와 전송 직전 확인에서 반복하는 조건을 단순화할 수 있다. 창 간 복구와 종료 경합 시험은 유지한다.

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

열린 후속은 GitHub 이슈로 관리한다(사용자 결정 2026-11-25, [ADR 0018](adr/0018-v1-release-gate-and-scope.md) 결정 5). 여기에는 [차단] 항목과 이슈 링크만 둔다. v1.1.1의 [남은 한계와 미실행 항목](#남은-한계와-미실행-항목)은 §1에 있다. 2026-11-25에 옮기기 전의 전문은 `a09a9966`의 이 파일 §4에 있고, 그 전의 출처·근거·검토 판정은 [docs/history.md](history.md)가 가리킨다.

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
- 1.2.0은 `devbox-verification/v120/`에 과제별 로그와 자원 집계(`s20-compiler-total.json`·`s20-resource-audit-thru-branch.json`), 요구별 근거(`evidence-paths.json`·`v120-evidence.json`), PR 검사(`s20-pr-*`), WSL 실기(`s20z-wsl-proof.json`·`s20-echo-verify.json`), 수용 입력과 결과(`s20-harness-archive/`·`s20-821fbb33-*.json`·`s20-native-history.json`)를 둔다. 실제 설치본과 정리 근거는 `devbox-verification/s7/`에 보관한다.
- 1.1.1의 과제·시험·성능과 병합 근거는 `devbox-verification/stability-110/`에 있다. 그 아래 `15/`에 공개·운영 확인 결과, `16/`에 공개 기록 검토 결과를 보관한다. 수용 입력과 공개·운영 검증 도구는 `devbox-verification/v111/`에 둔다.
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
| 2026-12-29 | Codex · 하위 에이전트 구현·독립 검토 | 누적 이력 조회와 저장 용량 확인 | `fix/history-query-cost` · `c59b8a33a` 브랜치 전체 독립 검토에서 발견한 CPU 측정과 용량 집계의 중첩을 해소했다. 취소 중 다음 창의 조회와 재측정, DB 변환 실패 후 재시작·복구를 확인했다. 파일 DB에서 완료 10만 건 복구 후보 조회 p95 0.73ms, 지시 1만 건 대기 집계 0.043ms. 전체 검사 PASS(`c59b8a33a`, 100분 43초, 로컬 10분 초과). Rust 6,809건·Vitest 10,230건·브라우저 297건 통과, Rust 85건·브라우저 17건 제외. Windows 52402105199 `c59b8a33-99425381` A1·A2·runView·A6·A7·M4와 정리 9건 통과, 운영본 지문 일치·잔여물 0건. #797 자동 리뷰 NOT_RUN(꺼짐), PR 독립 검토 1회에서 수정 지적·이월 0건. 첫 필수 CI 모두 통과. 보존 정책은 #784에서 추적한다. 백업 뒤에 끝난 예약은 과거 사본 복원 시 재실행될 수 있다. Windows 설치본의 용량 패널 수동 확인은 미실행이다. 검토 기록 반영 후 최종 필수 CI 대기. |
| 2026-12-29 | Codex · 하위 에이전트 구현·독립 검토 | 파일 검색과 입력 대기 판정 | `fix/search-and-waiting` · `a26bbf205` 브랜치 전체 독립 검토의 지적 3건을 해소했다. 상위 5개 적중은 195/200·1,497/2,000건, 입력 대기 360건은 오탐과 누락이 없었다. 통합 후보의 10만 경로 재검색 p95는 49.8·59.3ms였다. 두 창에 저장 이벤트를 다르게 전달한 600회 모두 지시 중복·유실이 없었다. 잠금을 얻기 전 1회 일시적 불일치도 기록했다. 4차 연속 시험은 848회 뒤 내부 오류로 중단했다. Windows 첫 시도는 기동 확인과 종료가 실패해 소유 도우미로 회수했다. 로컬 전체 검사 FAIL(`39dcf8e6c`, 82분 4초, 10분 초과). Rust 6,870건·Vitest 10,257건·브라우저 298건 통과, Rust 85건·브라우저 17건 제외. CLI 게이트웨이 시험의 unwrap 5곳만 수정한 뒤 해당 시험, 서식과 워크스페이스 clippy, Biome CI 통과. Windows 52436065734 `ec2dc869-168f4aa0` A1·A2·A6·A7·M4와 정리 9건 통과, 운영본 지문 일치·잔여물 0건. #798 자동 리뷰 꺼짐, PR 독립 검토 1회 지적 3건을 수정하고 이월 없음. Codex·Claude·OpenCode 전송 보류 등 92+22건 통과(3건 제외). 첫 CI에서 설정 목록 재조회 수 시험 실패 후 재연결과 주기 조회를 분리해 관련 111건 통과. 두 번째 CI에서 응답 유실 뒤 답변 표시 실패. 요청 초점 직후 Tab 이동을 고쳐 관련 368건·브라우저 8건 통과. 통합본의 다른 창 즉시 조회 시험 FAIL. 후속 600회 중 4회 일시적 차이, 잠금 뒤 모두 일치. 52461422823 `a26bbf20-500b2634` 설치·정리 통과. 첫 검색 p95 190.7·247.7ms로 목표 초과. 실제 Windows 한글 입력기·내레이터 NOT_RUN. #798 최종 필수 CI 대기. |
| 2026-12-29 | Codex · 하위 에이전트 구현·독립 검토 | 터미널 연결과 탭 전환 | `fix/terminal-tab-latency` · `beb599475` DB 행만 남은 터미널 재생성과 입력 이양 때 붙여넣기가 잘리는 문제를 브랜치 전체 독립 검토에서 찾아 고쳤다. 두 창의 안내·조합 각 100회와 tmux 3.2a·3.6의 128KiB 이양을 확인했다. 디버그 데몬 즉시 이양 7/45→45/45건 정확. 관련 Rust 154건(하위 실행 포함), Vitest 616건, Chromium 13건과 Clippy·타입·Biome CI 통과. 로컬 전체 검사 FAIL(`2692e3c71`, 132분 39초, 10분 초과). Rust 6,887건·Vitest 10,371건·브라우저 298건 통과, Rust 85건·브라우저 17건 제외. Mermaid와 모의 tmux 시험을 수정한 뒤 Vitest 53건과 Rust 107건, 타입·서식·Clippy·Biome CI 통과. Windows 52513668988 `6b69e774-77ba3b3e` A1·A2·A6·A7·M4와 정리 9건 통과, 운영본 지문 일치·잔여물 0건. #799 자동 리뷰 NOT_RUN(꺼짐), 독립 코드·보안 검토 1회. 미확인 터미널 입력의 경고 누락과 이전 브리지의 지연 입력·응답 혼입 2건 수정, 이월 0건. 끊긴 창의 연결 재조회 추가. CI 2회 실패(고지문 지문, 노트 취소 호출), 각 원인 수정. 캡처 단축키 시험의 거짓 통과도 보강. 별도 검토와 최종 영향 범위 Vitest 761건·타입·Biome CI 통과. Windows SC10 FAIL(beb59947-80864adf, 입력 p95 51.2ms, 100MB 출력 중 ping p95 81.2ms, 입력 복귀 98.9ms). 설치본 52527806660 beb59947-911f192c 고지문 포함 6건·정리 9건 통과. 운영본 지문 일치·잔여물 0건. Windows SC10 FAIL(beb59947-80864adf, 입력 p95 51.2ms, 100MB 출력 중 ping p95 81.2ms, 입력 복귀 98.9ms). 이전 Windows SC10 세 건은 입력 지연 기준을 넘었다. 부하 중 일부 탭의 p95 100ms 초과. 2MiB 노트 90회 전환 뒤 위치 검증은 메모리 압박으로 중단. 실제 한글 IME 미실행. 최종 기록 반영 뒤 필수 CI 대기. |
| 2026-12-30 | Codex · 하위 에이전트 구현·독립 검토 | Windows 기동과 첫 화면 | `fix/launch-latency` · `7c59e0cda` PR 전 브랜치 전체 독립 검토 완료. 알림 이름·읽음과 구독 복원, 분리 창 편집기 준비 전 인계, 지연된 표·그림과 커서 문제를 수정하고 마지막 시험 변경까지 대조했다. Chromium 두 창의 편집기 미준비·정상 인계 6건을 확인했다. Windows 7/8묶음 통과. firstView FAIL(`7c59e0cd-741551bf`). SC10 입력 p95 8.1ms, 유휴 CPU 0.125%, 모든 묶음 정리 완료. 로컬 전체 검사 FAIL(`1f67704d6`, 89분 41초, 10분 초과, Vitest 14건 실패). Rust 6,939건, Vitest 10,785건, 브라우저 298건 통과. Rust 85건과 브라우저 17건 제외. 실패와 관련된 시험만 고쳤다. 14개 파일의 187건, 변경 범위 타입 검사와 전체 Biome CI 통과. Windows 52664143515 `7c59e0cd-4a097c72` A1·A2·A8·A6·A7·M4와 정리 9건 통과. 운영본 지문 일치, 잔여물 0건. 자동 리뷰 NOT_RUN(꺼짐, 개설 후 10분 내 요약 없음). PR #800 독립 검토 1회에서 수정 지적과 이월 모두 0건. 셸·에이전트 터미널 전환 100ms 초과. Windows 실제 한글 입력기·내레이터·시스템 배율별 수동 확인 미실행. #800에서 검토 뒤 기록만 바꿔 마지막 필수 CI 확인. |
| 2026-12-31 | Codex · 하위 에이전트 구현·독립 검토 | 노트 전환 후 검색 결과와 선택 유지 | `fix/note-view-continuity` · `237df67a8` PR 전 전체 브랜치 독립 검토 완료. `15f4f9c16` 검색·선택 571건, 실제 네 경로와 2MiB 읽기·위치 각 90/90회, 전체 검사 PASS(87분 2초, 목표 초과), Windows 두 묶음 통과. 최초 CI의 저장·실행 취소 시험 실패 뒤 `8ad3e5893`에서 응답 지연을 재현·수정하고 406건과 브라우저 4건 확인. `237df67a8`에서 복구본·비교 보완 뒤 관련 558건, 브라우저 5건, 타입·Biome CI와 필수 CI(34분 56초) 통과. 설치 전 WSL 통신 확인 한 번 실패 후 연결 확인. 새 Windows 52842820415 `237df67a-2d5ff0b8`과 `237df67a-6865a3de`의 초안·분리 노트와 읽기, 정리 각 9건 통과. 잔여물 0건, 운영본 지문 일치. #801 자동 리뷰 꺼짐(NOT_RUN). 개설 뒤 독립 검토 1회에서 지적 2건을 모두 반영하고 이월 0건. 전환 후 메모리 증가 16.1%와 32KiB 첫 읽기 109.1ms는 목표 미달. 별도 브라우저 8시간 시험은 WSL 메모리 압력으로 369/480회 중단. 이전 Windows 첫 표시와 셸·에이전트 전환은 목표 초과. Windows 실제 한글 입력기·내레이터·시스템 배율 수동 확인 미실행. #801 최종 문서 반영 후 필수 CI 확인. |
| 2026-12-31 | Codex · 하위 에이전트 구현·독립 검토 | 노트 복귀 시 그림 변경 확인 | `fix/note-image-revalidation` · `a2c0cfb43` PR 전 전체 브랜치 독립 검토 완료. 최초 전체 검사 중단, 나머지 5단계 중 Rust 9건 실패와 화면 4개 파일 미시작. 감시 등록 복구 뒤 같은 바이너리 9건 통과. 편집기 준비 지연을 재현·수정하고 영향 126건과 타입·Biome CI 확인. 브라우저 298건 통과, 17건 제외. Windows 52888168540 노트 6건 통과, 재기동 firstView 실패. 두 번 모두 정리 9건 통과, 잔여물 0건, 운영본 지문 일치. #802 첫 필수 CI 통과. 자동 리뷰 꺼짐(NOT_RUN). 개설 후 독립 코드·보안 검토 1회, 지적·이월 0건. 2MiB 첫 읽기 2.80초, 재조회 116ms, 원문·위치 각 90/90회 일치. 첫 읽기와 전환 직후 메모리 증가 10.8%는 목표 미달. 추가 브라우저 장기 시험은 WSL 메모리 압력으로 8/480회, 별도 진단 80/480회 중단. Windows 첫 표시 p95 31.18초로 초과. 실제 한글 입력기·내레이터·시스템 배율은 미실행. #802 최종 필수 CI와 병합 완료. |
| 2026-12-31 | Codex · 하위 에이전트 구현·독립 검토 | v1.1.1 공개 준비 | `release/1.1.1` · `16f7aa2f2` 과제 검토에서 복원할 배포판과 계정·데몬 중지 확인을 보완했다. PR 전 전체 브랜치를 독립 검토하고 시험 수정 후에도 전체 변경을 검토했다. 릴리스 시험 8건·고지 49건, 안내 링크와 Biome CI 통과. 전체 검사 `b76bf8717` FAIL(202분 26초). Vitest 1건·작업자 4개와 Rust 10건 실패. 같은 제한 시간의 분리 검사 5개 파일 165건·Rust 10건 PASS. E2E 298건 통과, 17건 제외. `1092c2b67`에서 가상 시각을 앞당기기 전에 개인 예약 결과를 기다리도록 시험을 고쳤다. 실패 재현 뒤 시각 시험 3건과 해당 crate의 clippy 통과. 추가 검토 의견 1건을 반영해 새 PC를 처음 열기 전의 사본 보관과 이전 중 예약 중복 방지 절차를 명시했다. 과제 검토에 따라 연결 문서의 마지막 재실행 지시도 보류하도록 했다. 합성 DB 변환·복구 무결성 16건과 예약 중복 등록 거절 11건 확인. Windows 수용은 직전 코드 후보 결과 사용(NOT_RUN). 그 후보에서 노트는 통과, 재기동 첫 표시는 실패했다. 최종 브랜치 추가 지적·이월 0건. #803 최초 필수 CI 통과. 자동 리뷰 꺼짐(NOT_RUN), 개설 후 독립 코드·안전 검토 1회, 지적·이월 0건. 검토 기록을 포함한 최종 필수 CI를 확인하고 main 병합본으로 Windows 설치와 업데이트를 검증한다. 정식 공개와 운영 업데이트는 미실행이다. |
| 2027-01-01 | Codex · 하위 에이전트 구현·독립 검토 | v1.1.1 공개와 운영 업데이트 | `docs/record-v1.1.1` · `aadf7d9ba` 공개와 한 대의 앱·데몬 업데이트를 확인했다. 새 설치와 업데이트 스모크 PASS, 재기동과 터미널 성능 일부 FAIL, 운영 예약 일부 미확인. 과제별 검토에서 시험 출처와 실패 원인 표기를 고쳤다. PR 전 브랜치 전체 독립 검토에서 문서 4개를 대조했다. 추가 지적과 이월은 없었다. [#804](https://github.com/jihoon22-lee/devbox/pull/804) 개설 뒤 자동 리뷰 NOT_RUN(꺼짐). `9ce137cbf`의 독립 코드·보안 검토 1회에서 지적·차단·이월 각 0건. 필수 검사 4건과 Biome CI 통과. Windows 수용은 NOT_RUN(문서 전용)이다. |
| 2027-01-02 | Codex · 하위 에이전트 구현·독립 검토 | v1.2.0 개발 | `release/1.2.0` · 29개 요구 구현·전체 독립 검토 뒤 `f5ebc15da`에서 Windows 8회차 중 7회차 PASS. 첫 표시 1차 FAIL과 2차 PASS 모두 §1에 있다. 다음은 단일 PR, 필수 CI·리뷰와 병합 후 main 실기다. 공개와 운영 업데이트는 별도 승인이다. |
| 2027-01-02 | Codex · 하위 에이전트 구현·독립 검토 | v1.2.0 PR 검토와 제품 수용 | `release/1.2.0` · #805 최초 CI 실패 9건 수정. 자동 리뷰 NOT_RUN(꺼짐), 독립 검토 1회 지적 3건 수정·이월 0건. `821fbb33c` 필수 CI 4개와 WSL 18건 PASS. Windows 13회 중 PASS 6회·FAIL 6회·NOT_RUN 1회, 정리 118건 PASS. 문서 반영 뒤 필수 CI와 main 병합본의 새 설치·업데이트 확인 예정. |
