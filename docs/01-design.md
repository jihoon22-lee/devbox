# Devbox v1 설계 (설계 원장)

- 상태: v3 확정 · 교차 검증 반영 · 권장안 확정(2026-10-08, 00-roadmap §5) · 세 계획 통합·검수 반영(2026-10-08, [08 §8·§9](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/08-review-record.md)) · S0b–S7 머지, `v1.0.0-rc.1`·`v1.0.0-rc.2` prerelease 공개 · S8 완료 · 구현과 달라진 설명은 S7-11(2026-10-29)에서 정정 · 진행 상태의 원장은 [PROGRESS](PROGRESS.md)
- 작성: 2026-10-07 · 기준 원격 `main@72ff50c7`(v0.9.0 공개본). 작성 당시 이 PC의 로컬 main에는 그 위에 원격에 없는 커밋 2개(끝난 계획 정리·의존성 보안 업데이트)가 더 있었다
- 입력:
  - 본질 기준 전면 리뷰(2026-10-07). 결론은 이 문서 §0·§2·§3에 흡수했고, 원본 보고서(`~/projects/devbox-review-2026-10-07/`)는 2026-10-08에 지웠다.
  - 아래 §0의 사용자 결정
  - [교차 검증 기록](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/08-review-record.md)
  - 다른 세션의 v0.9.0 리뷰 교차 검증 두 건(CV·AR, 2026-10-07). 결론·결함·재현 입력값은 08 §8, 00-roadmap §4와 이 문서 §9.4(옛 00-roadmap §7)에 옮겼고, 원본 폴더는 통합 뒤 지웠다(08 §9)
