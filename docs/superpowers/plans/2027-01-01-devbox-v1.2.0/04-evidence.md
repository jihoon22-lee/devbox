# 사용자 동작과 검증 위치

판정과 미실행 기록은 [진행 원장](../../../PROGRESS.md)에 둔다. 아래 경로는 저장소 루트를 기준으로 하며 화면 시험은 `app/src/`, Rust 시험은 각 crate의 `src/` 아래에 있다. 브라우저 시험과 설치본 수용은 각각 해당 소스의 실행 결과로 확인한다.

## 작업 홈과 승인

| 요구 | 사용자가 확인할 동작 | 연결 코드와 재현 시험 |
| --- | --- | --- |
| A1 | 요청이 먼저 표시되고, 없을 때 새 결과로 이동한다. 응답 없는 종료와 화면에서 추정한 대기는 완료 답변 수를 늘리지 않는다. | `agents/inbox.rs`, `agents/chat/apply_tests.rs`, `agents/service_tests.rs`, `features/agents/inbox.test.ts`, `features/agents/AgentCommands.test.tsx`, `workbench/FirstScreen.test.tsx`, `app/e2e/agents.spec.ts` |
| A2 | 미룬 시각은 다시 열어도 남는다. 같은 요청을 반복해도 유지하고 새로운 질문·승인·실패는 즉시 표시한다. | `agents/inbox_tests.rs`, `features/agents/AgentList.test.tsx`, `features/agents/AgentData.test.tsx`, `features/agents/inbox.test.ts`, `features/notifications/AttentionBridge.reconnect.test.tsx`, `app/e2e/agents.spec.ts` |
| A7 | 위임한 자식의 요청으로 이동한다. 도구 안의 하위 세션은 같은 부모의 다른 자식과 섞이지 않는다. 개별 취소 지원과 요청 ID를 확인한다. | `harness/adapter/acp/subagent_tests.rs`, `harness/adapter/acp/work_tests.rs`, `features/agents/chat/RequestCard.test.tsx`, `features/agents/chat/StillRunning.test.tsx`, `app/e2e/chat-delegate.spec.ts` |
| B2 | 위임 결과는 수신 번호로 확인한다. 두 창의 읽음 처리와 늦게 복원된 새 답변을 구별한다. 선택한 결과는 부모 초안에만 들어간다. | `agents/delegation/news_tests.rs`, `agents/delegation/outcome_tests.rs`, `features/agents/delegation/NewsLine.test.tsx`, `daemon/routes.rs`, `app/e2e/chat-delegate.spec.ts` |
| A3 | 목록을 조작하는 동안 값은 갱신하고 행을 유지한다. 사라진 프로세스의 PID가 재사용돼도 원래 대상을 바꾸지 않는다. | `features/rowOrder.tsx`, `features/agents/AgentsRoute.test.tsx`, `features/runs/ObservationTables.test.tsx`, `app/e2e/agents.spec.ts` |
| B7 | 반환 시각과 마지막 기준을 비교한다. 다른 창에서 이미 확인한 기록, 바뀐 파일, 끊긴 연결, 변경된 보관함을 구분한다. | `agents/pins/tests.rs`, `features/pins/Interests.test.tsx`, `workbench/FirstScreen.test.tsx` |
| A4 | 같은 HEAD에서 바뀐 파일·인덱스·검사 정의와 검사 도중 변경, 읽기 한도 초과, 다른 시도의 종료를 구분한다. | `git/verification/tests.rs`, `runtime/evidence/tests.rs`, `features/runs/CheckEvidence.test.tsx` |
| A5 | 원래 정의와 실제 작업 폴더를 대조한다. 성공한 재검사가 다른 실패나 같은 ID의 새 시도를 해결 처리하지 않는다. | `runtime/evidence/retry.rs`, `runtime/evidence/tests.rs`, `features/runs/RunFailureTaskAction.test.tsx`, `features/agents/detail/RunTab.test.tsx` |
| A8 | 요청한 작업이 시작되지 않았어도 실제 선행 실패의 시도와 로그를 확인한다. 구버전 서비스 재사용은 현재 통과를 보류한다. | `runtime/execution/start.rs`, `runtime/evidence/tests.rs`, `features/runs/RunsRoute.personal.test.tsx` |
| B1 | 수동·검토·결과·검사 조건을 구분한다. 다른 폴더의 성공, 새 실패 뒤의 과거 답변, 손상된 근거와 종료 후 상태를 다룬다. | `agents/criteria/tests.rs`, `daemon/check_routes.rs`, `features/agents/criteria/Criteria.test.tsx`, `features/agents/criteria/StartCriteria.test.tsx` |
| A6 | 끝난 도구만 접고 실패·질문·본문을 유지한다. 선택 복사·개별 위치 복귀와 새 답변 도착 시 부분 이어받기, 목차의 앞쪽·최신 전환을 확인한다. | `features/agents/chat/ChatToolGroups.test.tsx`, `features/agents/plans/WorkPlan.test.tsx`, `agents/plans/tests.rs`, `agents/chat/timeline_tests.rs`, `app/e2e/chat.spec.ts`, `app/e2e/chat-layout.spec.ts`, `app/e2e/chat-restart.spec.ts` |
| B4 | 구조화된 도구 계획과 사용자 편집을 따로 버전 관리한다. 중복 이벤트, 초기화, 오래된 편집, 형식 손실, 과거 버전과 변경 상태를 확인한다. | `harness/adapter/acp/items_tests/plan_progress.rs`, `harness/adapter/codex/turn_tests/items.rs`, `agents/plans/tests.rs`, `features/agents/plans/WorkPlan.test.tsx` |
| A9 | 선택한 내용만 새 작업·보조 질문·인계 또는 기존 초안에 넣는다. 받는 작업이나 비밀 값이 바뀌면 중단하고 연결만 재시도한다. | `features/agents/context/ContextHost.test.tsx`, `features/agents/context/attachments.test.tsx`, `features/agents/detail/ComposeDelivery.test.tsx`, `agents/bundles/tests.rs` |
| B10 | 출처별 범위와 지문을 대조한다. 다른 프로젝트의 출처, 마스킹 뒤의 상태, 동시에 수정한 버전, 읽을 수 없는 자료의 선택 삭제를 확인한다. | `agents/bundles/safety.rs`, `agents/bundles/tests.rs`, `features/agents/context/sources.test.ts`, `features/agents/context/ContextHost.test.tsx` |
| B11 | 미리 본 기록을 기존 노트 경로로 넘긴다. 지시와 인용을 분리하고, 구성 복제 시 확인·권한·기존 결과를 넘기지 않는다. | `features/agents/records/Records.test.tsx`, `features/agents/records/model.test.ts`, `agents/task_info.rs`, `agents/bundles/tests.rs` |
| B8 | 실행 식별자·소속·터미널 세션을 검증하고 대상별 자원과 포트를 표시한다. 실행 교체·관측 불가·오래된 값·표본 상한과 숨김 전환을 검증한다. | `observe/task_resources/tests.rs`, `agents/resources_tests.rs`, `terminal/listing.rs`, `daemon/task_resources.rs`, `features/runs/TaskResources.test.tsx`, `features/terminal/SessionList.lifecycle.test.tsx` |
| B9 | 시작 시각과 선택한 리스너를 대조한다. 신호 접수 후 실제 종료·소켓 상속·해제·재점유·확인 불가를 구별하고 읽기 재시도 때 신호를 보내지 않는다. | `observe/termination/tests.rs`, `observe/processes_tests.rs`, `features/runs/ProcessTermination.test.tsx`, `features/runs/ObserveActions.test.tsx` |

