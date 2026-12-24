# 프로젝트 선택 해제와 공통 작업 화면

[로드맵](00-roadmap.md) · [작업 위치와 소유자](02-architecture.md) · PR02~04

사용자가 겪은 첫 문제는 이전 프로젝트를 벗어나 일반 터미널을 열기 어렵다는 점이다. 시작 위치를 매번 다시 고르지 않아도 되고, 다시 고르고 싶을 때 선택지가 눈에 보여야 한다. 터미널 다음에 프로젝트 없는 에이전트 작업을 만들고, 공통 탭과 분할은 그 뒤에 올린다(사용자 결정 2026-12-23).

첫 진입에는 새 에이전트 작업, 새 터미널, 새 노트, 입력 대기, 최근 작업을 함께 표시한다([UI-01](#ui-01--pr04--공통-탭과-분할)). 재시작할 때는 기존 시작 섹션 설정과 복원 가능한 배치를 우선한다. 왼쪽 영역에서 터미널 이름·현재 경로로 검색하고 열린 칸이 있으면 그 칸으로 이동한다([TM-01](#tm-01--pr02--터미널부터-독립시키기)).

## TM-01 · PR02 · 터미널부터 독립시키기

**먼저 고정할 실패**  프로젝트 A를 선택하고 재시작한다. 프로젝트 전환기에서 전체로 돌아간 후 홈 터미널을 연다. A에 속한 기존 셸은 그대로이고 새 셸만 미연결 목록에 나타나야 한다. 창과 데몬을 다시 열어도 두 셸은 각각 하나여야 한다.

### 현재 동작과 변경

- `ProjectSwitcher.tsx`와 `projects/store.ts`는 선택한 프로젝트를 기억한다. 전환기 첫 두 행에 [전체]와 [미연결]을 상시 제공한다. 등록 프로젝트가 없거나 조회에 실패해도 이 두 동작과 일반 셸은 사용할 수 있다.
- `crates/terminal/src/service.rs`는 명시 경로, 프로젝트 경로, 홈 순서로 처리한다. `terminal.list`의 `projectId: null`은 전체 조회다. `useSessions.ts`는 같은 입력에서 `projectId`가 `null`인 행만 남겨 미연결만 보인다. 빈 문자열은 사용하지 않는다. 전체 목록의 조회와 화면 필터를 분리한다.
- 앱 주 창 어디서나 `Ctrl+Shift+T`, 상단 [새 터미널], 팔레트, 빈 화면에서 같은 명령을 호출한다. 옆 메뉴에 [홈에서 열기]·[폴더 선택]·프로필·기존 zellij 연결을 둔다. 하단 패널과 트레이에서 기존 셸을 다시 보이는 동작은 새 셸 생성과 분리한다.
- 왼쪽 목록에서 터미널 이름과 현재 경로로 찾는다. 고른 터미널이 이미 열려 있으면 새로 열지 않고 그 칸으로 이동한다.
- 분리 창의 공통 명령은 기존 주 창 전달 경로에서 처리한다. 도구·설정 입력을 덮을 수 있으면 기존 확인을 거친다. OS 단축키를 임의로 추가하거나 바꾸지 않는다.

### 실제 시작 위치

공통 탭(UI-01)이 들어오기 전에는 지금 보는 섹션에서 초점이 있는 셸·작업·문서를 활성 칸으로 본다.

| 활성 칸 | 새 탭의 위치 후보 | 주의할 점 |
|---|---|---|
| 직접 연 셸 | 데몬이 확인한 해당 tmux 칸의 현재 경로 | `cd` 후에도 갱신한다. 원격 OSC 7이나 화면 문자열만으로 로컬 폴더를 정하지 않는다. |
| 에이전트 작업 | 실제 작업 경로 | 해당 작업의 하위 셸로 열어도 에이전트 입력 채널을 공유하지 않는다. |
| 소스·문서 | 열려 있는 파일의 실제 상위 폴더 | 보관함이나 저장소 접근 권한은 자동 이전하지 않는다. |
| 실행·로그 | 선택한 단일 실행의 확인 가능한 WSL 작업 경로 | 혼합 로그·외부 컨테이너·가상 화면에는 단일 경로가 없다. |
| 활성 폴더 없음 | 프로젝트를 골랐으면 그 프로젝트의 폴더. 전체와 미연결에서 셸은 WSL 홈, 새 대화는 전용 폴더 | 프로젝트를 고른 것과 프로젝트 카드에서 직접 시작한 것은 명시 선택이다. |

명시 선택을 먼저 적용한다. 자동 후보는 실행 직전에 데몬이 확인한다. 원래 대상이 닫히거나 경로가 사라진 경우 실행하지 않고 선택한 위치와 [폴더 다시 선택]을 표시한다. 전환기에서 [전체]로 바꿔도 활성 탭은 유지된다. 위치에 관계없이 개인 셸을 열려면 [홈에서 열기]를 한 번 누른다.

### 계약과 수용

1. `terminal.current_directory`는 세션 ID에 연결된 소유 tmux 칸의 로컬 절대 경로를 확인한다. 경로 후보는 재검증한다. `terminal.create`는 기존 필드를 유지하고 현재 폴더와 프로젝트 연결을 따로 받는다.
2. `terminal.set_project`는 셸 ID·기존 연결·새 프로젝트 ID 또는 연결 해제를 받는다. 직접 연 셸에만 허용한다. 데몬은 이전 연결과 프로젝트 존재 여부를 같은 트랜잭션에서 확인하고 변경 번호를 발행한다. 에이전트 작업의 터미널은 대상에서 제외한다. 시작 구성으로 연 셸은 생성 시 출처를 기록하고 연결 변경 대상에서 제외한다. 지금의 `terminal_sessions`에는 출처를 적을 칸이 없어 [스키마를 올린다](02-architecture.md#데이터-이전과-복구-순서). 기존 셸은 출처가 불확실하면 사용자가 세션과 연결 대상 양쪽을 확인한 뒤 바꾼다.
3. 새 연결로 명령·프로세스·위치가 바뀌지 않는지 확인한다. 재연결·프로젝트 제거 경합, 잘못된 경로, 미설치 프로필, 중복 클릭, 목록 갱신 지연과 다음 페이지의 세션을 시험한다. 사라진 항목은 필터가 없는 완전한 목록에서 종료를 확인한 후에만 정리한다.

### 상세화 (2026-12-23)

앞 절의 요구를 과제로 나눈다. 과제마다 실패 시험 → 구현 → 별도 검토 → 직접 영향 시험 → Biome CI → 커밋 순서를 지킨다. 여기 적은 이름·형·글이 과제 사이의 약속이다.

#### 모든 과제에 적용하는 것

- **시작 폴더.** 사용자가 고른 폴더 → 활성 칸의 실제 폴더 → 조회 범위가 프로젝트면 그 프로젝트의 폴더(`cwd: null`) → WSL 홈. 분할은 나누는 칸의 폴더를 쓴다. zellij 연결은 폴더를 정하지 않는다. 프로젝트를 고르고 열린 칸이 없을 때 프로젝트 폴더를 쓰는 것은 지금 동작이다. 프로젝트를 고른 것을 명시 선택으로 본다.
- **프로젝트 연결.** 새 셸은 누른 때의 조회 범위에 연결한다. 전체와 미연결이면 연결하지 않는다. 폴더나 활성 셸에서 추측하지 않는다. [홈에서 열기]는 범위와 관계없이 `{projectId: null, cwd: null}`인 개인 셸이고, 탭은 지금 범위의 배치에 연다.
- **활성 칸.** 지금 보는 섹션의 셸·작업·문서·단일 실행만 폴더를 낸다. 하단 터미널에 초점이 있으면 그 셸이 활성 칸이다. 상단 줄이나 대화상자로 초점이 옮겨 가도 바뀌지 않는다.
- **전체로 바꾸기.** 보던 탭과 초점이 그대로 이어지고 셸에 다시 붙지 않는다. 그 셸을 전체에서 이미 다른 셸과 나눠 두었으면 그 분할을 보인다. 다른 프로젝트나 미연결로 바꾸면 그 범위의 저장된 배치를 연다. 하단 터미널은 지금처럼 프로젝트마다 하나이고, 전체와 미연결은 연결 없는 하단 셸 하나를 함께 쓴다.
- **완전한 목록.** 셸이 살아 있는지, 칸을 정리해도 되는지는 필터 없는 `terminal.list` 전체로 판단한다. 조회 범위는 왼쪽 목록에 무엇을 보일지만 정한다. 조회가 실패했거나 진행 중이면 정리하지 않는다.
- **출처를 모르는 셸.** 확인받고 연결을 바꾸어도 출처는 모름으로 남긴다.
- **메서드의 주체.** `terminal.current_directory`와 `terminal.set_project`는 다른 `terminal.*`처럼 모든 클라이언트에서 받는다. 연결은 표시와 묶음만 바꾸고 권한을 주지 않는다.
- **배치 키.** 화면이 배치를 읽고 쓸 때는 `scopeKey(scopeOf(…))`를 쓴다. `projectKey`는 프로젝트 ID가 있는 곳(소스의 터미널 동작, 시작 구성, 하단 터미널)에서만 쓰고 빈 ID를 받지 않는다.
- **다른 화면.** 이 PR에서 에이전트·검색은 미연결을 전체와 같게 보이고(모두 보임), 소스·실행·로그·문제는 전체와 미연결에서 프로젝트 선택 안내를 보인다. 프로젝트 없는 작업과 실행의 목록은 PR03과 PR13에서 만든다.
- 화면에 쓰는 새 말은 Task 2.3에서 용어집에 먼저 넣는다. 셸의 폴더 경로는 로그에 남기지 않는다.

**특히 확인할 입력** (괄호는 시험을 둘 과제)

1. 한글·공백·`$`·따옴표·끝의 `;`가 든 폴더. LANG이 없는 데몬에서도 같다(2.2).
2. 셸 안에서 다른 프로그램이 도는 동안 연 새 터미널. 앞에서 도는 프로세스의 로컬 폴더를 쓴다(2.2).
3. 연결이 끊긴 동안 누른 `Ctrl+Shift+T`. 폴더 창이 아니라 연결 오류를 알리고, 다시 연결돼도 저절로 만들지 않는다(2.8).
4. 만드는 중에 조회 범위를 바꾼 경우. 셸은 누른 때의 범위에 한 번만 나타난다(2.8).
5. 프로젝트 목록이 실패했거나 다시 연결하는 중인 경우. 고른 범위를 그대로 두고, 성공한 목록에 없을 때만 전체로 바꾼다(2.3).

#### Task 2.0: 이슈와 변경 전 기준선

- GitHub 이슈 "터미널: 프로젝트를 고른 뒤 선택을 해제할 수 없음"을 만들고 PR 본문에서 닫는다.
- **파일** `app/e2e/measure-new-shell.spec.ts`(새 파일). `DEVBOX_MEASURE=1`일 때만 돈다. 터미널 화면에 기준 셸 하나를 열어 둔다. `Ctrl+Shift+T`를 누른 때부터 새 칸에 친 `echo m<n>`의 출력이 보일 때까지를 30회씩 3세트 재고, 매번 새 셸을 끝내 셸 수를 맞춘다. 활성 셸이 있으므로 변경 뒤에는 폴더 확인 왕복까지 들어간다. 세트별 p50·p95(오름차순 0.95n 올림 번째)와 원표본을 JSON으로 첨부한다.
- 제품 코드를 바꾸기 전에 한 번 재고 결과를 `devbox-verification/v110/pr02/`에 둔다. 브라우저 개발 화면의 값이며 Windows 설치본의 결과가 아니다.
- B1·B2의 동작 수를 v1.0.5에서 센다. B1은 `Ctrl+2`, `Ctrl+Shift+T` 두 번이다. B2는 프로젝트를 제거하지 않고는 선택을 해제할 수 없어 할 수 없다.
- **커밋** `test: measure how long a new shell takes to accept input`

#### Task 2.1: 셸의 출처와 프로젝트 연결 (데몬)

**파일** `crates/terminal/src/{model,store,lib,service}.rs`, 새 `crates/terminal/src/link.rs`(`listing.rs`처럼 `service.rs`에서 `#[path]`로 넣는다), `crates/daemon/src/{routes,launch}.rs`, 새 시험 `crates/terminal/tests/links.rs`, `crates/terminal/tests/command_limits.rs`(칸 이름 없이 넣는 INSERT), `crates/cli/tests/projects_launch/projects_launch.rs`(시작 구성, 칸 이름 없는 INSERT), `app/src/rpc/{gen/rpc.ts,agentMessages.ts,messages.test.ts}`.

**Interfaces → Produces**

```rust
// 스키마 2: ALTER TABLE terminal_sessions ADD COLUMN origin TEXT CHECK(origin IN ('direct','launch'))
pub enum SessionOrigin { Direct, Launch }          // SQL과 통신 모두 "direct" | "launch"
// TerminalSession에 더함. 모르면 None이고 통신에서 뺀다(TS: origin?: SessionOrigin).
pub origin: Option<SessionOrigin>
pub struct SessionLink { pub project_id: Option<String> }
pub struct SetSessionProject {
    pub id: String,
    pub project_id: Option<String>,                // None이면 연결 해제
    pub expect: SessionLink,                       // 화면이 보고 있던 연결
    #[serde(default)] pub confirmed: bool,         // 출처를 모르는 셸을 사용자가 확인했다
}
method!(pub TerminalSetProject = "terminal.set_project", mutation, SetSessionProject => Done, TerminalError);
impl TerminalService {
    pub async fn create_launched(&self, params: CreateSession) -> Result<TerminalSession>; // 출처 launch
    pub async fn set_project(&self, params: SetSessionProject) -> Result<Done>;
}
// TerminalError에 더함
LaunchOwned = "terminal.launch_owned"
OriginUnconfirmed = "terminal.origin_unconfirmed"
StateChanged { project_id: Option<String> } = "terminal.state_changed"   // 통신에서도 detail.project_id
```

- `create`(RPC, 언어 서버 설치)는 `direct`, `create_launched`(시작 구성)는 `launch`, 에이전트 터미널은 출처를 비운다. `create_internal`·`create_internal_with_id`의 공개 모양은 그대로 둔다.
- `set_project`는 한 쓰기 트랜잭션에서 차례로 본다: 없음 `not_found` → 에이전트 `agent_owned` → 시작 구성 `launch_owned` → `expect`가 지금과 다름 `state_changed`(지금 연결) → 출처 모름이고 `confirmed`가 아님 `origin_unconfirmed` → 대상 프로젝트 없음 `project_not_found` → 바꾸고 `terminal.changed`를 낸다. tmux는 건드리지 않는다.
- 새 오류의 글(제목 / 다음 동작): `launch_owned` "시작 구성이 연 터미널은 프로젝트 연결을 바꿀 수 없습니다.", `origin_unconfirmed` "연 방법을 알 수 없는 터미널입니다." / "터미널과 바꿀 프로젝트를 확인한 뒤 다시 시도해 주세요.", `state_changed` "그사이 터미널의 프로젝트 연결이 바뀌었습니다." / "지금 연결을 확인하고 다시 골라 주세요."
- `projects.in_use`의 다음 동작은 "열린 에이전트 작업과 터미널을 끝내세요. 직접 연 터미널은 [프로젝트 연결 바꾸기…]로 연결만 풀어도 됩니다. 남은 작업 폴더, 브랜치와 이 PC 실행 정의도 정리한 뒤 다시 시도하세요."로 바꾼다.

**시험** (`links.rs`)

- `link_change_keeps_the_process_command_and_folder`: 프로젝트 A의 셸에서 `cd`한 뒤 A→없음→B로 바꾼다. `#{pane_pid}`·명령·폴더는 같고 목록의 `projectId`만 바뀌며 변경 번호가 오른다.
- `launched_and_agent_terminals_keep_their_project`: 각각 `launch_owned`, `agent_owned`이고 행이 그대로다.
- `an_unknown_origin_needs_confirmation_and_stays_unknown`
- `a_stale_view_a_missing_project_and_a_missing_session_change_nothing`: `state_changed`의 내용은 지금 연결이다.
- `link_change_and_project_removal_have_one_winner`: 20회 동시에 돌려도 제거된 프로젝트에 연결된 행이 없다. 한쪽은 `project_not_found` 또는 `projects.in_use`다.
- `sessions_from_schema_one_keep_everything_and_have_no_origin`: `MIGRATIONS[..1]`로 만든 DB를 다시 연다. 옛 행의 모든 칸이 같고, 이전 전 백업이 옛 스키마로 남고, `PRAGMA foreign_key_check`가 비고, 옛 `MIGRATIONS[..1]`로는 다시 열리지 않는다.
- 통신 모양: `origin`은 모르면 빠지고 `confirmed`는 생략할 수 있다(생성된 TS 형에서는 필수다). 시작 구성으로 연 셸은 `terminal.list`에서 `launch`다.

**커밋** `feat(terminal): record where a shell came from and let its project link change`

#### Task 2.2: 실제 폴더 조회 (데몬)

**파일** `crates/terminal/src/{tmux,tmux_tests,listing,model,store,service,lib}.rs`, 새 `crates/terminal/src/directory.rs`, 새 시험 `crates/terminal/tests/directory.rs`, `crates/daemon/src/routes.rs`, `crates/protocol/src/system.rs`, `crates/runtime/src/{run_model.rs,execution/records.rs}`, `app/src/rpc/{gen/rpc.ts,revisions.ts}`와 그 시험.

**Interfaces → Produces**

```rust
pub struct SessionDirectory { pub id: String }
pub struct CurrentDirectory { pub path: String }   // 심볼릭 링크를 푼 절대 경로
method!(pub TerminalCurrentDirectory = "terminal.current_directory", query, SessionDirectory => CurrentDirectory, TerminalError);
// TerminalSession에 더함. 살아 있는 셸의 지금 폴더(표시용). 없으면 통신에서 뺀다.
pub current_path: Option<String>
// DaemonInfo에 더함(둘 다 선택 필드). 노트가 꺼져 있으면 notes_vault를 뺀다.
pub home_dir: Option<String>, pub notes_vault: Option<String>
// RunDetail에 더함. Linux 실행이 시작된 절대 경로. Windows 실행과 옛 기록에는 없다.
pub cwd: Option<String>
```

- 폴더는 tmux에 칸의 프로세스 ID만 묻고, 그 터미널 앞에서 도는 프로그램의 작업 폴더를 Linux(`/proc`)에서 읽는다. tmux 3.4와 3.5는 일부 이름(이름 속 `$HOME`, 제어 문자)을 출력할 때 바꾸기 때문이다. UTF-8 로캘이 없으면 tmux는 출력의 한글과 **탭**을 `_`로 바꾼다(tmux 3.6에서 확인). 지금의 `list()`는 탭으로 칸을 나누므로 LANG이 없는 데몬에서는 모든 셸이 끝난 것으로 보인다. `list-sessions`를 `tmux -u`로 실행해 고친다.
- `current_directory`는 소유한 세션이 DB와 tmux에 모두 있을 때만 답한다. 없으면 `not_found`. 답은 `create`와 같은 검사(절대 경로, 폴더, 제어 문자 없음)를 거친다. 지워진 폴더의 ` (deleted)` 꼬리는 떼고, 같은 이름의 폴더가 다시 있으면 그 폴더로, 없으면 `cwd_invalid { path }`로 답한다. 목록의 `currentPath`에서도 같은 꼬리를 뗀다. 꼬리까지 포함한 경로가 실제로 있으면 그것이 이름이므로 떼지 않는다. `display-message`는 없는 세션에도 성공으로 끝나므로 종료 코드로 판정하지 않는다.
- `shareTerminalLive`는 같은 변경 번호에서도 `currentPath`를 새 값으로 바꾼다.

**시험** `directory.rs`: `follows_cd_through_links_and_special_names`(한글·공백·`$`·따옴표·끝의 `;`), `ignores_a_printed_osc7`, `sessions_and_paths_survive_a_daemon_without_a_locale`(시험이 자신을 LANG·LC_ALL·LC_CTYPE 없이 다시 실행), `a_program_in_front_reports_its_own_folder`, `a_deleted_folder_is_refused_with_its_last_path`, `an_ended_or_unknown_session_has_no_directory`, `an_agent_terminal_reports_its_folder`, `list_reports_folders_of_live_sessions_only`. `system.info`의 새 필드가 없는 옛 응답도 읽힌다. `runtime.get`은 Linux 실행의 폴더만 준다. `revisions`는 같은 번호의 폴더 변경을 받아들인다.

**커밋** `feat(terminal): report the folder a shell is really in`

#### Task 2.3: 조회 범위와 전환기

**파일** `docs/ui-terms.md`, `app/src/features/projects/{store.ts,ProjectSwitcher.tsx,ProjectData.tsx,AddProjectAction.tsx}`, 새 `ProjectTitle.tsx`·`ScopeRow.tsx`, `app/src/shell/Shell.tsx`(가져오는 경로만), 시험.

**Interfaces → Produces**

```ts
export type Scope = { kind: "all" } | { kind: "unlinked" } | { kind: "project"; id: string };
export const scopeOf = (state: { id?: string; unlinked: boolean }): Scope;
// useCurrentProject: id는 그대로 두고 더한다. set(id)는 프로젝트, set(undefined)는 전체다.
unlinked: boolean; showUnlinked(): void;
```

- 용어집에 전체, 미연결, 새 터미널, 새 터미널 메뉴, 홈에서 열기, 폴더 선택, 폴더 다시 선택, 프로젝트 연결 바꾸기를 넣는다. "세션(단독)" 대신 터미널을 쓴다.
- 저장 키 `devbox.currentProject`를 그대로 쓴다. 저장값에 `id`가 있으면 프로젝트, `unlinked: true`만 있으면 미연결, 나머지는 전체다.
- 전환기의 첫 두 행은 언제나 [전체](모든 프로젝트와 미연결)와 [미연결](프로젝트에 연결하지 않은 것)이다. 목록이 비었거나 불러오는 중이거나 실패했을 때, 그리고 검색 중에도 보인다. 지금 범위의 행에 "현재"를 붙인다.
- 처음 고른 행은 좁은 범위를 보고 있으면 [전체], 전체를 보고 있으면 첫 프로젝트(없으면 [전체])다. 목록이 늦게 오면 사용자가 방향키를 누르거나 입력하기 전까지 이 규칙으로 다시 정한다. 검색어가 있으면 이름이나 경로가 맞는 첫 행이고, [전체]와 [미연결]도 이름으로 찾는다. 맞는 행이 없으면 고른 행이 없어 Enter가 아무것도 하지 않고 아래 방향키는 첫 행으로 간다. 방향키는 두 행도 지난다.
- 상단 제목은 `전체`·`미연결`·프로젝트 이름이다. 프로젝트를 골랐는데 이름을 아직 모를 때만 "프로젝트 확인 중…"(불러오는 중)이나 "프로젝트"(실패)를 쓴다. `전체`·`미연결`과 이미 아는 이름은 목록 상태와 관계없이 보인다. 버튼의 접근 이름은 "프로젝트 전환"으로 둔다.
- `NoProjectState`는 등록된 프로젝트가 있으면 [프로젝트 선택]으로 전환기를 연다(`projects.open` 명령).

**시험** 프로젝트가 없거나 조회가 실패해도 두 행을 키보드와 마우스로 고를 수 있다. A를 보다가 `Ctrl+Shift+O`, Enter로 전체가 되고 다시 불러와도 전체다. 미연결은 다시 불러와도 미연결이다. 고른 프로젝트가 제거되거나 성공한 목록에서 사라지면 전체가 된다. 목록이 실패했거나 불러오는 중이거나 다시 연결하는 중이면 고른 프로젝트를 유지한다. 경로만 맞는 검색어에도 Enter가 듣는다. `ProjectSwitcher.test.tsx`와 `ProjectExternal.test.tsx`의 행 수와 처음 고른 행 시험은 두 행을 더해 고친다.

**커밋** `feat(projects): let the switcher leave a project for everything or unlinked work`

#### Task 2.4: 완전한 목록과 찾기

**파일** `app/src/features/terminal/{useSessions.ts,TerminalPage.tsx,SessionList.tsx,BottomTerminal.tsx,PopoutTerminal.tsx,TerminalView.tsx}`, 새 `SessionRow.tsx`, `app/src/features/agents/detail/AgentDetail.tsx`, `app/src/features/settings/GeneralSettings.tsx`(글), 시험.

**Consumes** Task 2.2 `TerminalSession.currentPath`·`DaemonInfo.homeDir`, Task 2.3 `Scope`·`scopeOf`.

**Interfaces → Produces**

```ts
export function useSessions(options?: { enabled?: boolean });  // 언제나 필터 없는 완전한 목록
export function inScope(items: Session[], scope: Scope): Session[];
```

- 왼쪽 목록만 `inScope`를 거친다. 붙일 수 있는지, 정리, 하단 셸, 에이전트 상세는 완전한 목록을 본다. 연결을 바꾼 셸의 칸은 열린 채로 남는다.
- 목록의 둘째 줄은 `프로젝트 이름(전체에서만) · 명령 · 폴더`다. 폴더는 `currentPath ?? cwd`이고 홈은 `~`로 줄이며 전체 경로를 `title`에 둔다. 연결이 없는 셸은 이름 자리에 "미연결"이라고 쓴다. 프로젝트 목록을 읽지 못하면 이름 대신 "프로젝트 확인 불가"라고 쓴다.
- 목록 위 입력란 "터미널 목록에서 찾기"는 이름과 폴더로 찾는다. 폴더는 `~` 표기와 전체 경로 양쪽에서 찾는다. 맞는 것이 없으면 "일치하는 터미널이 없습니다"다. 제목은 전체 터미널·미연결 터미널·프로젝트 터미널이다. 이미 열린 셸을 고르면 새 탭 없이 그 칸으로 간다.
- 위 파일의 화면 글에서 셸을 가리키는 "세션"을 "터미널"로 바꾼다. 목록 메뉴는 [터미널 끝내기]다. zellij 세션과 에이전트 작업의 글은 그대로 둔다.

**시험** 전체의 목록에는 모두, 미연결에는 미연결만 보인다. 257번째 셸이 열려 있어도 정리되지 않는다. 연결이 바뀐 셸의 칸이 남는다. 목록 조회가 실패하거나 늦으면 정리하지 않는다. 폴더 이름으로 찾아 고르면 그 칸에 초점이 간다. `terminal.list`는 언제나 `projectId: null`로 묻고 다른 프로젝트에 연결된 살아 있는 셸도 칸과 하단에 붙는다. 지금의 반대 동작을 고정한 시험(`useSessions`, `SessionPagination`, `BottomTerminal`, `TerminalPage`, `SessionList.lifecycle`, `Shell.agents`)은 이 규칙에 맞게 고친다. 옛 시험을 맞추려고 필터를 되살리지 않는다.

**커밋** `feat(terminal): list every shell and find one by name or folder`

#### Task 2.5: 전체로 바꿔도 이어지는 탭

**파일** `app/src/features/terminal/{store.ts,TerminalPage.tsx,TerminalCommands.tsx,BottomTerminal.tsx}`, 새 `scope.ts`, `app/src/features/projects/{ProjectSwitcher.tsx,ProjectData.tsx}`, 새 `app/src/shell/mainWindow.ts`(`NotesCommands.tsx`의 주 창 판정을 옮겨 함께 쓴다), 시험(`store.test.ts`, `TerminalPage.test.tsx`, `TerminalView.test.tsx`, `BottomTerminal.test.tsx`, `Shell.native.test.tsx`).

**Consumes** Task 2.3 `Scope`·`scopeOf`, Task 2.4 `useSessions`.

**Interfaces → Produces**

```ts
// store.ts
export const projectKey = (id: string) => `project:${id}`;       // 빈 ID를 받지 않는다
export const scopeKey = (scope: Scope): string;                   // "all" | "none" | projectKey(id)
export function carryTab(target: Layout, tab: Tab): Layout;
export function activeSession(key: string): string | undefined;   // 활성 탭에서 초점이 있던 셸, 없으면 첫 칸
// scope.ts
export function showEverything(): void;                            // 활성 탭과 초점을 이어 전체로 바꾼다
```

- 저장값을 읽을 때(`merge`) `all`이 없으면 `none`으로 채우고, `none`도 없으면 빈 배치로 채운다. 다음 저장부터 `all`이 함께 남으므로 한 번만 채워진다. 지금까지 프로젝트 없이 쓰던 탭이 전체에서 보인다.
- `showEverything()`은 어느 섹션에서 부르든 떠나는 범위의 활성 탭과 초점을 전체의 배치로 옮긴다. 전환기의 [전체], 프로젝트 제거, 목록에서 사라진 프로젝트(`ProjectData`)가 모두 이것을 쓴다. 분리 창은 배치의 사본만 가지므로 조회 범위만 바꾸고 배치를 쓰지 않는다.
- `carryTab`은 전체에서 만든 분할을 되돌리지 않는다. 대상의 한 탭이 옮길 탭의 셸을 모두 담고 다른 셸도 담고 있으면 그 탭을 그대로 활성으로 하고 초점만 맞춘다. 칸 구조가 달라 이때만 한 번 다시 붙는다. 그 밖에는 옮길 탭의 셸을 대상 배치에서 먼저 빼고, 그 셸이 있던 첫 자리(없으면 끝)에 같은 탭 ID로 넣어 활성으로 만든다. 대상에 남은 탭이 같은 ID를 쓰고 있으면 남은 탭이 새 ID를 받는다. 이미 전체를 보고 있으면 아무것도 바꾸지 않는다.
- 하단 터미널의 키는 프로젝트를 고른 때 `projectKey(id)`, 아니면 `none`이다. 하단 패널 단축키(`` Ctrl+` ``)와 트레이·전역 단축키로 열 때 살아 있는 하단 셸이 있으면 새로 만들지 않고 붙는다. 없으면 지금처럼 하나 만든다. 앱을 다시 열 때 복원된 패널은 저절로 만들지 않는다.

**시험** A의 셸을 연 채 전체로 바꾸면 같은 칸이 남고 `TerminalView`가 새로 마운트되지 않는다. 나눈 탭의 비율과 초점도 같다. 전체에 이미 같은 셸의 탭이 있으면 하나만 남는다. 전체에서 그 셸을 나눈 뒤 A로 갔다가 전체로 돌아와도 분할이 그대로다. 다른 섹션에서 바꿔도 같고, 프로젝트를 제거해 전체가 돼도 연결을 푼 셸의 탭이 남는다. 분리 창의 `ProjectData`는 저장된 배치를 바꾸지 않는다. `none`만 있던 저장값에서 탭이 보이고, 그 뒤 미연결에서 연 탭은 다시 불러와도 전체에 들어오지 않는다. 하단 셸이 살아 있으면 전체·미연결·프로젝트 어디서든 다시 보일 때 `terminal.create`를 보내지 않는다. 하단이 열린 채 A에서 전체로 바꿔도 새 셸을 만들지 않는다. 하단의 두 시험은 지금도 통과할 수 있는 지킴 시험이다.

**커밋** `feat(terminal): keep the open tab when leaving a project`

#### Task 2.6: 늘 보이는 목록이 단축키를 막지 않게

**파일** `app/src/shell/{keymap,nativeRuntime,openMain}.ts`, `Shell.tsx`, `app/src/features/tools/api/grpc/MethodPicker.tsx`, `app/src/features/tools/api/mcp/McpCatalog.tsx`, 시험.

- 지금은 화면에 `role="listbox"`가 하나라도 있으면 앱 단축키가 모두 멈춘다. gRPC 메서드와 MCP 항목은 늘 보이는 목록 상자라 그 화면에서는 어떤 단축키도 듣지 않는다.
- 두 목록에 `data-inline`을 붙이고, 키보드를 넘겨받는 것(대화상자, 메뉴, 팝업 목록)을 찾는 선택자를 `keymap.ts`의 `OPEN_POPUP` 하나로 모아 네 곳이 함께 쓴다. `[role="listbox"]:not([data-inline])`로 찾는다. 편집기 자동 완성 목록에는 `data-state`가 없으므로 그 속성으로 구분하지 않는다.

**시험** gRPC·MCP 화면에서 `Ctrl+1`이 듣는다. 열린 고르기 상자, 편집기 자동 완성, 메뉴, 대화상자가 있으면 듣지 않는다.

**커밋** `fix(shell): keep shortcuts working beside a permanent list`

#### Task 2.7: 활성 칸의 폴더

**파일** 새 `app/src/shell/startSource.ts`와 시험, `app/src/shell/Frame.tsx`, `TerminalPage.tsx`, `BottomTerminal.tsx`, `PopoutTerminal.tsx`, `AgentDetail.tsx`, `SourcePage.tsx`, `PopoutCode.tsx`, `NotesPage.tsx`, `PopoutNote.tsx`, `RunsPage.tsx`.

**Consumes** Task 2.2 `DaemonInfo.notesVault`·`RunDetail.cwd`.

**Interfaces → Produces**

```ts
export type StartSource = { kind: "terminal"; id: string } | { kind: "folder"; path: string };
export function useStartSource(area: "page" | "bottom", source: StartSource | undefined): void; // 보이는 동안만 등록
export function activeSource(): StartSource | undefined;
export function parseStartSource(value: unknown): StartSource | null | undefined; // null은 "없음", undefined는 잘못된 값
```

- 내는 곳: 터미널 화면의 초점 칸(셸 ID), 하단 터미널(셸 ID), 터미널 분리 창(셸 ID), 에이전트 상세와 분리 창(`task.workdir`), 소스와 코드 분리 창(열린 파일의 상위 폴더), 노트와 노트 분리 창(`notesVault` 아래 상위 폴더), 실행 화면에서 고른 단일 실행(`RunDetail.cwd`).
- 본문과 하단 터미널에 `data-start-area`를 두고 `focusin`으로 마지막 영역을 기억한다. 표시가 없는 곳의 초점은 무시한다. 하단 셸이 사라지거나, 하단에 초점이 없는 채 다른 섹션으로 가면 본문으로 돌아간다.
- `parseStartSource`는 셸 ID `^[A-Za-z0-9_-]{1,64}$`, 폴더는 `/`로 시작하고 제어 문자가 없는 4,096자 이하만 받는다.

**시험** 각 화면이 위의 값을 낸다. 하단 셸에 초점을 두면 하단, 상단 단추를 눌러도 하단, 하단을 닫으면 본문이다. 하단의 로그·문제, 컨테이너·혼합 로그·에이전트 목록·설정·도구는 값을 내지 않는다.

**커밋** `feat(shell): know which folder the active pane works in`

#### Task 2.8: 새 터미널 명령

**파일** 새 `app/src/features/terminal/newTerminal.ts`, `TerminalCommands.tsx`, 새 `app/src/features/folders/FolderDialog.tsx`, `TerminalPage.tsx`, 시험.

**Consumes** Task 2.2 `terminal.current_directory`·`homeDir`·`currentPath`, Task 2.5 `scopeKey`·`activeSession`, Task 2.7 `activeSource`.

**Interfaces → Produces**

```ts
export interface NewTerminalRequest {
  at?: "auto" | "home" | { folder: string };  // 기본 auto
  source?: StartSource | null;                 // 없으면 beside의 셸, 그것도 없으면 activeSource(). null이면 활성 폴더 없음
  place?: "tab" | "row" | "column";            // 기본 tab
  beside?: string;                             // 분할할 칸의 셸
  command?: string; label?: string;            // 프로필의 명령과 이름(이름은 알림에만 쓰고 title은 null이다)
  attachZellij?: string;
}
export function openNewTerminal(request?: NewTerminalRequest): Promise<boolean>;
export function chooseNewTerminalFolder(request?: NewTerminalRequest): void; // 폴더 선택 창을 연다
export const useNewTerminal; // { busy: boolean }
export function FolderDialog(props: {
  title: string; confirmLabel: string; initial: string; problem?: string;
  onSubmit: (path: string) => Promise<string | undefined>;  // 돌려준 글은 창 안에 오류로 보인다
  onClose: () => void;
}): JSX.Element;
```

- 주 창의 `TerminalCommands` 하나가 요청을 처리한다. 분리 창에는 두지 않는다(Task 2.10이 주 창으로 보낸다). 같은 `terminal.create` mutation을 계속 써서 응답을 잃은 요청을 다시 눌러도 요청 ID가 같다. 만드는 중(`busy`)에는 새 요청을 무시하고 목록 정리를 멈춘다. 범위와 배치 키는 누른 때 정한다.
- 셸이 기준이면 `terminal.current_directory`로 폴더를 확인하고 그 값을 `cwd`로 만든다. 폴더가 기준이면 그대로 `cwd`로 보내 데몬이 검사한다.
- `terminal.not_found`(기준 셸이 끝남)나 `terminal.cwd_invalid`면 만들지 않고 "폴더 다시 선택" 창을 연다. 위에는 이유와 마지막 경로, 입력란에는 그 경로, 아래에는 홈·열린 셸의 폴더·프로젝트 폴더를 보인다. 고른 폴더로 원래 요청(명령, 나눌 칸)을 이어 간다. 다른 오류는 지금처럼 알림으로 보인다.
- `~`와 `~/…`는 `homeDir`로 바꾼다. 상대 경로는 보내지 않고 창 안에서 알린다. [폴더 선택…]의 첫 값은 활성 셸의 `currentPath`나 활성 폴더, 없으면 `~`다.
- 탭으로 열면 터미널 화면으로 옮기고 새 칸에 초점을 둔다. 프로필이나 zellij로 연 셸이 5초 안에 끝나면 "시작하자마자 끝났습니다"와 이름을 알리고 빈 탭을 남기지 않는다.
- `Ctrl+Shift+T`는 앱 범위 단축키다. 팔레트에는 [새 터미널]·[홈에서 새 터미널]·[폴더를 골라 새 터미널]을 둔다. 터미널 화면의 분할과 빈 화면의 [새 터미널 열기]도 같은 명령을 부른다.

**시험** 프로젝트 0개에서 `cwd: null`·`projectId: null`로 만든다. A 범위에서 활성 셸이 없으면 `projectId: A`·`cwd: null`이다. 활성 셸이 있으면 데몬이 답한 폴더다. 하단에 초점이 있어도 분할은 나누는 칸의 폴더에서 열린다. 홈에서 열기는 A 범위에서도 둘 다 `null`이고 그 탭은 목록을 새로 읽은 뒤에도 A의 배치에 남는다. zellij로 열 때는 `terminal.current_directory`를 부르지 않는다. 기준 셸이 끝났거나 그 폴더가 사라졌으면 `terminal.create`를 보내지 않는다. 폴더가 기준이면 데몬이 `cwd_invalid`로 거절하고 셸 수는 그대로이며 폴더 창이 열린다. `~/x`는 절대 경로로 보내고 상대 경로는 보내지 않는다. 연속으로 두 번 눌러도 요청은 하나다. 응답을 잃은 뒤 다시 누르면 요청 ID가 같다. 연결이 끊긴 동안에는 폴더 창을 열지 않고 다시 연결돼도 만들지 않는다. 만드는 중 범위를 바꿔도 누른 때의 배치에 한 번만 들어간다. 바로 끝난 프로필은 탭 없이 이유를 알린다. `TerminalPage`·`TerminalView`의 만들기 시험은 `TerminalCommands`를 함께 띄우고, OSC 7로 폴더를 정하던 시험은 화면 글자와 관계없이 데몬이 답한 폴더를 쓰는지 보는 시험으로 바꾼다.

**커밋** `feat(terminal): open a new shell where the active pane is, from anywhere`

#### Task 2.9: 화면 글자로 폴더를 정하던 처리 제거

**파일** 삭제 `app/src/features/terminal/{useOsc7.ts,osc.ts,osc.test.ts}`, `TerminalView.tsx`, `PaneTree.tsx`, `focus.ts`(`cwd`·`setCwd`), `TerminalPage.tsx`(`onCwd`), `crates/protocol/src/system.rs`, `crates/daemon/src/routes.rs`, `crates/cli/tests/daemon.rs`, `app/src/rpc/gen/rpc.ts`, 관련 시험.

- 새 터미널의 폴더는 데몬이 확인하므로 프로그램이 출력한 OSC 7은 더 읽지 않는다. 쓰는 곳이 없어진 `onCwd`와 `focus.cwd`를 지운다.
- `DaemonInfo.hostname`은 이 처리만 읽었다. 선택 필드이고 앱과 데몬은 같은 빌드로 맞추므로(01-design §5.1) 함께 뺀다. `crates/daemon/src/hostname.rs`는 노트의 PC 이름에 계속 쓴다.

**시험** OSC 7을 출력하는 셸에서도 화면이 그대로다(글자가 보이거나 멈추지 않음). `rg "useOsc7|parseOsc7|setCwd|onCwd"`가 비어 있다. `TerminalView.test.tsx`에서 `onCwd`만 보던 시험 네 개를 지우고 나머지 터미널 화면 시험은 그대로 통과한다.

**커밋** `refactor(terminal): stop reading folders from terminal output`

#### Task 2.10: 상단 단추와 분리 창

**파일** 새 `app/src/features/terminal/NewTerminalControls.tsx`(기존 `NewSessionMenu.tsx`를 대신한다), `app/src/shell/{TitleBar.tsx,Frame.module.css,openMain.ts,Shell.tsx}`, `SessionList.tsx`, `TerminalPage.tsx`, 시험, `app/e2e/layout.spec.ts`.

**Consumes** Task 2.7 `activeSource`·`parseStartSource`, Task 2.8 `openNewTerminal`·`chooseNewTerminalFolder`·`useNewTerminal`.

**Interfaces → Produces** `openMain({ newTerminal: StartSource | null })`.

- 상단 프로젝트 제목 옆에 [새 터미널]과 [새 터미널 메뉴]를 둔다. 메뉴는 [홈에서 열기]·[폴더 선택…]·프로필·[기존 zellij 세션에 붙기]다. 프로필은 메뉴를 처음 열 때 읽고, 읽지 못하면 메뉴 안에 [프로필 다시 불러오기]를 보인다(`ui/Menu.tsx`에 `onOpenChange`를 더한다). 왼쪽 목록 머리의 [새 터미널]·[새 세션 ▾]은 뺀다. 모두 Task 2.8의 명령을 부른다.
- 폭이 좁으면 상단 줄의 컨테이너 조회로 단축키 표시와 글자를 줄이고 접근 이름은 남긴다. 960×600, 배율 150%에서 넘치지 않는다.
- 분리 창의 `Ctrl+Shift+T`는 그 창의 활성 폴더와 함께 주 창으로 보낸다. 주 창은 `parseStartSource`로 검사하고, 도구·설정·입력 중인 화면이면 기존 확인을 거친 뒤 자신의 범위에서 만든다. 문자열 `"term.new"`는 지금처럼 거절한다. 새 네이티브 이벤트는 더하지 않는다. `openMain.ts`의 "보기만 연다"는 주석에 이 예외와 이유를 적는다.
- 이 확인 창의 제목은 "분리 창에서 요청한 새 터미널을 열까요?", 단추는 "새 터미널 열기"다. 요청 객체가 제목과 단추 글을 함께 갖게 해 `Shell.tsx`가 커지지 않게 한다.

**시험** 메뉴의 각 항목이 정해진 요청을 만든다. 터미널 분리 창의 요청은 주 창에서 그 셸의 폴더로 열린다. 잘못된 값은 아무 일도 하지 않는다. 설정에 입력하던 중이면 확인 전에는 만들지 않는다. 배치 시험은 단추가 모두 화면 안에 있고 가로로 넘치지 않는지 본다.

**커밋** `feat(shell): put new terminal in the title bar and forward it from popouts`

#### Task 2.11: 프로젝트 연결 바꾸기

**파일** 새 `app/src/features/terminal/SessionProjectDialog.tsx`와 시험, `SessionRow.tsx`, `app/src/rpc/agentMessages.ts`.

**Consumes** Task 2.1 `terminal.set_project`와 오류, `TerminalSession.origin`.

- 터미널 목록의 메뉴 [프로젝트 연결 바꾸기…]는 직접 연 셸과 출처를 모르는 셸에 보인다. 시작 구성이 연 셸에는 "시작 구성이 연 터미널(연결 고정)"을 누를 수 없게 보이고 에이전트 터미널에는 보이지 않는다.
- 창은 셸 이름·폴더·지금 연결과 새 연결(미연결과 프로젝트 목록)을 보이고, 실행 중인 명령과 폴더는 그대로라고 알린다. 출처를 모르면 셸과 대상을 확인하라는 안내와 [확인하고 바꾸기]를 쓴다(`confirmed: true`).
- `state_changed`면 지금 연결을 보이고 그 값으로 다시 고르게 한다. 그 밖의 오류도 창 안에 보인다.

**시험** 보낸 값에 `expect`가 있다. 출처를 모르는 셸은 확인 글을 보인 뒤에만 `confirmed: true`를 보내고 그 밖에는 `false`다. `state_changed` 뒤 다시 보내는 `expect`는 새 값이다. 성공하면 창을 닫고 목록을 새로 읽는다.

**커밋** `feat(terminal): change which project a shell belongs to`

#### Task 2.12: 전체 흐름과 문서

**파일** `app/e2e/terminal.spec.ts`(필요하면 `terminal-scope.spec.ts`로 나눈다), `docs/{01-design.md,guide.md}`, 이 문서의 UI-01 4번(`all` 배치도 가져오되 `none`의 사본일 수 있으므로 같은 셸은 한 번만).

- `leaving a project keeps its shell and opens a personal one`: gamma를 고르고 셸을 연 뒤 다시 불러온다. `Ctrl+Shift+O`, Enter로 전체, [홈에서 열기]로 새 셸을 연다. 새 셸의 `pwd`는 홈이고 gamma의 셸은 같은 `$$`로 남는다. 미연결에는 새 셸만 보인다. 화면을 다시 불러오고 데몬을 다시 시작한 뒤에도 두 셸이 각각 하나다.
- `a new shell follows cd and refuses a removed folder`: 한글 폴더로 `cd`한 뒤 연 셸의 `pwd`가 같다. 폴더를 지우고 누르면 셸 수가 그대로이고 폴더 창에 그 경로가 보인다. 홈을 고르면 열린다.
- `changing the link keeps the process`와 `a popout opens its folder in the main window`.
- 설계 §2.1·§8.1·§8.2·§8.5·§9의 터미널 부분과 사용 안내의 시작·터미널 절을 구현과 맞춘다.
- Task 2.0의 측정을 바뀐 코드에서 다시 돌려 전후를 PROGRESS와 PR 본문에 적는다. 목표는 p95 1초 이하다.

**커밋** `test: cover leaving a project end to end and update the guide`

## WS-01 · PR03 · 프로젝트 없는 에이전트 작업

### 과제 1 · 어느 폴더에서나 시작

**먼저 고정할 실패**  프로젝트가 없는 상태로 Git이 없는 WSL 폴더에서 지원 CLI를 시작한다. 시작 전후에 프로젝트와 Git 브랜치가 생기지 않아야 한다.

- `AgentEmpty.tsx`와 `NewTaskDialog.tsx`의 첫 동작을 새 에이전트 작업으로 연결한다. 도구·위치·지시를 기본으로 보인다. 위치는 [독립 폴더]·[폴더 선택]·[프로젝트]·[작업 폴더] 중에서 고르고, 전역 단축키로 열어도 [활성 칸의 실제 폴더](#실제-시작-위치)를 먼저 제안한다. 활성 폴더가 없으면 독립 폴더를 쓴다. 프로젝트 목록이 비었거나 조회에 실패해도 시작할 수 있다.
- 제목이 비면 첫 지시의 첫 유효 줄을 가림 처리해 짧게 쓰고, 쓸 수 없으면 도구 이름과 생성 시각을 쓴다. 제목은 직접 수정할 수 있다.
- `agents.start`의 위치 분기를 이 단계에서 만든다. 우선 기존 CLI 방식으로 검증하고 통합 대화는 [PR05와 PR07~09](04-agent-runtime.md)에서 순차 연결한다. 독립 폴더에는 프로젝트 신뢰 조회, 시작을 위한 Git 탐색, 복사·준비·정리 명령을 적용하지 않는다. 이 폴더의 Git은 사용자가 과제 2의 [변경]을 열 때만 조회한다.
- **전용 폴더(설계 기본값).** `~/devbox-work/` 아래에 작업마다 하나씩 만들고 작업 ID로 구분한다. `accept`와 `dev` 채널은 `~/devbox-accept-work`와 `~/devbox-dev-work`를 쓴다. 시험 인스턴스는 `~/devbox-<인스턴스 이름>-work`다. Devbox의 데이터 폴더(`~/.local/share/devbox/<인스턴스 이름>`) 안에는 만들지 않는다. 그 안은 파일 보기·편집·검색에서 막혀 있어(`crates/daemon/src/knowledge.rs`의 `private`) 프로젝트로 등록해도 열 수 없다. 보관 후에도 보존한다. 수용 harness의 경로 목록(`acceptance/harness/fixture.py`의 `accept_paths`)에도 더해, 수용이 만든 폴더가 남으면 잡히게 한다.
- [프로젝트로 등록]은 실제 폴더를 기존 등록 절차로 연결하고, 이미 시작한 작업의 권한과 경로를 다시 쓰지 않는다. 전용 폴더를 등록한 뒤 파일 트리에서 열고 고치고 검색되는지 시험한다.
- 에이전트 목록의 [현재 프로젝트만]을 [현재 범위만]으로 바꾼다(`AgentFilterBar.tsx`). 프로젝트를 골랐으면 그 프로젝트의 작업, 미연결이면 프로젝트가 없는 작업만 보인다.
- 프로젝트가 없는 작업은 Git 병합·PR·정리 동작을 숨기고 서버에서도 거절한다. 기존 `worktree` 동작은 신뢰 확인과 소유권 검사를 거친다.
- **함께 쓰는 작업 폴더.** 작업 폴더에서 다른 대화나 셸을 열 수 있으므로, 살아 있는 다른 작업·셸·실행이 그 폴더나 그 아래를 쓰면 제거를 막는다. 탭을 닫았거나 프로젝트가 달라도 마찬가지다. 병합·PR 뒤의 자동 정리와 폐기에도 적용하고, 무엇이 쓰고 있는지 보인다. 지금의 검사(`crates/agents/src/cleanup.rs`)는 같은 프로젝트에서 폴더나 브랜치가 같은 작업만 본다.
- **작업 끝내기.** 지금 작업을 닫는 길은 병합·PR·폐기와 Claude 대화 복구용 보관뿐이고, 앞의 셋은 Git이 필요하다. Git 작업 폴더를 만들지 않은 작업(독립 폴더, 직접 고른 폴더, Git이 없는 프로젝트)을 위해 `agents.close`를 더한다. 프로세스를 끝내고 작업을 `closed`로 바꾸며 끝낸 시각과 새 닫힘 사유 `ended`를 남긴다. 폴더와 파일은 그대로 두고 위치를 알린다. 기존 `archived`는 목록에서 바로 빠지는 사유라 쓰지 않는다. 살아 있는 프로세스가 있으면 확인받는다.
- Antigravity는 지금 작업 폴더가 있어야 시작한다(`antigravity_service.rs`의 `work_folder_check`). 이 단계에서는 규칙을 그대로 두고 독립 폴더에서 고를 수 없는 이유를 보인다. [PR08](04-agent-runtime.md)에서 푼다.
- [스키마 이전](02-architecture.md)과 함께 이전 작업·런타임·닫힌 검토 ID를 대조한다. 사라진 폴더, 경로 교체, 비 Git 폴더, 작업 중 네트워크 단절, 잘못된 CLI, 대화 재개 실패를 시험한다. 실패 뒤에도 초안과 사용자의 기존 파일을 남긴다.

### 과제 2 · 등록하지 않은 폴더 보기

**먼저 고정할 실패**  등록하지 않은 Git 폴더에 폴더 밖을 가리키는 링크를 두고, 저장소가 실행할 수 있는 명령마다 표식 파일을 만들게 한다. fsmonitor, 외부 diff, textconv, clean 필터(이름에 `=`가 든 것과 전역 설정에 있는 것 포함), `post-index-change` hook, 하위 모듈의 clean 필터, 부분 복제 저장소가 빠진 객체를 받아 올 때 부르는 명령이다. 파일과 변경을 열었을 때 링크 너머의 내용이 보이거나, 표식이 생기거나, `.git`이 바뀌면 실패다. 같은 보기로 저장·삭제·스테이지를 요청하면 데몬이 거절해야 한다.

- 에이전트 작업의 [파일]·[변경]과 터미널의 [이 폴더 보기]에서 연다. `folders.open`은 작업 ID나 터미널 세션 ID를 받는다. 데몬이 그때의 실제 폴더를 찾아 그 폴더에 묶인 보기 ID를 돌려준다. 화면이 보낸 임의 경로는 받지 않는다. 셸이 다른 폴더로 옮겨도 열어 둔 보기는 그대로이고 [현재 폴더로 바꾸기]를 보인다. 데몬이 다시 시작되면 다시 연다.
- `folders.tree`·`folders.find`·`folders.read`·`folders.changes`는 보기 ID만 받는 조회 메서드이고 앱 채널에서만 받는다. 쓰기 메서드도 쓰는 `SourceTarget`과 `FileTreeQuery`는 넓히지 않는다.
- 파일은 `crates/documents/src/scope.rs`처럼 연 폴더에서부터 링크를 따라가지 않고 연다. 크기와 이진 파일 제한은 기존 미리보기를 따른다. Devbox의 데이터·상태·실행 파일과 unit(`knowledge.rs`의 `private`)은 홈에서 연 보기에서도 목록·내용·변경에 넣지 않는다.
- **Git 조회.** `crates/git/src/run.rs`의 실행을 재사용하고 연 폴더 아래의 변경만 보인다. 지금의 변경 목록(`git diff --name-status`)은 쓰지 않는다. Git 2.53의 시험 저장소에서 이 명령은 `GIT_OPTIONAL_LOCKS=0`에서도 색인을 고쳐 쓰고 `post-index-change` hook과 하위 모듈의 필터를 실행했다.
  - 목록은 `git status --porcelain=v2 --ignore-submodules=dirty`로, 내용은 `PATCH_DIFF`에 같은 하위 모듈 옵션을 더해 읽는다. 둘 다 `core.hooksPath=/dev/null`과 `GIT_NO_LAZY_FETCH=1`로 실행한다. 받아 오지 않은 객체가 있으면 그 파일의 내용만 볼 수 없다고 알린다. `GIT_NO_LAZY_FETCH`를 모르는 옛 Git에서는 부분 복제 저장소의 변경을 열지 않는다.
  - clean 필터는 저장소 설정과 전역 설정(Git LFS 등) 어디에 있든 실행하지 않는다. 설정된 필터 이름을 모두 읽어 `clean`과 `process`는 비우고 `required`는 끈 값을 환경 변수 `GIT_CONFIG_KEY_n`·`GIT_CONFIG_VALUE_n`으로 덮는다. `-c`로는 이름에 `=`가 든 필터를 덮지 못했다. 필터를 쓰는 파일은 바뀌지 않았어도 바뀐 것으로 보일 수 있다고 알린다. 필터를 비울 수 없는 옛 Git(2.31 미만)에 필터가 설정돼 있으면 변경을 열지 않는다.
- 검색 색인, 파일 감시, 언어 서버, 작업 자동 감지에 넣지 않는다. `folders.find`는 [`@` 자동 완성](05-agent-experience.md)에 쓴다. 등록한 프로젝트의 작업도 본 폴더가 아니라 그 작업의 실제 폴더에서 찾는다. Git 폴더에서는 `git ls-files`로 추적 중인 파일과 무시하지 않은 새 파일을 찾고, 그 밖의 폴더는 직접 훑는다. 폴더는 찾은 경로에서 뽑는다. 홈처럼 큰 폴더에서도 파일 20,000개에서 멈추고 일부 결과임을 알린다. 편집하려면 [프로젝트로 등록]을 누른다.

### 상세화 (2026-12-23)

[과제 3.0~3.14](tasks/pr03-ws-01.md). 구현 전 독립 검토 한 번에서 차단 1건·중요 5건·사소 11건을 받아 모두 반영했다.

## UI-01 · PR04 · 공통 탭과 분할

**먼저 고정할 실패**  프로젝트 A의 셸과 B의 에이전트 작업을 나란히 연다. A에서 붙여넣기를 시작한 직후 B에 포커스를 옮기고 A를 다시 연결한다. 어느 쪽에도 지연된 입력이 도착해서는 안 된다.

```text
[전체 ▾]   [명령·검색]                     [+ 새 탭]   [알림]
탐색        ┌ 에이전트 작업 A ─────┬ 셸 B ─────────┐
에이전트    │ 응답·도구·승인       │ 현재 선택한 셸           │
터미널      │                      ├ 문서 D ────────────────┤
실행        │ 변경 인용            │ 기록과 체크 목록         │
소스        │ 다음 지시            │                          │
노트·도구   └──────────────────────┴──────────────────────────┘
             하단 터미널 · 로그 · 문제             연결 · WSL
```

그림의 각 칸은 자신의 대상을 표시한다. 같은 탭의 분할 트리에서 칸을 바꿔도 다른 칸의 작업 대상과 목록 필터는 바뀌지 않는다. 독립 탭은 상단 탭 줄에서 고정·이동할 수 있다.

1. **명령 대상**  `Shell.tsx`의 URL 이동을 대상 열기 요청으로 바꾼다. 창당 한 명령 처리기가 활성 칸과 대상 ID를 확인한다. 팔레트를 열기 전의 칸을 기억하고, 명령 실행 전에 그 대상이 바뀌면 실행을 취소한다. 기존 단축키, 대화상자, 한글 조합, 편집기·터미널 키 우선순위를 보존한다.
2. **배치**  기존 분할 트리를 종류와 대상 ID가 있는 칸으로 확장한다. 읽기 전용 로그와 폴더 보기, 터미널·에이전트, 문서·소스 순서로 연결한다. 탭 가장자리로 끌기와 키보드 메뉴 모두로 이동·분할·합치기·고정·최근 탭 전환이 가능해야 한다. 선택한 칸을 테두리와 제목으로 표시한다.
3. **수명**  같은 문서를 다시 열면 편집권을 가진 탭으로 이동한다. 다른 창의 인계가 끝날 때까지 읽기 전용을 유지한다. 터미널·에이전트 전용 분리 창에 문서 권한을 추가하지 않는다. 닫기는 표시를 닫고, 종료는 해당 프로세스만 확인 후 정지한다.
4. **복원**  기존 `devbox.terminalLayout`의 `all`·`none`·`project:*` 배치(`all`은 `none`의 사본일 수 있으므로 같은 셸은 한 번만)와 기존 파일·패널·로그 상태를 한 번만 가져온다. 대상 ID, 순서, 분할 비율, 포커스만 저장한다. 기존 환경 기억 설정을 존중한다. 복원 시 작업을 자동 생성하지 않고 손상된 칸은 개별 복구한다. 복원할 배치가 없으면 새 에이전트 작업·새 터미널·새 노트와 입력 대기, 최근 작업을 모은 첫 화면을 연다.
5. **수용**  서로 다른 프로젝트의 동명 탭, 분리 창 인계 취소, 목록 256개 초과, 자동 접힘, 화면 배율 150%, 로그 대량 출력과 백그라운드 탭을 검증한다. 숨은 탭의 화면 조회는 중지하고 상태·승인 알림은 유지한다. [성능 계획](11-performance.md)으로 실제 전환 지연을 측정한다.

### 상세화 (2026-12-24)

[과제 4.0~4.19](tasks/pr04-ui-01.md). 구현 전 독립 검토에서 25건(차단 4, 중요 8, 사소 13)을 받아 모두 반영했다. 가장 큰 것은 파일이 없는 노트의 칸이 빈 편집기로 열려 그 노트를 다시 만들던 것, 칸이 없는 코드 문서까지 닫던 규칙, 로그 탭이 돌아올 때마다 처음부터 읽던 것이다.
