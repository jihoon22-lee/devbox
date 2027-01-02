# 과제와 검증 단위

## S00 · 개발 규약

- 선행 승인과 원본 확인 · 대상 AGENTS.md, CONVENTIONS.md, 01-design §11
- 입력 기존 check-inner와 CI → 결과 검증 분담과 릴리스 문서
- 실패 시험 · 분담 항목 누락
- 완료 · 전체 검사가 CI에서 빠지지 않는다
- 커밋 `docs: adopt scoped verification for the 1.2 release`

## S01 · 저부하 모드

- 선행 S00 · 대상 scripts/verify-resources.py, package.json
- 입력 메모리, PSI와 공유 잠금 → 결과 pnpm verify:local, 자원 기록
- 실패 시험 · 연속 압력·잠금 경합·PSI 없음
- 완료 · CPU 2, jobs와 workers와 시험 스레드 각 1로 직렬 검사하고 보류를 기록한다
- 커밋 `feat: add resource-aware local verification`

## S02 · 시험 실행 파일

- 선행 S01 · 대상 crates/cli/tests, scripts/ci-cli.py
- 입력 ACP·위임 시험과 support → 결과 공유 모듈과 CLI 시험 대상
- 실패 시험 · 기존 시험 누락·중복
- 완료 · 시험 목록과 CI 분할을 보존하고 링크 수를 줄인다
- 커밋 `test: consolidate related conversation targets`

## S03 · 공통 데이터

- 선행 S02 · 대상 agents, runtime, projects, api, daemon
- 입력 1.1.1 DB와 기존 백업 → 결과 도메인별 migration, 요청 식별과 확인 상태
- 실패 시험 · 구형 자료 변환 중단·미확인 이전 실행
- 완료 · 기존 자료와 예약을 보존하고 형식을 확인한다
- 커밋 `feat: persist task and orchestration records`

## S04 · A1 A2 A7 B2 · 답할 일과 결과

- 선행 S03 · 대상 agents/chat, delegation, harness/acp, agents 화면과 알림
- 입력 질문·turn·ChildNews → 결과 AttentionItem, agents.attention/snooze/mark_read
- 실패 시험 · 부모·자식 중복, 재연결, 미룬 뒤 새 승인
- 완료 · 질문 우선 이동, 미루기, 읽음, 자식 출처와 결과 구독이 창 간 일치한다
- 커밋 `feat: distinguish requests and unseen task results`

## S05 · A3 B7 · 선택과 복귀

- 선행 S04 · 대상 agents, runs, 홈
- 입력 작업 ID, PID와 시작 시각, 마지막 확인 → 결과 고정 대상과 복귀 요약
- 실패 시험 · 정렬 중 PID 재사용과 새 행 도착
- 완료 · 선택이 유지되고 종료 대상이 바뀌지 않는다
- 커밋 `feat: preserve row identity and summarize pinned activity`

## S06 · A4 A5 A8 B1 · 검사 근거

- 선행 S05 · 대상 runtime, agents, git, runs
- 입력 검사 정의와 작업 사본, 실행 시도 → 결과 VerificationEvidence, RunLineage, CompletionCriterion, runtime.evidence/recheck/lineage, agents.criteria
- 실패 시험 · 검사 도중 변경·일부 재검사·선행 준비 실패
- 완료 · 검사 범위와 유효성, 미해결 실패, 실제 선행 실행을 표시한다
- 커밋 `feat: track check evidence and run ancestry`

## S07 · A6 B4 · 대화와 계획

- 선행 S06 · 대상 harness, agents/chat, Feed
- 입력 timeline 위치, 도구와 ACP 단계 → 결과 TaskPlan, PlanStep, agents.plan, 목차
- 실패 시험 · 긴 답 뒤 추가 글, 계획 수정, 복귀
- 완료 · 필수 요청을 보존하고 펼침과 위치를 유지한다
- 커밋 `feat: navigate grouped tools and versioned plans`

## S08 · A9 B10 B11 · 선택 자료

- 선행 S07 · 대상 agents 인용과 인계, notes
- 입력 선택한 범위와 원본 지문 → 결과 ContextBundle, 보조 질문·개발 기록·재사용
- 실패 시험 · 오래된 자료, 기존 초안, 다른 프로젝트
- 완료 · 선택한 내용만 확인 후 전달하고 권한은 복제하지 않는다
- 커밋 `feat: reuse selected sources and task records`

## S09 · B8 B9 · 자원과 종료

- 선행 S08 · 대상 observe, agents/resources, 실행 화면
- 입력 scope, 프로세스 시작과 소켓 → 결과 ResourceSample, observe.task_resources/termination_status
- 실패 시험 · 프로세스 교체와 포트 재점유
- 완료 · 관측 불가와 실제 해제를 구분하고 추이를 제한한다
- 커밋 `feat: inspect resource history and process termination`

## S10 · B5 B6 C6 C7 · 비교와 기록