- 이 문서는 1.1.0의 설계를 설명한다. [v1.1.0 계획과 기록](history.md#v110-계획과-기록)과 [v1 재구축 계획](history.md#v1-계획-문서)은 당시의 결정과 작업 순서를 담고 있다.
- 외부 검토 번호는 출처를 앞에 붙인다: `RV-`(본질 리뷰), `CV-`, `AR-`, `AU-`(10-03 감사: `docs/superpowers/plans/2026-10-03-product-readiness/08-traceability.md`(v0.9.0 공개본 커밋 `72ff50c7`에 있음: `git show 72ff50c7:<경로>`)의 S·W·AS·AX·K·C 번호에 `AU-`를 붙임), 교차 검증 소견 `UX-`·`FS-`·`SE-`·`PD-`·`PL-`.

## 0. 결정 요약

| ID | 결정 | 근거 |
|---|---|---|
| D1 | **본질:** Windows 11 + WSL에서 혼자 개발하는 사람이 여러 프로젝트를 AI 에이전트와 함께 열고·돌리고·지켜보고·기록하는 일을 한곳에서 잇는 개인 개발 허브. 개발에 필요한 도구를 한곳에 모으는 것도 목적에 포함한다. | 사용자 답 1 |
| D2 | 앱 개수는 기준이 아니다. 기준은 **높은 품질과 쉬운 사용성**이다. 이 설계는 Windows 앱 하나와 WSL 데몬 하나로 구성한다. | 답 1·4 |
| D3 | 사용 빈도: **A 에이전트 ≫ B 실행·관찰 = C 터미널 ≫ E 기록 > D 편집 = F API = G 변환 도구**. D·F·G는 빼지 않는다. | 우선순위 답 |
| D4 | 편집기는 파일 편집 + 언어별 하이라이트 + LSP 검사면 된다. 형태는 상관없다. | 답 2 |
| D5 | 개발 도구는 "정말 쓸 일이 없을 것"만 뺀다. | 답 3 |
| D6 | 설치·배포는 관리·배포가 쉬운 방식으로 한다. | 답 5 |
| D7 | 과도한 검증을 줄이고, 검증 비용을 실제 품질 기여에 맞춘다. | 답 6 |
| D8 | v0.9.0(및 이전) 데이터는 가져오지 않는다. | 답 7 |
| D9 | **WSL 중심:** 실제 작업은 WSL 안의 Linux 데몬이 하고, Windows에는 얇은 Tauri 앱이 화면·트레이·단축키·알림·활동 기록을 맡는다. 프로젝트는 `/home/<user>/projects` 아래에 있다. Windows 앱 개발도 "WSL에서 개발, Windows에서 테스트"로 한다. | 답 + 승인 |
| D10 | 기술 스택은 Tauri v2·React 19·TypeScript·Rust·pnpm 9을 유지한다. | 가정, 이의 없음 |
| D11 | 같은 저장소의 `main`에서 빈 구조로 다시 짓는다. 기존 코드는 `v0.9.0` 태그로 보존하고 참고용 worktree로만 연다. | 권장안 |
| D12 | 버전은 모든 하위 프로젝트가 끝난 뒤 한 번만 올린다(v1.0.0). 중간 공개 릴리스는 없다. 그 사이에는 로컬 빌드로 직접 써 본다. | 기존 사용자 규칙 |
| D13 | 보안은 개인용 범위(ADR 0016)를 유지한다. 비밀 값은 DPAPI 봉인 키로 보호한다. | 기존 사용자 규칙, Q1 확정 |
| D14 | 제외 후보 X-1–X-10은 모두 v1에서 뺀다. | Q2 확정 |
| D15 | 앱 identifier는 `io.github.jihoon22lee.devbox`, 노트 vault 기본 위치는 `~/notes`다. | Q3·Q4 확정 |
| D16 | 계획은 subagent-driven-development로 실행한다(과제별 구현 + 검토 하위 에이전트). | 권장안 확정 |

1.0.0 뒤의 D3·D5 적용(F·G 동결, Windows 실행은 실험 기능)과 1.0.0 공개 기준은 [ADR 0018](adr/0018-v1-release-gate-and-scope.md)이 정한다(사용자 결정 2026-11-25).

### 0.1 점진 개선 의견과의 관계

다른 세션의 검토(CV·AR)는 "현 구조를 유지하고 결함과 흐름을 단계적으로 고치자"고 권고했다. 그 판단의 전제는 네 가지였다.
- 기존 데이터·설치·연동의 보존
- Windows·WSL의 대칭 지원
- 네 제품 경계
- 현재 검증 정책

이번 결정 D8·D9·D2·D7로 네 전제가 모두 바뀌었다. 바뀐 조건에서는 다음 계층이 필요 없다.
- 설치 세대·활성화
- 제품 간 연결·전달
- Windows 측 프로세스·파일 처리
- WSL helper 중계

측정(2026-10-08, 08 §8.2)으로는 이 계층의 전용 코드와 각 엔진의 Windows·WSL 이중 경로 파일이 전체 약 49.7만 줄의 약 25%(파일 단위 하한)이고, `.github`·`scripts`가 5.6만 줄이다. 더 큰 이유는 본질의 중심인 에이전트 기능(앱을 닫아도 유지되는 세션, hook 상태 감지, 알림, 재개)이 현 구조에 없고, 두 검토가 확정한 결함 약 20건 중 에이전트·터미널 결함은 0건이라는 점이다. 결함을 고쳐도 사용 빈도 1위 영역은 나아지지 않는다. 그래서 재구축을 택한다. 다만 그 의견에서 다음은 받아들인다.

1. **구조 확인 실험:** S0a에서 새 구조의 핵심 가정을 측정한다. 브리지·PTY 지연과 hook 획득을 측정하고, 에이전트 반영·터미널 전체 경로는 S1 SC3·SC10 절대 기준으로 판정한다. v0.9.0 시작 시간 비교는 02 Task 7에 따라 생략한다. 구조 변경이 필요한 실패는 대체 경로를 검토한다.
2. **확정 결함은 회귀 조건으로:** 두 검토가 확정한 결함 전부(CV-F01–F09, AR-F01·F02·F04·F06–F10·F12·F13·F15·F16·D01, 재시작 backoff 정책 AR-F14)를 새 구조의 회귀 조건으로 넣는다(§9.1). 결함별 시험 위치와 입력값은 §9.4 추적표에 있다.
3. **근본 원인은 설계 규칙으로:** 결함들의 공통 원인(본 것과 실행하는 것의 분리, 성공한 변경 뒤 조회 실패, 관찰 신호와 데이터 변경의 혼동, 화면 수명과 작업 수명의 혼동, 전환 때 초안 버림)을 §8.6 정합성 규칙으로 둔다.
4. **기존 보호를 다시 만들지 않기:** 검증된 로직은 테스트와 함께 그대로 옮긴다(§9.3 이식 표).
5. **v0.9.0 사용 중 회피:** 재구축 기간 동안 v0.9.0에서 피할 동작 목록을 [00-roadmap §4](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/00-roadmap.md)에 둔다.

## 1. 목표와 성공 기준

**목표.** 사용자가 하루를 시작할 때 devbox 하나를 열면 다음이 끊김 없이 이어진다.

1. 진행 중인 에이전트 작업의 상태(입력 대기·실패·검토 대기)를 보고 바로 대응한다.
2. 프로젝트의 개발 서버·작업을 띄우고 로그·포트·오류를 지켜본다.
3. 터미널에서 일한다.
4. 필요할 때 파일을 고치고, API를 시험하고, 변환 도구를 쓰고, 기록을 남긴다.

**성공 기준.** 최종 측정은 S6에서 한다. 각 하위 프로젝트의 완료 조건에도 해당 항목을 넣는다.

| ID | 기준 | 측정 방법 |
|---|---|---|
| SC1 | 첫 설치: WSL(systemd 켜진 배포판)이 있는 계정에서 devbox 흔적을 지운 뒤, setup 실행 → 첫 화면까지 사용자가 할 일은 배포판 확인 1번 이하 | 수동 1회 |
| SC2 | 트레이 상주 중 전역 단축키 → 명령 팔레트 표시 300ms 이내. 콜드 스타트 → 첫 화면 데이터 표시 3초 이내(WSL 실행 중), 10초 이내(WSL 정지 상태) | 앱 계측 로그 |
| SC3 | 새 에이전트 작업: 제목 입력 + 도구 선택 + 시작 1번으로 worktree 준비·세션 생성·도구 실행까지. 입력 대기·턴 종료가 2초 안에 에이전트 목록과 Windows 알림에 반영 | L3 + 에이전트 실제 hook·Windows 설치본 스모크(§11, 04b Task 24) |
| SC4 | 앱 창 닫기·데몬 재시작·앱 업데이트 뒤에도 에이전트·터미널 세션과 서비스가 유지 (WSL 종료·PC 재부팅은 제외. 재부팅 뒤에는 에이전트 "재개"로 이어감) | L2 + 에이전트 실제 user systemd·Windows 설치본 스모크(§11, 04b Task 24) |
| SC5 | 사용자에게 보이는 오류는 모두 정해진 코드와 "원인 + 다음 행동" 문구로 끝난다. `internal`은 진단 ID와 함께만 나온다 | 생성 타입의 전수 검사(컴파일 오류) |
| SC6 | 개발 루프: 화면 코드 변경 → 실제 데몬에 연결된 브라우저 화면 반영 2초 이내. 데몬 코드 변경 → 재시작·재연결 15초 이내 | 개발 스크립트 |
| SC7 | 검증 비용: PR CI 15분 이내, 로컬 전체 테스트(L3 포함) 10분 이내, 릴리스 워크플로 40분 이내. `.github` + `scripts` 합계 2,000줄 이하(2026-10-26 사용자 추가 승인), 워크플로 3개 이하. flaky 테스트는 발견한 PR에서 고치거나 지운다(재시도 래퍼 금지) | CI 기록, 줄 수 |
| SC8 | 규모 예산(관찰용 트리거, 게이트 아님): 제품 코드(Rust + TS, 테스트 제외) S1 끝 6만, S3 끝 12만, S6 끝 20만 줄 이하. 초과하면 다음 S 전에 단순화를 검토 | 줄 수 통계 |
| SC9 | 데몬 유휴 자원: 실행 중인 작업이 없을 때 RSS 60MB 이하, CPU 0.5% 이하 | `systemctl --user status`, `/proc` |
| SC10 | 터미널 반응: 입력 1바이트 → 같은 바이트의 출력 수신(브리지·데몬·PTY·tmux 경유, 화면 그리기 제외) p50 10ms·p95 25ms 이하. 한 터미널이 100MB를 출력하는 동안 다른 창의 `system.ping` p95 100ms 이하, 출력이 끝난 뒤 그 터미널 입력이 1초 안에 반영 | S0a 측정(IR-6), S1 Task 24 계측 |

## 2. 기능 범위

표기:
- **유지:** 같은 사용자 가치를 새 구조로 다시 제공
- **단순화:** 가치는 유지하되 형태를 줄임
- **신규:** v0.9.0에 없던 기능
- **제외:** v1에서 빼는 것(Q2에서 모두 빼기로 확정)
- **폐기:** 새 구조에서 의미가 없어진 것

### 2.1 핵심 (A·B·C)

| 영역 | 기능 | 판정 | 비고 (v0.9.0 출처) |
|---|---|---|---|
| 프로젝트 | WSL 경로 프로젝트 등록·자동 탐색(`~/projects`, 에이전트 worktree 위치는 제외), clone으로 추가, worktree 목록, 즐겨찾기 | 유지 | `projects-engine`, `workspace-core`, ProjectWizard(clone만) |
| 프로젝트 | 시작 구성 `[launch]`: 서비스·터미널·worktree 없는 에이전트 작업·열 편집기를 한 번에 시작 | 단순화 | profiles/templates/Development Sessions를 하나로 |
| 프로젝트 | 프로젝트 설정 파일 `.devbox/devbox.toml`(선택, Git 공유). 다른 `.devbox/` 파일(v0.9.0의 `project.json` 등)은 무시 | 신규 | 두 PC 간 공유 수단 |
| 에이전트 | 도구 프로필·위치·지시문으로 작업을 만든다. 대화는 호스트에서, 터미널 작업은 tmux에서 도구를 띄운다. 위치는 독립 폴더(운영 환경에서는 `~/devbox-work/` 아래에 작업마다 새 폴더)·고른 폴더·프로젝트 폴더·작업 폴더(worktree, 기준 브랜치 선택)이고, 프로젝트 없이도 시작한다. 준비(`[agent] copy`·`setup`)는 작업 폴더와 프로젝트 폴더에서만 한다. 제목은 비우면 지시문의 첫 줄(알려진 토큰은 가림)로 짓고 나중에 고칠 수 있다 | 유지·강화 | `agent_hub` |
| 에이전트 | 대화로 하는 작업: 도구의 터미널 화면 대신 Devbox 화면에서 지시하고 답을 본다. 새 작업 창의 실행 방식이 [대화]·[터미널]을 가른다. 대화를 할 수 있는 도구는 [대화]가 처음 값이고, 프로필 명령에 적은 권한을 대화가 쓰지 못하면 [터미널]이다. 명령이 작업 폴더에서 도구를 실행할지 확인할 수 없으면 [터미널]만 고를 수 있다. 승인과 질문에 화면에서 답하고, 답변 중에는 다음 지시를 예약하고, 끝난 도구는 같은 대화로 다시 연다. 데몬이 다시 시작해도 도구와 답변은 이어진다. 지금 할 수 있는 도구는 기본 도구 여섯(Codex, Claude Code, Antigravity, OpenCode, Pi, omp)과 프로필에 `acp`를 적은 도구다 | 신규 | 1.1.0 |
| 에이전트 | 폴더 보기: 작업이나 셸의 실제 폴더에서 파일과 Git 변경을 읽기 전용으로 본다. 등록하지 않은 폴더의 저장소 명령은 실행하지 않는다(§9.2). 고치려면 프로젝트로 등록 | 신규 | 1.1.0 |
| 에이전트 | 목록: 긴급순(입력 대기 → 실패 → 검토 대기 → 실행 중 → 준비 중 → 닫힘). 행마다 hook 메시지 한 줄, 경과 시간, CPU·메모리, 토큰 합계, 변경 파일 수, 기준 대비 뒤처짐 | 강화 | `agent_resources`, `agent_usage` |
| 에이전트 | 격자 보기: 여러 에이전트 터미널을 읽기 전용으로 동시에(분리 창 가능) | 신규 | |
| 에이전트 | 상태 감지: 기본 도구 6종 가운데 5종(Claude Code·Codex·opencode·pi·Antigravity). omp는 터미널 작업의 상태를 듣지 않음. 연결은 작업 실행마다 주입하고 사용자 설정은 건드리지 않음. Claude Code hooks(`--settings`)·Codex `notify`(`-c`, 턴 완료 후보)와 rollout 기록·opencode 플러그인(`OPENCODE_CONFIG_CONTENT`에 이미 있는 값에 플러그인 폴더를 더한다. 그 안의 `index.ts`, 권한 요청·질문. `--help`에 `--standalone`이 있는 버전은 시작과 재개 줄에 그것을 붙여 작업마다 서버를 따로 띄움)·pi 확장(`-e`, 준비 알림·폴더 신뢰 질문)·Antigravity hook 폴더(작업 폴더 옆 `<작업 폴더>.agy-hooks`의 `.agents/hooks.json`을 `agy --add-dir`로 작업 공간에 더함, `SessionStart`·`PreInvocation`·`Stop`만 등록, 작업 폴더가 있는 작업에만 만들고 작업 폴더와 함께 지움(작업 표시 파일과 `.agents/hooks.json` 말고 다른 것이 들어 있으면 지우지 않고 남김), 폴더 신뢰 질문에는 답하지 않음. 작업 폴더가 없는 작업은 hook 없이 `agy`만 엶) → `devbox agent event` → 데몬. 승인·입력 대기 화면은 `hooks` 계열마다 늘 붙는 기본 패턴(`family_patterns.rs`)과 프로필의 `waitingPatterns`로 tmux 화면에서 알아봄. `DEVBOX_AGENT_ID`가 없으면 hook·플러그인·확장은 아무것도 하지 않음 | 신규 | 화면 긁기 대신 공식 hook(PL-5). 4종 연결은 S7-5·S7-7·S7-8, Antigravity는 1.0.0 뒤(#672) |
| 에이전트 | 터미널 작업의 세션 ID 기록과 재개(`claude --resume <id>`, `codex resume <id>`, `opencode -s <id>`, `pi --session-id <id>`, `agy --conversation <id>`). id를 모르면 pi·Antigravity·opencode는 지시문 없이 새 세션을 열고 나머지는 처음 지시문으로 새로 시작. Antigravity는 지시문을 인자로 넘기지 않음. 작업 폴더가 없는 작업에서는 화면에 남겨 사용자가 직접 입력하고(지시 기록에는 보내지 않음), 작업 폴더가 있는 작업에서는 빈 입력창이 보이면(대기 화면 없이 2초 넘게 그대로, 이번 시작의 hook(내용과 상관없이)이나 화면의 턴·이미 받은 지시가 보이기 전. 데몬이 시작할 때 기다리던 것(이 데몬 프로세스가 만든 작업 제외)은 처음 읽은 화면이 신뢰 질문·로그인 선택일 때만 계속 기다림) 처음 지시로 한 번 앞의 빈 줄과 끝의 공백·줄바꿈을 빼고(첫 줄 들여쓰기는 남기고, 끝이 `\`이면 빈칸 하나를 붙여) Enter 없이 붙여 넣고, 화면을 다시 읽어 입력창 첫 줄이 그 지시문 첫 줄의 앞부분(16글자 이상)이나 agy가 큰 붙여 넣기 대신 보이는 자리표시(`[Pasted text #<번호> +<줄 수> lines]`·`[Pasted text #<번호> <글자 수> chars]`, 붙여 넣은 글과 수가 같을 때) 하나로 시작할 때만 Enter를 누름(아니면 전달 확인 안 됨, 다시 보내지 않음, 작업은 붙여 넣기 전처럼 지시를 기다림. agy가 입력창에서 쉬고 있으면 다음 지시 대기가 되고, 알림은 마지막으로 읽은 입력창에 그 지시가 보였는지로 고름. 사용자가 입력창에 써 둔 글이 있는 동안은 보내지 않고 작업이 실행 중으로 보이는 것이 알려진 한계. 지시 기록에 기다림·보내는 중·전달됨·전달 확인 안 됨·보내지 않음, 재개는 보내지 않음, `!`·`/`로 시작하는 지시문과 제어 문자가 있는 지시문으로는 작업을 만들지 않음). 재개한 뒤 첫 hook의 대화 id가 작업의 것과 다르면 그 대화로 바꾸지 않고 실패(`session_mismatch`)로 표시하고, 그 밖에 같은 시작에서 다른 대화 id의 `SessionStart`가 오면 작업의 세션 id와 기록 파일을 그 대화로 바꾸고(실제 agy의 `/new`는 hook을 보내지 않고, 그 뒤 첫 지시의 `SessionStart`로 새 대화를 알림), 다른 대화 id의 다른 hook은 무시함. 지시문·이어서 지시 이력·토큰 합계·커밋 목록을 종료 시 DB에 고정 | 신규 | Claude transcript는 30일 뒤 삭제됨 |
| 에이전트 | 검토: 변경(파일별 '봤음', 줄 인용으로 지시) · 커밋 · 실행(테스트) 탭 → 병합(merge·squash·rebase) · PR(gh) · 폐기 · 이어서 지시 | 강화 | Source 검토 흐름 |
| 에이전트 | 기준 반영(rebase)과 뒤처짐 표시. 충돌 시 충돌 화면 또는 에이전트에게 해결 지시 | 신규 | |
| 에이전트 | 정리: 병합·폐기 뒤 tmux 세션·worktree·로컬 브랜치 정리(기본 켬, teardown 명령 실행), 연결 없는 worktree·병합된 브랜치 정리 목록 | 유지 | `CleanupPanel` |
| 에이전트 | 도구 프로필(`[[agents.profiles]]`의 `id`·`label`·`command`·`hooks`·`waitingPatterns`, 예: 명령 `claude --permission-mode plan`, [설정 파일 안내](config.md)), 지시문 템플릿(`.devbox/prompts/*.md` + 변수 치환), 작업별 포트(`DEVBOX_PORT`부터 10개) | 신규 | |
| 에이전트 | Windows 알림: 입력 대기·턴 종료·실패. 작업 표시줄 오버레이 배지·창 깜빡임, 같은 작업 알림은 교체 | 신규 | |
| 에이전트 | MCP 서버: 프로젝트·실행·로그·문제·노트 조회, 작업 실행·노트 추가(쓰기는 설정에서 켬) | 유지 | `apps/devbox-agent/src/mcp` |
| 에이전트 | 지난 대화를 읽고 검색한다. 비용·계정 한도 대시보드와 전체 작업의 동시 실행 상한은 두지 않는다. 전송 예약과 작업 위임 한도는 대화에 적용한다 | 변경 | FS-17 · 1.1.0 |
| 터미널 | tmux 기반 세션(앱을 닫아도 유지), 탭·분할(분할 칸 하나 = tmux 세션 하나), 프로젝트에 연결하거나 연결하지 않은 셸, 활성 칸의 실제 폴더에서 새 터미널, 프로필, 검색·링크·복사, 분리 창, 빠른 호출 전역 단축키 | 유지 | `terminal-engine` |
| 터미널 | 셸 연동 최소 범위(벨 표시). 현재 폴더는 터미널 출력(OSC 7)이 아니라 데몬이 확인한 값을 쓴다 | 단순화 | ShellIntegration |
| 터미널 | 기존 zellij 세션에 붙기 | 단순화 | 새 세션은 tmux로 |
| 실행 | 작업(일회성)·서비스(상시)·예약(cron, DST 고려). 의존 순서, 재시작 정책(systemd), 환경 변수·비밀 참조, 실행할 worktree 선택. 프로젝트에 두거나 프로젝트 없이 "개인"으로 둔다(실행 폴더를 직접 고르고, 예약은 확인한 내용 그대로일 때만 돈다) | 유지 | `runtime-engine` |
| 실행 | 서비스 준비 상태: `ports_hint` 포트가 수신 중이면 "준비됨"(관찰만). Windows 대상 서비스는 port마다 그 실행의 소유 Windows Job 안 프로세스가 연 loopback·wildcard listener가 있을 때만 준비됨이며, 무관 listener·조회 실패는 미준비다. port가 없는 Windows 서비스는 시작 시 준비됨(S6-4a). 서비스 의존 순서는 앞 서비스의 준비됨을 기다린다(기본 60초, 넘으면 실패). health 실패로 재시작하지 않는다 | 단순화 | v0.9.0 health probe·유예·health 재시작 폐기(AR-F02, IR-4) |
| 실행 | 작업 자동 감지(package.json·Makefile·justfile·Cargo·docker compose) | 유지 | tasks ImportDialog |
| 실행 | 로그: 실시간 tail, 검색·필터, 여러 소스 병합 보기. 소스는 devbox 실행·파일 tail·Docker/Podman 컨테이너 | 유지 | `logs-engine` |
| 실행 | Docker 컨테이너 목록·상태·시작/중지/재시작, 포트의 컨테이너 표시. Compose 작업 폴더가 등록한 프로젝트 폴더 안이면 그 프로젝트의 컨테이너로 보고, 실행 목록은 현재 프로젝트의 컨테이너만 펴고 나머지는 '다른 컨테이너 N개'로 접는다 | 유지 | `terminal-engine` docker_ps·docker_action |
| 실행 | 포트: 수신 포트 → 프로세스·실행·컨테이너 연결, 브라우저로 열기, 점유 프로세스 종료. 컨테이너가 연 포트는 그 컨테이너의 프로젝트를 따르고, 현재 프로젝트의 포트를 먼저 보인다 | 유지 | `ports-engine` |
| 실행 | 프로세스: 프로젝트 관련 우선 목록, 종료 | 유지 | |
| 실행 | 사용자 서비스: `~/.config/systemd/user`의 `systemctl --user` 서비스·타이머를 읽기 전용으로 보인다(상태·다음 실행·현재 프로젝트 먼저). 시작·중지 없음 | 신규 | 1.0.1, #675 |
| 실행 | 문제: 로그·빌드 출력·LSP 진단에서 file:line 추출 → 편집기로 | 유지 | `problems_host` |
| 실행 | WSL 상태 요약: 메모리·스왑·PSI·디스크 | 단순화 | wsl-resource-guard와 겹쳐 요약만 |
| 실행 | Windows에서 실행: `target = "windows"` 작업은 Windows 사본 폴더(`windows_dir`)로 동기화한 뒤 PowerShell로 실행 | 신규 | `cmd.exe`는 UNC 작업 폴더 불가, WSL `node_modules`는 Linux용(FS-14) |
| 실행 | 알림: 예약 실패, 승인이 없거나 내용이 바뀌어 건너뛴 예약, 서비스 재시작 한도 초과, 폴더가 없거나 바뀌어 시작하지 않은 개인 서비스 | 신규 | |

### 2.2 기록 (E)

| 기능 | 판정 | 비고 |
|---|---|---|
| 노트: vault 폴더(WSL, 기본 `~/notes`, Git 동기화 권장)의 Markdown 파일. 편집·원문·읽기, 블록과 표 편집, 즐겨찾기·최근·폴더·태그, 하위 페이지, 위키링크·백링크, 템플릿, 이미지 붙여넣기, Mermaid, 살균된 미리보기, 페이지 안의 데이터베이스(표·보드) | 유지·확장 | §8.4 |
| 자동 저장(1초 멈춤) + 복구 저널 + 외부 변경 비교 | 유지 | 문서 모델(§8.4) |
| 일일 기록 + "오늘 한 일" 요약 삽입(활동·커밋·닫힌 에이전트 작업·실행 결과) (1.0.0에는 활동 합계가 없다 — [#661](https://github.com/jihoon22-lee/devbox/issues/661)). 요약은 PC 이름 소제목 아래에 넣는다 | 단순화 | 두 PC 동시 기록 충돌 방지 |
| 빠른 캡처: 전역 단축키 → 작은 창 → inbox | 유지 | |
| 노트에서 에이전트 작업 만들기(선택한 내용을 초기 지시문으로) | 신규 | 선택이 없으면 노트 전체에서 앞 64 KiB까지 |
| 노트로 보내기, 관련 작업 연결 | 신규 | 로그와 대화의 글을 확인한 뒤 넣는다. 프로젝트·작업·실행 링크는 해당 화면만 연다 |
| 활동 기록: Windows 전면 창(앱·제목) 수집, 동의·일시중지, 개인정보 규칙(fail-closed), idle 세션화, 프로젝트 귀속, 일·주 보기, 내보내기 | 유지 | `activity-engine` |
| 통합 검색: 노트 + 프로젝트 코드 + 파일 이름, 저장된 검색, 제외 규칙. 진입점 둘(Ctrl+Shift+F 검색 탭, 편집기의 프로젝트 검색)이 같은 `search` crate를 쓴다 | 단순화 | `content-index-engine`, `search` |

### 2.3 편집 (D)

| 기능 | 판정 | 비고 |
|---|---|---|
| CodeMirror 6 편집기, 언어 하이라이트(`@codemirror/language-data`), 다크·라이트 테마, 파일 트리·탭·빠른 열기·찾기/바꾸기 | 유지·강화 | `packages/editor`, files |
| 파일 미리보기: Markdown·Mermaid·SVG(노트 렌더러 공유) | 유지 | `PreviewPane` |
| LSP: 진단·호버·정의 이동·서식·이름 바꾸기·자동완성. 데몬이 WSL에서 서버를 실행하고 메시지를 중계하며 진단을 엿봐 문제 패널로 보낸다 | 단순화 | editor-engine LSP 관리 30K줄 → 중계 + `@codemirror/lsp-client` |
| 언어 서버 설치: 감지 + 설치 명령을 터미널 세션에서 실행(sudo 비밀번호 입력 가능) | 단순화 | 관리형 설치기 폐기 |
| 저장: 원자적 쓰기, mode·EOL·BOM 보존, 외부 변경 감지, 초안 복구 | 유지 | |
| 외부 편집기로 열기(VS Code·Cursor `--remote wsl+<distro>`, Zed) | 신규 | |
| Git: 상태·hunk stage/discard·commit/amend·branch·stash·log·blame·fetch/pull/push·3-way 충돌 해결(외부 변경 감지)·worktree·PR·안전 정리. 에이전트 검토와 같은 diff·병합·충돌 컴포넌트를 쓴다 | 유지 | `repositories-engine` |
| Dependency Lens: 로컬 의존성 목록·중복 버전 + OSV 취약점 조회 | 단순화 | X-3 |

### 2.4 개발 도구 (F·G)

| 기능 | 판정 | 비고 |
|---|---|---|
| API 요청: HTTP·GraphQL·WebSocket·SSE·gRPC(reflection·proto)·MCP 클라이언트(stdio·HTTP, OAuth 2.1). 만드는 순서: HTTP·GraphQL·가져오기 → WS·SSE → gRPC·MCP·OAuth | 유지 | `http-client-engine`, `api-protocols` |
| 공통: 환경·변수·비밀 참조, 인증(Basic·Bearer·API key·OAuth2 client credentials·auth code + PKCE), 쿠키, TLS(클라이언트 인증서·CA·검증 끄기), multipart, 바이너리 응답, assertion·캡처(체이닝)·세션 변수·JSONPath, 컬렉션 실행기, 코드 생성, 응답 비교 | 유지 | AU-AS-01/02/07 수정본에서 이식 |
| 가져오기: cURL·Postman·Insomnia·Bruno·HAR·OpenAPI | 유지 | importers |
| 저장: 프로젝트 컬렉션은 `<프로젝트>/.devbox/api/`, 개인 컬렉션은 `~/.config/devbox/api/`(둘 다 파일, Git·dotfiles로 공유). 기록 본문은 파일, 색인은 DB | 단순화 | API Workspace 묶음 폐기(X-9) |
| API 응답을 노트에 붙이기 | 단순화 | 초안 보관함·전달 기록은 폐기 |
| 웹훅·모의 서버: 리스너(포트·LAN 허용), 실시간 수신 기록, 응답 규칙(경로·메서드·순서 응답), fixture 저장·재전송, chunked·100-continue·바이너리 | 유지 | `webhook-core` |
| 변환 도구 21종(JSON 4, 인코딩 7, 시간 1, 텍스트 3, 보안 3, 정규식 1, 차이 1, JWT 1) + 자동 감지·도구 제안 + 최근 사용 도구. 명령 팔레트에서 클립보드 값으로 실행, 편집기·로그·터미널 선택을 변환 도구로 보내기 | 유지 | `api-studio-tools.json`, transforms, `selection_send` |
| 개발 환경 점검: WSL·systemd·linger(권장)·WSL 유휴 종료 설정(`instanceIdleTimeout`·`vmIdleTimeout`)·tmux 버전·inotify 한도·잡아 둔 사용자 환경(PATH)·git·node·rust·docker·gh 버전과 gh 인증 상태·에이전트 CLI 6종(codex·claude·agy·opencode·pi·omp)의 경로·출처(대화형 셸·로그인 셸)·버전(devbox가 확인한 가장 낮은 버전보다 낮으면 경고)·claude·codex 인증 파일 존재·hook은 작업마다 연결함(전역 설정은 읽지 않음). 관련 도구 설치(Windows: winget, WSL: 터미널 세션에서 명령 실행). 도구마다 결과(정상·업데이트 필요·설치되어 있지 않음·확인하지 못함·문제 있음), 로그인 셸·대화형 셸의 경로와 Devbox가 쓰는 쪽, 버전, 로그인 상태를 한 칸에 보이고, 즐겨찾기와 도구 하나·전체의 다시 점검을 둔다. 설치는 확인한 뒤에만 시작한다 | 유지 | `installation-tools` |

### 2.5 공통

- 명령 팔레트, 빠른 열기, 전역 단축키(§8.5)
- 트레이, 알림 센터(제목 표시줄)
- 설정, **앱 진단**(데몬 상태·로그·`devbox doctor` 결과·다시 설정·지원 번들. 진단 화면은 하나)
- 업데이트 확인

### 2.6 제외

v1에서 빼는 것이다. 2026-10-08 Q2에서 모두 빼기로 확정했다. 다시 필요해지면 v1 뒤에 별도 계획으로 다룬다.

| ID | 대상 | 빼는 이유 |
|---|---|---|
| X-1 | Office·PDF 문서 내용 색인 | 개발 허브의 검색은 노트·코드·파일 이름으로 충분 |
| X-2 | 변환 파이프라인 저장 목록 | 자동 감지·최근 사용 도구로 충분 |
| X-3 | Dependency Lens의 deps.dev 메타데이터 보강 | OSV 취약점 조회로 핵심 가치 충족 |
| X-4 | 개발 환경 구성 내보내기·적용(winget configuration) | 점검의 "없는 도구 + 설치"로 충분 |
| X-5 | OpenAPI → 모의 응답 규칙 초안 생성 | OpenAPI → 요청 생성은 유지 |
| X-6 | 터미널 입력 브로드캐스트 | 사용 빈도 낮음 |
| X-7 | 활동 요약 전달 이력·재생성 관리 | "일일 기록에 요약 삽입" 하나로 |
| X-8 | Windows 경로 프로젝트의 1급 지원(Windows Git·ConPTY·Windows LSP) | 사용 패턴상 거의 없음. Windows 대상 작업(§2.1)으로 대체 |
| X-9 | API Workspace 묶음 | 프로젝트·개인 컬렉션 파일로 대체 |
| X-10 | 로그 북마크·저장된 보기 | 검색·필터로 충분 |

1.1.0은 이 PC와 WSL에서 쓴다. 원격 서버 관리, 휴대폰과 다른 기기에서의 접속, 노트 공동 편집과 클라우드 동기화, 데이터베이스 간 관계·집계와 달력 보기는 범위 밖이다.

### 2.7 폐기

- Suite 설치 세대·활성화·복구, 설치별 데이터 namespace, portable 배포
- 제품 간 연결·전달·수신 검토
- route 허용표, session·replay·provenance 검사
- 모든 이전 버전 데이터 가져오기
- Control Center 제품 화면, 브라우저 미리보기 전용 v0.7 화면
- 후보 승격·seal·fixture receipt 릴리스 절차
- 여러 WSL 배포판 동시 지원, 포트 관찰 타임라인

## 3. 시스템 구조

```
Windows 11                                        WSL2 (배포판 하나, systemd 켜짐)
┌─────────────────────────────┐                   ┌──────────────────────────────────────────┐
│ Devbox.exe (Tauri v2)       │                   │ devbox daemon   (devbox@<인스턴스>.service) │
│  ├ 창: 메인·분리 창·빠른 캡처 │                   │  ├ projects · git · agents · terminal     │
│  ├ 트레이·전역 단축키·알림    │ wsl.exe --exec    │  ├ runtime · logs · observe · lsp         │
│  ├ 활동 수집(전면 창)         │ devbox bridge     │  ├ notes · search · activity              │
│  ├ 외부 열기·업데이트         │◄──── stdio ──────►│  ├ api · webhooks · tools · secrets       │
│  └ 프레임 라우팅(crates/mux) │ (채널 헤더만 읽음) │  ├ devbox.db · index.db · 파일             │
└─────────────────────────────┘                   │  └ $XDG_RUNTIME_DIR/devbox-<인스턴스>.sock │
                                                  │                                          │
 개발 중: 브라우저 ◄─ WebSocket ─ devbox dev-gateway│ devbox exec (실행 래퍼, systemd-run 안)     │
                                                  │ devbox agent-host (대화의 도구, 데몬과 따로)│
          (127.0.0.1:1451, 토큰, 개발 전용)        │ tmux -L devbox-<인스턴스> (devbox-tmux@)    │
                                                  │ devbox mcp ◄─ Claude Code·Codex           │
                                                  │ devbox <CLI 명령>                         │
                                                  └──────────────────────────────────────────┘
```

| 구성 요소 | 책임 | 하지 않는 것 |
|---|---|---|
| `devbox daemon` | 모든 도메인 상태·데이터·프로세스, RPC·이벤트·스트림 | 화면 |
| `devbox bridge` | stdio ↔ unix socket 바이트 중계 | 메시지 해석 |
| `devbox exec` | 실행 래퍼: 자식 출력에 줄별 시각·스트림 표시, 로그 회전, 종료 코드를 파일과 데몬에 보고 | 상태 저장 |
| `devbox agent-host` | 대화 하나의 도구를 띄우고 그 입출력을 데몬이 저장할 때까지 들고 있음(§4.3) | 도구가 한 말의 해석, 저장, 로그 |
| `devbox mcp` | MCP stdio 서버, 데몬 RPC 호출 | 자체 상태 |
| `devbox <명령>` | CLI(`run`, `agent new`, `agent event`, `note add`, `project list`, `project add`, `doctor`, `setup`, `secrets export-key` 등) | |
| `devbox dev-gateway` | 개발·E2E 전용 WebSocket ↔ unix socket | 배포 환경에서 실행 |
| `Devbox.exe` | 창·트레이·단축키·알림·활동 수집·외부 열기·업데이트, 데몬 배치·기동, 프레임 라우팅 | 도메인 로직, 데이터 저장 |

**경계 규칙**
- 도메인 로직은 Rust 도메인 crate에만 둔다. Tauri에 의존하지 않는다.
- Windows 앱의 Rust 코드는 Windows 기능과 프레임 라우팅만 한다. 라우팅 로직은 플랫폼 독립 crate `crates/mux`에 두고 Linux에서 시험한다.
- 화면은 데몬이 준 데이터를 보여 주고 의도를 RPC로 보낸다. 같은 판단을 화면과 데몬에서 두 번 하지 않는다.

**인스턴스.** 환경 변수 `DEVBOX_INSTANCE`(기본 `prod`. 개발은 `dev`, 테스트는 `test-<난수>`)가 다음을 함께 정한다.
- 소켓 `devbox-<i>.sock`, 대화 호스트의 소켓 폴더 `devbox-<i>-agents/`
- tmux 서버 `-L devbox-<i>`
- systemd unit 인스턴스 `devbox@<i>`, `devbox-tmux@<i>`, 실행 unit 접두사 `devbox-<i>-run-`, 에이전트 도구의 scope 접두사 `devbox-<i>-agent-`
- 데이터 경로 `~/.local/share/devbox/<i>/`

인스턴스가 다르면 서로의 세션·실행을 보지 않는다. 이름은 `^[a-z][a-z0-9-]{0,31}$`를 따르되 공유 바이너리 디렉터리와 충돌하는 `bin`은 예약 이름으로 거부한다.

## 4. 데몬

### 4.1 기동과 수명

- **Windows 앱의 기동** — 배포판을 정한 뒤 첫 `wsl.exe`에서 systemd와 사용자 관리자를 확인한다. 자동 기동의 첫 확인은 3초, 이후 확인과 사용자가 직접 고른 배포판의 확인은 최대 15초 동안 기다린다. 자동 기동에서 일시적 연결 오류가 나면 이 확인만 다시 시도한다. 응답이 없으면 기존 자식 프로세스를 회수한 뒤에 다음 확인을 시작한다. 자동 재연결 중에는 사용자가 [다시 시도]를 누르거나 다른 배포판을 고를 수 있다. 앱은 `DEVBOX-PROBE/1` 한 줄을 받은 뒤 설치·정리 잠금을 잡고 내장 파일의 SHA-256을 표준 입력으로 보낸다. 자동 기동과 배포판 선택 때는 크기도 보낸다. 앱은 실패한 설치·설정 절차를 자동으로 반복하지 않는다.
- **바이너리 배치** — 설치 스크립트는 소유 표식과 잠금, 파일과 링크를 확인한다. 자동 기동과 배포판 선택 때는 현재 링크가 같은 해시 이름의 실행 파일을 가리키면 크기를 대조한다. 버전 변경과 [다시 시도]·[다시 설정] 때는 해시를 다시 계산한다. 이미 맞으면 `kept`, 전송이 필요하면 `send`로 응답한다. 앱은 `send`를 받았을 때만 파일을 전송하고 표준 입력을 닫는다. 스크립트는 해시를 확인한 파일을 `devbox-<sha256>`로 두고 `devbox` 링크를 바꾼다. 설치 디렉터리 잠금을 놓고 `DEVBOX-INSTALLED/1`을 보낸 뒤 `setup`과 `doctor --json --launch-check`를 표준 입력이 `/dev/null`인 별도 셸에서 차례로 실행한다.
- **브리지 연결** — 자동 기동에서 `kept`를 받았을 때만 앱이 첫 프로세스의 표준 입력을 열어 둔다. 두 명령이 모두 성공하면 셸은 NUL로 시작하는 `DEVBOX-STARTED/1` 완료행을 보낸다. 앱은 이 행을 확인하고 설치·정리 잠금을 놓은 뒤 `DEVBOX-START-BRIDGE/1`로 응답한다. 셸은 응답을 한 줄 다 읽고 같은 프로세스에서 `exec`로 브리지를 시작한다. 파일 전송 뒤와 [다시 시도]·배포판 선택 뒤에는 새 `wsl.exe`에서 브리지를 연다. 브리지를 다시 연결할 때도 새 프로세스를 쓰며 설치는 반복하지 않는다. 연결된 상태의 [다시 설정]은 기존 개별 설치·설정 절차를 유지한다.
- `devbox setup [--instance <i>]`이 다음을 한다.
  1. `devbox` 심볼릭 링크를 새 버전으로 교체한다.
  2. **사용자 환경 잡기:** `bash -lc 'env -0'`으로 로그인 셸 환경(특히 `PATH`의 `~/.local/bin`·`~/.cargo/bin`·nvm 경로)을 잡아 `~/.config/devbox/<i>/env`(EnvironmentFile 형식)에 쓴다. systemd user manager의 기본 PATH에는 이 경로들이 없어서, 그대로면 실행·tmux에서 `pnpm`·`cargo`·`claude`·`codex`를 못 찾는다(PL-위험1, 실측). 사용자가 셸 설정을 바꾸면 앱 진단의 [환경 다시 잡기]로 갱신한다.
  3. 템플릿 unit을 `~/.config/systemd/user/`에 쓴다: `devbox@.service`, `devbox@.socket`, `devbox-tmux@.service`. 모두 `EnvironmentFile=%h/.config/devbox/%i/env`를 쓴다.
  4. `systemctl --user daemon-reload`를 실행하고, `devbox@<i>.socket`과 `devbox@<i>.service`를 `enable --now`한다.
  5. linger를 확인한다. WSL은 사용자 로그인 세션을 직접 만들어 user manager를 띄우므로 linger는 필수가 아니라 보험이다(PL-2). 꺼져 있으면 doctor가 "권장"으로 표시하고, 사용자가 누르면 Windows 앱이 `wsl.exe -d <distro> -u root loginctl enable-linger <user>`로 켠다(비밀번호 불필요, 실측).
- `XDG_RUNTIME_DIR`이 없으면 bridge·CLI는 `/run/user/$(id -u)`로 계산한다.
- **기동 시점:** enable로 데몬은 WSL user manager가 시작될 때 함께 뜬다. socket activation은 데몬이 죽었을 때의 보조 경로다.
  - WSL은 Windows 앱(로그인 자동 시작)이 브리지를 열 때 켜진다. 사용자가 터미널에서 WSL을 열어도 켜진다.
- **예약:** 데몬이 실행 중일 때만 동작한다. PC가 절전이던 동안을 포함해 놓친 예약은 예약마다 설정한 대로 "1회 보충" 또는 "건너뜀"(기본)으로 처리한다.
- `devbox@.service`: `Type=notify`(sd_notify READY), `Restart=on-failure`, `KillMode=mixed`. 데몬 자신만 종료되고, 실행·tmux는 별도 unit이라 유지된다.
- **WSL 유휴 종료 대응(PL-1):**
  - 배포판은 연결된 `wsl.exe` 클라이언트가 없으면 `instanceIdleTimeout`(기본 15초) 뒤, VM은 `vmIdleTimeout`(기본 60초) 뒤 멈춘다. systemd 서비스는 "사용 중"으로 치지 않는다.
  - 트레이 상주 Windows 앱이 브리지 연결을 계속 유지해 배포판이 멈추지 않게 한다. 앱이 비정상 종료하면 약 15초 뒤 배포판이 멈출 수 있다.
  - 앱을 완전히 종료할 때 실행 중인 에이전트·서비스가 있으면 "WSL이 멈추면 함께 종료됩니다"를 알리고 확인받는다.
  - 로그인 자동 시작은 기본 켬이다(첫 실행에서 묻는다).
  - 앱이 꺼져 있어도 세션을 유지하고 싶은 사용자를 위해 `.wslconfig`의 `instanceIdleTimeout=-1`을 앱 진단에서 선택 사항으로 안내한다(앱이 직접 바꾸지 않음).
  - WSL은 이 밖에도 Store 자동 업데이트, 사용자의 `wsl --shutdown`(VHDX 압축 등)으로 멈춘다. 다음 기동 때 끊긴 세션·실행을 "WSL 정지로 끊김"으로 표시한다(§9.2 `session_lost`).
- systemd가 꺼진 배포판은 지원하지 않는다. 첫 실행 화면이 켜는 방법을 안내한다(§6.5).

### 4.2 내부 구성

- `tokio` 멀티스레드 런타임 하나. musl 정적 빌드의 기본 할당자는 멀티스레드에서 느리므로 `mimalloc`을 쓴다.
- `Hub`가 도메인 서비스와 이벤트 버스를 가진다.
  - 이벤트 버스는 토픽별 `rev`를 붙여 발행한다.
  - 연결마다 제한 큐를 두고, 넘치면 해당 토픽을 `Resync{topic}` 하나로 합친다.
  - Hub는 어떤 연결 때문에도 기다리지 않는다.
- 각 도메인 crate는 `Service`(async 메서드), 발행 이벤트 타입, `method!`·`topic!` 선언과 `export` 함수(생성기용)를 제공한다.
- 데몬은 요청과 구독을 받으면 앱 전용 메서드와 토픽의 채널·클라이언트·인스턴스를 확인한다(§9). 허용한 요청을 도메인 메서드에 연결한다.
- 오래 걸리는 작업은 **진행 작업**(operation) ID를 돌려주고, 진행 이벤트로 알린다. 취소는 `CancellationToken`으로 한다.

### 4.3 프로세스·세션 관리

**실행(작업·서비스·예약 실행)**
- `systemd-run --user --unit devbox-<i>-run-<runId> --collect --property=... -- <home>/.local/share/devbox/bin/devbox exec --run <runId> -- <명령>` 형태로 띄운다.
- 속성: `WorkingDirectory`, `EnvironmentFile`(잡아 둔 사용자 환경) + `Environment`(작업 변수, 기본 `PYTHONUNBUFFERED=1`·`FORCE_COLOR=1`. TTY가 없어 버퍼링·색 꺼짐을 막는다), `KillMode=control-group`, `MemoryAccounting=yes`. CPU 사용량은 항상 제공되는 `CPUUsageNSec`로 읽는다(`CPUAccounting`은 systemd 259에서 무시됨, PL-3).
- `ExecStopPost=<devbox> run-exited --run <runId>`를 붙여 `$SERVICE_RESULT`·`$EXIT_CODE`·`$EXIT_STATUS`를 `.exit` 파일에 남긴다. 래퍼가 강제 종료돼 직접 기록하지 못해도 결과가 남는다. 정상 종료한 transient unit은 바로 정리되므로(기본 `CollectMode`) 결과는 파일로만 신뢰한다.
- 서비스는 `Restart=`(정의의 `restart`: `no`·`on-failure`·`always`), `RestartSec=1s`, `RestartSteps=5`, `RestartMaxDelaySec=30s`, `StartLimitBurst`, `StartLimitIntervalSec`를 붙인다. 빠르게 반복해 죽으면 간격이 1초에서 30초까지 늘어난다(systemd 254 이상, 이 PC는 259. IR-5). 재시작 주체는 systemd 하나뿐이고, 데몬은 표시만 한다.
- 재시작 원인은 프로세스 종료뿐이다. health 실패로 재시작하지 않는다(AR-F02). 준비 상태는 `observe`가 `ports_hint` 포트의 수신(`127.0.0.1`·`::1`·`0.0.0.0`·`::` 모두)을 보고 표시만 한다(§2.1).
- **`devbox exec` 래퍼:**
  - 자식의 stdout·stderr를 줄 단위로 읽어 `<시각>\t<o|e>\t<줄>` 형식으로 `runs/<runId>.log`에 쓴다.
  - 64MiB를 넘으면 앞부분을 잘라내고 표시를 남긴다.
  - 종료 코드를 `runs/<runId>.exit`에 쓰고, 데몬에 `runtime.exited`로 알린다. 데몬이 없으면 파일만 쓴다(`ExecStopPost`가 보충).
- **실행 상태 맞춤** — 데몬 시작 시 `systemctl --user list-units 'devbox-<i>-run-*'`와 `.exit` 파일로 실행 상태를 맞춘다. 일반 작업이 실행 중일 때만 종료 파일 변경을 감시하고, 1초마다 실행 중인 일반 작업의 종료 파일도 확인한다. 래퍼 보고와 파일 감시는 같은 잠금에서 실행 ID와 시도 번호가 맞을 때만 상태를 반영한다. 복구 과정에서 작업을 다시 실행하지 않는다.

**터미널·에이전트 세션**
- tmux 서버는 setup이 쓰는 `devbox-tmux@<i>.service`로 띄워 데몬 재시작과 무관하게 유지한다. tmux가 `-D`(포그라운드 서버)를 지원하면 `Type=exec` + `tmux -D -L devbox-<i> -f <conf>`로, 아니면 `Type=forking`으로 띄운다(S0a에서 배포판 tmux 버전 확인). 서버의 전역 환경은 잡아 둔 사용자 환경으로 채운다(`set-environment -g`). 설정 파일은 devbox 소유이다.

```
set -g prefix None
unbind -a
set -g mouse off
set -g status off
set -ga terminal-overrides ',*:smcup@:rmcup@'
set -g default-terminal "tmux-256color"
set -ga terminal-overrides ',xterm-256color:Tc'
set -g window-size latest
set -g history-limit 50000
set -gq allow-passthrough on
set -g set-clipboard on
set -g exit-empty off
set -g escape-time 0
set -s extended-keys on
set -sq extended-keys-format csi-u
```

- `allow-passthrough`는 `-gq`로 켠다. tmux 3.2는 이 옵션을 몰라서, `q`가 없으면 첫 셸 화면을 오류 화면이 덮는다.
- 화면의 분할 칸 하나 = tmux 세션 하나이다. tmux 안의 분할은 쓰지 않는다.
- 새 세션의 시작 폴더는 `new-session` 클라이언트의 작업 폴더로 넘긴다. `-c`는 쓰지 않는다. tmux가 그 값을 형식 문자열로 펼쳐 폴더 이름 속 명령이 실행될 수 있기 때문이다.
- 살아 있는 셸의 지금 폴더는 데몬이 tmux에서 칸의 프로세스 ID를 받아 Linux(`/proc`)에서 읽는다. 앞에서 도는 프로그램의 폴더를 쓴다. tmux 3.4와 3.5는 일부 폴더 이름을 출력할 때 바꾸기 때문이다.
- 에이전트 명령은 pane 안에서 `systemd-run --user --scope --unit devbox-<i>-agent-<id>-<세대>.scope -- <도구 명령>`으로 실행해 에이전트별 CPU·메모리를 잰다(cgroup v2, user manager가 cpu·memory·pids 위임, 실측). 세대는 그 작업에서 도구를 띄운 횟수이고, 번호 없는 이름은 1.0.x가 띄운 것이다. scope는 tmux unit과 별도 cgroup이지만 tmux 종료로 PTY가 닫히면 SIGHUP을 받아 끝날 수 있다(S0a 실측). SIGHUP을 무시하는 프로세스는 남을 수 있으므로, 에이전트 작업을 닫을 때 scope를 명시적으로 멈춘다. 세션 유지 보장은 데몬 재시작에 대한 것이며 tmux 서버 자체 종료는 포함하지 않는다.
- **화면 터미널:**
  - 데몬이 PTY(`portable-pty`)로 `tmux -L devbox-<i> attach -t <세션>` 클라이언트를 띄우고, 출력은 스트림(§5.1)으로 보낸다.
  - 입력도 스트림으로 받는다. 같은 출처의 주 창과 분리 창은 세션별 Web Lock을 잡은 칸에서만 입력한다. 다른 창이 입력을 가져갈 때는 기존 입력부터 막고 늦게 열린 스트림까지 닫는다.
  - 데몬이 쓰기 연결에 `inputDrain: true`를 알리고 그 칸에서 입력을 보냈다면, 정상적으로 칸을 닫거나 입력권을 넘길 때 입력 FIN을 먼저 보낸다. 같은 채널의 `terminal.wait_input`은 해당 스트림의 앞선 입력이 모두 PTY에 기록되고 tmux 쪽 읽기 대기열이 비었는지 최대 5초 동안 확인한다. 프로그램이 명령을 실행했는지까지 알 수는 없다. 확인이 끝나면 스트림을 닫는다. 확인할 수 없으면 사용자에게 알리고 입력을 재전송하지 않는다. 지원 표시가 없는 구판에는 이 조회를 보내지 않는다.
  - Windows 앱은 앞선 입력과 닫기 요청을 브리지 전송 큐에 넣은 뒤 잠금을 넘긴다. 연결 취소 응답이나 입력 확인을 포함한 닫기 요청의 전송 확인이 10초 안에 오지 않으면 그 창의 RPC 연결을 끊고 복구한다. 이때 같은 연결의 다른 요청도 중단될 수 있다. 전송에 실패하면 앱이 이전 창 연결을 해제하거나 새 연결로 대체할 때까지 입력 권한을 넘기지 않는다.
  - Windows 앱은 각 쓰기 스트림에서 아직 전송을 확인하지 못한 입력을 센다. 이 입력이 남은 채 상대가 스트림을 닫거나 연결이 끊기면, 입력권을 넘길 때 해당 칸에 한 번만 알린다. 다른 칸의 미전송 입력과 구분하고, 입력을 다시 보내지 않는다.
  - 쓰기 연결은 창 크기를 정하는 tmux 제어 요청에서 세션과 버전도 확인한다. 크기를 반영한 뒤 같은 명령 큐에서 스크롤백을 2,000줄까지 받고 첫 화면을 그린다. 글꼴 준비 결과는 문서와 크기별로 재사용한다.
  - 격자 보기는 `attach -f read-only,ignore-size` 클라이언트를 원래 크기로 만들고 CSS로 축소한다.
  - 탭을 전환하면 숨겨진 칸은 마운트를 해제한다. 탭의 순서와 제목이 그대로일 때는 선택과 초점이 바뀐 버튼만 다시 그린다.
- tmux 하한은 3.2(OSC 8 링크는 3.3)이다. doctor가 확인한다.
- 테스트(L2)는 인스턴스 접두사와 테스트별 slice(`devbox-test-<난수>.slice`)를 써서 끝나면 한 번에 정지한다. unit은 user manager의 HOME으로 실행되므로 임시 HOME에 기대지 않고 `HOME`·`XDG_*`를 명시해 넘긴다(PL-위험3).

**대화의 호스트**
- 대화로 하는 작업에는 tmux 세션이 없다. 데몬이 `systemd-run --user --scope --collect --unit devbox-<i>-agent-<id>-<세대>.scope -- devbox agent-host --task <id> --generation <세대>`로 호스트를 띄우고, 호스트가 도구를 자식으로 띄워 표준 입출력을 맡는다. 폴더와 도구의 명령은 시작 파일(`agents/<id>/host-<세대>.json`, 0600)로 넘기고 호스트가 읽자마자 지운다.
- **수명:** 호스트는 자기 세션(`setsid`)과 scope에서 돌아 데몬이 다시 시작해도 남는다. 도구가 낸 줄에 번호를 매겨 데몬이 저장했다고 답할 때까지 32MiB까지 들고 있고, 다시 이은 데몬에 그다음 번호부터 준다. 도구가 끝난 것까지 데몬이 저장하면 호스트도 끝난다. SIGTERM을 받으면 도구부터 끝낸다.
- **세대:** 도구를 다시 띄울 때마다 하나 는다. 소켓(`devbox-<i>-agents/<id 앞 12자>-<세대>.sock`)과 scope가 세대마다 따로라 앞 세대의 도구가 남긴 개발 서버는 새 세대가 떠도 그대로 돈다.
- **데몬이 시작할 때:** 예약을 멈추고, 지금 세대의 소켓이 답하면 다시 잇고, 앞 세대의 호스트는 끝낸다. 호스트가 없으면 도구가 끝난 것으로 적는다(답변 중이었으면 실패). 통신 번호가 다른 옛 호스트는 [재연결]이 끝낸다.
- **끝낼 때 찾는 것:** 그 작업의 살아 있는 scope 모두(앞 세대 포함)의 프로세스에서 호스트, 도구와 그 도우미, 첫 지시 전부터 떠 있던 것을 뺀 나머지와 도구가 알린 배경 작업이다. 하나라도 있거나 다 읽지 못했거나 답변 중이면 끝내지 않고 명령줄을 보인다(`agents.work_running`). 사용자가 확인한 목록이 그대로일 때만 모두 끝낸다.

**쉬는 대화의 도구**

- 기본 설정에서는 마지막 사용 뒤 60분이 지나면 도구를 끝낸다. [설정](config.md)의 `[conversations]`에서 `idle_stop_minutes`를 0으로 두면 끝내지 않는다. 터미널 작업과 직접 등록한 도구에는 적용하지 않는다.
- 자동 실행에 필요한 선행 대화와 후속 지시를 받을 대화는 유휴 종료 직전에 워크플로의 현재 실행과 사용자가 허용한 단계를 확인한다. 유효한 허용이 있으면 유휴 종료를 미루며, 철회·중지·만료 뒤에는 다음 유휴 검사에서 기존 규칙을 적용한다. 이 판단은 새 도구를 시작하거나 허용 기한을 늘리지 않는다.
- 같은 대화를 다시 여는 것을 확인한 판부터 적용한다. 하한은 Codex 0.180.0, Claude Code 2.1.358, Antigravity 1.6.4, OpenCode 2.6.7, Pi 1.11.0, omp 19.8.11이다. 판을 모르거나 아직 지시를 받지 않은 대화는 그대로 둔다.
- 답변·압축·요청·미전달 지시·설정 변경이 남아 있거나 위임 상대가 일하면 기다린다. 도구가 띄운 작업이 남았거나 확인할 수 없어도 기다린다. 확장의 상태 표시와 표준 오류 출력만으로는 사용 시각을 갱신하지 않는다.
- 대화와 초안은 남는다. 끝내는 동안 온 지시는 저장하고 종료를 확인한 뒤 같은 대화로 보낸다. 다시 열 때 대화를 찾지 못하거나 다른 대화가 열리거나 도구 오류가 나면 알리고 그 데몬에서 해당 도구의 자동 종료를 멈춘다.

**Windows에서 실행**
- `target = "windows"` 작업은 실행 전에 프로젝트를 `windows_dir`(예: `C:\dev\devbox`)로 동기화한다. 대상은 `git ls-files -co --exclude-standard` 결과다.
- 동기화한 뒤 `powershell.exe -NoProfile -Command`로 실행한다. 출력은 래퍼가 받는다.
- 종료는 interop 프로세스 종료이고, Windows 쪽 자식까지는 보장하지 않음을 화면에 표시한다.
- 데몬(systemd 서비스)에서 interop이 동작하는지는 S0a에서 확인한다(§14 R10).

### 4.4 저장소

| 파일 | 내용 | 백업·마이그레이션 |
|---|---|---|
| `devbox.db` | 프로젝트·에이전트 작업과 대화·실행 기록·예약·웹훅 규칙·활동·설정 중 DB 항목·암호화한 비밀 | 마이그레이션 전 `VACUUM INTO backups/devbox-pre-<버전>.db` 1개 보관 |
| `index.db` | 노트·지난 대화 FTS5, 파일 이름·API 기록 색인 | 백업·마이그레이션 없음. 도메인(`notes`·`search`·`api`·`history`)마다 버전을 두고, 버전이 바뀐 도메인의 테이블만 지우고 다시 만든다(`IndexDb::ensure_domain`, S2 Task 15b) |
| `agents/<작업 ID>/images/<그림 ID>` | 지시에 넣은 그림 사본. 폴더 0700, 파일 0600 | DB 백업에 들어가지 않는다. 기록을 지울 때 작업별 폴더도 지운다 |
| `runs/` | 실행 로그·종료 기록 | 로그마다 64 MiB에 이르면 오래된 내용부터 덜어 낸다. 끝난 실행의 DB 행과 파일은 기간이 지나도 지우지 않는다. |
| `api-history/`, `webhooks/` | API·웹훅 본문 파일 | 보관 기한(기본 30일)으로 정리 |

- `rusqlite`(bundled), WAL. DB 파일마다 쓰기 전용 연결 1개(전용 스레드) + 읽기 연결 풀.
- 시작할 때 활성 실행 색인과 이 인스턴스가 소유한 unit의 실행 ID로 복구 후보를 찾는다. 설정에서 직접 측정한 경우에만 `runtime.summary`가 실행 기록 건수와 본문 바이트 수를 합산한다. DB 읽기가 끝나면 로그 파일 크기를 별도로 합산한다. 일부만 읽었을 때는 `partial`을 표시하고 직전 전체 측정값을 유지한다. 보관 기간과 자동 삭제는 [#784](https://github.com/jihoon22-lee/devbox/issues/784)에서 따로 정한다.
- `agents` 스키마 7까지만 아는 1.1.0 공개본은 스키마 8로 올린 DB의 열기를 거부한다. 복구할 때는 해당 변환 직전의 백업이 필요하다. 이미 처리한 예약의 기록이 백업에 없으면 그 예약이 다시 실행될 수 있다.
- 1.0.5는 1.1.0으로 변환한 DB를 열 수 없다. 옮긴 뒤 생긴 기록과 노트를 먼저 보존한다. [복구 절차](guide.md#105로-돌아가기)에 따라 변환 전 백업으로 돌아간다. 백업 뒤의 실행 기록이 빠져 예약이 다시 돌 수 있다.
- 마이그레이션 버전은 도메인별로 둔다(`schema_versions(domain, version)`). 여러 worktree에서 병렬로 개발해도 번호가 충돌하지 않는다. 백업 소유 receipt는 전체 `(domain, version)` 묶음을 기록하여 같은 앱 버전의 새 묶음은 새 snapshot을 만들고, 부분 실패한 같은 묶음의 재시도는 원본을 보존한다. 새 snapshot·receipt를 동기화한 뒤 게시하고 이전 소유 백업만 정리한다.
- 활동처럼 쓰기가 잦은 데이터는 1초 또는 100건 단위로 묶어 쓴다.
- 이벤트는 커밋 뒤에 발행하고, 그 커밋의 `rev`를 담는다.
- enum 컬럼은 공통 `ToSql/FromSql` 파생 매크로로 처리한다(문자열 수작업 parse 금지).
- 테이블 이름은 `<domain>_<name>`이다. 다른 도메인의 테이블은 그 도메인 서비스를 통해서만 접근한다.
- `agents` 스키마 8은 작업(`agents_tasks`), 실행(`agents_runtime`), 닫힌 검토(`agents_closed_reviews`), 이 PC에서 회차를 끝낸 도구의 버전(`agents_tool_worked`)과 다음 표를 둔다.
  - `agents_chats`: 대화 하나에 한 줄. 세대, 도구의 대화 ID, 열린 턴, 고른 설정과 도구가 알린 설정, 예약이 멈춘 이유, 어디까지 받고 보냈는지.
  - `agents_items`: 화면에 보이는 항목(지시·답·명령·파일·요청 등). 순서(`position`)와 마지막으로 바뀐 번호(`change`)로 읽는다. 비밀 칸의 값은 넣지 않는다.
  - `agents_instructions`에는 보냈거나 기다리는 지시와 그 상태를 저장한다. ID는 화면이 만든 요청 번호다. 대기·전송 중·결과 불명·거절 상태만 따로 색인해 지난 지시를 모두 읽지 않고도 대기 건수를 계산한다. 이 변경은 기존 지시를 수정하거나 다시 보내지 않는다.
  - `agents_folder_trust`: 폴더의 도구 설정을 쓸지 답한 것. 도구와 폴더마다 한 줄이고 그때 보인 파일 이름을 함께 둔다.
  - `agents_presets`는 시작 프로필, `agents_keep`은 보관 기간과 선택 시각(`chosen_ms`), 마지막 정리 시각(`ran_ms`), `agents_deleted`는 지운 작업을 다시 만들지 않기 위한 값이다.
  - `agents_images`는 그림의 이름·크기·해시·완료 여부와 사용 여부, `agents_images_upkeep`은 정리 시각이다. `agents_items.turn`은 본문에서 회차를 읽는 생성 열이다.
  - 위임을 처음 켜거나 부모 대화를 이어서 할 때 `agents_lines`에 시작 횟수를 둔다. 터미널에서 대화를 바꾸거나 중간 기록을 지워도 이어진 부모가 한 줄기의 총 세 번과 동시 두 자리를 쓴다. `agents_delegation`에는 부모별 줄기, 켜짐, 설정 버전과 확인한 대상을 둔다. 위임 전 연결은 버전 0으로 끄고 대상을 비운다. 권한은 이어지지 않고 처음 켜면 버전 1이다. 기존에 빠진 연결은 작업 폴더·프로젝트·프로필·도구와 이어진 대화 기록이 맞는 경우에 복구한다. 가져온 기록과 맡긴 작업은 제외한다.
  - `agents_children`은 부모와 번호로 자리를 찾는다. 자리를 잡으면(`held`) 횟수를 쓰고 작업을 만드는 쓰기에서 연결한다(`bound`). 작업이 생기지 않아 돌려준 자리(`returned`)만 횟수에서 뺀다. 동시 사용량은 잡은 자리와 실행 중인 자식을 합해 구한다.
  - `agents_calls`는 부모·실행 세대·호출 번호마다 턴, 인자 해시와 처리 상태를 둔다. `agents_news`는 자식의 완료·실패·중단과 답의 위치, 소식을 받았는지를 기록한다.
- `index.db`의 `history` 영역(버전 1)은 닫힌 작업의 제목·지시·답에서 모양을 아는 토큰을 가려 색인을 만든다. 기동 때 빠진 부분을 뒤에서 채운다. 결과의 글은 `devbox.db`에서 다시 읽는다. 채우는 동안 `filling`으로 결과가 더 있을 수 있음을 알린다.
- `runtime`의 표 가운데 정의(`runtime_definitions`)·실행(`runtime_runs`)·예약 상태(`runtime_schedule_state`)·예약 기록(`runtime_schedule_claims`)은 소유자를 `owner` 열에 둔다(스키마 7). `personal`이거나 `project:<프로젝트 ID>`이고, 프로젝트 것만 `project_id`가 있어 프로젝트를 제거하면 함께 지워진다. 두 열이 어긋나는 행은 CHECK가 막는다. 정의·예약의 이름은 소유자 안에서만 하나다.
  - 스키마 5·6의 행은 모두 `project:<ID>`로 옮긴다. 실행 ID·시각·예약 승인은 그대로다. 표 넷을 한 트랜잭션에서 새로 만들어, 도중에 끊기면 옛 표가 그대로 있고 다음 시작이 처음부터 다시 한다. 옮기기 전의 데이터베이스는 백업에 있다.
  - `runtime_schedule_state.confirmed_digest`는 사용자가 확인한 개인 예약의 요약값이다(§7). 비어 있으면 "사용 안 함"이다.

**예약 하나를 실행하는 순서.** 개인과 프로젝트가 같다. 예약한 시각마다 `runtime_schedule_claims`에 한 줄을 넣고, 넣은 줄은 한 번만 실행에 쓴다.

1. 다음에 볼 시각을 옮기고 그 시각의 줄을 `claimed`로 넣는다. 한 트랜잭션이고 디스크에 닿은 뒤에 이어 간다(`write_durable`).
2. 정의를 다시 확인한다. 프로젝트는 승인, 개인은 요약값이다.
3. 선행 작업·서비스를 차례로 실행한다.
4. 예약한 작업의 실행 행을 넣고 줄을 `running`과 그 실행 ID로 바꾼다. 한 트랜잭션이다.
5. systemd에 시작을 요청한다.

| 멈춘 때 | 남는 것 | 다음 시작이 하는 일 |
|---|---|---|
| 1 전 | 없음 | 놓친 예약의 규칙을 따른다 |
| 1 뒤, 4 전(앱 업데이트처럼 정상으로 끈 때도) | `claimed`, 실행 ID 없음 | `unknown`(화면의 "실행 여부를 알 수 없음"). 다시 실행하지 않는다 |
| 4 뒤, 5 전 | 실행 행만 있고 unit과 시작 표식이 없음 | 실행과 예약이 `failed`. 명령은 돌지 않았다 |
| 5 뒤 | unit이나 종료 기록 | 이어서 보거나 그 결과를 적는다 |
| 5 뒤 명령이 도는 중에 PC가 꺼짐 | 시작 표식만 있고 unit과 종료 기록이 없음 | 실행은 `failed`, 예약은 `unknown` |

### 4.5 로그와 진단

- 문제 패널은 프로젝트마다 최근 완료 실행 128개와 실행 중이거나 따로 선택한 실행을 읽는다. 관측 대상에서 빠지면 진단과 읽던 위치만 비우고, 로그와 DB 기록은 남겨 둔다. 한 프로젝트의 로그를 읽지 못해도 다른 프로젝트의 갱신은 계속한다.

- `tracing` + `tracing-appender`(일 단위 회전, 7일): `~/.local/state/devbox/<i>/logs/daemon.log`.
- 기록하는 것: 메서드·소요 시간·오류 코드·진행 작업 ID. 인자·본문·비밀·파일 내용은 기록하지 않는다.
- 대화에서는 작업 ID·세대·번호·코드·개수·걸린 시간만 남긴다. 지시·답·제목·경로·명령·도구의 표준 오류와 오류 글은 남기지 않고, 대화를 다루다 난 panic은 소스의 위치만 적는다. 호스트와 `systemd-run`의 인자에도 인스턴스·작업 ID·세대만 둔다. 인자는 이 PC의 다른 프로그램이 읽을 수 있고 systemd가 저널에 적는다.
- panic hook: 버전·스레드·위치·최근 이벤트 50개를 `crash-<시각>.log`로 남긴다.
- 릴리스 빌드는 `debug = "line-tables-only"`로 한다.
- `devbox doctor`와 앱 진단 화면은 같은 점검 목록을 쓴다(손으로 실행한 doctor는 데몬 환경 파일의 PATH로 찾는다).

### 4.6 업데이트·재시작

1. Windows 앱이 새 바이너리를 배치하고 `devbox setup`을 실행한다. setup은 `systemctl --user restart devbox@<i>.service`를 unit·환경 파일·`tmux.conf`가 바뀌었거나, 서비스가 실행 중이 아니거나, 지금 배치한 실행 파일로 실행 중이 아닐 때(`/proc/<MainPID>/exe`로 확인)만 실행하고, 아니면 재시작 단계를 "건너뜀(변경 없음)"으로 보고한다(S7-O O1a). 사용자가 누른 [다시 시도](연결 화면, 그리고 5회 실패 뒤 연결 배너)와 [다시 설정]은 `devbox setup --restart`로 바뀐 것이 없어도 다시 시작한다. 멈춘 데몬을 사용자 행동으로 되살릴 길이 남아야 하기 때문이다. 배포판을 고르는 것은 다시 시작하지 않는다(S7-13 Fix E의 `SetupTrigger`: Retry·Redeploy만 다시 시작).
2. 실행 unit·tmux 세션은 유지된다.
3. 재시작 중 요청은 `daemon_restarting`(적용 안 됨)을 받는다. 연결이 응답 전에 끊기면 클라이언트는 `connection_lost`(결과 불명)를 만든다.
4. 화면은 query만 자동 재시도한다. mutation은 "결과 확인 필요"로 표시하고 상태를 다시 읽는다.

## 5. 통신

### 5.1 전송·프레임·흐름 제어

- 데몬은 unix socket(`$XDG_RUNTIME_DIR/devbox-<i>.sock`, 0600)만 연다. TCP 예외는 다음 셋뿐이다.
  - 사용자가 켠 웹훅 리스너
  - OAuth PKCE 콜백 리스너(127.0.0.1, 인증 진행 중에만)
  - 개발 전용 dev-gateway
  - (R3 대체 경로를 쓰게 되면 그것도 예외에 추가한다.)
- **프레임:** `u32 LE 길이`(뒤따르는 바이트 수, 0 금지) + `u8 종류` + `u32 채널` + 본문.
  - 종류 0 JSON 메시지: 평소 1MiB 이하, 하드 상한 16MiB. 큰 결과는 페이지나 스트림으로 보낸다.
  - 종류 1 스트림 조각: `u32 스트림 ID` + `u8 플래그(FIN)` + 최대 64KiB.
  - 종류 2 제어: `ChannelOpen`, `ChannelClose`, `StreamCredit{stream, bytes}`, `StreamClose{stream}`.
  - 잘못된 프레임을 받으면 그 연결을 끊는다.
- **채널:**
  - 창(또는 WebSocket·CLI 연결) 하나가 채널 하나다.
  - Tauri는 프레임 헤더의 채널 번호만 보고 창으로 보낸다. JSON은 해석하지 않는다.
  - 창이 닫히거나 새로 고쳐지면 `ChannelClose`를 보낸다. 데몬은 그 채널의 구독·스트림·문서 lease를 일괄 정리한다.
- **흐름 제어:**
  - 스트림마다 신용 창(256KiB)을 둔다. 화면은 실제로 소비한 뒤(xterm `write` 콜백 등) `StreamCredit`를 보낸다.
  - 신용이 바닥나면 생산자가 멈춘다. 터미널은 PTY 읽기를 멈추고(tmux가 다시 그림), 로그 tail은 파일 오프셋에서 기다린다. SSE·WebSocket은 상한까지 쌓은 뒤 버리고 `dropped n`을 표시한다. LSP는 그 세션을 끊는다.
  - 데몬 송신기는 채널별 큐를 라운드로빈으로 돌리고, JSON 응답을 스트림보다 먼저 보낸다.
  - 입력 FIN은 입력만 닫고 남은 출력을 받을 수 있다. 클라이언트가 스트림을 폐기할 때는 `StreamClose{stream}`으로 해당 채널 소유 스트림만 취소·해제한다. 신용 대기 중인 생산자도 끝내되 다른 스트림과 RPC는 유지한다(S1 Task 1 누수 회귀 보정).
- **메시지(JSON):**
  - `Hello{version, protocol, client, instance, supportsLookup?}` → `Welcome{version, protocol, daemonId, supportsLookup?}`
  - `Request{id, method, params, clientRequestId?}` 또는 `Lookup{id, method, params, clientRequestId}` → `Response{id, result}` 또는 `Response{id, error, diagnosticId?}`
  - `Cancel{id}`
  - `Subscribe{id, topic, params}` → 응답 `{subId, rev}`, 이후 `Event{subId, rev, payload}` / `Resync{subId}` / `Unsubscribe{subId}`
  - 스트림은 `kind: stream` 메서드의 응답으로 `{streamId}`를 받아 연다. 데이터는 종류 1 프레임, 끝은 FIN으로 표시한다.
- **버전:** 앱·데몬·CLI는 같은 빌드에서 나온다. `Hello` 버전이 다르면 앱이 데몬을 다시 배치한다. 호환 협상은 하지 않는다.
  - 업데이트 전에 시작한 에이전트 도구 세션의 hook과 MCP 서버는 예전 실행 파일을 계속 쓴다. 그래서 `client`가 `cli`·`mcp`인 연결은 `protocol`만 같으면 버전이 달라도 받아들이고, `Welcome.version`에 클라이언트 버전을 그대로 돌려준다(rc.1의 `Client::connect`도 자기 버전이 돌아와야 연결한다). 앱·dev·test 연결은 지금처럼 같은 버전이어야 한다. 앱은 데몬 버전을 `system.info`로 읽는다(S7-1). 1.1보다 앞선 버전의 `cli`·`mcp` 연결에 답하는 `agents.list`에서는 그 버전이 읽지 못하는 작업(프로젝트가 없는 작업 등)을 뺀다. 그런 작업 하나가 목록 전체를 읽지 못하게 만들기 때문이다.

### 5.2 타입 계약과 생성

- `crates/protocol`의 `method!`·`topic!`(macro_rules)로 메서드와 구독 주제를 하나씩 선언한다. 문자열 이름, 종류, 확인 정책, 파라미터·결과·오류 타입을 함께 적는다. 도메인 오류는 `domain_error!`(§5.3)로 만든다. 정의는 03 Task 4의 코드가 원장이다.

```rust
method!(pub AgentsCreate = "agents.create", mutation, CreateAgentTask => AgentTask, AgentsError);
method!(pub AgentsList = "agents.list", query, ListAgentTasks => AgentTaskList, AgentsError);
method!(pub AgentsDiscard = "agents.discard", mutation(always), DiscardAgentTask => AgentTask, AgentsError);
topic!(pub AgentsChanged = "agents.changed", AgentChanged);
```

- **종류:** `query`, `mutation`, `subscription`, `stream`.
- **확인 정책 `confirm`:** `none`, `always`, `reversible`(되돌리기 알림). 화면은 이 값으로 확인 대화상자나 되돌리기 알림을 자동으로 붙인다.
- **본 것과 실행할 것의 결속(IR-11, AR-F01):** `confirm = always` 메서드의 파라미터는 확인 대화상자가 보여 준 대상 상태의 `expect`를 담는다(예: 병합·push·pull은 `{ branch, headOid, upstreamOid }`, 폐기는 `{ headOid, unmergedCount }`, 프로세스 종료는 `{ pid, startTimeMs }`). 데몬은 실행 직전 현재 상태와 비교해 다르면 실행하지 않고 `<domain>.state_changed`(세부 = 지금 상태, 예: `{ head, base, unmerged }`)를 돌려준다. 화면은 새 상태로 확인을 다시 받는다. 외부 프로그램과의 완전한 원자성을 주장하지 않는다. 확인 이후 바뀐 상태를 실행하지 않는 것이 목적이다. `agents.close`는 확인 창에 표시한 도구 실행 여부를 `stopRunning`으로 받는다. 도구가 돈다고 보여 준 창만 `true`를 보내고, `false`인데 도구가 살아 있으면 `agents.tool_running`이다.
- **매크로가 만드는 것:**
  - 메서드마다 `impl Method { const NAME; const KIND; const CONFIRM; type Params; type Output; type Error; }`, 주제마다 `impl Topic { const NAME; type Payload; }`
  - 데몬은 `Router::add::<M, _, _>(handler)`로 메서드를 등록하고, `Router::names()`로 등록 목록을 낸다. 선언했는데 등록하지 않은 메서드는 데몬의 `every_declared_method_is_routed` 시험이 잡는다(03 Task 13).
- **생성기 `cargo run -p xtask -- gen-ts [--check]`:**
  - `ts-rs` 12와 v0.9.0 `TypeExporter` 방식을 쓴다. 설정은 `Config::new().with_large_int("number")`.
  - 결과는 `app/src/rpc/gen/rpc.ts` 한 파일이다: 모든 타입 선언, `interface Methods { "agents.create": { kind; confirm; params; result; error } }`, `interface Topics`, `METHOD_INFO`, `RPC_ERROR_CODES`, `type RpcErrorCode`. 같은 이름에 다른 정의가 있으면 실패한다. 손으로 고치지 않는다.
- **타입 규칙:**
  - 응답 결과는 실제 타입으로 직렬화한다(`serde_json::Value`를 경계 타입으로 쓰지 않음).
  - 2^53을 넘을 수 있는 정수와 ID·해시는 문자열로 보낸다.
  - 시간은 `*_ms: i64`로 보낸다(ts-rs에는 `Duration` 구현이 없음).
- CI는 `gen-ts --check`와 `tsc`를 돌린다.

지난 대화와 시작 설정, 작업 위임에 쓰는 다음 메서드와 토픽은 앱 전용이다.

| 용도 | 메서드와 토픽 |
|---|---|
| 시작 프로필 | `agents.presets`, `agents.preset_save`, `agents.preset_delete` |
| 찾기와 이어서 하기 | `agents.history`, `agents.past`, `agents.start`의 `past` 대상, `agents.started`, `agents.terminal_plan`, `agents.to_terminal` |
| 지우기와 보관 | `agents.history_delete`, `agents.deleted`, `agents.history_keep`, `agents.history_keep_set`, 토픽 `agents.history_deleted` |
| 그림 | `agents.attach`, `agents.attachment`, `agents.attachments`, `agents.attachment_remove`. 글 지시의 `images`에 다 올린 그림의 ID를 넣는다 |
| 가져오기 | `agents.import_candidates`, `agents.import_session` |
| 인용·인계와 회차별 변경 | `secrets.mask`, `agents.handover_changes`, `agents.turn_changes` |
| 작업 위임 설정 | `agents.delegation`, `agents.set_delegation`, `agents.folder_workers` |
| 맡긴 작업과 소식 | `agents.children`, `agents.child_result`, `agents.news_taken` |

`agents.start`의 `delegation`은 새 대화에서 허용할 대상이다. `agents.interrupt`의 `what.type`이 `everything`이면 그 대화와 실행 중인 자식을 함께 멈춘다. [중단하고 보내기]는 `turn`과 확인한 자식 ID 목록을 보낸다. 확인하지 않은 자식이 돌고 있으면 멈추기 전에 다시 묻는다.

### 5.3 오류와 결과

- 도메인 오류는 `domain_error!` 매크로로 만든다.
  - `#[derive(thiserror::Error, Serialize, TS)] #[serde(tag = "code", content = "detail")]`
  - 변형마다 `rename = "<domain>.<code>"`
  - `const CODES`
  - 오류는 생기는 곳에서 이 enum으로 만든다. 세부 필드 이름은 한 단어 소문자다(TS와 그대로 맞추기 위해).
  - **`Result<T, String>` 허용 범위:** RPC 응답 오류와 도메인 crate가 다른 crate에 내보내는 함수는 이 enum(또는 crate 오류 타입)을 쓴다. `Result<T, String>`은 ① crate 안에서 바로 도메인 오류나 응답의 `message` 세부 필드로 바꾸는 helper, ② `crates/cli`의 setup·doctor 단계 결과, ③ Windows 앱(Tauri 명령 반환 포함)에서만 쓴다. 리뷰로 확인한다.
- 내부 원인(io 오류 문장 등)은 로그에만 남긴다. 응답에는 `Response.diagnosticId`만 붙인다.
- 공통 오류:
  - `internal`, `invalid_params`, `not_found`, `cancelled`
  - `daemon_restarting`(적용 안 됨)
  - `request_capacity`(새 요청을 실행하지 않음), `result_unknown`(이전 요청의 결과 확인 필요)
  - `Hello`에서 `supportsLookup`을 켜지 않은 클라이언트에는 두 오류를 `internal`로 전달한다. 같은 버전의 이전 창이 모르는 코드로 연결 전체를 닫지 않도록 응답을 전송할 때만 바꾼다.
  - `secrets_locked`, `secrets.key_mismatch`
  - 클라이언트 전용 `connection_lost`(결과 불명)
- **커밋 뒤 부분 실패:** Err로 돌려주지 않는다. `Ok({ value, warnings: Warning[] })`로 돌려준다(예: 저장은 됐고 색인은 미뤄짐).
- **잘린 결과:** 상한에 걸려 잘렸으면 결과의 bool 표시(`truncated`, 부분별로는 `bodyTruncated`·`historyTruncated`·`previewTruncated`·`tokensTruncated`)를 `true`로 둔다. 잘린 이유는 싣지 않는다(ADR 0005 유지).
- **변경 요청의 중복 방지** · 데몬은 메서드와 `clientRequestId`가 같은 일반 변경 요청을 한 번만 실행한다. 이 번호가 없는 요청과 채널에 묶인 내부 작업·문서 임대는 대상에서 뺀다. 내용이 다르면 `invalid_params`로 거절한다. 실행 중인 요청과 완료 후 10분이 지나지 않은 요청을 합쳐 4,096건까지 기억한다. 한도가 차면 새 번호의 요청은 실행 전에 `request_capacity`로 거절한다. 결과 본문은 합계 8 MiB 안에서 최근 완료 순으로 보관한다. 한 번에 이보다 큰 답도 이미 기다리는 호출자에게는 보낸다. 본문을 먼저 비워도 처리 기록은 유지하고, 완료 후 10분이면 유휴 중에도 둘 다 지운다.
- **응답 유실** · 데몬이 `supportsLookup: true`를 알리면 같은 동작의 결과는 원래 요청 번호와 내용으로 `Lookup`에서만 확인한다. 진행 중이면 기다리고 본문이나 처리 기록이 없으면 재실행 없이 `result_unknown`을 답한다. 앱에서는 최초 요청 후 10분이 지났거나 데몬이 바뀌거나 조회를 지원하지 않으면 전송 전에 결과 불명으로 처리한다. 결과를 모르면 관련 상태를 다시 읽는다. 예전 클라이언트는 `Request`를 쓰며 만료 후나 데몬 재시작 뒤에는 같은 번호를 새 요청으로 받을 수 있다.
- **결과 확인과 새 요청** · 터미널 지시는 초안에 남은 번호로 [전송 결과 확인]을 눌러 읽기만 한다. 실행 화면은 같은 연결 클라이언트에서 대상을 바꾸거나 화면을 닫아도 진행 중인 요청과 미확정 번호를 구분한다. 상태를 읽은 뒤 [새 요청으로 전환]을 눌러 해당 번호만 해제한다. 비밀 설정은 이름·동작별로 상태를 보관하고 과거 성공을 조회해도 그 뒤 요청의 번호를 지우지 않는다.
- **빠른 캡처 확인** · 창에서만 호출하는 읽기 요청 `notes.capture_status`는 설정의 받은 글 노트 경로와 비슷한 본문 유무만 돌려준다. 노트를 만들거나 수정하지 않는다. 같은 글이 있어도 특정 요청의 성공으로 판정할 수 없어 사용자가 직접 새 저장을 선택해야 한다. 미확인 본문의 식별값은 캡처 창의 세션 저장소에 보관한다. 새 저장 준비는 같은 연결·편집 버전에서만 유효하다.
- **에이전트 작업 시작** · `agents.start`는 별도로 처리한다. 화면이 정한 요청 번호(`requestId`)와 요청 내용의 해시를 작업과 함께 DB에 저장하므로, 시간이 지났거나 데몬이 다시 시작했거나 작업이 끝났어도 같은 번호는 그 작업을 답한다. 내용이 다르면 `agents.request_reused`다. 시작 결과를 받지 못한 앱은 도구를 다시 시작하기 전에 `agents.started`로 그 번호의 작업 ID와 요청 내용의 해시가 같은지 확인한다. 내용이 같으면 그 작업을 열고 다르면 초안을 남기고 [열기]를 보인다. 작업이 없는 인계는 받는 도구와 비밀을 다시 확인하고, 글이 바뀌면 사용자가 다시 눌러야 보낸다.
- **문구:** `app/src/rpc/messages.ts`는 `{ [C in RpcErrorCode]: Message | ((detail) => Message) }` 객체 리터럴이다. 빠진 키와 남는 키가 모두 컴파일 오류가 된다.

### 5.4 브리지와 Tauri 연결

- Windows 앱은 `wsl.exe -d <distro> --exec <home>/.local/share/devbox/bin/devbox bridge --instance <i>`를 `CREATE_NO_WINDOW`로 띄운다. 앱 프로세스당 하나이고, 모든 창이 공유한다.
  - 실측 성능: 64B 왕복 p50 0.16ms·p99 0.25ms, 처리량 77–93 MiB/s, 8MiB 무작위 바이트 왕복 일치(PL-8).
  - 브리지는 시작하자마자 고정 표지 바이트열(`DEVBOX-BRIDGE/1\n`)을 먼저 보낸다. 앱은 이 표지가 없으면 출력을 `wsl.exe` 자체 오류(UTF-16LE 현지화 문장)로 보고 오류 코드(`WSL_E_*`)로 판정한다(PL-위험4).
  - `wsl.exe` 자식은 Job Object(`KILL_ON_JOB_CLOSE`)에 넣어 앱이 죽어도 정리되게 한다.
- `crates/mux`(플랫폼 독립):
  - 프레임 경계·헤더 읽기, 창 ↔ 채널 배정, 재연결(0.2·0.5·1·2·5초), 연결 상태 이벤트를 맡는다.
  - 창마다 Tauri `ipc::Channel`을 등록한다. 브리지를 다시 열면 창 등록은 유지하고 브리지 번호와 창별 전송 채널 번호를 새로 부여한다. 모든 채널 열기 요청을 먼저 큐에 넣고 창에 알린다.
  - 앱은 창 등록 번호와 브리지 번호가 모두 일치할 때만 전송 큐에 쓴다. 창은 현재 채널의 프레임만 받고, 브리지 교체 안내가 끊김 안내보다 먼저 도착해도 이전 연결을 끝낸 뒤 새 `Hello`에 대한 `Welcome`을 기다린다.
  - 끊긴 창은 2초 뒤 자기 창의 등록 상태를 조회하고, 그대로 끊겨 있으면 5초 간격으로 확인한다. 연결이 열리거나 창 등록이 끝나면 조회를 중단한다. 연결 안내를 놓친 유휴 창도 이 조회로 복구한다.
  - 새 메서드를 추가해도 Tauri 코드는 바뀌지 않는다.
- 끊긴 동안 화면은 마지막 데이터를 "마지막 갱신 hh:mm"과 함께 유지한다. 문서 편집은 계속할 수 있다(§8.4).

### 5.5 화면 쪽 상태 갱신 규칙

- 서버 상태는 TanStack Query로 관리한다. 화면 코드는 생성된 `Methods`·`Topics` 타입을 쓰는 공용 훅 `useRpcQuery(method, params)`·`useRpcMutation(method)`·`useTopicInvalidation(topic, keys)`·`confirmPolicy(method)`(03b Task 18)로만 서버 데이터를 다룬다. 메서드별 훅은 생성하지 않는다.
- **rev 규칙:**
  - R4: 조회 결과와 `*.changed` 이벤트는 `rev`를 담는다. DB 상태는 커밋 순번, 메모리 상태는 데몬 카운터다. `daemonId`가 바뀌면 캐시 전체를 버린다.
  - R5: 캐시의 rev가 이벤트 rev 이상이면 이벤트를 무시한다. mutation 응답으로 캐시를 쓸 때(`setQueryData`)는 응답 rev가 캐시 rev보다 클 때만 쓴다. 응답과 이벤트의 도착 순서에 의존하지 않는다.
  - R6: 재연결 순서는 `Welcome` → 구독 재등록 응답 대기 → 활성 쿼리 전부 다시 조회다.
  - R7: 데몬은 커밋 뒤에만 이벤트를 낸다.
  - R8: 관찰 시각(`observedMs`·`lastSyncedMs` 등)만 바뀐 상태는 rev를 올리지 않고 `*.changed`도 내지 않는다. 관찰 시각은 상태 표시용 별도 필드로만 보낸다(CV-F07).
- **예외: 대화.** 대화의 항목과 상태는 공용 훅이 아니라 작업마다 하나인 `Feed`가 읽는다(`app/src/features/agents/chat/feed.ts`). 화면이 행마다 알림을 받아, 글 한 조각에 그 행 하나만 다시 그리려는 것이다. `agents.timeline`·`agents.conversation`을 따로 조회하지 않는다.
- `agents.timeline`에 `afterChange`와 함께 보낼 수 있는 `resume`은 창이 가지고 있는 열린 본문 최대 16개의 위치(`position`)·마지막 조각 번호(`part`)·보유한 본문의 UTF-8 바이트 수(`bytes`)·`continuation`이다. 데몬 재시작이나 재생, 대화 세대·본문·순서 변경 없이 최근 64개 조각 안에서 이어질 때만 `afterPart` 뒤의 글을 보낸다. 나머지는 전체 행으로 읽으며 창도 조각을 합치기 전 같은 기준인지 확인한다. 대화 기록의 추가 위치 정보는 선택 사항이며 이를 읽지 못해도 원문을 읽는다.
- 폴링은 기본적으로 쓰지 않는다. 이벤트 원천이 없는 관찰 대상(포트·프로세스·WSL 자원)만, 화면이 보일 때 2–5초 간격으로 조회한다. 창을 트레이로 닫거나 최소화한 동안은 보이지 않는 것으로 보고, 다시 보이면 곧바로 한 번 조회한다.
- 실행 목록(`runtime.overview`)은 `runtime.changed`가 올 때(1초에 한 번까지) 읽고, 읽지 못한 프로젝트가 있을 때만 30초마다 다시 읽는다. 실행 목록이 보이는 동안 `runtime.containers`는 5초, `observe.units`는 10초마다 읽는다. 상태줄의 `observe.port_list`는 3초이며 그 안의 컨테이너 포트는 30초 안에 읽은 것(`containers: "recent"`)을 쓴다. 컨테이너 포트는 실행 목록이 보이면 10초 안에, Devbox가 시작·중지·재시작한 뒤에는 3초 안에 다시 읽는다. [포트 목록]이 보이면 `containers: "now"`로 읽어 3초마다 새로 읽는다(2초 안에 읽은 답은 다시 쓴다). 목록을 접거나 보이지 않으면 읽지 않는다.

### 5.6 dev-gateway

- `devbox dev-gateway --instance dev --port 1451`: 127.0.0.1에만 연다.
- 시작할 때 무작위 토큰을 출력하고, `Origin`이 `http://localhost:1450`(화면 개발 서버, strictPort)일 때만 받는다.
- WebSocket 하나 = 채널 하나로 프레임을 중계한다.
- 개발과 L3 E2E에서만 쓴다.

## 6. Windows 앱

### 6.1 책임

| 기능 | 구현 |
|---|---|
| 식별자·폴더 | identifier `io.github.jihoon22lee.devbox`(v0.9.0의 `com.devbox.v08.*`와 겹치지 않음). 설치는 NSIS 사용자 단위 기본 폴더, 앱 데이터는 `%LOCALAPPDATA%\io.github.jihoon22lee.devbox\`. 수용 검증용 `accept` 채널(S2 Task 15c)은 identifier `io.github.jihoon22lee.devbox.accept`와 별도 이름·폴더·프로토콜(`devbox-accept://`)·자동 시작 항목을 쓰고 WSL 인스턴스 `accept`에 붙는다. 실사용 채널(prod)과 동시에 설치·실행돼도 서로의 자원을 바꾸지 않는다 |
| 창 | 메인 창 + 분리 창(터미널·에이전트 상세·에이전트 격자·노트·요청) + 빠른 캡처 창 + 명령 팔레트 오버레이. 기본 크기는 작업 영역의 80%(최대 1600×1000, 최소 1180×760), 최소 960×600 |
| WebView2 | 브라우저 가속키를 끈다(`AreBrowserAcceleratorKeysEnabled=false`: Ctrl+P 인쇄, F5 새로고침, Ctrl+± 확대 차단). 확대는 앱 UI 배율로 처리 |
| 트레이 | 열기·빠른 캡처·활동 일시중지·실행 요약(에이전트 n, 서비스 n)·종료. 처음 창을 닫으면 "트레이에서 계속 실행됩니다"라고 알림 |
| 전역 단축키 | `tauri-plugin-global-shortcut`. §8.5. 등록에 실패하면 트레이·설정에 표시 |
| 알림 | Tauri 알림 플러그인은 데스크톱에서 클릭 이벤트를 주지 않는다(PL-7). 그래서 `crates/win`이 WinRT `ToastNotification`을 직접 띄우고, 클릭은 protocol activation(`devbox://agents/<id>`) + `tauri-plugin-deep-link` + single-instance로 기존 창의 해당 화면을 연다. 같은 작업은 tag로 교체, 동시에 여러 개는 묶음, [열기] 버튼. 작업 표시줄 오버레이 배지(입력 대기 수)와 `FlashWindowEx`(방해 금지 모드 대비). Windows 토스트는 설치본(AUMID 등록)에서만 동작하므로, 개발 실행에서는 배지·깜빡임·앱 안 알림 센터로 확인한다 |
| 자동 시작 | `tauri-plugin-autostart`. 첫 실행에서 묻고 기본 켬 |
| 단일 인스턴스 | `tauri-plugin-single-instance`. 두 번째 실행은 기존 창을 활성화 |
| 활동 수집 | `crates/win`: `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` + 제목 변경 + `GetLastInputInfo`. 개인정보 규칙을 Windows 쪽에서 먼저 적용한 뒤 보낸다(§6.2). 연결이 끊긴 동안은 앱 메모리에 최대 1,000건 보관하고, 넘치면 버리고 버린 수를 표시 |
| 외부 열기 | VS Code/Cursor(`code --remote wsl+<distro> <path>`), 탐색기(`\\wsl.localhost\<distro>\...`), Windows Terminal(`wt.exe -p <profile> -d <path>`), 브라우저 |
| 파일 선택 | 화면 안 WSL 폴더 선택기(데몬 목록 조회). 필요하면 Windows 대화상자로 `\\wsl.localhost` 경로를 받아 변환 |
| 업데이트 | §10. 진행 상태는 앱이 소유하고 모든 창에 알린다 |
| 첫 실행·복구 | §6.5 |

### 6.2 활동 수집의 개인정보 규칙

- 규칙(프로세스 제외·제목 마스킹/치환·정규식)은 데몬 설정에 저장한다. 앱은 연결할 때 받아 캐시한다.
- 규칙을 받지 못했거나 정규식 컴파일에 실패하면 **제목을 보내지 않는다**(fail-closed). 앱 이름과 시간만 보낸다.
- 일시중지 중에는 보내지 않는다. 동의 전에는 수집기를 시작하지 않는다. 동의를 철회하면 대기열을 비운다.
- v0.9.0 Knowledge의 활동 수집이 켜져 있으면, 첫 실행에서 한쪽만 켜도록 안내한다.

### 6.3 비밀

- 비밀 값은 `devbox.db`에 XChaCha20-Poly1305로 암호화해 저장한다. AAD는 `secret_id | key_id`.
- **데이터 키 생성:** 32바이트 무작위. 첫 설정 때 만든다.
  - DPAPI(CurrentUser)로 봉인한 blob을 `~/.local/share/devbox/<i>/keys/data.key.dpapi`에 둔다.
  - 지문 `key_id`를 DB에 기록한다.
- **키 사용:**
  - 데몬이 시작할 때 interop으로 `powershell.exe -NoProfile -NonInteractive`를 띄워 blob을 표준 입출력으로 풀고, 키는 메모리에만 둔다.
  - interop이 안 되는 환경(S0a 확인 결과에 따름)에서는 Windows 앱이 연결 직후 대신 풀어 `secrets.unlock`으로 전달한다. 그 전까지 비밀이 필요한 동작은 `secrets_locked`를 반환한다.
- **복구:**
  - 첫 설정 때 `devbox secrets export-key`로 복구 문자열을 보여 주고 보관을 권한다.
  - 키를 풀 수 없거나(`key_id` 불일치) DPAPI가 실패하면 `secrets.key_mismatch`를 한 번 알리고, "복구 문자열 입력" 또는 "비밀 다시 입력"을 제공한다.
  - 이런 경우는 다른 PC로 WSL을 옮기거나, Windows를 재설치하거나, 계정 비밀번호가 재설정된 경우다.
- **비밀이 나가지 않는 곳:** 파일(`.devbox/`·`~/.config/devbox/`)·로그·프로세스 인자·MCP 응답에 평문으로 나가지 않는다.
  - 실행 시에는 래퍼가 환경 변수로만 주입한다.
  - 파일에는 `{{secret:<이름>}}` 참조만 둔다.
  - 비밀 이름 목록은 설정 파일로 두 PC가 공유하고, 값이 없는 PC에서는 "이 PC에 값 없음 · 입력"을 표시한다.
- DPAPI 봉인으로 확정했다(2026-10-08 Q1). 0600 키 파일 방식은 만들지 않는다.

### 6.4 WebView

- CSP: `default-src 'self'`.
- 노트 [읽기]와 문서 미리보기는 데몬에서 `pulldown-cmark` + `ammonia`로 살균한 HTML을 받는다. 노트 [편집]은 CodeMirror가 글 자체에 장식과 위젯을 그린다. 본문 HTML은 넣지 않는다. 그림의 바이트를 읽고 다이어그램을 그릴 때는 세 화면이 같은 함수와 제한을 쓴다.
- 대화 답변의 Markdown은 화면이 글에서 React 요소로만 그린다. 글 속의 HTML은 글자 그대로 보인다. 주소는 http·https만 앱 밖에서 열고, 원격 이미지는 불러오지 않는다.
- Mermaid는 `securityLevel: "strict"`로 렌더한다. 원격 이미지는 막는다.

### 6.5 첫 실행과 장애 상태 화면

| 상태 | 화면 | 사용자 동작 |
|---|---|---|
| WSL 미설치 | "WSL이 필요합니다" + 관리자 PowerShell `wsl --install`·PC 재시작 안내 | [다시 시도]. 설계의 [WSL 설치] 버튼·자동 이어서 진행은 구현되지 않음(설계 차이, S6-5 확인) |
| 배포판 여러 개 | 배포판 선택(기본 배포판 미리 선택). 도구 내부용 배포판(`docker-desktop*`·`rancher-desktop*`·`podman-machine*`)은 세지도 보이지도 않는다. 이 PC처럼 Ubuntu + docker-desktop이면 고르기 없이 Ubuntu | 선택 |
| WSL1 배포판 | "WSL2만 지원" + 변환 명령 안내 | [다시 시도] |
| systemd 꺼짐 | `/etc/wsl.conf`에 `[boot] systemd=true`를 넣고 `wsl --shutdown`하라는 안내와 실행 중인 WSL 프로그램이 모두 종료된다는 경고 | 사용자가 직접 수정한 뒤 [다시 시도]. 설계의 [자동으로 켜기]는 구현되지 않음(설계 차이) |
| tmux 없음·3.2 미만 | 별도 연결 화면 상태 없음. doctor 점검(설정 → 앱 진단)이 결과를 보여 준다 | 설계의 [터미널에서 설치]는 구현되지 않음(설계 차이) |
| linger·setup 실패 | "WSL 쪽 설치에 실패했습니다". 원인(실패한 단계·원문·최근 데몬 로그)은 [자세히] 아래에 있다 | [다시 시도][자세히]. [로그 열기][진단] 버튼은 없다(설계 차이). 데몬 상태·로그 위치·점검은 설정 → 앱 진단에서 본다 |
| WSL 쪽 배치·setup 중(연결 시작마다 실행. 설치된 실행 파일의 SHA-256이 같으면 보내지 않는다. 데몬 서비스는 바뀐 것이 있을 때만 재시작) | 진행 표시. 바뀐 것은 unit·환경 파일·`tmux.conf`, 서비스가 실행 중이 아님, 실행 중인 데몬이 지금 배치한 실행 파일이 아님이다. 바뀐 것이 없으면 재시작 단계는 "건너뜀(변경 없음)"이다(S7-O O1a). 배포판 선택도 다시 시작하지 않는다 | — ([다시 시도]·[다시 설정]은 늘 다시 시작한다. §4.6) |
| 데몬 끊김 | 상단 배너 "WSL 쪽 devbox에 다시 연결하고 있습니다 · 마지막 갱신 hh:mm"(첫 연결에서는 5회 실패 전까지 배너가 없다). 터미널 위에는 "다시 연결 중 · 입력 전송 안 됨"을 덮어 표시. 연결 시도가 Welcome 없이 끝나는 일(5초 기한 초과, Welcome 전에 닫힘)이 5회 쌓이면(약 29초로 계산했고 실제 Windows에서는 재지 않았다) Windows 앱의 배너가 "WSL 쪽 devbox가 응답하지 않습니다. [다시 시도]를 누르면 WSL 쪽 devbox를 다시 시작합니다."로 바뀐다 | [다시 시도](`gate_retry`, 데몬 서비스를 강제로 다시 시작). [WSL 재시작][진단] 버튼은 구현되지 않음(설계 차이). 진단은 설정 → 앱 진단이고, 데몬이 응답하지 않아도 그 [다시 설정]은 보인다 |
| 업데이트 설치 중 | 설정 정보·상태 표시줄의 설치 준비 상태 | [설치 준비 취소]. 설치·재실행 실패는 다음 실행 때 원인 안내, 상태 불명은 자동 재시도 없이 설치 프로그램 종료 확인 안내 |
| 비밀 키 불일치 | §6.3 | [복구 문자열 입력][비밀 다시 입력] |
| hook 미연결 | 에이전트 목록 상단 배너 "상태 알림이 연결되지 않았습니다" | [연결 확인](doctor의 hook 점검) |

## 7. 데이터와 설정

설정 파일 네 개(`~/.config/devbox/config.toml`·`config.local.toml`, 프로젝트의 `.devbox/devbox.toml`, Windows 앱의 `settings.json`)의 위치·키·병합 규칙은 [설정 파일 안내](config.md)를 따른다. 아래 표는 설정 파일이 아닌 데이터·상태 위치와 설정 파일 밖의 폴더다.

| 위치 | 내용 | 공유 |
|---|---|---|
| `~/.local/share/devbox/<i>/devbox.db`, `index.db` | §4.4 | PC별 |
| `~/.local/share/devbox/<i>/runs/`, `api-history/`, `webhooks/`, `backups/`, `keys/` | 실행 로그, 본문, 백업, 봉인 키 | PC별 |
| `~/.local/share/devbox/<i>/agent-probe/`, `agent-apart/` | 도구에 대화를 할 수 있는지 물을 때 쓰는 폴더(omp의 확인이 띄운 `omp daemon`의 자리 `omp-daemon/`도), 작업 폴더의 설정 없이 열 때 도구를 띄우는 빈 폴더 | PC별 |
| `$XDG_RUNTIME_DIR/devbox-<i>-agents/` | 대화 호스트의 소켓(폴더 0700, 소켓 0600). WSL이 멈추면 없어진다 | PC별 |
| `~/.local/state/devbox/<i>/logs/` | 데몬 로그 | PC별 |
| `~/.config/devbox/api/` | 개인 API 컬렉션·환경(비밀은 참조만) | dotfiles로 공유 |
| `<프로젝트>/.devbox/api/`, `.devbox/prompts/` | 프로젝트 API 컬렉션, 지시문 템플릿 | Git |
| `~/notes`(설정 가능) | 노트 vault | Git |
| `~/devbox-work/<제목>-<작업 ID 8자>`(prod. 다른 인스턴스는 `~/devbox-<i>-work`) | 독립 폴더 작업의 폴더(0700). 작업을 끝내도 Devbox가 지우지 않는다 | PC별 |
| `%LOCALAPPDATA%\io.github.jihoon22lee.devbox\` | 창 상태, 앱 로그(7일) | PC별 |

- 설정은 파일이 원장이다. 화면에서 바꾸면 해당 파일에 쓴다. DB에는 화면 상태처럼 파일로 둘 필요가 없는 것만 둔다.
- 앱에서 작업을 만들면 "프로젝트 파일에 저장"(기본)과 "이 PC에만 저장" 중 고른다. 같은 ID가 둘 다에 있으면 프로젝트 파일이 우선하고, 화면에 출처를 표시한다. 개인 작업은 저장 위치를 묻지 않고 이 PC의 DB에만 둔다. 이름이 같은 프로젝트 작업과는 서로 가리지 않는 별개의 작업이다.

`.devbox/devbox.toml`의 키와 예시는 [설정 파일 안내](config.md#devboxdevboxtoml)를 따른다.

Windows 작업(`target = "windows"`)의 사본 위치는 config.md에 `<root>\.devbox-v1\`까지만 있다. 그 아래는 소유자 해시·프로젝트 id·`main` 또는 `worktree-<해시>`를 거쳐 `files` 폴더다(S6-1a.3, `crates/runtime/src/windows_copy.rs`).

**저장소 명령 신뢰 확인(2026-10-13 S1 추가 승인)**

프로젝트 등록·clone은 저장소 명령 실행을 승인하지 않는다. `[agent]`의 setup·test·teardown과 `[launch]`의 터미널 명령·에이전트 도구/지시문을 실행하기 전에 경로와 내용을 보여 주고 명시적으로 승인받는다. 승인은 프로젝트의 정규 경로와 `.devbox/devbox.toml`의 전체 내용 digest, 실행 범위 버전에 묶어 데몬 DB에 저장하며, 내용이나 경로·실행 범위가 바뀌면 다시 승인받는다. S1은 실행 범위 버전 1이며, 전체 설정에 S1 실행 정의가 없을 때는 승인이 필요 없다. 아직 실행하지 않는 task/service/schedule 정의는 S1 실행 정의로 세지 않지만 전체 내용 digest에는 포함한다. S2에서 실행 의미를 추가할 때는 명령 미리보기를 확장하고 실행 범위 버전을 올려 재승인받는다.

**실행 범위 버전 2(S2, 2026-10-14 계획 보강).** S2는 `[[task]]`·`[[service]]`·`[[schedule]]`의 명령·실행 위치·환경 변수·대상(Linux/Windows)·의존 순서·쓰는 비밀 이름을 실행 정의에 더하고 `SCOPE_VERSION`을 2로 올린다.
- 승인이 필요한지는 설정에 들어 있는 실행 정의의 최소 범위로 정한다. 범위 1 정의만 있는 설정은 범위 1 이상 승인이면 그대로 유효하고, task/service/schedule 정의가 하나라도 있으면 범위 2 승인이 필요하다. 그래서 S1에서 승인한 프로젝트는 task/service/schedule을 쓰기 전까지 다시 묻지 않는다.
- 데몬은 실행 시작(수동·의존 순서·시작 구성의 서비스·`agents.test`·MCP `devbox_run_task`·예약 실행) 전에 승인을 확인하고 승인된 불변 snapshot의 정의만 실행한다. 비밀은 이름만 미리보기에 보이고 값은 보이지 않는다.
- 예약은 무인 실행이다. 실행 시점에 승인이 없거나 낡았으면 실행하지 않고 `skipped(trust)` 결과를 남기고 알림을 한 번 띄운다. 사용자가 다시 승인하면 다음 예약부터 실행한다. 놓친 예약 처리(`missed=RunOnce`)도 같은 확인을 거친다.
- systemd `Restart=`에 따른 재시작은 처음 승인된 snapshot으로 만든 unit을 다시 띄우는 것이라 다시 확인하지 않는다. 사용자의 수동 재시작·다음 시작은 현재 설정과 승인을 다시 확인한다. 설정이 바뀌면 실행 중인 것은 그대로 두고 화면에 "설정이 바뀌어 다음 시작에 재승인 필요"를 보인다.
- "이 PC에만" 정의와 개인 정의(DB)는 사용자가 devbox 화면에서 직접 입력한 것이라 저장소 내용이 아니므로 승인 대상이 아니다. 개인 것 가운데 예약은 사람이 없는 때 돌므로 따로 확인받는다(아래 "개인 예약의 확인"). 자동 감지 제안은 실행하지 않고, 사용자가 추가할 때 명령을 보여 준다.
- devbox가 `runtime.define`/`undefine`으로 `.devbox/devbox.toml`을 직접 고치면 digest가 바뀐다. 쓰기 직전에 읽은 바이트가 유효한 상태였을 때만(그 바이트의 digest가 필요한 범위로 승인돼 있거나, 실행 정의가 없어 승인이 필요 없었을 때) 쓴 결과 바이트의 digest로 현재 `SCOPE_VERSION` 승인을 같은 DB 쓰기에서 기록한다(사용자가 화면에서 입력한 정의만 더해졌기 때문). 그래서 실행 정의가 없던 프로젝트에 화면에서 첫 작업을 저장해도 방금 입력한 명령의 재승인을 묻지 않는다. 쓰기 직전 바이트가 승인과 다르고 승인이 필요한 상태였으면(밖에서 고침) 기록하지 않고 기존 재승인 흐름을 따른다.
- MCP와 직접 RPC는 승인을 만들 수 없다. 승인은 화면의 확인 대화상자에서만 한다(S1과 같다).
- 이 승인은 정의된 명령에 대한 동의이며, 그 명령이 부르는 `package.json` 스크립트·Makefile 내용까지 승인하는 것은 아니다(S1의 Git hook 한계와 같은 범위).

**개인 예약의 확인(1.1.0)**

- 개인 예약은 "예약 사용" 창에서 확인한 뒤에만 돈다. 창이 보인 내용의 요약값(SHA-256)을 `confirmed_digest`에 두고, 예약한 시각마다 지금 내용의 요약값과 비교해 같을 때만 실행한다. 다르면 실행하지 않고 `skipped(trust)`로 남기며 알림을 한 번 띄운다. 다시 확인하면 그다음 시각부터 실행한다.
- 요약값에 드는 것: 예약의 이름·작업·예약 식·시간대·놓친 예약, 그리고 실행하는 순서대로 단계마다 종류·이름·명령·폴더·환경 변수·비밀 이름·선행 작업·서비스 설정(재시작·포트·준비 대기).
- 들지 않는 것: 명령이 부르는 파일의 내용, 비밀 값, 셸 환경 변수, 시간대를 비웠을 때 이 PC의 시간대, 이미 실행 중이어서 다시 쓰는 선행 서비스가 시작할 때의 명령. 창이 이것을 알린다.
- 확인(`runtime.schedule_use`)은 앱 채널에서만 받는다. 화면이 읽은 요약값을 함께 보내고, 그사이 내용이 바뀌었으면 거절한다. MCP와 CLI는 확인할 수 없다.

확인 화면뿐 아니라 직접 RPC와 내부 호출에서도 데몬이 승인을 강제한다. digest 계산과 해석은 한 번 읽은 동일한 바이트를 사용하고, 한 작업은 승인된 불변 설정 snapshot만 실행한다. 복합 시작 구성의 터미널과 에이전트도 같은 snapshot을 사용한다. 저장소 명령을 실행하는 경로에서는 자원 생성·종료·삭제 전에 신뢰를 확인하며, 변경된 teardown이 승인되지 않았다면 작업 폴더와 브랜치를 보존하고 오류를 남긴다. 승인은 명령 정의에 대한 동의이며 worktree·systemd scope나 외부 스크립트의 sandbox를 의미하지 않는다.

이 승인은 `.devbox/devbox.toml`에 정의된 실행 명령에 적용된다. 사용자가 확인한 PR·병합·rebase는 기존 Git hook 설정을 따르며, hook 내용은 이 승인에 포함되지 않는다. 저장소 전체에 대한 실행 차단이나 sandbox를 제공하지 않는다. 복제·작업 폴더 생성 중 암묵 실행되는 checkout hook은 별도로 차단한다.

화면의 사전 조회는 데몬의 실제 동작 분기에 따라 승인 필요 여부를 안내한다. 자동 정리를 끈 병합/PR, inline 세션 종료, 브랜치만 정리하는 경우처럼 `.devbox/devbox.toml`에 정의된 명령이 실행되지 않으면 승인 창을 생략한다. 이 안내는 실행 권한을 부여하지 않으며, 실제 mutation은 현재 상태를 다시 검사하고 필요한 승인 snapshot을 확보한다.

**지난 대화 보관**

보관 기간은 인스턴스의 DB에만 둔다. 기본은 직접 지울 때까지다. 30·90·180일 중 더 짧은 기간을 고르면 끝낸 시각부터 세어 지금 지울 수 있는 수를 보여 준다. 저장 직전 이전 값이 바뀌거나 수가 늘면 다시 묻는다. 데몬은 기동 5분 뒤부터 한 시간마다 하루가 지났는지 본다. 자동 삭제는 작업 폴더·브랜치가 남았거나 이를 확인할 수 없는 기록을 건너뛴다.

## 8. 화면

### 8.1 프레임과 범위

```
┌──────────────────────────────────────────────────────────────────────────┐
│ ▣ devbox [devbox ▾ · main] [+ 새 터미널▾] ⌕ 명령·검색 (Ctrl+Shift+P)  🔔2 ● │ 제목 표시줄 36px
├────┬─────────────────────┬───────────────────────────────────────────────┤
│ 에 │ (섹션별 목록)         │                                               │
│ 터 │                     │ 탭 │ 탭 │ +                              ◫ ⬓     │
│    │                     │  칸                    │  칸                  │
│ 실 │                     │                                               │
│ 소 │                     ├───────────────────────────────────────────────┤
│ 노 │                     │ 터미널 │ 로그 │ 문제 3          하단 패널(접기)  │
│ 도 │                     │                                               │
│ ⚙  │                     │                                               │
├────┴─────────────────────┴───────────────────────────────────────────────┤
│ 데몬 ● · 에이전트 3(입력 대기 1) · 실행 2 · 포트 5173,8080 · WSL 6.1/20GB    │ 상태 표시줄 24px
└──────────────────────────────────────────────────────────────────────────┘
```

- **활동 막대(48px):** 에이전트·터미널·실행·소스·노트·도구(Ctrl+1–6), 아래에 설정. 섹션은 왼쪽 목록만 고른다.
  - 아이콘 + 툴팁 + 배지(입력 대기·실패·변경 수).
  - 시작 화면은 마지막으로 쓴 섹션이고, 처음 실행할 때는 에이전트다.
- **목록 영역:** 기본 260px, 크기 조절, Ctrl+Shift+B로 접기.
- **하단 패널:** 터미널·로그(출처 선택·고정)·문제 세 탭. Ctrl+\`로 토글. 소스·노트 섹션에서는 기본으로 닫혀 있다.
- **상태 표시줄:** 데몬 연결, 에이전트·실행 요약, 포트, WSL 메모리. 클릭하면 해당 화면.
- **제목 표시줄:**
  - 프로젝트 전환기(Ctrl+Shift+O)를 연다. 전환기의 첫 두 행은 [전체]와 [미연결]이고, 그 아래는 프로젝트 카드(브랜치·변경 수·실행 중 서비스·포트·에이전트·최근 노트)와 [시작 구성 실행]을 보여 준다.
  - [새 터미널]과 그 메뉴(홈에서 열기·폴더 선택·프로필·기존 zellij 세션에 붙기)는 모든 섹션에 있다.
  - 명령 팔레트 입구, 알림 센터(🔔), 데몬 연결 점(●, 초록 연결·노랑 재연결 중·빨강 끊김)이 있다.
  - 배포판 이름은 툴팁으로 보여 준다.
- **뒤로·앞으로:** Alt+←/→, 마우스 4·5번 버튼.
- **본문:** 주 창의 본문은 하나이고 탭과 칸이다(`app/src/workbench/`). 칸 하나는 대상 하나를 보이고 한 대상은 창 안에 칸 하나만 가진다. 사용자가 고른 대상은 `openTarget`, 알림·딥 링크·다른 창이 보낸 대상은 `openFromOutside`, 닫기는 `closeTargets`로만 배치를 바꾼다. 보이는 탭만 마운트한다.
- **분리 창:** "새 창으로"를 누르면 별도 창으로 연다. 저장한 배치를 읽지도 쓰지도 않고, 주 창에서 열 것은 `openMain`으로 넘긴다.
- **창 크기에 따른 접기:** 1100px 미만이면 목록 영역, 760px 높이 미만이면 하단 패널을 자동으로 접는다. 본문은 기본 창에서 화면의 65% 이상을 가진다.
- **범위 규칙:**
  - 조회 범위는 목록만 바꾼다. 범위를 바꿔도 칸이 열리거나 닫히거나 옮겨지거나 다시 붙지 않고, 다른 프로젝트의 대상을 열어도 범위는 그대로다.
  - 에이전트·알림·상태 표시줄은 모든 프로젝트를 보여 주고, 필터 칩으로 좁힌다.
  - 터미널 목록은 조회 범위(전체·미연결·프로젝트)를 따른다.
  - 실행 목록은 전체에서 프로젝트와 개인 실행을 함께 보인다. 미연결에서는 개인 실행과 프로젝트에 속하지 않는 컨테이너·사용자 서비스를 보인다. 두 범위에서 새 작업을 추가할 때 처음 값은 개인이다. 개인 작업은 이 PC의 WSL에서만 실행한다. 외부 사용자 서비스와 타이머는 조회만 한다.
  - 소스는 고른 프로젝트를 따른다. 노트는 프로젝트와 관계없이 보관함 전체에서 찾는다.
  - 에이전트 검토는 전역 프로젝트 맥락을 바꾸지 않고 상세 안에서 한다.

### 8.2 섹션별 화면

섹션은 왼쪽 목록을 정하고, 본문 열은 그 섹션에서 여는 칸의 종류다.

| 섹션 | 목록과 칸 | 핵심 동작 |
|---|---|---|
| 에이전트 | 목록에서 [격자]와 [지난 대화]를 연다. 칸에는 작업 상세, 격자, 지난 대화가 온다. [지난 대화]는 끝낸 작업을 도구·위치·기간과 찾는 말로 좁힌다. 맞은 행을 읽기 전용으로 연다. 목록: 긴급순 그룹(답할 일·새 결과·입력 대기 추정·실패·검토 대기·실행 중·준비 중·다음 지시 대기·미룬 작업·닫힘 24시간), 행에 hook 메시지 한 줄. 상세: 머리줄(작업·프로젝트·폴더·브랜치·도구·상태·경과·CPU·메모리·토큰·뒤처짐) + 동작 버튼 + 탭(터미널·파일·변경·커밋·실행·지시. 기준 브랜치가 없는 작업은 커밋·실행이 없고 변경이 폴더 보기다) + 지시 작성란(Enter 줄바꿈, Ctrl+Enter 보내기). 대화로 하는 작업의 [대화] 탭: 머리(설정·문맥·폴더), 대화 목록, 승인·질문 카드, 도구가 띄운 작업, 상태 줄, 예약, 요청 줄, 작성칸. 새 작업 창: 도구·위치(독립 폴더·폴더 선택·프로젝트·작업 폴더)·지시문, 접힌 [자세히]. 처음 위치는 활성 칸의 폴더이고, 없으면 조회 범위가 프로젝트일 때 그 작업 폴더, 아니면 독립 폴더. 초안은 성공할 때까지 남긴다 | 새 작업(Ctrl+Shift+N), 다음 입력 대기로(Ctrl+Shift+J), 이어서 지시, 테스트 실행, 기준 반영, 병합▾·PR·폐기, 세션 끝내기, 프로젝트로 등록, 현재 범위만, 재개, 새 창 |
| 터미널 | 목록: 조회 범위의 터미널(이름·폴더로 찾기). 칸: 셸(tmux 세션), 폴더 보기 | 새 터미널, 분할, 프로젝트 연결 바꾸기, 이 폴더 보기(읽기 전용 파일·변경), 분리 창, 검색, 선택을 변환 도구로 |
| 실행 | 목록: 서비스·작업·예약·정의 없는 실행·컨테이너(Compose 묶음·단독, 범위가 프로젝트면 접힌 '다른 컨테이너')·사용자 서비스. 조회 범위(프로젝트·전체·미연결)는 목록만 바꾸고, 개인 것은 전체와 미연결에 나온다. 읽지 못한 프로젝트는 빈 곳으로 보이지 않고 목록 위에 까닭을 보인다. 목록 위 [작업 추가]·[시스템 상태]와 찾기·상태·유형 필터. 칸: 실행·컨테이너의 로그(가상 스크롤, 시각·스트림 열) + 위쪽 포트·자원 칩, 시스템 상태(포트·프로세스·사용자 서비스·WSL 리소스) | 시작·중지·재시작, 개인 예약 확인([예약 사용]), 로그 검색·필터·소스 병합, 대화에 인용, 포트 열기·점유 종료, 문제 이동 |
| 소스 | 목록 위 [파일 \| 변경 \| 브랜치] 전환. 칸: 파일마다 편집기, 프로젝트마다 Git 도구(비교·커밋 기록·브랜치·충돌 해결) | 파일 편집, stage/commit/push, 충돌 해결, 정리, 미리보기 |
| 노트 | 목록에 노트 찾기, 즐겨찾기·최근·폴더, 태그, 활동(일·주). 본문에 경로 줄, 편집·원문·읽기와 미리보기 분할, 목차와 백링크(좁은 칸에서는 아래). 편집·읽기에는 표와 보드, 행 노트의 본문 위에는 행 속성을 둔다 | 새 노트, 하위 페이지 추가, 일일 기록(Ctrl+Alt+D), 빠른 캡처, 에이전트 작업 만들기, 관련 작업 연결, 새 데이터베이스, 새 행, 기존 노트 추가 |
| 도구 | 목록: API 컬렉션 트리 · 웹훅 · 변환 도구 · 개발 환경 점검. 칸: 도구(요청 \| 응답 2분할, 칸 폭이 760px 미만이면 응답이 아래로, 요청 종류에 맞는 패널만) | 보내기(Ctrl+Enter), 저장, 코드 생성, 가져오기, 응답을 노트에 |
| 검색(칸) | Ctrl+Shift+F로 열리는 통합 검색 탭(노트·코드·파일 이름) | 결과 열기, 저장된 검색 |
| 설정(칸) | 일반·단축키·에이전트(도구 프로필·hook)·실행·노트·활동·비밀·앱 진단·정보 | 다시 설정, 지원 번들, 업데이트 |

**대화의 입력과 설정**

- 처음에는 Enter로 줄을 바꾸고 Ctrl+Enter로 보낸다. [Enter로 보내기]를 켜면 Enter로도 보내고 Shift+Enter로 줄을 바꾼다. 한글 조합 중에는 보내지 않는다. 이 PC의 에이전트 지시 입력란에만 적용한다.
- 답변 중에는 기본으로 전송을 예약한다. [지금 개입]은 지원하는 도구에만 있다. `/` 명령과 `@` 파일 후보를 골라도 글만 넣는다. 붙여 넣은 글은 명령으로 실행하지 않는다.
- 모델·추론·권한 변경과 문맥 압축은 도구가 지원하는 만큼만 제공한다. 권한을 넓힐 때는 다시 묻는다. 고른 설정은 다음 지시부터 적용하거나 같은 대화를 다시 열어 적용한다. 문맥 사용률은 도구가 현재 크기와 한도를 함께 알려 줄 때만 계산한다.
- [시작 프로필]에는 도구·실행 방식·모델·추론 수준·권한을 둔다. 위치·제목·지시문과 작업 위임은 저장하지 않는다.

**작업 위임**

- 위임은 대화마다 꺼진 채 시작한다. [이어서 하기]도 꺼진 채 남은 횟수만 이어받는다. 맡은 작업의 승인과 질문에는 사용자가 그 작업에서 직접 답한다.
- 대화 머리의 [작업 위임: 꺼짐]과 새 작업 창 [자세히]의 [설정…]에서 같은 창을 연다. 이 대화에 한해 도구 프로필, 모델·추론 수준·권한과 위치를 묶은 대상을 여덟 개까지 허용한다. 대화 도중에 처음 켜면 도구를 다시 연다.
- [맡긴 작업] 띠는 줄기의 사용 횟수와 실행 수를 보인다. 펼치면 이 대화가 맡긴 작업별 상태와 위치가 나온다. 질문이 오면 저절로 펼친다. [요청 보기]는 자식의 카드를 열고 자식 머리의 [열기]는 맡긴 대화로 돌아간다.
- 이전 버전에서 같은 줄기의 위임 사용 기록이 갈라져 총횟수를 확정할 수 없으면, 이미 설정한 위임과 자식 목록 응답에 `budgetUncertain`을 표시한다. 창은 해당 부모의 횟수를 전체로 표시하지 않는다. 새 위임과 도구의 추가 지시를 거절하고 조회·중단·위임 해제는 허용한다. 사용자가 직접 맡긴 작업을 다시 깨울 때는 같은 줄기에서 사용 중인 자리를 합산한다.
- 부모 턴이 끝나면 아직 받지 않은 소식을 보인다. [지시에 넣기]는 가린 답을 초안에 넣는다. 같은 번호의 같은 답은 창이 둘이어도 한 번만 넣는다. [닫기]는 소식만 치운다. 어느 쪽도 부모의 턴을 열지 않는다.

**터미널**
- 새 터미널의 시작 폴더는 고른 폴더, 활성 칸의 실제 폴더, 조회 범위인 프로젝트의 폴더, WSL 홈 순서로 정한다. 분할은 나누는 칸의 폴더를 쓴다. zellij 연결은 폴더를 정하지 않는다.
- 새 셸은 누른 때의 조회 범위가 프로젝트면 그 프로젝트에 연결한다. 전체와 미연결이면 연결하지 않는다. [홈에서 열기]는 늘 연결하지 않은 셸을 홈에서 연다.
- 기준 셸이 끝났거나 폴더를 쓸 수 없으면 만들지 않고 [폴더 다시 선택] 창을 연다.
- 조회 범위를 바꿔도 열린 셸 칸은 그대로이고 다시 붙지 않는다. 범위는 목록이 보이는 셸만 정한다.
- 한 셸은 한 곳(셸 칸·에이전트 작업 칸·하단 패널)에만 붙는다. 마지막에 사용자가 연 곳이 갖고, 나머지는 어디 있는지 알리고 [여기서 보기]를 둔다.
- 하단 터미널은 프로젝트마다 하나이고, 전체와 미연결은 연결 없는 셸 하나를 함께 쓴다.
- 프로젝트 연결을 바꾸면 표시와 묶음만 바뀌고 프로세스는 그대로다. 에이전트 터미널과 시작 구성이 연 터미널은 바꾸지 않는다. 연 방법을 모르는 옛 터미널은 확인을 받는다.

### 8.3 디자인 시스템 (`app/src/ui`)

**토큰(CSS 변수, 의미 기반, 다크·라이트 두 벌, 시스템 설정 따르기 옵션)**
- 배경 4단계, 표면, 경계 2단계, 글자 3단계
- 강조, 상태(성공·경고·위험·정보·진행), 선택·포커스 링, 그림자 2단계
- 행 높이(24·28·32), 컨트롤 높이(24·28·32)

**크기·글꼴·아이콘**
- 간격은 4px 격자다.
- 글자 크기는 12·13·14·16·20·24이고, 본문은 13px이다.
- 모서리는 4·6·8이다.
- 글꼴은 Pretendard Variable(OFL, 포함)이다.
- 코드 글꼴은 Cascadia Mono → D2Coding(OFL, 포함)이다. 한글 셀 폭을 맞추기 위해서다. xterm은 `addon-unicode11`을 쓴다.
- 아이콘은 lucide-react다. 상태는 색 + 모양(아이콘)으로 구분한다.

**컴포넌트:** Radix Primitives 위에 CSS Modules로 스타일을 입힌다. 필요할 때 만들고, S1에서 쓰는 것부터 만든다.
- 기본: Button·IconButton·Toolbar(넘침 메뉴)·Tabs·SplitPane·Tree·VirtualList·DataTable(가상 스크롤·고정 헤더)
- 대화·알림: Dialog·ConfirmDialog·Popover·Menu·ContextMenu·Tooltip·Toast(되돌리기)·Banner·NotificationCenter
- 표시: Badge·StatusDot·Kbd·EmptyState·ErrorState·Skeleton·Progress·PathLabel·Timeline
- 입력: Field·TextArea(자동 높이)·Select·ChoiceMenu(설명이 붙는 선택 목록)·Combobox·Checkbox·Radio·Switch·SegmentedControl·KeyValueEditor
- 복합: CommandPalette·DiffView(공용)·TerminalView(연결 상태 덮개 포함)

**상태 표시:** loading(300ms 넘을 때만 스켈레톤)·empty(주 동작 하나)·error(제목 + 다음 행동)·stale(마지막 갱신 시각)·disconnected·forced-colors 대응·reduced-motion 존중.

**편집기·터미널 테마:** CodeMirror·xterm·diff 색을 같은 토큰에서 만든다. 테마 모듈은 하나다.

### 8.4 상태 관리와 문서 모델

- **서버 데이터:** TanStack Query(§5.5).
- **화면 상태:** 영역별 Zustand store. 칸이 숨거나 다시 마운트되어도 남아야 하는 값은 저장소·문서 세션·`useKept`에 두고 컴포넌트 상태에 두지 않는다. 칸을 닫으면 `useKept`의 값은 잊는다.
- **배치:** 탭·칸의 배치는 store 하나(`workbench/store.ts`)가 갖고 주 창이 `localStorage`의 `devbox.workbench`(버전 1)에 저장한다. 임시 탭과 빈 칸은 저장하지 않는다. 읽지 못하는 값은 옮겨 두고 알린다. 옛 배치(1.0.5의 터미널 배치와 현재 프로젝트의 파일 탭·실행)는 새 키가 없을 때 한 번 가져오고 옛 키는 읽기만 한다. [프로젝트별 작업 환경 기억]을 끄면 셸 칸만 저장한다.
- **대상을 여는 길:** `openTarget`(사용자), `openFromOutside`(알림·딥 링크·다른 창. 대화상자·메뉴가 열려 있거나 한글을 조합하는 중이면 뒤 탭), `closeTargets`(문서는 저장 선택을 거친다). 사용자가 방금 한 동작만 초점을 옮긴다.
- **문서 한 칸:** 한 문서는 창 안에서 칸 하나만 가진다. 같은 문서를 다시 열면 그 칸으로 가고, 칸을 닫을 때 아래의 저장 선택을 거친다.
- **대화:** 작업마다 `Feed` 하나가 항목과 상태를 갖는다(§5.5). 읽던 자리는 작업마다 `localStorage`에 남긴다(주 창과 분리 창을 따로, 최근 100개). 초안은 창끼리 `localStorage`로 나눈다. 각 창은 Web Locks로 초안과 전송 기록을 읽고 바꾸고 저장하는 동안만 잠근다. 사용자 확인과 RPC를 기다릴 때는 잠금을 푼다. 창은 자기가 바꾼 작업의 것만 쓰고, 다른 창의 변경은 자기 글이 앞서 저장된 것과 같고 한글을 조합하는 중이 아닐 때만 받는다. 전송 결과를 받으면 보낸 초안의 버전과 첨부한 항목을 대조해 그때 보낸 것만 비운다. 다른 창이 저장한 초안을 보지 못한 채 입력했으면 두 글을 함께 저장한다. 전송할 본문과 보관한 글을 분리하고, 한글 조합을 취소하면 이미 전송된 글을 되살리지 않는다. 예약을 고칠 때는 처음 열었던 버전과 비교하고 두 창에서 고친 글을 각각 보관한다.
- **라우팅:** TanStack Router(타입 있는 경로). 분리 창은 자기 경로(`/popout/…`)를 별도 창에서 연다.
- **문서(노트·코드 파일):** 공통 `DocumentStore`가 소유한다.
  - **편집 lease:** 같은 문서는 데몬의 편집 lease를 가진 한 창에서만 편집한다(`documents.claim{path} → {leaseId, rev, text, journal?}`). 다른 창은 읽기 전용으로 보여 주고 [여기로 가져오기]를 제공한다. 저장과 저널 쓰기는 `leaseId`와 `baseRev`로 CAS한다.
  - **문서 필드:**
    - `key{rootId, realRelPath}`, `leaseId`, `diskRev{hash, size, mtimeNs, ino}`
    - `editSeq`, `savedSeq`, `inflight{seq, baseRev}`, `journalSeq`
    - 문서별 `EditorState`(undo 포함), `policy`
  - **undo:** 문서를 바꿀 때 `view.setState()`로 그 문서의 `EditorState`로 전환한다. 텍스트만 교체하지 않는다(AU-K1).
  - **노트 편집기**는 Markdown 하나를 쓴다. 처음에는 [편집]으로 연다. [편집]과 [읽기]의 기본 본문 폭은 76자다. 창을 닫을 때까지 노트마다 보기를 기억한다. 마지막에 고른 보기와 [넓게 보기]는 이 PC에만 남는다. [편집]·[원문]은 같은 상태에서 `layerSlot`의 확장만 바꾼다. [읽기]에서도 편집기를 유지하며 체크 상자는 원문의 한 글자를 바꾼다. 보기와 접기는 글을 바꾸지 않는다. 편집 확장에서 오류가 나면 안전망이 그 노트만 같은 글의 [원문]으로 돌리고 저장을 이어 간다.
  - **바깥 글**은 서로 떨어진 변경으로 나누어 한 번에 반영한다. 큰 변경은 같은 앞뒤를 빼고 가운데를 한 번에 바꾼다. 조합 중에는 변경을 보관하고 그동안 친 글에 맞춰 위치를 옮긴 뒤 조합이 끝나면 반영한다.
  - **`DocumentPolicy`:**
    - 저장: 노트는 1초 자동, 코드는 수동(설정 가능)
    - 저장 뒤: 노트는 링크 색인, 코드는 LSP `didSave`
    - rename: 노트는 링크 재작성, 코드는 이동만
    - 크기 상한: 종류별로 다름
  - **연결이 끊겼을 때:** 편집은 계속한다. 저널은 화면 쪽 임시 저장소(IndexedDB, 문서당 최신 1개)에 두고, 재연결하면 같은 `baseRev`로 저장한다.

**노트 안의 데이터베이스**

- 열·선택지·보기(필터와 정렬 포함)는 정의 페이지 본문 최상위의 `devbox-db` 코드 블록 하나에 JSON으로 둔다. 처음에는 [전체] 표와 [상태별] 보드를 만든다. 상태는 할 일·진행 중·완료다.
- 표의 한 행과 보드의 카드 하나는 같은 Markdown 노트다. 한 노트는 한 데이터베이스에 속한다. 파일 첫머리의 `---` 사이에 속성을 `이름: 값`으로 적는다. 화면의 이름을 바꿔도 저장한 키와 선택지 값은 그대로 둔다([파일 예시](guide.md#데이터베이스)).
- `devbox-row: 데이터베이스ID/행ID`로 소속과 행을 식별한다. 행 ID가 아직 없으면 `devbox-row: ops`처럼 데이터베이스 ID만 적어도 된다. 앱에서 속성 값을 처음 고칠 때 행 ID도 함께 붙는다. 속성 키와 선택지 값은 글자로 시작하며 `true`, `false`, `yes`, `no`, `on`, `off`, `null`, `y`, `n`은 대소문자를 바꿔도 쓸 수 없다. 속성 키에는 `title`, `tags`, `aliases`, `cssclasses`와 `devbox-`로 시작하는 이름도 쓸 수 없다.
- 편집과 읽기는 같은 React 화면을 한 곳에만 붙인다. 문서 ID가 같으면 호스트를 옮겨서 쓰고 스크롤과 초점을 복원한다. 편집 옆 미리보기에는 안내만 둔다. 원문은 파일의 글을 모두 보인다.
- CodeMirror의 닫힌 블록은 화살표로 들어가고 Esc로 빠져나온다. 거르개는 블록 전체를 고른 삭제는 허용하고 일부만 바꾸거나 경계의 줄바꿈을 없애는 입력은 막는다. 행 속성을 위에 보인 동안에는 앞부분을 본문 선택·복사·잘라내기에서 뺀다. 되돌리기로 복원한 선택도 본문에서 시작한다.
- 칸의 한글 조합이 끝날 때까지 그리는 위치와 편집 대상을 유지한다. 바깥 변경은 조합 뒤에 반영하고 행 속성의 바깥 변경은 본문 되돌리기에 넣지 않는다. 저장을 기다리는 값과 거절된 초안은 창에서 원래 행과 속성에 묶어 둔다. 사용자가 다시 확인하기 전에 같은 쓰기를 되풀이하지 않는다.

**DocumentStore 상태 기계**

| 상태 | 이벤트 | 동작 | 다음 상태 |
|---|---|---|---|
| Closed | open | `documents.claim` | Loading |
| Loading | 저널 없음 | 디스크 내용 로드 | Clean |
| Loading | 저널 있음 | 저널과 디스크 비교 표시 | Recovering |
| Loading | 이진·비 UTF-8·상한 초과 또는 lease가 다른 창에 있음 | — | ReadOnly |
| Recovering | 복원 | `baseRev = diskRev`로 버퍼 적용 | Dirty |
| Recovering | 버림 | 저널 삭제(CAS) | Clean |
| Clean | edit | `editSeq++`, 저널 300ms 예약, auto 정책이면 저장 1초 예약 | Dirty |
| Dirty | 저널 tick | `documents.journal{lease, seq, baseRev, text}` | Dirty |
| Dirty | save | `inflight = editSeq`, `documents.save{lease, baseRev, text}` | Saving |
| Saving | edit | `editSeq++` | Saving |
| Saving | 외부 변경 이벤트 | 보류 | Saving |
| Saving | ok(newRev) | 보류한 이벤트 중 rev == newRev(자기 저장 echo)는 버림. `editSeq == inflight`면 저널 삭제(CAS ≤ inflight) | Clean, 아니면 Dirty(`baseRev = newRev`) |
| Saving | conflict(diskRev, diskText) | 버퍼·저널 보존, 비교 화면 | Conflict |
| Saving | io 오류·연결 끊김 | 오류 배지, 재연결 뒤 같은 `baseRev`로 재시도 | Dirty |
| Clean | 외부 변경 | undo 가능한 트랜잭션으로 다시 읽기 | Clean |
| Dirty | 외부 변경 | — | Conflict |
| Clean·Dirty | 외부 삭제 | 버퍼 유지. 저장은 `expect: absent`로 다시 만들기 | Orphaned |
| Conflict | 내 것 유지 | `baseRev = diskRev`로 저장 | Saving |
| Conflict | 디스크 것 | 버퍼 교체(undo 가능), 저널 삭제(CAS ≤ 현재 `journalSeq`). 다음에 열 때 Recovering으로 가지 않는다(AR-F13) | Clean |
| Conflict | 병합 | 편집 | Dirty |
| Clean·Dirty | rename | 새 경로 저널 확정 → `RENAME_NOREPLACE` → (노트) 링크 재작성 → 옛 저널 삭제. 실패하면 원래 상태로 | 원래 상태 |
| 모든 상태 | lease 빼앗김 | — | ReadOnly |
| Dirty | close | 저장 / 버림(저널 삭제, CAS) / 초안 유지(저널 보존) 중 선택 | Closed |

- 저널을 지우는 모든 행은 "그 문서의 저널이 다음 시작에 복구 후보로 다시 나오지 않는다"를 시험으로 고정한다(§9.4, CV-F03·AR-F13).

### 8.5 키보드

**포커스 범위 규칙**
- 터미널이나 편집기에 포커스가 있으면, 앱은 Ctrl+Shift+문자, Ctrl+Alt+문자, Ctrl+숫자, F키와 Ctrl+Tab·Ctrl+Shift+Tab, Ctrl+PageUp/PageDown, Ctrl+Alt+화살표, Ctrl+F6·Ctrl+Shift+F6만 가져간다. F6·Shift+F6은 셸에서는 가져가지 않는다(htop·mc가 쓴다). 셸은 Ctrl+Shift+X와 Ctrl+X를 같은 바이트로 받으므로 잃는 키가 없다.
- 단독 Ctrl+문자는 터미널·편집기 밖에서만 별칭으로 동작한다.

**매칭과 등록**
- 단축키는 `event.code`(물리 키)로 매칭한다. 한글 입력 상태에서도 같은 키로 동작한다.
- 레지스트리 하나에 범위(전역·앱·섹션·터미널·편집기)와 함께 정의한다. 설정 화면에서 충돌을 검사한다.

**IME**
- 노트에서 조합 중에 누른 키는 뗄 때까지 블록 명령과 메뉴의 Enter·Tab에 쓰지 않는다. 글의 Enter·Backspace와 방향키는 입력기가 넘긴 대로 받는다. 표의 칸에서도 조합을 센다.
- [편집]의 블록 키는 이동 Alt+↑↓, 복제 Shift+Alt+↑↓, 삭제 Ctrl+Shift+K, 목록 들여쓰기·내어쓰기 Tab·Shift+Tab, 할 일 전환 Ctrl+Enter, 블록 메뉴 메뉴 키·Shift+F10, 넣기 `/`, 접기·펴기 Ctrl+Shift+[·]다. 표 안에서는 칸의 키가 먼저다.
- 지시를 쓰는 입력란의 Enter·Tab·Esc는 `composeKey` 하나가 정한다. 한 번 누름에 한 가지 일만 한다. 누른 채 되풀이되는 키는 보내지도 고르지도 않는다.
- 조합을 끝내는 Enter는 글자만 확정한다. 조합 중에 누른 Ctrl+Enter는 `compositionend` 뒤 한 번 보낸다.
- 에이전트 지시는 xterm이 아니라 작성란에서 받고 bracketed paste로 보낸다.

| 기능 | 기본값 |
|---|---|
| 섹션 이동 | Ctrl+1–6 |
| 분할·칸 닫기 | Ctrl+Shift+E · D · W |
| 최근 탭 | Ctrl+Tab · Ctrl+Shift+Tab |
| 옆 탭 | Ctrl+PageUp · Ctrl+PageDown |
| 옆 칸 | Ctrl+Alt+화살표 |
| 다음 영역 | F6 · Shift+F6, 셸에서는 Ctrl+F6 · Ctrl+Shift+F6 |
| 명령 팔레트 | Ctrl+Shift+P, F1 (터미널·편집기 밖에서는 Ctrl+K도) |
| 빠른 열기 | 터미널·편집기 밖에서 Ctrl+P (팔레트와 같은 창, 파일·노트·프로젝트·요청) |
| 프로젝트 전환 | Ctrl+Shift+O |
| 새 터미널 | Ctrl+Shift+T (주 창 어디서나. 분리 창에서는 주 창에 요청) |
| 목록 접기 | Ctrl+Shift+B |
| 하단 패널 | Ctrl+\` |
| 새 에이전트 작업 | Ctrl+Shift+N |
| 다음 요청이나 새 결과 | Ctrl+Shift+J |
| 일일 기록 | Ctrl+Alt+D |
| 검색 | 터미널 포커스면 터미널 검색, 그 밖에서는 통합 검색 (Ctrl+Shift+F) |
| 확대·축소 | 터미널 포커스면 글꼴, 그 밖에서는 UI 배율 (Ctrl+= / Ctrl+-) |
| 보내기 | Ctrl+Enter (CodeMirror에는 `Prec.highest`로 등록). [Enter로 보내기](기본 꺼짐)를 켜면 지시를 쓰는 곳에서 Enter도 보내고 Shift+Enter가 줄바꿈 |
| 답변 중단 | Ctrl+Shift+X (현재 칸의 대화. 중단할 답변이 없으면 셸·편집기가 키를 받는다) |
| 되돌리기 알림 실행 | 입력란 밖에서 Ctrl+Z (10초) |
| 전역: 팔레트 | Ctrl+Alt+Space (개발 빌드는 Ctrl+Alt+Shift+Space) |
| 전역: 빠른 캡처 | Ctrl+Alt+N (개발 빌드는 Ctrl+Alt+Shift+N) |
| 전역: 터미널 빠른 호출 | 설정에서 지정(기본 없음) |

### 8.6 동작 규칙과 문구

**확인과 되돌리기**
- `method!`의 확인 정책 값으로 자동으로 붙인다(화면은 `confirmPolicy(method)`로 읽음).
- `reversible` → 바로 실행하고 10초 되돌리기 알림을 띄운다. 예: 서비스 중지, hunk stage, 노트 휴지통 이동.
- `always` → 대상이 적힌 확인을 받는다. 예: 프로세스 종료, 커밋하지 않은 변경 버리기, force push, 병합하지 않은 커밋이 있는 에이전트 작업 폐기.
  - 확인 버튼은 "worktree 삭제"처럼 동사 + 대상으로 쓴다. 기본 포커스는 취소에 둔다.

**오류 위치**
- 입력 오류는 입력란 아래에 보인다.
- 배경 작업의 오류는 토스트로 띄우고 알림 센터에 보관한다.
- 영역 전체가 실패하면 ErrorState를 보인다.
- 칸마다, 그리고 왼쪽 목록에 React 오류 경계(`SectionBoundary`)를 둔다. 한 곳의 그리기 오류가 다른 칸이나 열린 문서의 초안을 지우지 않고, ErrorState에 [다시 시도]와 함께 칸은 [닫기], 목록은 [다른 섹션으로]를 준다. 비동기·이벤트 오류는 경계가 잡지 않으므로 위 규칙(토스트·결과 확인 필요)을 따른다(AR U07).
- 결과를 모르는 mutation은 "결과 확인 필요"로 표시한다.
- 대화에서 지금 보낼 수 있는지와 으뜸 단추가 무엇인지는 상태 표 하나(`chatStatus`)가 정한다. 상태 줄, 예약, 요청 줄, 작성칸은 그 답을 그리기만 한다.

**정합성 규칙(CV·AR 결함의 근본 원인, 08 §8.2)**

새 기능을 설계할 때 아래 다섯 가지를 확인한다. 각 규칙에 대응하는 v0.9.0 결함을 괄호에 적는다.

1. **본 것과 실행할 것을 묶는다.** 확인을 받는 변경은 사용자가 본 상태의 `expect`를 함께 보내고, 데몬이 실행 직전 비교한다(§5.2. AR-F01, CV-F01).
2. **성공한 변경과 뒤따르는 조회를 나눈다.** 생성·변경 응답으로 화면 상태(새 ID, 편집 모드)를 먼저 확정한다. 이어지는 목록 조회가 실패하면 조회 오류로만 보이고 변경을 다시 하지 않는다. 다시 누르면 같은 `clientRequestId`를 쓴다(AR-F04·F15).
3. **관찰 신호와 데이터 변경을 나눈다.** heartbeat·관찰 시각은 rev를 올리지 않는다(§5.5 R8). 갱신 중에는 마지막 성공 결과와 선택을 유지한다(CV-F07, AR-F11·F12).
4. **화면 수명과 작업 수명을 나눈다.** 오래 걸리는 작업은 데몬·Windows 앱이 진행 작업 ID로 소유하고, 화면은 다시 붙는다. 결과는 그 작업을 시작한 요청의 출처(메서드·대상·요청 ID)와 함께 보여 준다(CV-F09, AR-F08·F16).
5. **전환은 초안을 버리지 않는다.** 종류·대상·필터를 바꿔도 편집 중인 초안은 종류·대상별로 메모리에 남긴다. 보내기·저장할 때만 활성 항목으로 줄인다. 사용자가 버리기를 고른 초안은 복구 저장소에서도 지운다(AR-F06·F07·F13, CV-F03).

**용어**
- 작업 = `[[task]]`, 서비스, 예약
- 실행 = 작업·서비스를 한 번 돌린 것
- 에이전트 작업
- 진행 작업 = 오래 걸리는 데몬 작업
- 작업 폴더 = worktree
- 전체 용어 표는 `docs/ui-terms.md`에 둔다.

**문구**
- 한국어로 쓴다. 작업·대상·결과 중심으로 쓴다.
- 내부 용어와 v0.7 앱 이름을 쓰지 않는다. 단축키는 `Ctrl`로 적는다.
- CI의 금지어 검사가 화면 문자열에서 `Workbench`·`Code Pad`·`Repo Manager`·`Run Manager`·`Log Lens`·`Port Manager`·`⌘`·`route`·`generation`·`receipt`·`provenance`를 찾는다.

## 9. 도메인별 설계

각 도메인 crate의 구성:
- `lib.rs`: Service·공개 타입·`method!`·`topic!`
- `model.rs`: 순수 로직
- `store.rs`: SQLite
- `sys.rs`: OS·외부 명령
- `tests/`

`agents.start`·`agents.set_title`·`agents.close`, 지난 대화와 시작 설정의 메서드(§5.2), 대화의 메서드(아래 표)와 토픽 `agents.timeline_changed`·`agents.history_deleted`, `folders.*`는 앱 채널에서만 받는다(`crates/daemon/src/app_only.rs`). 로그 인용과 노트에 넣기, 데이터베이스 쓰기, 개인 예약 사용 확인도 앱 전용이다. 운영·수용 환경은 `App`의 0이 아닌 채널만 허용한다. `Dev`는 개발·시험 인스턴스에서, `Test`는 시험 인스턴스에서만 앱으로 친다. 셸의 `devbox` 명령과 MCP는 앱 전용 메서드를 부를 수 없다.

작업 목록(`agents.list`·`agents.get`, 토픽 `agents.attention`, MCP `devbox_agents`)은 CLI와 MCP에서도 읽는다. 거기에는 대화로 하는 작업의 첫 지시, 제목, 폴더와 알림 한 줄(마지막 답의 첫 줄, 승인을 기다리는 명령이나 파일, 질문, 또는 도구가 알린 실패 이유)이 들어 있다.

| crate | 책임 | 주요 메서드(예) | 이벤트 |
|---|---|---|---|
| `protocol` | 프레임·메시지·`method!`·`topic!`·`domain_error!`·라우터·공통 오류 | — | — |
| `mux` | 프레임 헤더 라우팅·채널·재연결 상태(플랫폼 독립) | — | — |
| `core` | 인스턴스·경로·설정(toml)·DB(writer·마이그레이션·백업)·로그·원자적 쓰기·`systemd-run`·`systemctl` 헬퍼 | — | — |
| `secrets` | 데이터 키(DPAPI blob via interop)·AEAD·비밀 CRUD·복구 문자열 | `secrets.list/set/delete/export_key/import_key` | — |
| `projects` | 프로젝트·worktree 목록, 탐색, clone, `.devbox/devbox.toml` 읽기·감시, 시작 구성 | `projects.list/add/clone/remove/launch` | `projects.changed` |
| `git` | git CLI(porcelain v2): 상태·diff·hunk·commit·branch·stash·log·blame·remote·충돌·worktree·rebase·정리·gh PR | `git.status/diff/stage/commit/...` | `git.changed`(조회한 checkout의 Git 폴더를 500ms마다 확인. 5분 동안 쓰지 않은 감시는 마지막 `git.changed`를 내고 멈춘다. 128개를 넘으면 가장 오래 쓰지 않은 감시를 바꾼다) |
| `terminal` | tmux 서버·세션 관리, PTY attach 스트림, 스크롤백 선채움, 격자용 읽기 전용 attach, 프로필, 셸의 실제 폴더 조회, 프로젝트 연결과 연 방법(직접·시작 구성) 기록 | `terminal.list/create/attach/resize/close/set_project/current_directory` | `terminal.changed`, 스트림 |
| `harness` | 대화의 도구와 말하는 층: 호스트(`devbox agent-host`)와 그 소켓 통신, 도구에 상관없는 항목·요청·설정의 모델, 도구마다의 어댑터(Codex, Claude Code, Agent Client Protocol로 말하는 Antigravity와 OpenCode, JSON을 한 줄씩 주고받는 Pi와 omp, 직접 등록한 ACP 도구, 시험용 합성 도구). 작업·프로젝트·DB를 모르고 다른 `devbox-*` crate에 기대지 않는다 | — | — |
| `agents` | 에이전트 작업 상태 기계(§9.2), 준비·hook·재개·기록 고정·기준 반영·정리, 자원·토큰, 도구 프로필·템플릿·포트. 대화의 저장·예약·승인·다시 열기 | `agents.start/create/set_title/list/send/resume/close/rebase/merge/pr/discard/cleanup`, 대화 `agents.capabilities/conversation/timeline/submit/queue/respond/interrupt/configure/compact/reopen` | `agents.changed`, `agents.attention`, `agents.timeline_changed` |
| `folders` | 작업·셸의 실제 폴더를 읽기 전용으로 여는 보기(최대 64개, 데몬이 다시 시작하면 없어짐): 목록·내용·찾기·Git 변경. 화면이 보낸 경로는 받지 않고 색인·감시·LSP에 넣지 않는다 | `folders.open/tree/read/find/changes/patch` | — |
| `runtime` | 작업·서비스·예약 정의(DB + toml 병합), `systemd-run` 실행, 실행 래퍼 보고, cron(DST), 놓친 예약, Windows 대상 동기화·실행, Docker 컨테이너. 실행 목록은 `runtime.overview`가 범위·필터를 데몬에서 적용해 커서로 나눠 주고, 지난 실행은 `runtime.runs`의 커서로 이어 읽는다(시작 시각 내림차순·실행 ID 오름차순, 최대 256건). 스키마 6은 이 조회의 열과 색인을 더하고 7은 소유자(개인·프로젝트)를 더한다(§4.4). 개인 실행의 폴더는 저장할 때와 시작하기 바로 전에 실제 경로를 확인한다 | `runtime.overview/list/runs/start/stop/restart/logs/containers`, 개인 예약 `runtime.schedule_preview/schedule_use` | `runtime.changed`, 로그 스트림 |
| `observe` | 포트(`/proc/net/tcp*`)·프로세스(`/proc`)·사용자 systemd unit 목록(읽기 전용)·문제 추출·WSL 자원(PSI·meminfo·df)·로그 소스(파일 tail·컨테이너 로그) | `observe.port_list/processes/units/problems/system`, `logs.search/quote`(인용은 저장한 비밀 값과 알려진 토큰 형식만 가린다) | `observe.problems.changed` |
| `lsp` | 서버 수명(프로젝트·언어별, 세션 0개부터 15분 유휴 종료), 메시지 단위 중계(데몬이 Content-Length 프레이밍을 벗기고 붙여 JSON 문자열을 주고받음, `@codemirror/lsp-client`의 `Transport`와 맞춤) + `publishDiagnostics` 엿보기, URI 권위, UTF-16 위치만 광고, 재시작 백오프(5분 3회 초과면 실패), 서버 감지·설치 명령. `/mnt/c`의 Windows 쪽 변경은 inotify가 감지하지 못함 | `lsp.open/close/servers/install` | 스트림, `lsp.restarted` |
| `documents` | 문서 lease·읽기·저장(CAS·원자적 교체·mode/EOL/BOM 보존)·저널·rename·외부 변경 감시. 저널은 데이터 폴더(`<data>/journals/`)에만 둔다. 원자적 교체의 같은 폴더 임시 파일은 `.devbox-tmp-<난수>` 이름을 쓰고, 트리·감시·색인·링크 재작성에서 제외하며, 데몬 시작 때 1시간 넘은 것을 지운다(CV-F06) | `documents.claim/release/save/journal/rename` | `documents.changed` |
| `notes` | vault·frontmatter·위키링크·백링크·템플릿·첨부·링크 재작성·일일 기록·살균 HTML·태그별 목록·되풀이해도 한 번만 넣기·데이터베이스 | `notes.tree/daily/render/links/with_tag/insert_preview/insert/...`, `notes.database_view`, `notes.row`, `notes.row_update`, `notes.database_update`, `notes.database_create`, `notes.row_create`, `notes.row_preview`, `notes.row_attach` | `notes.changed` |
| `search` | 노트 FTS5(`index.db`) + 코드 검색(`grep-searcher`·`ignore`) + 파일 이름, 저장된 검색 | `search.query/saved` | — |
| `activity` | 이벤트 저장(묶어 쓰기), sessionizer(idle), 개인정보 규칙 검증·저장, 프로젝트 귀속, 요약·내보내기 | `activity.ingest/day/range/rules/summary` | `activity.changed` |
| `api` | HTTP·GraphQL·WS·SSE·gRPC·MCP 실행, 환경·변수·비밀, 인증·쿠키·TLS, assertion·캡처, 실행기, 코드 생성, 가져오기, 기록 | `api.send/cancel/collections/import/codegen/...` | 스트림 |
| `webhooks` | 리스너(hyper), 수신 기록, 응답 규칙, fixture·재전송 | `webhooks.start/stop/rules/history/replay` | `webhooks.received` |
| `tools` | 개발 환경 점검(doctor)·도구 설치 명령·지원 번들. 변환 도구 21종은 화면(TS)에 둔다(해시·HMAC는 WebCrypto) | `tools.doctor/install_command/support_bundle` | — |
| `cli` | 바이너리 조립: daemon·bridge·exec·mcp·dev-gateway·setup·doctor·secrets·CLI | — | — |
| `win` | Windows 앱 전용: 활동 수집, 오버레이 배지·FlashWindow, (대체 경로) DPAPI | — | — |

**가져오기와 인계**

사용자가 고른 대화만 가져온다. Codex·OpenCode·Antigravity는 목록에서 고른다. Claude Code는 ID로 연결만 한다. Pi와 omp는 가져오기를 지원하지 않는다. [인계](guide.md#가져오기와-인계)할 때는 고른 답과 작업 요약에서 저장한 비밀과 알려진 토큰을 가린다. 받는 도구·위치·권한과 보낼 글을 확인한 뒤 새 작업을 만든다.

**도구 설정과 기록**

- 로그인은 도구가 맡는다. 폴더의 설정 파일은 열기 전에 확인받는다. 직접 등록한 ACP 도구는 실행 파일과 인자를 보이고 그 폴더에서 쓸지 묻는다. 프로필의 `acp`가 바뀌면 다시 묻는다.
- 폴더 설정을 다시 확인하는 조건은 §12를 따른다. 권한을 따로 정하지 않으면 OpenCode는 명령과 수정 전에 묻고 omp는 [실행 전에 묻기]로 연다. Pi는 묻지 않고 실행한다. 프로필 명령이 권한을 정하는 경우와 읽기 예외는 [도구별 차이](guide.md#대화-화면)를 따른다.
- 인용과 인계는 보낼 글을 먼저 보인다. 노트에서 관련 작업 링크를 열면 그 작업을 보여 준다. 로그나 답변을 지시에 넣으면 초안에만 붙인다. 도구의 글을 HTML로 실행하거나 외부 그림을 저절로 불러오지 않는다.

**지난 대화 지우기**

직접 지우기·가져온 대화의 연결 해제·기간이 지난 기록 지우기는 같은 경로를 쓴다. 한 요청은 200개까지, 한 작업씩 쓰며 `history::blocked`에서 닫힘·도구 종료·정리 상태와 필요한 확인을 다시 본다. 기간이 지난 기록은 작업 잠금을 잡고 쓰기 직전에 폴더와 브랜치를 다시 확인한다. 하나라도 남아 있거나 확인할 수 없으면 보관한다. 지운 ID·시작 요청 ID·프로젝트 ID·브랜치·작업 폴더와 선택한 경로·지운 시각을 남겨 늦은 시작 요청과 경로 재사용을 막는다. 본문과 검토 기록을 지운 뒤 색인과 소유 폴더를 정리한다. 도중에 데몬이 끝나면 다음 기동에서 마친다. 앱은 삭제 알림을 받거나 다시 연결할 때 지운 작업의 초안과 에이전트 알림을 버린다. 도구 원본·작업 폴더·브랜치와 실행 기록은 남는다.

**도구 대화를 쥐는 규칙**

도구 대화 하나를 쓰는 프로그램은 하나다. 이어서 하면 같은 도구와 폴더에 새 작업을 만들고 `continues`에 앞 작업의 ID를 쓴다. 두 창에서 함께 시작하면 나중 창은 먼저 만들어진 작업으로 간다. 거절된 지시가 남아 있으면 터미널로 옮길 수 없다. 앱은 예약 회수나 터미널 이동을 요청하기 전에 복구할 글을 저장하고 다시 읽어 확인한다. 응답을 잃으면 보관본을 남겨 사용자가 결과를 확인하게 한다. 터미널로 옮길 때 데몬은 대화 프로세스를 끝내기 전과 마지막 트랜잭션에서 앱이 보관한 예약의 ID·버전·순서(`reservations`)를 확인한다. 목록을 보내지 않은 이전 앱은 예약이 없을 때만 옮길 수 있다. 마지막 트랜잭션에서 폴더 설정 사용 여부를 포함한 계획을 다시 확인한다. 계획이 달라지면 예약을 취소하지 않고 다시 묻는다. 터미널을 띄우거나 재개할 때도 폴더의 식별값과 설정 파일 목록을 다시 읽는다. 현재 실행에서 다른 대화로 전환한 보고를 받으면 그 대화 ID와 현재 프로필의 권한으로 새 계획을 만든다. 앱은 달라진 계획을 확인받은 뒤 `agents.resume`에 계획의 해시를 넣는다. 그 터미널의 도구가 도는 동안은 돌아올 수 없다. 다른 프로그램에서 연 대화는 알 수 없어 가져온 대화를 이을 때마다 확인한다. Antigravity는 이력을 읽는 것만으로도 진행 중인 답변을 멈춘 것으로 기록하므로 읽기 전에도 확인한다.

**작업 위임의 보안**

부모는 작업을 맡기는 대화이고 자식은 그 작업이다. 줄기마다 세 번, 함께 두 개까지다. 자식은 다시 맡길 수 없다. 위임 도구는 `list_targets`, `start_child`, `child_status`, `send_child`, `stop_child` 다섯이다. 일반 `devbox mcp`의 목록이나 쓰기 설정은 바뀌지 않는다.

**누가 묻는가**

세대마다 하나인 host가 연결에서 부모를 정하고 호출에 번호를 붙인다. 서버 이름은 열 때마다 `devbox_delegate_` 뒤에 임의의 16진수 여덟 자리를 붙인다. 프로필 명령에 이미 있는 이름은 다시 뽑는다. 다음 여섯 도구에서 위임을 켤 수 있다. 직접 등록한 ACP 도구에는 위임 도구를 주지 않는다.

| 도구 | host가 확인하는 경로 | 도구가 만든 내부 작업 |
|---|---|---|
| Codex | `app-server`가 띄운 `devbox agent-tools`의 입력 파이프 | 첫 연결 뒤에는 같은 세대의 다른 서버에 도구를 주지 않는다 |
| Claude Code | `claude`가 띄운 서버의 입력 소켓 | 같은 서버를 써서 부모의 호출로 센다 |
| OpenCode | `opencode acp`의 자식인 `opencode serve`가 띄운 서버의 입력 소켓. 두 프로세스의 실행 파일도 같아야 한다 | 부모의 호출로 센다 |
| Antigravity | `agy acp --process-per-session`의 자식인 `agy acp --worker`가 띄운 서버의 입력 파이프. 두 프로세스의 실행 파일도 같아야 한다 | 부모의 호출로 센다 |
| Pi | `-e` 확장에서 `registerMcpServer`로 등록한 서버의 입력 소켓 | 내부 작업이 없다 |
| omp | host가 직접 읽는 표준 출력의 `host_tool_call` | 위임 도구가 없다 |

서버는 host의 전용 소켓에 연결한다. host는 프로토콜 번호, 같은 사용자와 PID 네임스페이스, 실행 파일의 장치와 inode를 확인한다. host 자신 또는 현재 Devbox 실행 파일과 같아야 한다. 프로세스의 조상을 따라 host에 닿고 도구의 표준 입력이 이 host의 파이프인지 본다. 서버의 부모가 입력 파이프에 쓰거나 입력 소켓의 상대여야 한다. 확인 중 프로세스가 바뀌면 거절한다. 동시에 한 연결만 받는다.

같은 Linux 사용자가 도구의 입력이나 실행 파일을 바꾸는 일은 막지 못한다. 폴더 선택은 파일 접근을 격리하지 않는다. 별도로 시작한 CLI 작업과 도구의 내부 작업 수는 세지 않는다. 자식의 답을 데이터라고 표시해도 지시 주입을 막을 수 있다는 보장은 없다.

**권한과 설정 파일**

묻지 않고 하는 일을 읽기(1), 작업 폴더 수정(2), 모두 실행(3)으로 견준다. 도구 자체의 허용 규칙은 셈하지 않는다. 2단계에서도 Codex는 폴더 안의 명령을 실행한다. Antigravity는 훅을 바꿀 수 있고 omp는 폴더 밖도 고칠 수 있어 자식일 때 더 넓게 센다.

| 도구 | 권한 값 | 부모 | 자식 |
|---|---|---|---|
| Codex | `read-only` / `workspace` / `full` | 1 / 2 / 3 | 1 / 2 / 3 |
| Claude Code | `plan` / `default` / `acceptEdits` / `bypassPermissions` | 1 / 1 / 2 / 3 | 1 / 1 / 2 / 3 |
| OpenCode | `ask` | 1 | 1 |
| Antigravity | `plan` / `default` / `accept-edits` | 1 / 1 / 2 | 1 / 1 / 3 |
| Pi | `unasked` | 3 | 3 |
| omp | `always-ask` / `write` / `yolo` | 1 / 2 / 3 | 1 / 3 / 3 |

- 권한을 고르지 않았거나 단계가 없으면 허용하지 않는다. 프로필 명령이 권한을 넓히지 않는지 판단할 수 없는 자식은 3단계로 친다. 부모는 고른 권한과 도구가 알린 권한 중 낮은 쪽이다.
- 대상 확인 때 부모 단계를 상한으로 저장한다. 시작할 때는 그 상한과 지금 부모 단계 중 낮은 쪽을 쓴다. 추가 지시 때는 자식이 시작한 때의 상한도 지킨다. 자식의 선택값·보고값·변경 중인 권한의 이전 값 중 가장 높은 단계가 확인한 대상보다 넓으면 보내지 않는다.
- 폴더의 실제 위치와 도구 설정 파일의 이름·내용(SHA-256)을 확인한다. 프로젝트는 기준 브랜치에 있는 내용도 본다. 시작 전과 실제 작업 폴더에서 도구를 띄우기 직전, 추가 지시 때 다시 견준다. 설정을 빼고 열기로 했으면 여전히 뺄 수 있어야 한다. 마지막 확인 뒤 도구가 읽을 때까지 파일을 잠그지는 않는다.
- 폴더에서 2단계 이상으로 일할 때 부모 폴더와 겹치면 함께 쓰겠다는 확인을 받는다. 다른 작업은 저장할 때 알리고, 함께 쓰도록 허용하지 않았으면 실제로 도는 동안 시작과 추가 지시를 막는다.

**멈춘 뒤**

호출은 받은 턴에만 유효하다. 자리 확보, 작업 연결과 추가 지시를 쓰는 트랜잭션마다 세대·턴·허용·중단 여부를 확인한다. 부모의 턴이 끝나거나 사용자가 멈추면 아직 답하지 않은 호출을 이미 한 일에 맞춰 정산하고 남은 자리를 돌려준다. 곧바로 새 턴이 열려도 앞 호출은 일을 시작하지 못한다.

부모를 중단하면 실행 중인 자식에 중단 시각을 적고 각각 멈추게 한다. 데몬이 다시 뜨면 남은 중단을 이어 간다. 위임을 끄거나 탭을 닫거나 부모의 세션을 끝내도 이미 도는 자식은 계속 돈다. 터미널로 옮긴 자식은 사용자가 맡으며 부모의 중단과 동시 한도에서 빠진다. 시작 횟수에는 남는다.

### 9.1 회귀 조건 (도메인별로 꼭 지킬 동작)

1. **Git 충돌 해결 (CV-F01):**
   - 미리보기를 만든 시점의 작업 파일 해시와 index stage OID를 기록한다. 적용 직전에 다시 비교하고, 달라졌으면 적용하지 않고 비교로 돌아간다.
   - 작성 중인 해결안은 보존한다.
2. **문서 저장 (CV-F02·F03·F06, AR-F13, PD-M5):**
   - §8.4 상태 기계를 따른다. 원자적 교체는 `renameat2(RENAME_EXCHANGE)`, 새 파일은 `RENAME_NOREPLACE`를 쓴다.
   - mode·EOL·BOM을 보존하고, symlink는 realpath 대상에 쓴다.
   - 이진·비 UTF-8·크기 초과 파일은 읽기 전용으로 연다.
   - 저장 충돌은 생성된 오류 코드(`documents.conflict`)로만 분류한다. 문구·정규식으로 분류하지 않는다(CV-F02).
   - 저널은 데이터 폴더에만 둔다. 같은 폴더 임시 파일(`.devbox-tmp-*`)과 vault `.trash/`는 트리·색인·백링크·링크 재작성에서 제외한다(CV-F06).
   - 사용자가 버린 초안(Recovering → 버림, Conflict → 디스크 것, close → 버림)과 rename의 옛 경로 저널은 다음 시작에 복구 후보로 다시 나오지 않는다(CV-F03·AR-F13).
3. **여러 파일 링크 재작성 (AR-D01):**
   - 노트 rename의 링크 재작성은 먼저 대상 파일 목록과 각 `baseRev`를 확정하고, 진행 저널을 기록한 뒤 파일별로 CAS 저장한다.
   - 중간에 프로세스가 종료되면, 다음 시작 때 진행 저널로 남은 파일을 다시 시도하거나 사용자에게 목록을 보여 준다.
   - 대상이 열려 있고 dirty이면 그 버퍼에 적용하거나 rename을 거부한다.
4. **API 실행 (CV-F04·F05, AU-AS-01·02·07):**
   - 편집 초안과 실행 snapshot을 분리한다.
   - 캡처 값은 실행 ID·생산 요청 ID를 출처로 가진다. 생산 요청이 건너뛰기·취소·실패면 그 값을 쓰지 않는다.
   - 활성 헤더의 이름·값은 RFC 9110 문법으로 전송 전에 검사한다.
   - 비활성 본문·인증은 보내지 않는다. query·form은 URL serializer로 인코딩한다.
5. **검색·관찰 표시 (CV-F07, AR-F11·F12):** 갱신 중에는 마지막 성공 결과와 선택을 유지한다. 데이터 rev가 바뀌었을 때만 다시 조회한다(관찰 시각만 바뀐 것은 R8). 수집 상태(`activity.status`)처럼 제어 버튼의 의미를 정하는 값은 목록 조회와 별도 query로 두어, 늦게 끝난 목록 조회가 덮지 못하게 한다.
6. **활동 저장 실패 (CV-F08, AR-F05):**
   - 데몬 DB 오류는 화면과 트레이에 "저장 중단"으로 표시한다.
   - 묶어 쓰기에서 실패한 묶음은 버리지 않고 데몬 메모리 재시도 큐에 둔다(상한 10,000건, 넘치면 오래된 것부터 버리고 버린 수를 표시, 06 Task 8). 묶음 중 한 건의 실패가 나머지를 잃게 하지 않는다. 중복은 세션 ID로 막는다.
   - 수집 중지 요청은 저장 실패와 관계없이 바로 따른다.
   - 연결이 끊긴 동안의 대기는 §6.1의 1,000건 규칙을 따른다.
7. **긴 작업 다시 붙기 (CV-F09):**
   - 진행 작업 ID로 다시 붙을 수 있다.
   - 업데이트 진행은 Windows 앱이 소유하고 모든 창에 알린다.
8. **노트 전환 (AU-K1):** 문서마다 `EditorState`를 둔다.
9. **에이전트 병합:**
   - 병합 전에 대상 브랜치 체크아웃의 작업 트리가 깨끗한지 확인한다.
   - 충돌이 나면 병합을 중단하고 충돌 해결로 간다.
   - 폐기할 때 병합되지 않은 커밋이 있으면 개수를 보여 주고 확인받는다.
10. **서비스 재시작 (AR-F14):** 재시작 간격은 systemd `RestartSec=1s`·`RestartSteps=5`·`RestartMaxDelaySec=30s`로 늘어난다. 재시작은 systemd 한도(`StartLimitBurst`)를 따른다. 한도를 넘으면 `failed`로 두고 알린다. 수동 재시작은 한도를 초기화한다(`reset-failed`).
11. **터미널 입력 순서:** 붙여넣기·Enter·동시 입력은 스트림 순서대로 쓴다. 전송에 실패하면 남은 입력을 버리고 알린다(v0.9.0 `orderedInput` 이식).
12. **확인한 상태로만 실행 (AR-F01):** 에이전트 병합·PR·폐기, Git push·pull·force push·브랜치 삭제, 프로세스 종료는 §5.2의 `expect`를 받는다. 확인 뒤 브랜치·HEAD·upstream이 바뀌었으면 `git.state_changed`로 거절하고 원격 ref를 바꾸지 않는다.
13. **생성 결과와 조회 실패의 분리 (AR-F04·F15):** 생성 mutation이 성공하면 화면은 응답의 ID로 편집 상태를 바로 바꾼다. 이어지는 목록 조회 실패는 조회 오류로만 보이고, 저장 버튼을 다시 눌러도 같은 `clientRequestId`로 보내 새로 만들지 않는다. 열린 상세는 `*.changed` rev로 갱신한다(처음 읽은 값에 고정하지 않음).
14. **API 초안과 결과 출처 (AR-F06·F07·F08):** 본문 종류(GraphQL·JSON·raw·form·multipart)와 gRPC (대상, 메서드)마다 초안을 메모리에 따로 둔다. 송신 snapshot과 파일 저장에는 활성 종류만 넣고 비밀 정화 규칙을 그대로 지킨다. 결과는 그것을 만든 요청(메서드·요청 ID)을 표시하고, 지금 편집기와 출처가 다르면 드러낸다. 컬렉션 요청은 "저장"(같은 파일 갱신)과 "새 요청으로 저장"을 나누고 dirty를 표시한다(AR U04).
15. **텍스트 범위의 단위 (AR-F09):** 텍스트 안의 위치를 데몬과 화면 사이로 보낼 때는 UTF-16 code unit으로 보내고 필드 이름에 단위를 적는다(`*_utf16`). 노트 [읽기]의 표시 `data-at`·`data-task`도 UTF-16이다. 변환 도구 정규식은 화면(TS)에서 실행한다. LSP는 UTF-16만 광고한다(§9 `lsp`).
16. **노트 제목 대체 (AR-F10):** frontmatter `title`이 없거나 공백뿐이면 색인·위키링크 해석의 제목은 파일 이름(확장자 제외)이다. 원본 노트는 고치지 않는다.
17. **서비스 준비와 재시작 원인 (AR-F02):** 재시작 원인은 프로세스 종료뿐이고 `restart` 정책을 systemd가 그대로 따른다(`no`면 다시 띄우지 않음). 준비 상태는 `ports_hint` 포트 수신 관찰로만 정한다(`127.0.0.1`·`::1`·`0.0.0.0`·`::`). 서비스 의존 순서는 앞 서비스의 준비됨을 기다리고(기본 60초), 넘으면 뒤 서비스를 시작하지 않고 실패로 표시한다.
18. **대화에 보내기:**
   - [중단하고 보내기]는 답변을 멈추기 전에 초안의 글·명령·그림 식별자를 보관한다. 다른 창이 그 글을 보내거나 보관본을 회수하면 앞선 창의 대기 중인 전송을 취소한다. 전송이 거절되면 원문을 저장된 초안이나 사용자가 꺼낼 수 있는 보관본으로 남긴다. 저장을 확인할 수 없는 동안에는 기존 사본을 지우지 않는다.
   - 같은 요청 번호의 지시나 응답은 최대 한 번만 전달한다. 앱은 모든 창이 같은 초안 버전에 쓸 요청 번호를 저장한 뒤에 지시를 보낸다. 대화 모드에서는 응답을 기다리는 원문과 첨부 식별자도 함께 보관한다. 같은 번호를 여러 창에서 요청한 경우 한 창의 거절로 다른 창의 미확인 요청을 지우지 않는다. 결과를 모르는 지시를 다시 보낼 때는 같은 번호를 쓰고, 전송을 확인한 뒤 같은 글을 다시 쓰면 새 번호를 쓴다. 데몬은 보내기 전에 저장한다. 도구에서 온 항목도 저장한 뒤에 호스트에 수신을 알린다.
   - 도구에 닿지 않은 것이 확실할 때만 다시 보낸다. 알 수 없으면 "전달 확인 안 됨"으로 두고 사용자가 정한다. 같은 요청 번호로 다시 온 지시는 새로 만들지 않는다.
   - 예약은 턴·열린 요청·보내는 지시가 없을 때 하나씩만 나간다. 데몬이 다시 시작하거나, 턴이 실패하거나 중단되거나, 답변 중에 도구가 끝나면 멈추고 [계속]을 기다린다. 목록에 끝나지 않은 지시가 하나도 남지 않으면 멈춤도 끝난다. 사용자가 스스로 멈춘 것과 폴더의 도구 설정을 묻는 멈춤은 남는다.
19. **대화의 승인과 질문에 답하기:**
   - 화면이 보인 내용의 번호(`shown`)와 세대가 지금과 같을 때만 받는다. 그 사이 요청이 바뀌었으면 다시 묻는다. 한 요청에는 한 번만 답한다.
   - 내용을 모두 보일 수 없는 요청은 거절만 받는다. 명령이 길어 카드 안에서 스크롤해야 할 때는 끝까지 내려 봐야 허용할 수 있다. 단추가 나타나거나 움직인 뒤 0.5초 안의 허용은 화면이 무시한다.
20. **대화 다시 열기:**
   - 저장한 대화 ID로 연다. 도구가 다른 대화를 열거나 그 대화를 찾지 못하면 아무것도 보내지 않고 실패한다. 아직 쓰지 않은 대화만 새 대화로 바꿀 수 있다.
   - 앞의 도구가 살아 있으면 먼저 끝낸다. 끝났는지 알 수 없으면 새로 띄우지 않는다.
   - 폴더에 전에 보이지 않은 도구 설정 파일이 있으면 열기 전에 묻는다. 데몬이 스스로 여는 때도 같다.

21. **보기만 한 노트**는 쓰지 않는다. 보기 전환·접기·너비 조절·커서 이동으로 파일의 바이트와 수정 시각이 바뀌거나 저널이 생기지 않는다.
22. **편집 확장의 오류**가 나면 같은 글의 원문으로 돌아가고 저장이 이어진다.
23. **노트에 넣기**는 같은 요청에 한 번만 쓴다. 결과를 모르면 다시 쓰지 않는다. 확인한 글이나 대상이 달라졌거나 비밀 값을 가릴 수 없으면 쓰지 않는다.
24. **데이터베이스의 원본.** 정의와 값은 노트 파일에만 둔다. `index.db`의 노트 색인은 6판으로 바뀌며 첫 실행에 파일에서 다시 만든다. 색인과 조회는 노트에 쓰지 않는다. 보관함을 옮겨도 ID가 같으면 같은 행과 보기가 나온다.
25. **값과 정의의 대조.** 쓰기 직전에 사용자가 본 행·속성의 값이나 정의의 판을 최신 파일과 견준다. 값이 다르면 `notes.state_changed`와 지금 값을 돌려주고, 정의가 다르면 다시 읽어 사용자가 확인하게 한다. 그사이 바뀐 본문은 보존한다.
26. **모르는 원문의 보존.** 읽을 수 없는 값과 중복 키는 고치지 않는다. 다른 속성·주석과 정의에서 모르는 항목을 보존한다. ID가 겹치면 어느 노트인지 짐작해 쓰지 않는다.

### 9.2 에이전트 작업 상태 기계

| 상태 | 뜻 | 들어오는 조건 |
|---|---|---|
| `preparing` | worktree 생성·copy·setup 실행 중(독립 폴더·고른 폴더는 도구를 여는 동안) | 생성 직후 |
| `running` | 도구가 일하는 중 | 준비 완료 후 도구 시작, 지시 전송(작업 폴더가 있는 Antigravity 작업의 처음 지시는 빈 입력창에서 devbox가 보냄), hook `UserPromptSubmit`·도구 사용, Antigravity hook `PreInvocation` |
| `waiting` | 사용자 입력 필요(권한 요청·질문) | Claude hook `PermissionRequest` 즉시, `Notification` 권한/입력 알림 fallback, (보조) 일정 시간 출력 없음 + 프롬프트 패턴 |
| `idle` | 턴 종료, 다음 지시를 기다림 | Claude hook `Stop`, Codex `notify`(agent-turn-complete), 완료 보고가 이번 지시의 것인지 증거가 없으면 빈 입력창이 10초 그대로일 때, Antigravity hook `Stop`, opencode 플러그인이 알린 쉬는 상태, 지시 없이 시작한 launch(재개한 Claude·Codex·Antigravity, 지시문 없이 만든 Antigravity 작업)가 빈 입력창에 있을 때. 작업 폴더 없이 시작한 Antigravity 터미널 작업은 hook이 없어 `running`에 남는다 |
| `failed` | 준비 실패, 도구 비정상 종료, 도구가 작업의 대화가 아닌 대화를 엶 | setup 실패, scope 종료 코드 ≠ 0, 재개한 Antigravity의 첫 hook 대화 id가 작업의 것과 다름(`session_mismatch`, 도구는 계속 돈다) |
| `review` | 사용자가 "검토 시작"을 눌렀거나 도구가 정상 종료 | 사용자 동작, scope 종료 코드 = 0 |
| `closed` | 병합·PR 생성 후 닫기·폐기·세션 끝내기·목록에서 정리 | 사용자 동작. 닫힘 사유는 `merged`·`pullRequest`·`discarded`·`ended`(끝냄)·`archived`(Claude 대화를 잃은 작업의 정리)·`imported`(가져온 대화) |

- 목록의 "입력 대기" 그룹은 `waiting`과 `idle`이다. 행에 어느 쪽인지 표시한다. 세션이 없고 `closed`가 아니면 [재개]를 보인다.
- 터미널 작업은 도구의 hook을 우선한다. 선택창이 그려지는 중이면 다른 칸을 먼저 확인하고 100ms 뒤 해당 칸을 다시 읽는다. 화면에서 추정한 입력 대기만으로 승인하거나 지시를 전송하지 않는다.
- **대화의 상태:** 대화로 하는 작업은 hook이나 화면이 아니라 저장한 대화에서 상태를 정한다. 위에서부터 처음 맞는 것이다.
  1. 실패 기록이 있음 → `failed`(`start_failed`·`setup:<종료 코드>`·`open_failed`·`session_lost`). [재연결]이 풀 때까지 그대로다.
  2. 도구를 띄우고 여는 중 → `preparing`. 준비하던 작업의 도구와 통신할 수 없을 때도 그대로 둔다.
  3. 답을 기다리는 요청이 있음 → `waiting`
  4. 턴이 열려 있거나 지시를 보내는 중 → `running`
  5. 사용자가 "검토 시작"을 누른 작업 → `review`
  6. 그 밖 → `idle`. 도구가 꺼져 있어도 같고, 다음 지시가 같은 대화를 다시 연다.
- **위치와 연결:** 작업이 도는 곳(`location`: `managed`·`directory`·`project`·`worktree`)과 목록에서 묶는 프로젝트(`projectId`, 없을 수 있음)는 따로다. 신뢰·복사·준비·정리 명령·테스트·병합·PR·정리는 `project`·`worktree`에만 적용한다. 앞의 둘은 연결한 프로젝트가 있어도 그 규칙이 없고, 시작할 때 Git을 보지 않는다.
- **끝내기:** 작업 폴더가 없고 기준 브랜치도 없는 작업(`managed`·`directory`, Git 없는 `project`)과 기준 브랜치가 없어진 `project` 작업은 `agents.close`로 도구를 멈추고 `ended`로 닫는다. 등록한 `project`·`worktree`의 폴더가 그대로이고 `.git`이 사라졌거나 첫 커밋이 없음을 확인한 경우에도 파일과 브랜치를 남겨 두고 세션만 닫을 수 있다. `worktree`에서 폴더는 남아 있고 Git 이력이 없다는 안내를 확인한 요청만 `missingGit: true`를 보낸다. 폴더가 사라졌다는 확인과 이 확인은 서로 대신할 수 없다. 도구 중지 전후 같은 조건을 확인하고, 거절되면 해당 작업의 폴더 상태를 새로 읽는다. 비교하지 못한 변경의 폐기는 허용하지 않는다. 나머지는 병합·PR·폐기로 닫는다.
- **재개의 폴더:** `managed`·`directory`는 저장한 `workdir`가 지금도 링크 없이 같은 폴더를 가리킬 때만 재개한다(`agents.folder_invalid`).
- **전이 규칙:**
  - 도구 프로세스 종료는 scope unit 종료로 안다. 종료 코드가 128+신호이면 `failed(reason=killed:<신호>)`로 둔다. 다른 도구(이 PC의 wsl-resource-guard는 사용자 scope 프로세스를 화면에서 끝낼 수 있다)나 커널 OOM이 끝낸 경우다. 화면은 "외부에서 종료됨"과 [재개]를 보인다.
  - 재부팅 뒤 데몬이 시작하면, `running`·`waiting`·`idle`인 터미널 작업 중 tmux 세션이 없는 것을 `failed(reason=session_lost)`로 바꾸고 [재개]를 제공한다. 대화는 답변 중이었을 때만 그렇게 바꾸고 [재연결]을 제공한다.
- **worktree 위치:** `<프로젝트 상위 폴더>/<프로젝트 이름>-agents/<slug>`.
  - 프로젝트 자동 탐색에서 `*-agents` 폴더는 제외한다.
  - 이 폴더는 등록한 프로젝트의 쓰기 허용 범위(§12)에 포함된다.
- **폴더 규칙:** 저장하는 `workdir`는 링크를 푼 절대 경로다. Devbox의 데이터·설정·unit 폴더 안에서는 시작하지 않는다(`agents.folder_private`). Devbox가 지우는 폴더는 `worktree` 작업의 작업 폴더뿐이고(폐기, 병합·PR 뒤의 자동 정리, 정리 목록), 다른 열린 작업·살아 있는 셸·끝나지 않은 실행이 그 폴더나 그 아래를 쓰면 지우지 않는다(`agents.folder_in_use`). 쓰는 곳을 읽지 못해도 지우지 않는다. 편집기·Windows 프로그램이 연 폴더와 셸 뒤에서 도는 프로그램의 폴더는 알 수 없다.
- **신뢰하지 않은 폴더의 Git:** 폴더 보기의 변경은 `git status --porcelain=v2 --ignore-submodules=dirty`와 파일별 `git diff --no-ext-diff --no-textconv`로 읽고, 그 밖에는 설정 이름·HEAD·속성 조회(`config`·`rev-parse`·`check-attr`)만 실행한다. `core.hooksPath=/dev/null`, `core.fsmonitor=false`, `GIT_NO_LAZY_FETCH=1`, 색인을 고치지 않는 설정으로 실행하고, 설정된 필터(`clean`·`process`·`required`)는 환경 변수로 비운다. 필터를 비울 수 없는 옛 Git(2.31 미만)에 필터가 설정돼 있거나, 지연 fetch를 끌 수 없는 옛 Git에서 부분 복제 저장소를 열면 변경을 열지 않는다(`folders.git_unsupported`). 파일 보기와 찾기는 된다.
- **브랜치:** `agent/<slug>`. 겹치면 `-2…-99`를 붙인다(`agent_hub/plan.rs` 이식).
- **hook 주입(PL-5):** 사용자 설정 파일(`~/.claude/settings.json`, `~/.codex/config.toml`)은 건드리지 않고 실행 인자로만 넣는다.
  - Claude: `claude --settings <데이터 폴더>/agent-hooks/claude.json`. `PermissionRequest`(즉시 → `waiting`), `Notification`(stdin의 `notification_type`이 `permission_prompt`·`agent_needs_input` → `waiting`, `idle_prompt` → `idle`. `idle_prompt`는 턴이 끝난 뒤 60초 넘게 입력이 없을 때 오는 알림이라 질문이 아니다. 알 수 없는 notification_type은 무시), `Stop`(→ `idle`), `UserPromptSubmit`(→ `running`), `SessionStart`(세션 ID 기록)을 `<devbox> agent event --from claude`로 보낸다. stdin JSON의 `session_id`·`message`를 쓴다.
  - Codex: `codex -c 'notify=["<devbox>","agent","event","--from","codex"]'`. 마지막 인자의 JSON(`type = agent-turn-complete`, `last-assistant-message`)은 완료 후보이다. 정확한 rollout의 `source=cli`·`thread_source=user`와 작업 launch/workdir를 검증해 최초 주 thread를 연결하고, 그 주 thread의 lifecycle로 확인한 현재 turn까지 일치할 때만 `idle`로 바꾼다. 같은 ENV/cwd의 자동 제목 thread·이전 turn 완료는 무시한다. newest-cwd 파일/첫 notify 선택은 금지하고, metadata 누락·모호함은 상태 불변·bounded retry·typed diagnostic으로 처리한다. 알려진 주 thread resume도 ID를 검증한다(04 Task 8·10). Codex의 승인 대기는 notify에 없고, Codex hook(`PermissionRequest`)은 사용자가 신뢰 승인을 해야 동작하므로 기본으로 쓰지 않는다. 대신 tmux 출력 감지(일정 시간 출력 없음 + 프롬프트 패턴)로 `waiting`을 추정한다. 완료는 바이트 위치나 완료 보고의 마지막 입력 글로 이번 지시의 것임이 확인될 때만 적용한다. 시각은 증거로 쓰지 않는다.
  - 환경 변수 `DEVBOX_AGENT_ID`, `DEVBOX_INSTANCE`, `DEVBOX_PORT`를 넣는다. hook 명령은 `DEVBOX_AGENT_ID`가 없으면 아무것도 하지 않는다.
  - S0a에서 두 도구의 현재 버전(claude 2.1.x, codex-cli 0.160.x)으로 실제 동작을 확인한다.
- **기록 고정:** `closed`가 될 때 지시문·이어서 지시 이력·세션 ID·토큰 합계·커밋 목록·결과를 DB에 남긴다.

### 9.3 이식 표

| 출처(v0.9.0) | 대상 | 방식 |
|---|---|---|
| `crates/runtime-engine/src/core/cron.rs` (+테스트) | `runtime::cron` | 그대로 이식 |
| `crates/activity-engine/src/core/{sessionizer,privacy,idle,attribution}.rs` (+테스트) | `activity::model` | 그대로 이식. v0.9.0에는 AU-K2(반복 관찰 뒤 idle 종료 시 마지막 입력 뒤 298초 집계) 수정이 이미 들어 있다. 회귀 테스트 `idle_retroactively_excludes_all_last_input_tail_intervals` 등을 함께 옮긴다 |
| `apps/devbox-workspace/src-tauri/src/agent_hub/plan.rs`의 slug·branch (+테스트) | `agents::model` | 그대로 이식 |
| `crates/wsl-helper/src/agent_usage.rs`, `agent_resources.rs` | `agents::usage` | 이식 후 정리(Linux 직접 접근) |
| `crates/wsl-helper/src/document.rs`, `crates/knowledge-vault-engine/src/platform/document_publish.rs`의 RENAME_EXCHANGE | `documents::sys` | 그대로 이식 |
| `crates/knowledge-vault-engine/src/core/{rename,vault}.rs` | `notes` | 참고(링크 재작성 규칙) |
| `crates/terminal-engine/src/core/{multiplexer,shell_integration,parsers}.rs`, `packages/workspace-features/src/terminal/lib/orderedInput.ts` | `terminal`, 화면 | 참고 + `orderedInput` 그대로 |
| `crates/repositories-engine/src/commands/conflicts.rs`, `core/cleanup.rs`, `core/history_diff.rs` | `git` | 참고 |
| `packages/api-studio-features/src/requests/lib/importers/*`, `lib/{codegen,assertions,captures,jsonPath,graphql,openapi}.ts` (+테스트) | 화면 `tools/api` | 그대로 이식(TS) |
| `packages/api-studio-features/src/transforms/tools/*` (+테스트) | 화면 `tools/transforms` | 그대로 이식(TS) |
| `crates/http-client-engine/src/commands/request.rs`(AU-AS 수정본) | `api::http` | 참고 + 테스트 이식 |
| `crates/webhook-core` | `webhooks` | 이식 후 정리 |
| `crates/product-ipc/src/lib.rs`의 `TypeExporter`, `issue_codes!` | `protocol`, `xtask` | 참고 |
| `crates/agent-protocol`의 프레임 디코더(부분 수신·poisoning) | `protocol::frame` | 참고 + 테스트 이식 |
| `crates/markdown`(ammonia 설정) | `notes::render` | 그대로 이식 |

### 9.4 검토 결함 추적표 (CV·AR → 새 구조)

CV·AR이 확정한 v0.9.0 결함을 새 구조에서 어떻게 막는지 적는다([08 §8](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/08-review-record.md)). "구조로 제거"도 시험 하나는 둔다. 구조가 막는다는 주장을 시험으로 고정하기 위해서다. 입력값은 AR이 실행으로 재현한 값이다.

- 이 표는 00-roadmap §7에 있던 것을 S8-2(2026-11-03)에 옮겼다. 시험 위치의 S·Task 번호는 [끝난 계획](history.md)의 과제다.

| 출처 | v0.9.0 결함 | 새 구조에서 | 설계 | 시험 위치와 입력 |
|---|---|---|---|---|
| CV-F01 | Git 충돌 미리보기 뒤 외부 편집을 오래된 해결안으로 덮어씀 | 회귀 시험 | §9.1-1 | S4-6: 미리보기 → 외부 수정 → 적용 → 적용 거부, 작성 중 해결안 보존, stage 변화 0 |
| CV-F02 | 복구 CAS 오류 코드를 문자열 정규식으로 분류해 재시도가 반복됨 | 구조로 제거: 오류는 생성된 코드 타입으로만 분류 | §5.3, §9.1-2 | S3 Task 3: `documents.conflict`를 두 번 연속 받아도 같은 문서 버퍼·저널을 덮지 않음 |
| CV-F03·AR-F13 | dirty 파일 rename·다시 읽기·디스크 것 선택 뒤 옛 복구본이 다음 시작에 다시 나옴 | 회귀 시험 | §8.4 표(rename·Conflict·Recovering 행) | S3 Task 2·3: dirty → rename → 저장 → 다시 열기에서 옛 경로 저널 0개. Conflict → [디스크 것] → 다시 열기에서 Recovering 아님 |
| CV-F04·AR-F03 | 건너뛰기·취소된 생산 요청의 이전 캡처 값을 다음 요청이 사용 | 회귀 시험 | §9.1-4 | S5-3: 이전 토큰이 있는 세션에서 생산 요청을 비밀 재검토 skip·파일 누락 skip·취소 → 소비 요청 송신 0회, `stopOnFailure` 참·거짓 모두. 정상 토큰 갱신은 이전 값을 입력으로 쓸 수 있음 |
| CV-F05 | 문법이 틀린 활성 헤더를 조용히 빼고 전송 | 회귀 시험 | §9.1-4 | S5-2: 이름 `X API Key`, 값에 개행 → 전송 전 `api.invalid_header{index}`, 네트워크 송신 0회 |
| CV-F06 | 내부 복구 파일이 노트 색인·위키링크·rename 재작성 대상 | 구조로 제거: 저널은 데이터 폴더. 같은 폴더 임시 파일·`.trash/`는 제외 규칙 | §9 `documents`, §9.1-2 | S3 Task 4·7: `.devbox-tmp-*`·`.trash/` 아래 노트가 트리·검색·백링크·링크 재작성에 나오지 않음 |
| CV-F07·AR-F11 | 내용 변화 없는 WSL heartbeat가 검색을 다시 실행하고 선택·메뉴를 닫음 | 구조로 제거: 관찰 시각만 바뀐 상태는 rev를 올리지 않음 | §5.5 R8, §9.1-5 | S3 Task 7: 색인 상태의 관찰 시각만 바뀐 이벤트 3회 → `search.query` 추가 호출 0, 선택 유지 |
| CV-F08·AR-F05 | 활동 저장 실패 시 확정 세션 유실, 화면은 정상 수집 표시 | 회귀 시험 | §9.1-6 | S3 Task 8: 3세션 중 두 번째 INSERT 실패 주입 → "저장 중단" 표시 → 회복 뒤 3건 모두, 중복 0 |
| CV-F09·AR-F16 | 업데이트 다운로드 중 화면 이동 뒤 진행·취소를 잃음 | 구조로 제거: 진행은 Windows 앱이 소유 | §9.1-7 | S6-3: 다운로드 중 창 닫기·다시 열기 → 같은 진행·취소 |
| CV-F10 | 위키링크 rebuild helper | 해당 없음(CV가 결함 아님으로 판정) | — | — |
| AR-F01 | 승인 뒤 외부 checkout이 일어나면 승인하지 않은 브랜치를 push | 회귀 시험 | §5.2 `expect`, §9.1-12 | S1 Task 6·9(병합·PR·폐기), S4-5(push·pull): A 상태 확인 → 외부에서 B checkout → 승인 → `git.state_changed`, 원격 ref 변화 0. 변화 없는 A는 정상 |
| AR-F02a·b·c | `localhost` health 실패, "재시작 안 함"인데 health 실패로 재시작, 시작 유예 미적용 | 구조로 제거: health로 재시작하지 않음 | §9.1-17 | S2 Task 4·8: `restart = "no"` 서비스가 `exit 1` → 재시작 0회. `127.0.0.1`·`::1`·`0.0.0.0`에서 수신하면 모두 "준비됨" |
| AR-F04·AR-F15 | 생성 성공 뒤 목록 조회 실패 → 다시 저장하면 중복 생성. 서비스 상세가 처음 읽은 값에 고정 | 구조로 제거: `clientRequestId` 멱등, 생성 응답으로 화면 확정, rev 규칙 | §9.1-13 | S2 Task 13: 생성 성공 + `runtime.list` 실패 주입 → 편집기는 생성된 ID의 수정 모드, 다시 저장해도 생성 1회. 시작·재시작 뒤 열린 상세의 PID·실행 ID가 최신 |
| AR-F06·F07·F08 | 본문 종류 전환·gRPC 필터 전환으로 초안 소실, 늦은 gRPC 응답이 다른 메서드 화면 아래 출처 없이 표시 | 회귀 시험 | §9.1-14 | S5-3: GraphQL → 없음 → GraphQL에서 세 필드 보존, JSON → GraphQL 편집 → JSON에서 본문 보존(송신·저장은 활성 종류만). S5-5: 메서드 A 초안 → 필터로 B → A에서 초안 보존. A 대기 중 B 선택 → A 응답은 "A의 결과"로 표시 |
| AR-F09 | 정규식 위치를 Rust byte로 주고 화면은 UTF-16으로 자름 | 구조로 제거: 변환 도구는 TS에서 실행 | §9.1-15 | S5-7: `가a나`에서 `a` → 1..2, `😀a`에서 `a` → 2..3, 조각을 이으면 원문과 같음 |
| AR-F10 | 기본 템플릿의 빈 title 때문에 새 노트가 파일 이름으로 검색되지 않음 | 회귀 시험 | §9.1-16 | S3 Task 4·7: `title: ""`·`title: "  "`·title 없음 → 색인 제목은 파일 이름(`idea`), 이름 검색 1건 |
| AR-F12 | 늦게 끝난 Timeline 조회가 최신 수집 제어 표시를 덮음 | 구조로 제거: 조회마다 별도 query + R5 | §5.5, §9.1-5 | S3 Task 11: `activity.day` 응답을 늦게 풀어도 `activity.status`의 "수집 중" 표시 유지 |
| AR-F14 | 빠른 반복 종료에도 재시작 간격이 1초로 고정 | 정책 결정: systemd 단계 증가 | §4.3, §9.1-10 | S2 Task 4: `unit_args`에 `RestartSteps=5`·`RestartMaxDelaySec=30s` 포함, 한도 초과 → `failed` 알림 1회, 수동 재시작은 한도 초기화 |
| AR-D01 | 여러 노트 링크 재작성 도중 프로세스 종료 시 참조·대상 불일치 | 회귀 시험 | §9.1-3 | S3 Task 5: 대상 이동 직후·첫 참조 재작성 뒤 두 지점에서 서비스 종료 → 다음 시작에 진행 저널로 나머지를 처리하거나 목록으로 보여 줌 |

## 10. 설치·업데이트·릴리스

- **빌드:**
  - Linux 바이너리: `x86_64-unknown-linux-musl` 정적 빌드(Linux CI).
  - Windows 앱: Tauri NSIS(`installMode: currentUser`), Windows CI 러너. Linux 바이너리를 리소스로 포함한다.
- **설치:**
  1. setup 실행 → 사용자 폴더에 설치 → 앱 시작
  2. §6.5 확인 → `devbox setup` → 연결
  3. 첫 화면(에이전트)이 열린다.
  - 관리자 권한은 필요 없다(WSL 설치가 필요한 경우는 예외).
- **업데이트(릴리스 빌드만):**
  1. prod 채널의 정식(`x.y.z`) 버전 앱만 24시간에 최대 한 번(재시작해도 유지되는 마지막 확인 시각 기준)과 요청 시 GitHub Releases `latest`를 조회한다.
  2. 새 버전이면 상태 표시줄·설정에 알린다.
  3. [업데이트 다운로드] → `devbox-<v>-setup.exe` 하나를 받아 크기·GitHub 자산 digest(SHA-256)와 비교 → [업데이트] → 실행 중 작업 요약을 보여 주고 확인받는다. 앱이 실행한 Windows 작업이 진행 중이거나 상태를 모르면 설치를 막고 사용자가 직접 끝내게 한다. 업데이터는 그 작업을 중지하지 않는다.
  4. 모든 창이 종료(열린 문서 저장 준비)를 승인하고 이전 앱 process 종료가 확인된 뒤 `/S`로 setup이 실행되고 앱이 다시 열린다. 실패·상태 불명은 다음 실행에서 표시하며 상태 불명은 자동 재시도하지 않는다.
  5. 새 앱이 데몬을 다시 배치한다(§4.6).
  - 서명 기반 Tauri updater는 쓰지 않는다(ADR 0016).
  - 개발 빌드(`1.0.0-dev`)·릴리스 후보(`1.0.0-rc.N`)처럼 pre-release가 붙은 버전과 dev·accept 채널은 업데이트 확인을 끈다.
- **자산 이름:** `devbox-<v>-setup.exe`. v0.9.0 업데이터가 찾는 `Devbox_{v}_x64-setup.exe`·`release-manifest.json`과 겹치지 않는다. v1.0.0 릴리스 노트에 "새 앱 수동 설치 → v0.9.0 수동 제거"를 적는다.
- **제거:** NSIS 제거 프로그램이 Windows 쪽을 지운다. WSL 쪽 데이터는 남긴다. 앱 진단의 "WSL 쪽 정리" 버튼이 unit과 바이너리를 지운다.
- **self-check:** `Devbox.exe --self-check`는 실행 여부와 내장 Linux 바이너리 버전 일치만 확인한다.
- **릴리스:**
  1. 주석 태그 `vX.Y.Z` 또는 `vX.Y.Z-rc.N`을 push한다. 워크플로는 `v*` 태그에서 시작하고 `scripts/release.py`가 다른 형식과 주석 없는 태그를 거절한다. `-rc.N`은 GitHub prerelease로 공개한다.
  2. 워크플로가 Linux 테스트·빌드 → Windows 빌드 → self-check → GitHub Release(setup 하나) 순으로 진행한다.
  - 문제가 있으면 다음 패치 버전을 낸다.
- **개발:**
  - WSL에서 `pnpm dev`: Vite(1450, strictPort) + `devbox daemon --instance dev` + dev-gateway(1451).
  - Windows 껍데기를 확인할 때만 `scripts/win-dev.ps1`(UNC 경로에서 `pnpm tauri dev`, 인스턴스 `dev`)을 쓴다.
  - 직접 써 보기(dogfood) 설치 파일은 기본으로 CI(`windows.yml`) 산출물을 `scripts/dogfood.sh`로 받는다. Windows 쪽 Rust·MSVC·pnpm을 설치했다면 `scripts/win-build.ps1`로 로컬에서 만들 수도 있다.
- **설치 채널(S2 Task 15c):** `prod`(실사용, 릴리스 자산)와 `accept`(에이전트의 설치본 수용 검증 전용) 두 가지다. 채널은 빌드할 때 정한다. `windows.yml`은 PR에서 Windows 컴파일·시험을 하고 수동 실행에서 두 채널의 NSIS를 함께 만들고(`devbox-setup`·`devbox-setup-accept` 산출물), 태그 릴리스에는 prod만 올린다. `accept` 채널은 prod와 Windows identifier·설치/데이터 폴더·프로토콜·자동 시작·단일 인스턴스 키가 다르고, WSL 쪽도 인스턴스 `accept`와 채널 전용 바이너리 경로·unit 템플릿을 써서 prod의 `~/.local/share/devbox/bin/devbox`·`devbox@.service`를 바꾸지 않는다. 전역 단축키는 OS 전역이라 prod가 실행 중이면 `accept`의 등록이 실패할 수 있다. 이때 단축키 항목만 미실행으로 기록한다.

## 11. 검증과 개발 방식

검증은 결함이 실제로 생기는 곳에 둔다. 검증 코드가 제품 코드보다 빨리 자라지 않게 한다(SC7).
로컬에서는 변경·직접 영향 범위와 실기를 확인한다. 코드 PR의 전체 검사는 GitHub Actions에서 나눠 실행한다([CONVENTIONS §5](../CONVENTIONS.md#5-검증)).

| 층 | 무엇 | 어디서 | 언제 |
|---|---|---|---|
| L1 | Rust 단위, 워크스페이스 테스트, Clippy, 포맷·RPC 생성물 검사, Python 시험 | Linux CI | 코드 PR마다 |
| L2 | `DEVBOX_INSTANCE=test-<난수>`로 실제 git·tmux·systemd user에서 데몬을 띄워 RPC 시나리오 실행 | Linux CI·실제 WSL | 코드 PR마다, WSL 수용은 아래 규칙대로 |
| L3 | 앱 타입 검사·Vitest·빌드, Playwright(Chromium) + dev-gateway + 실제 데몬으로 화면 E2E | Linux CI | 코드 PR마다 전부(별도 측정 제외) |
| 브라우저 부품 시험 | 실제 Chromium에서 데몬 없이 노트 편집기만 띄워 키·조합·초점·선택·배치 검증 | Linux CI | 코드 PR마다 전부 |
| L4 | Linux musl 빌드·테스트, Windows Rust·Tauri 검사 | `windows.yml` | 코드 PR마다. 설치본 빌드와 self-check는 수동 실행·코드 변경 main push·태그에서 수행 |
| L5 | 검증된 Windows CI 설치본 스모크 | 실제 Windows(WSL에서 절대 경로 PowerShell 호출) | 코드 PR 전 1회. 수용 예외와 SHA 변경 시 재검사는 CONVENTIONS §5·8 적용 |

- GitHub Ubuntu 러너에서 `XDG_RUNTIME_DIR`과 `DBUS_SESSION_BUS_ADDRESS`를 설정하고 systemd user 세션을 확인한다. CI에서 systemd user를 쓸 수 없으면 해당 L2 시나리오를 실제 WSL에서 필수로 확인하고 CI 실패도 해결한다.
- **flaky 테스트:** 발견한 PR에서 고치거나 지운다. 재시도 래퍼·격리 목록은 만들지 않는다.
- **PR 규칙:**
  - 1.0.0 뒤에는 작업 하나에 브랜치와 전용 worktree, PR을 하나씩 둔다([CONVENTIONS §8](../CONVENTIONS.md#8-git)).
  - PR 전 작업 브랜치 전체를 별도 검토하고 PROGRESS에 결과를 남긴다. 최종 SHA의 `Frontend (pnpm)`·`Rust (Cargo workspace)`·`Rust (Windows)`·`ci-ok` 필수 CI와 PR 리뷰 규칙(자동 리뷰 3회 상한, 꺼지면 독립 검토 1회)을 마친 뒤 squash 머지한다([CONVENTIONS §8](../CONVENTIONS.md)).
  - 진행 상태의 유일한 원장은 PROGRESS.md다. PR과 각 계획 문서 머리의 "상태" 줄은 이에 맞춘다. 체크박스는 작업 보조일 뿐이다.
- **에이전트 작업 규칙**
  - AGENTS.md는 한 장 이내로 쓴다. 로직은 좁은 실패 테스트부터 작성한다.
  - `pnpm verify:local`로 변경한 코드와 직접 영향받는 테스트를 검증하고, 완료 커밋·push 전 `pnpm exec biome ci .`를 실행한다. 로컬에서 `pnpm check`나 전체 Clippy·워크스페이스 테스트·빌드·E2E를 자동 실행하지 않는다. 실패를 고친 뒤 실패·영향 범위만 다시 검사한다.
  - 새 방어 장치·검증 단계를 더하기 전에 구조로 없앨 수 있는지 먼저 본다.
  - 파일 600줄, 컴포넌트 300줄을 넘으면 나눈다.
  - RPC 경계에 `serde_json::Value`를 쓰지 않는다. `Result<T, String>`은 §5.3의 허용 범위에서만 쓴다.
- **로컬 자원**
  - Rust와 화면 검사는 직렬로 실행한다. Cargo jobs·Rust test threads·Vitest 및 Playwright workers 각 1, CPU 2개·nice +10과 지원 cgroup 6/8GiB·swap 1GiB를 적용한다.
  - 무거운 검사 전에 `MemAvailable` 4GiB 미만, 메모리 PSI `full avg10` 2% 이상, 입출력 PSI `full avg10` 10% 이상 중 한 조건이 두 번 연속 관측되면 시작을 미룬다. cgroup 미적용 시 가용 메모리 2GiB 미만이면 즉시 무거운 빌드를 멈춘다.
  - 빌드 산출물 정리는 [CONVENTIONS §5](../CONVENTIONS.md#5-검증)를 따른다.
  - 무거운 검증은 한 번에 하나만 돌린다.

**성능과 정확도 비교**

- 빠른 열기는 입력이 바뀌면 이전 검색을 끊고 글자 조합이 끝나면 20ms 뒤 새 검색을 시작한다. 파일명 목록과 단어 경계는 같은 제외 규칙과 비공개 경로에 한해 30초 동안 재사용한다. 검색 응답의 `warnings`는 범위별로 생략할 수 있다. 색인이나 파일 목록을 읽지 못한 범위에는 다시 시도할 방법을 표시하고, 받았던 정상 결과와 표시 한도는 구분한다.
- 같은 환경과 합성 자료에서 배포용 빌드를 견준다. 단독 실행과 동시 부하, 처음 열기와 다시 열기를 나눈다. 일반 화면은 30회씩 세 세트에서 p50과 p95의 중앙값을 구한다. 미완료 표본은 판정을 보류한다. 기존 SC와 `pnpm perf`는 각각의 산식을 쓴다.
- 1.1.0의 p95 목표는 첫 데이터 표시 2.2초, 새 셸 첫 입력 1초, 열린 탭 전환·대화 출력·자동 완성 100 ms, 문서 입력 50 ms, 지난 대화 1,000건 검색·1,000행 표와 보드 전환 300 ms, 명령 500개 갱신 3 ms다.
- 빠른 열기는 고정 검색어 200개 중 195개 이상에서 원하는 파일이 상위 다섯에 들어야 한다. 입력 대기는 독립 자료 전체와 Codex의 줄 있는 입력칸·줄 없는 입력칸에서 각각 정밀도와 재현율이 모두 98% 이상이어야 한다. 활동 귀속은 재현율 95% 이상이고 다른 컴퓨터의 동명 프로젝트로 잘못 분류한 건이 없어야 한다.

### 실제 WSL·Windows 수용 검증

- SC3·SC4는 S0b 수용 시험처럼 고유 `DEVBOX_INSTANCE=test-<난수>`와 실제 user systemd에서 에이전트가 확인한다. `DEVBOX_NO_SCOPE` 없이 실제 `systemd-run --user --scope`를 거친다. 데몬 재시작 시 세션 유지와 tmux 종료 시 PTY 소실·SIGHUP 동작을 구분해 검증한다. §4.3에 따라 SIGHUP을 무시하는 프로세스는 남을 수 있으므로 작업 종료 시 scope를 명시적으로 멈추고 소유 자원만 정리한다. 실제 claude·codex hook을 각각 1회 발생시켜 `agents` 상태 반영을 확인한다. 가짜 hook·scope 우회 시험은 이 수용 검증을 대신하지 않는다.
- Windows 설치본 스모크는 에이전트가 WSL에서 PowerShell을 **절대 경로로 호출**해 CI 설치본을 설치·실행·제거한다(사용자 승인 2026-10-13). 실제 앱 실행과 배포 빌드는 Windows에서만 한다. `scripts/dogfood.sh`처럼 해당 브랜치 최종 SHA의 `windows.yml` 산출물을 받고 저장소·workflow·run·source SHA와 설치 파일 SHA256을 확인한 것만 사용한다. 출처·해시를 PROGRESS와 PR 본문에 기록한다.
- PR 전 로컬 변경·영향 검사와 브랜치 전체 검토를 마치고 최종 소스 SHA를 push한다. 수용 대상이면 해당 브랜치에서 `windows.yml`을 수동 실행하고 `accept` 설치본으로 스모크를 마친 뒤 PR을 연다. PR의 Windows 검사는 설치본을 만들지 않는다.
- 공통 S0b 범위: 첫 실행 배포판 선택, WSL 바이너리 배치, setup, `wsl.exe` 브리지, ping·projects 목록·추가, 창 닫기 뒤 Job 정리. 각 S가 추가한 Windows 기능을 함께 확인한다. S1은 알림·트레이·전역 단축키·분리 창이며 창 닫기와 앱 완전 종료의 Job 수명을 구분한다.
- S2 Task 15c부터 스모크는 `accept` 채널 설치본만 쓴다(사용자 결정 2026-10-14). prod 설치본·`devbox@prod`는 사용자의 실사용 자원이라 바꾸지 않고(불변 확인용 읽기 전용 해시·상태 비교만 한다), 있어도 멈추지 않는다. `accept` 채널 자원이 소유 표식 없이 이미 있을 때만 **제거하지 말고 멈춰서 묻는다**. Task 15c 전 스모크(prod 채널)는 기존 규칙대로 v1 설치본이나 `devbox@prod` 데이터가 있으면 멈춰서 묻는다. v0.9.0 앱(`com.devbox.*`, DevboxSuite)과 기존 devbox 데이터는 건드리지 않는다. 이번 스모크가 만든 설치 경로·데이터·WSL unit·소켓만 제거한다. 기존 자원과 소유 자원을 설치 전후 비교해 식별한다.
- 설치본 스모크는 `windows-acceptance` 공통 잠금(S2 Task 15b)을 잡고 한 번에 하나만 한다.
- UAC 승인 창·재부팅·사용자 클릭이 필요하면 멈추고 보고한다. 앱·데몬 로그, `systemctl --user` unit 상태, 진단 정보와 필요시 스크린샷으로 근거를 남긴다. UI 자동 조작이 필요하면 tauri-driver/WebDriver 등 가능한 방법을 검토하고 쓸 수 없으면 **그 항목만 미실행**으로 기록한다.
- 로컬·CI·실기 결과를 PROGRESS와 PR 본문에 **PASS·FAIL·NOT_RUN**으로 구분한다. 자동 시험 성공을 Windows 실기 PASS로 바꾸지 않는다. 사용자에게 중간 확인 목록을 넘기거나 실사용을 기다리지 않는다. R1 30분 유휴 유지와 R2 WSL shutdown 뒤 재연결(걸린 시간 기록)은 **S6 공개 직전 사용자 확인**으로 남기며 그전까지 미실행이다(07 S6-6).

## 12. 보안 범위 (ADR 0016 유지)

**작업 위임 끄기**

도구 하나만 막으려면 해당 어댑터의 `delegates()`가 `DelegateWay::No`를 돌려주게 한다. 전체를 막으려면 `crates/agents/src/delegation/mod.rs`의 `AVAILABLE`을 `false`로 바꾼 판을 낸다. 이 데몬은 시작할 때 켜진 허용을 끄고 작업이 없는 자리를 돌려준다. 다시 여는 도구에는 위임 서버를 넣지 않는다. 켜기·새 작업 맡기기·추가 지시는 막히고 대상과 쓴 횟수, 자식과 소식, 중단은 남는다. 기능을 되살린 판에서도 사용자가 다시 켜야 한다.

**지난 대화의 보안과 복구**

인용·인계는 모양을 아는 토큰과 저장된 비밀 값을 가린다. 모든 비밀을 찾을 수는 없다. 기록 지우기는 디스크의 바이트나 기존 백업을 지우지 않는다. 문제가 생기면 `app/src/features/agents/limits.ts`의 `IMPORT`(새로 가져오기)·`HANDOVER`(인계), `crates/agents/src/history/keep.rs`의 `DAILY_DELETE`(기간에 따른 지우기)를 `false`로 바꾼 판을 낸다. 초안, 가져온 대화, 전달 상태와 저장한 기간은 그대로 둔다.

**유지하는 것**
- 데몬은 unix socket(0600)만 연다. TCP 예외는 §5.1의 셋뿐이다.
- 대화의 호스트는 사용자만 들어가는 폴더(0700)에 소켓(0600)을 열고, 다른 사용자의 연결은 읽지 않고 닫는다.
- dev-gateway는 개발 전용이고 토큰 + Origin 검사를 한다.
- 웹훅 LAN 허용은 사용자가 켤 때만 한다.
- 비밀은 DPAPI 봉인 키로 암호화한다. 로그·파일·인자·MCP 응답에 평문을 남기지 않는다.
- 개인정보 규칙은 fail-closed로 동작한다.
- Markdown을 살균하고, CSP를 적용한다.
- 파일 쓰기·삭제는 등록한 프로젝트(에이전트 worktree 폴더 포함)·vault·devbox 데이터 폴더 안에서만 한다(`realpath` 확인 + `O_NOFOLLOW`). 독립 폴더는 만들기만 한다.
- 프로젝트 밖에서도 셸·에이전트 작업·개인 작업을 시작할 수 있다. 폴더 선택은 실행 위치를 정할 뿐 파일 접근을 격리하지 않는다. 에이전트 작업을 고른 폴더에서 시작하는 메서드, 대화의 글을 읽고 지시하고 요청에 답하고 설정을 바꾸는 메서드, 폴더 보기는 앱 채널에서만 받는다. 작업 목록에 있는 첫 지시, 제목, 폴더, 알림 한 줄은 `devbox` 명령과 MCP도 읽는다(§9).
- 작업 폴더에 도구의 설정 파일이 있으면 대화를 열기 전에 그 파일을 쓸지 묻는다. 그 파일이 명령을 실행하거나 묻지 않고 실행할 명령을 늘릴 수 있어서다. 답은 도구와 폴더마다 저장하고(독립 폴더는 `~/devbox-work`, 작업 폴더는 프로젝트 폴더의 답을 쓴다), 새 파일이 생기거나 그 자리의 폴더가 바뀌면 다시 묻는다. Claude Code는 열려 있는 동안에도 새 설정을 스스로 읽으려 한다. Devbox가 막으므로 그 대화를 다시 열 때까지 쓰지 않는다. OpenCode, Antigravity, omp는 막을 수 없어, 지시를 보내기 바로 전에 폴더를 다시 살피고 새 파일이 있으면 답할 때까지 지시를 붙잡는다. 답변이 도는 사이에 생긴 파일과 지시 없이 바로 실행되는 것(OpenCode의 새 플러그인·MCP 서버, omp의 새 설정 파일에 적힌 확장)은 막지 못한다. 프로젝트의 저장소 명령 승인(§7)과는 다른 답이다.
- 폴더 보기는 읽기 전용이다. 연 폴더에서 링크를 따라가지 않고 열며, Devbox의 데이터·설정·unit 폴더는 목록·내용·찾기·변경에 넣지 않는다. 등록하지 않은 저장소의 명령(hook·fsmonitor·필터·외부 diff·textconv·지연 fetch)은 실행하지 않는다(§9.2).
- MCP 쓰기 도구는 기본으로 끈다.
- 외부 프로젝트를 처음 등록할 때 Git 실행 설정(`core.fsmonitor`·`core.hooksPath`·`filter.*`·`diff.external`)을 한 번 검사하고 경고한다.

**하지 않는 것**
- 코드 서명·업데이트 서명
- 렌더러 대상 session·route·replay·provenance 검사
- 네이티브 확인 대화상자
- 같은 사용자로 실행한 프로그램의 신원을 별도로 인증하는 기능(앱 채널 구분은 §9)

## 13. 기존 ADR 처리

- 새 ADR은 **0017 "재구축: 단일 앱 + WSL 데몬"** 하나다. 이 설계(01-design)를 원장으로 가리킨다.
- 옛 ADR은 상태 줄만 갱신한다(형태가 바뀐 0006·0008·0013은 대체 이유 한 줄을 더했다).
  - 대체됨(0017): 0001, 0002, 0003, 0004, 0006(Linux 형태로 축소), 0007, 0008(DPAPI 키 형태로 변경), 0009, 0010, 0011, 0012, 0013(모든 이전 데이터로 확대), 0014, 0015. 0006·0008·0013은 v1에서 형태가 바뀌어 대체로 본다(계획 10 S8-2 ADR).
  - 채택 · 0017에서 형태 조정: 0005, 0016. v1 형태는 ADR 0017 결과에 적었다.

## 14. 위험과 대응

| ID | 위험 | 대응 | 확인 시점 |
|---|---|---|---|
| R1 | WSL 배포판 유휴 종료(연결 없으면 15초)로 데몬·tmux가 멈춤 | 트레이 앱이 브리지 연결 유지, 자동 시작 기본 켬, 종료 시 경고, `instanceIdleTimeout=-1` 선택 안내. 합격 기준: 앱이 연결된 상태로 30분 유휴 뒤에도 WSL·데몬 유지(설치 창을 열고 연결 유지; 트레이 동작은 S1) | S6 공개 직전 사용자 확인(그전 미실행) |
| R2 | systemd user manager 동작 차이 | WSL이 로그인 세션으로 user manager를 띄움(실측), linger는 보험. 합격 기준: `wsl --shutdown` 뒤 앱이 다시 띄우고 데몬이 정상 복귀 | socket activation은 S0a 완료, shutdown 복귀·걸린 시간은 S6 공개 직전 사용자 확인(그전 미실행) |
| R3 | `wsl.exe` stdio 브리지의 지연·처리량·바이너리 안전성 | `cat` echo 실측은 목표의 수십 배(p50 0.16ms, 77–93 MiB/s, 바이너리 일치). S0a에서는 실제 bridge + 데몬 경로로 한 번만 확인. 미달이면 WSL localhost TCP + 토큰으로 전환 | S0a |
| R4 | Tauri Windows 빌드가 Windows에서만 가능 | 화면은 브라우저 + dev-gateway로 개발. 껍데기 변경은 드묾 | S0b |
| R5 | 에이전트 CLI(Claude Code·Codex·opencode·pi·Antigravity)의 hook·인자·로그 형식 변경 | 도구별 연결을 `crates/agents/src/hooks.rs`(Claude 설정·Codex notify)·`plugin_event.rs`와 `crates/agents/assets/`(opencode 플러그인·pi 확장)·`antigravity.rs`(Antigravity hook 폴더·payload·빈 입력창)에, 화면 감지(입력 대기)를 `crates/agents/src/family_patterns.rs`에 모은다. 그 기본 패턴은 프로필의 `hooks` 계열마다 `id`와 상관없이 늘 붙고(Codex의 화면 가운데 확인 상자와 화면을 덮는 보기는 읽은 화면 전체에서 찾는다), `profile.rs`의 `waitingPatterns`는 거기에 더해진다. 계약은 `crates/agents/tests/fixtures/`의 fixture로 시험한다. 실제 녹화(Codex 0.164.0 폴더 신뢰 화면, pi 1.3.0 화면, opencode 1.19.3 이벤트·export와 2.6.3 이벤트, Antigravity 1.5.17 화면·hook payload·기록 파일)와 도구의 공개 소스·설치본 문자열에서 만든 fixture(Codex 0.164–0.166 화면, Claude 폴더 신뢰·셸 모드, opencode 셸 모드)를 머리말에 구분해 적고, 소스·문자열 기반은 S7-14에서 실제 화면으로 확인한다. 환경 점검이 devbox가 확인한 가장 낮은 버전보다 낮은 CLI를 경고한다 | S0a·S1·S7 |
| R6 | 재구축이 기능 동등에 이르기 전에 멈춤 | 사용 빈도 순서. 각 S 끝의 빌드가 단독으로 쓸 만해야 함. **전환점:** S2 뒤 에이전트·실행·터미널의 선택적 조기 사용을 안내하되 기다리지 않음. 기능 완성 뒤 실사용이 기본 | 매 S |
| R7 | WSL 안 LSP 메모리 | 지연 시작, 세션 0개부터 15분 유휴 종료, 메모리 표시 | S4 |
| R8 | 다시 비대해짐 | SC8 예산 점검, "구조 먼저" 규칙 | 매 S |
| R9 | 같은 체크아웃에서 여러 에이전트 세션이 동시에 작업 | 하위 프로젝트마다 전용 worktree와 브랜치, 원본 체크아웃은 main | 상시 |
| R10 | systemd가 띄운 데몬에서 WSL interop(Windows 실행 파일 호출)이 안 될 수 있음 | S0a에서 확인. 안 되면 Windows 대상 작업·DPAPI 풀기·외부 열기를 Windows 앱이 대신 실행(브리지로 요청) | S0a |
| R11 | v0.9.0과 공존(단축키·트레이·활동 수집·업데이트 자산) | 개발 빌드 단축키 분리, 활동 수집 한쪽만, 자산 이름 분리, 개발 빌드 업데이트 끔 | S0b·S6 |
| R12 | Tauri 알림 플러그인은 데스크톱에서 클릭 이벤트가 없음(확인됨) | WinRT 토스트 + protocol activation + deep-link를 `crates/win`에서 직접 구현. 설치본에서만 동작 | S1 |
| R13 | systemd user manager 환경이 빈약해 실행·tmux에서 사용자 도구를 못 찾음(확인됨) | setup이 로그인 셸 환경을 잡아 `EnvironmentFile`로 주입, doctor 점검, [환경 다시 잡기] | S0b |
| R14 | inotify instances 한도(기본 128)가 LSP·감시기를 함께 쓰면 부족 | doctor가 한도와 사용량을 보이고, 늘리는 명령을 터미널에서 실행하도록 안내 | S4 |

## 15. 하위 프로젝트

| ID | 이름 | 완료 기준 요약 |
|---|---|---|
| S0a | 구조 확인 실험 | R3·R5(hook 획득)·R10·socket activation 자동 기준 측정, R1 유휴·R2 shutdown 복귀·걸린 시간은 S6 공개 직전 사용자 확인(그전 미실행), 결과를 ADR 0017 초안에 기록. 실패 항목은 대체 경로로 설계 갱신 |
| S0b | 걷는 뼈대 | 저장소 초기화(옛 코드·CI·지침 교체) · protocol·mux·core·cli(daemon·bridge·dev-gateway·setup) · `gen-ts` · 화면 골격(프레임·라우팅·RPC 클라이언트·연결 배너·오류 문구·팔레트 최소) · Windows 껍데기 최소(창·브리지·mux) · `system.ping`과 `projects.list/add`가 브라우저와 Tauri 양쪽에서 E2E 통과 · CI · 새 AGENTS.md·ADR 0017 |
| S1 | 에이전트·터미널·프로젝트 | 에이전트 전 과정(생성·준비 → 실행 → 입력 대기 알림 → 변경·커밋 검토 → 기준 반영 → 병합·PR·폐기·정리·재개), 격자 보기, 터미널 세션 유지·분리 창, 프로젝트 전환기·시작 구성(터미널·에이전트), 트레이·전역 단축키·알림, MCP 기본 도구, 이 섹션에 필요한 디자인 시스템 컴포넌트, SC3·SC4 |
| S2 | 실행·관찰 | 작업·서비스·예약·로그(소스 병합)·포트·프로세스·컨테이너·문제·WSL 상태, `.devbox/devbox.toml`, Windows 대상 실행, 비밀, 시작 구성(서비스), MCP 실행·로그 도구. **전환점** |
| S3 | 기록 | 노트·일일 기록·빠른 캡처·활동 기록·통합 검색, DocumentStore(노트 정책), MCP 노트 도구 |
| S4 | 편집·Git | 편집기 + 미리보기 + LSP, DocumentStore(코드 정책), Git 전체·충돌 해결·정리, Dependency Lens |
| S5 | 개발 도구 | API(순서대로 세 묶음)·웹훅·변환 도구 21종·개발 환경 점검·도구 설치. S2 뒤 S3와 동시에 진행(00-roadmap §3.6) |
| S6 | 마무리·출시 | S3·S4↔S5 기능 연결(S6-1b), 설치기·업데이트·릴리스 워크플로, 성공 기준 측정, 문서 정리, v1.0.0 |