## 변경 검토와 기여 기록

| 요구 | 사용자가 확인할 동작 | 연결 코드와 재현 시험 |
| --- | --- | --- |
| B5 | 같은 작업 폴더, 같은 파일, 같은 줄 또는 삽입 위치, 실제 충돌을 구분한다. 다른 기준과 확인 불가 정보로 충돌을 추정하지 않는다. | `git/compare/tests.rs`, `agents/compare/tests.rs`, `features/agents/compare/CompareDialog.test.tsx` |
| B6 | 결과·비용·미해결 실패·검사 범위·완료 조건을 대조하고 한 답변만 인계한다. 비용 기록이 잘리거나 중복되면 합계를 표시하지 않는다. | `agents/usage_plugins.rs`, `agents/usage_pi_tests.rs`, `features/agents/compare/model.test.ts`, `features/agents/compare/CompareDialog.test.tsx`, `shell/openMain.test.ts`, `app/e2e/agents.spec.ts` |
| C6 | 심볼·정의·참조와 검사 후보를 필요할 때 확인한다. 서버가 없거나 위치·식별자가 바뀌면 파일 비교로 돌아간다. | `daemon/semantic.rs`, `lsp/semantic/tests.rs`, `features/agents/semantic/SemanticComparison.test.tsx`, `features/agents/compare/Location.test.tsx` |
| C7 | 도구 보고와 실제 변경이 일치할 때만 자동 귀속한다. 미리 본 내용과 현재 작업이 같고 비밀 값이 없을 때만 로컬 JSON으로 내보낸다. | `agents/compare/evidence.rs`, `agents/compare/tests.rs`, `features/agents/compare/trace.test.ts`, `features/agents/compare/TracePanel.test.tsx` |

## 공동 작업 공간과 연결