- 선행 S09 · 대상 agents, git, lsp, 변경 화면
- 입력 diff·회차 보고·LSP 능력·검사 근거 → 결과 agents.compare, 심볼 탐색, Agent Trace 0.1.0
- 실패 시험 · 기준 차이, 영역 겹침, 출처 불명
- 완료 · 기여를 추측하지 않고 비교와 로컬 내보내기를 제공한다
- 커밋 `feat: compare parallel edits and export contributions`

## S11 · C1 · 공동 작업 공간

- 선행 S10 · 대상 projects, daemon, 작업 화면
- 입력 등록 프로젝트와 승인된 기준 → 결과 Workspace, WorkspaceMember, workspaces.list/save/prepare/status
- 실패 시험 · 두 번째 저장소 준비 실패
- 완료 · 성공한 사본을 보존하고 실패한 멤버만 재시도한다
- 커밋 `feat: coordinate related repositories`

## S12 · A10 · MCP

- 선행 S11 · 대상 cli/mcp, agent_tools, api/mcp
- 입력 초기화와 요청별 협상 → 결과 discover 및 양 세대 연결
- 실패 시험 · 구형 전용, 미지원 버전, 응답 유실
- 완료 · 실제 도구 호출을 중복하지 않고 권한을 지킨다
- 커밋 `feat: negotiate both MCP generations`

## S13 · B3 · 구조화된 결과

- 선행 S12 · 대상 agents/chat, 결과 화면
- 입력 A2UI 1.0, 자체 카탈로그 → 결과 StructuredResult, 입력 초안
- 실패 시험 · 잘린 메시지와 잘못된 참조
- 완료 · 지원하는 요소만 표시하고 원문을 보존한다
- 커밋 `feat: render validated A2UI results`

## S14 · C3 C4 · 외부 연결

- 선행 S13 · 대상 api, daemon, 에이전트 화면
- 입력 등록 주소와 비밀 참조 → 결과 AgentConnection, ExternalTask, connections.list/probe/send/task/cancel
- 실패 시험 · 조회 전용, SSE 분할·중단, 전송 유실
- 완료 · 지원 범위에 맞게 조회·전달·재개·취소·재생한다
- 커밋 `feat: connect outbound A2A and AG-UI clients`

## S15 · C5 · MCP Apps

- 선행 S14 · 대상 api/mcp, app/src-tauri, tools/api/mcp
- 입력 ui 리소스와 같은 연결의 공개 도구 → 결과 격리 WebView2와 확인 중계
- 실패 시험 · 바뀐 인자, 종료된 뷰, 미지원 권한
- 완료 · 격리와 중계를 모의 시험하고 실패 시 원문으로 돌아간다. Windows 양방향 실기는 S20에서 확인한다
- 커밋 `feat: host isolated interactive MCP views`

## S16 · C2 · 워크플로

- 선행 S15 · 대상 daemon, 워크플로 화면
- 입력 정의 버전, 단계, 대상과 권한 → 결과 WorkflowDefinition, WorkflowRun, workflows.save/start/pause/resume/cancel
- 실패 시험 · 순환·실행 중 수정·실패 분기
- 완료 · 기본 예제 넷, 병렬·확인·기록·재개를 지원한다
- 커밋 `feat: run versioned agent workflows`

## S17 · C8 · 자동 재호출

- 선행 S16 · 대상 workflows, agents/chat, 종료 확인
- 입력 확정된 입력·승인·조건과 원인 → 결과 AutomationGrant, 단계별 접수 이력
- 실패 시험 · 동시 조건·재시작·사용자 개입
- 완료 · 한도를 지키고 미확인 전송과 초안을 보호한다
- 커밋 `feat: bound automatic follow-up instructions`

## S18 · 통합과 안내

- 선행 S17 · 대상 app/e2e, acceptance/harness, docs
- 입력 전체 기능과 1.1.1 비교 자료 → 결과 모의 흐름, 한국어 안내와 복구 지침
- 실패 시험 · 다중 창·오프라인·갱신 중 입력
- 완료 · 수용 문서의 흐름과 회귀 조건을 대조한다
- 커밋 `test: cover integrated development journeys`

## S19 · 버전 변경

- 선행 S18 · 대상 manifest, lock, 고지
- 입력 검토한 기능 후보 → 결과 1.2.0 설치 입력
- 실패 시험 · 버전·고지 불일치
- 완료 · 런타임 버전과 고지 시험을 확인한다
- 커밋 `chore: prepare Devbox 1.2.0`

## S20 · 수용과 PR

- 선행 S19 · 대상 최종 브랜치, Windows accept
- 입력 검증한 소스 SHA → 결과 수용 근거와 단일 PR
- 실패 시험 · 잘못된 SHA·설치 실패·잔여 자원
- 완료 · Windows 양방향 실기와 필수 CI, 검토 후 squash하고 main을 확인한다
- 커밋 `docs: record release acceptance`
