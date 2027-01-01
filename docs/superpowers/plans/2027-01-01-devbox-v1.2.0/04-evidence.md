# 사용자 동작과 검증 위치

판정과 미실행 기록은 [진행 원장](../../../PROGRESS.md)에 둔다. 아래 경로는 저장소 루트를 기준으로 하며 화면 시험은 `app/src/`, Rust 시험은 각 crate의 `src/` 아래에 있다. 브라우저 시험과 설치본 수용은 각각 해당 소스의 실행 결과로 확인한다.

## 작업 홈과 승인

| 요구 | 사용자가 확인할 동작 | 연결 코드와 재현 시험 |
| --- | --- | --- |
| A1 | 요청이 먼저 표시되고, 없을 때 새 결과로 이동한다. 응답 없는 종료와 화면에서 추정한 대기는 완료 답변 수를 늘리지 않는다. | `agents/inbox.rs`, `agents/chat/apply_tests.rs`, `agents/service_tests.rs`, `features/agents/inbox.test.ts`, `features/agents/AgentCommands.test.tsx`, `workbench/FirstScreen.test.tsx` |
| A2 | 미룬 시각은 다시 열어도 남는다. 같은 요청을 반복해도 유지하고 새로운 질문·승인·실패는 즉시 표시한다. | `agents/inbox_tests.rs`, `features/agents/AgentList.test.tsx`, `features/notifications/AttentionBridge.reconnect.test.tsx`, `app/e2e/agents.spec.ts` |
| A7 | 위임한 자식의 요청으로 이동한다. 도구 안의 하위 세션은 같은 부모의 다른 자식과 섞이지 않는다. 개별 취소 지원과 요청 ID를 확인한다. | `harness/adapter/acp/subagent_tests.rs`, `harness/adapter/acp/work_tests.rs`, `features/agents/chat/RequestCard.test.tsx`, `features/agents/chat/StillRunning.test.tsx` |
| B2 | 위임 결과는 수신 번호로 확인한다. 두 창의 읽음 처리와 늦게 복원된 새 답변을 구별한다. 선택한 결과는 부모 초안에만 들어간다. | `agents/delegation/news_tests.rs`, `agents/delegation/outcome_tests.rs`, `features/agents/delegation/NewsLine.test.tsx`, `daemon/routes.rs` |
| A3 | 목록을 조작하는 동안 값은 갱신하고 행을 유지한다. 사라진 프로세스의 PID가 재사용돼도 원래 대상을 바꾸지 않는다. | `features/rowOrder.tsx`, `features/agents/AgentsRoute.test.tsx`, `features/runs/ObservationTables.test.tsx`, `app/e2e/agents.spec.ts` |
| B7 | 반환 시각과 마지막 기준을 비교한다. 다른 창에서 이미 확인한 기록, 바뀐 파일, 끊긴 연결, 변경된 보관함을 구분한다. | `agents/pins/tests.rs`, `features/pins/Interests.test.tsx`, `workbench/FirstScreen.test.tsx` |