| 요구 | 사용자가 확인할 동작 | 연결 코드와 재현 시험 |
| --- | --- | --- |
| C1 | 멤버별로 승인한 폴더와 커밋에 작업을 시작한다. 일부 거절·접수 불명·재시작·도구 설정 변경·폴더 교체와 미등록 멤버를 구별한다. 연결과 공간을 지워도 실제 작업은 남는다. | `projects/workspaces/tests.rs`, `agents/start_bound_tests.rs`, `daemon/workspaces/tests.rs`, `features/workspaces/WorkspaceDialog.test.tsx`, `features/workspaces/WorkspaceComparison.test.tsx`, `app/e2e/workspaces.spec.ts` |
| A10 | 공개·위임 서버와 검사기가 2025-06-18·11-25 초기화와 2026-07-28 요청별 협상을 구분한다. 지원 밖 버전, 로그인, 중복 ID, 쓰기 권한, 취소와 불완전한 응답을 확인한다. | `cli/tests/mcp_cases/{modern,delegated,paging}.rs`, `cli/tests/api_mcp.rs`, `api/tests/support/mcp_modern_stdio.rs`, `api/tests/mcp_http/mcp_modern.rs`, `features/tools/api/mcp/{session.test.ts,McpPanel.test.tsx}` |
| B3 | 완성된 A2UI 1.0 화면 한 개를 명시적으로 연다. 자체 카탈로그와 연결 자료를 검증하며, 화면을 그릴 수 없으면 원문을 보존한다. 선택한 값만 재검토 후 초안에 추가한다. | `features/agents/structured/{parse,catalog,selection,source}.test.ts`, `features/agents/structured/{SurfacePanel,Fallback}.test.tsx`, `features/agents/chat/ChatList.test.tsx` |
| C3 | 같은 출처의 등록 URL과 실제 에이전트 카드를 확인한다. 조회 전용 제약, 작업 목록·조회·전송·재개·취소, 응답 유실과 다른 창의 중복 답변, 비밀 변경, 삭제 이후 기록을 검증한다. | `api/connections/a2a/tests{,/remote}.rs`, `api/connections/tests{,/guards}.rs`, `features/connections/{ConnectionEditor,ConnectionsDialog,ExternalResult}.test.tsx`, `app/e2e/connections.spec.ts` |
| C4 | 끊어진 SSE, 순서·식별자, 도구·상태 변경, 입력 대기와 새 실행, 수신 중단을 구분한다. 완료 근거와 재생 범위를 대조하고 저장 직전에 다시 확인한다. | `api/connections/agui/tests.rs`, `agents/chat/replay/tests.rs`, `daemon/connections/replay/tests.rs`, `features/connections/{ConnectionsDialog,Replay}.test.tsx`, `app/e2e/connections.spec.ts`, `app/e2e/chat-layout.spec.ts` |
| C5 | 기존 명령 호출 경계와 전용 스트림, 두 출처와 내부 격리 프레임, 서버 결과에 묶인 열기, 재확인한 단일 호출, 선택한 초안, 수신 중단·화면 종료·원문 복귀를 검증한다. | `api/src/mcp/apps/tests.rs`, `api/tests/mcp_http/mcp_apps.rs`, `api/tests/support/mcp_window_stdio.rs`, `app/src-tauri/src/core/{mcp_document,mcp_window}/tests.rs`, `features/tools/api/mcp/views/*.test.*`, `app/e2e/mcp-apps.spec.ts`, `acceptance/harness/mcp_app_probe.py`, `acceptance/harness/native-mcp-app.ps1`, `acceptance/harness/test_mcp*.py`. 실제 Windows 설치본·임시 폴더 해소는 S20에서 별도 확인. |
| C2 | 기본 예제 넷, 여덟 종류의 단계, 저장한 버전의 실행과 사본, 의존·분기·공유, 확인과 복구. 늦은 결과·다른 창의 판단·같은 ID의 다른 실행을 구별한다. | `workflows/src/{contract_tests,engine/tests,store/tests}.rs`, `daemon/src/workflows/tests.rs`, `agents/src/chat/{workflow_tests,actor/workflow_tests}.rs`, `runtime/src/execution/workflow/tests.rs`, `features/workflows/{graph.test.ts,WorkflowDialog.test.tsx}`, `features/agents/records/Records.test.tsx`, `app/e2e/workflows.spec.ts` |
| C8 | 대화와 실행별 명시적 허용, 여섯 조건, 사용량 해제 근거, 대상과 권한 재확인, 사용자 개입·응답 유실·만료·중단, 횟수·동시성, 종료·업데이트 경고와 복원 후 재발행 방지를 검증한다. | `workflows/src/automation/tests.rs`, `workflows/src/store/tests/automation{,/recovery}.rs`, `daemon/src/workflows/automation/{tests,journal,condition,predecessors}.rs`, `agents/src/chat/workflow_tests/automatic.rs`, `harness/src/adapter/codex/turn_tests/quota.rs`, `features/workflows/{AutomationDialog.test.tsx,automation.test.ts}`, `cli/tests/chat_delegation/workflow.rs`, `shell/NativeMainController.test.tsx`, `features/settings/Update.install.test.tsx`, `app/e2e/workflows.spec.ts` |
