# 설정 파일

Devbox 1.1.1의 설정 파일은 아래 네 가지다. 경로는 prod 채널 기준이다. accept 채널은 `~/.config/devbox-accept`와 `%LOCALAPPDATA%\io.github.jihoon22lee.devbox.accept`를 쓴다.

| 파일 | 위치 | 담는 것 |
|---|---|---|
| `config.toml` | `~/.config/devbox/config.toml` | 여러 PC가 함께 쓸 설정 |
| `config.local.toml` | `~/.config/devbox/config.local.toml` | 이 PC에만 둘 설정. `[windows]`는 이 파일에만 둔다 |
| `.devbox/devbox.toml` | 각 프로젝트 저장소 | 작업·서비스·예약, 에이전트 작업의 준비·테스트·정리 명령, 시작 구성 |
| `settings.json` | `%LOCALAPPDATA%\io.github.jihoon22lee.devbox\settings.json` | Windows 앱 설정: 배포판, 전역 단축키, 활동 기록 동의 |

1.1.0이나 1.0.5에서 올릴 때 기존 설정 파일을 그대로 쓴다. [1.1.0으로 돌아갈 때](guide.md#110으로-돌아가기)는 변환 전 데이터베이스도 필요하다. [1.0.5로 돌아가면](guide.md#105로-돌아가기) Devbox는 `[conversations]`를 모르는 영역이라고 알리고 무시한다. `acp`를 적었거나 `hooks = "omp"`인 도구 프로필은 항목 전체를 건너뛴다. 설정 파일은 그대로 남는다.

앱을 끄기 전에 설정 → 정보 → 데몬 정보에서 ‘데이터’ 경로를 확인한다. 기본값은 WSL의 `~/.local/share/devbox/prod`다. PC마다 표시된 경로를 쓴다. 개인 작업·서비스·예약은 그 폴더의 `devbox.db`에 있어 설정 파일만 복사하면 옮겨지지 않는다.

아래 `toml` 예시의 첫 줄은 그 예시가 들어갈 파일 이름이다. 저장소의 `crates/cli/tests/docs_config_examples.rs`가 이 문서의 `toml` 예시를 모두 devbox가 쓰는 읽기 함수로 읽어 문제가 없는지 확인한다.

## 읽는 때

- WSL 쪽 devbox는 시작할 때 `config.toml`과 `config.local.toml`을 읽고, 다시 시작할 때까지 그 값을 쓴다. 파일을 직접 고쳤으면 설정 → 앱 진단의 [다시 설정]으로 다시 시작해야 반영된다. `[secrets] names`만은 비밀 이름 목록이 필요할 때마다(설정 → 비밀, 지원 번들 등) 두 파일에서 다시 읽는다.
- `devbox mcp`(MCP 서버)는 자기가 시작할 때 한 번 읽는다. `[mcp]`를 바꿨으면 MCP를 쓰는 에이전트 도구를 다시 시작한다.
- 앱에서 바꾼 활동 기록 규칙과 비밀 이름은 `config.toml`에 저장되고 바로 적용된다. 이때 그 영역의 키만 고치고 다른 영역과 주석은 그대로 둔다. 같은 폴더의 임시 파일(권한 0600)에 쓴 뒤 바꿔 넣으므로 하드 링크는 끊어진다. `config.toml`이 TOML로 읽히지 않거나 일반 파일이 아니면(심볼릭 링크 포함) 저장을 거절한다(`activity.config_unavailable`, `secrets.config_invalid`). 활동 기록 규칙은 `config.toml`이나 `config.local.toml`의 `[activity]`를 읽지 못할 때도 저장을 거절한다(`activity.config_invalid`). 비밀은 값을 저장하기 전에 이름 목록이 든 `config.toml`을 먼저 확인하므로(이름이 이미 있으면 파일은 쓰지 않는다), 이때는 이름이 이미 목록에 있어도 비밀 값을 저장하지 못한다.
- `config.toml`은 실제 폴더 안의 일반 파일로 둔다. `~/.config/devbox`나 그 위 폴더가 심볼릭 링크면 WSL 쪽 설정(`devbox setup`)이 실패한다. dotfiles로 관리하려면 파일을 복사하거나 `~/.config/devbox` 폴더를 Git으로 관리한다([README](../README.md)의 "백업과 다른 PC로 옮기기").
- 설정 폴더의 빈 파일 `.config.toml.lock`은 `config.toml` 동시 쓰기를 막는 잠금이다. 지우지 않는다.

## 병합 규칙

1. `config.toml`을 먼저 읽고 `config.local.toml`을 그 위에 합친다. 표(`[영역]`)는 키별로 합치고, 그 밖의 값과 배열은 `config.local.toml`의 값이 통째로 바꾼다. 예를 들어 `config.local.toml`에 `[[agents.profiles]]`가 하나라도 있으면 `config.toml`의 프로필 목록은 쓰지 않는다.
2. 어느 파일이든 읽을 수 없거나 TOML 문법이 틀리면 모든 영역을 아래 실패 정책으로 처리한다.
3. 파일마다 영역을 따로 확인한다. 어느 파일에서든 망가진 영역은 실패 정책을 따르고, 다른 파일에 있는 같은 영역으로 대신하지 않는다. `[notes]`·`[search]`·`[activity]`·`[conversations]`도 같다. 예를 들어 `config.toml`의 `[notes] vault`가 잘못됐으면 `config.local.toml`에 올바른 `vault`가 있어도 노트를 끈다. rc.1은 두 파일을 합친 값만 확인해서 이 경우에도 노트를 썼다.
4. 모르는 영역과 `config.toml`의 `[windows]`는 문제로 알리고 무시한다.
5. `[[agents.profiles]]`는 항목마다 확인한다. 잘못된 항목과 앞 항목과 `id`가 겹치는 항목만 건너뛴다. 같은 `id`는 처음 나온 항목이 가지며, 그 항목이 잘못됐어도 마찬가지다. 기본 도구 6종은 그대로 쓸 수 있다.

문제가 있으면 앱의 경고 배너가 파일·영역·내용을 보이고 [다시 설정]과 [경로 복사]를 준다. 파일을 고친 뒤 [다시 설정]을 누른다.

### 오류 동작

| 영역 | 읽기 실패 시 |
|---|---|
| 파일 전체 문법 오류 | 아래 모든 영역을 실패로 처리 |
| `[notes]` | 노트를 끈다. 기본 vault로 대체하지 않는다 |
| `[search]` | 검색을 끈다 |
| `[windows]`(config.local.toml) | Windows 사본을 쓰는 실행을 `windows.config_invalid`로 시작하지 않는다 |
| `[agents]` | 닫은 작업의 자동 정리를 끈다(`cleanup_after_close = false`). 도구 프로필은 아래 줄대로 확인한다 |
| `[[agents.profiles]]` | 잘못된 항목·중복 id만 건너뛴다 |
| `[mcp]` | `write = false` |
| `[activity]` | 활동을 기록하지 않는다. 아래 "활동 기록" |
| `[conversations]` | 쉬는 대화의 도구를 끝내지 않는다(`idle_stop_minutes = 0`과 같다) |
| 그 밖의 영역 | 기본값 |

## config.toml

모든 영역은 정해진 키만 받는다. 모르는 키가 있으면 그 영역을 읽지 못한 것으로 본다. `[notes]`, `[search]`, `[conversations]`는 값이 아래 규칙에 맞지 않을 때도 그렇다.

| 영역 | 키 | 기본값 | 뜻 |
|---|---|---|---|
| `[projects]` | `roots` | `["~/projects"]` | 프로젝트 후보를 찾을 폴더. 각 폴더 바로 아래 폴더를 후보로 보인다(`.`으로 시작하거나 `-agents`로 끝나는 폴더 제외) |
| `[pc]` | `name` | 호스트 이름 | 이 PC 이름. 일일 기록의 "오늘 한 일" 소제목에 쓴다 |
| `[terminal]` | `profiles` | 없음 | `[[terminal.profiles]]`의 `name`·`command`. 기본 셸(`bash -l`) 뒤에 터미널 목록으로 붙는다 |
| `[agents]` | `cleanup_after_close` | `true` | 병합하거나 PR을 만들어 에이전트 작업을 닫은 뒤 작업 폴더와 브랜치를 자동으로 정리한다. 정리 명령이 실패하거나 작업 폴더가 바뀌면 병합·PR 결과는 유지하고 폴더와 브랜치를 남긴다. 설정 파일이나 `[agents]`를 읽지 못한 동안에는 이 값과 상관없이 끈다(위 "오류 동작"). |
| `[agents]` | `profiles` | 없음 | 에이전트 도구 프로필. 아래 "에이전트 도구 프로필" |
| `[mcp]` | `write` | `false` | MCP 쓰기 도구를 켠다. 아래 "MCP" |
| `[secrets]` | `names` | 없음 | 비밀 이름 목록. 값은 이 PC의 `devbox.db`에 암호화해 저장한다. 설정 → 비밀에서 고친다 |
| `[notes]` | `vault` | `"~/notes"` | 노트 vault 폴더. 절대 경로이거나 `~/`로 시작해야 하고 `..`를 쓸 수 없다 |
| `[notes]` | `daily_folder`·`inbox`·`templates_folder` | `"daily"`·`"inbox.md"`·`"templates"` | vault 안의 상대 경로. `/`로 나누며 `\`·`:`·빈 부분·`.`·`..`·`.`으로 시작하는 부분은 쓸 수 없다. `inbox`는 `.md`로 끝나야 한다 |
| `[search]` | `exclude` | 없음 | 코드·파일 이름 검색에서 뺄 gitignore 형식 glob. 64개까지, 하나에 1–256바이트 |
| `[activity]` | 아래 "활동 기록" | | |
| `[conversations]` | `idle_stop_minutes` | `60` | 이 시간(분) 동안 쓰지 않은 대화의 도구를 끝낸다. 0–10080의 정수이고 0이면 끝내지 않는다. 다음 지시를 보내면 같은 대화를 다시 연다. 답변·승인·예약·설정 변경이 남았거나 도구가 시작한 명령이 돌고 있으면 끝내지 않는다. 같은 대화를 다시 열 수 있다고 확인한 버전 이상에만 적용한다. 버전을 알 수 없거나 직접 등록한 도구는 끝내지 않는다 |

**자동 정리와 설정 → 에이전트 → 정리 후보**

- 승인한 `[agent] teardown` 명령이 있으면 실행 전후에 작업 폴더의 파일 이름·크기·수정 시각 등 메타데이터를 비교한다. Git이 무시하는 파일도 포함한다. 명령이 남긴 파일과 다른 프로그램이 저장한 파일을 구분할 수 없으므로 변경을 되돌리거나 새 파일을 지우지 않는다. 비교할 수 없을 때도 정리를 멈춘다.
- Git에 커밋하지 않은 변경이 있거나, 인덱스에 변경을 숨길 수 있는 항목(`assume-unchanged` 또는 파일이 남아 있는 `skip-worktree`)이 있거나, 병합·rebase·cherry-pick·revert 등이 진행 중이면 폴더를 남긴다. 초기화된 하위 모듈이 있으면 다른 변경이 없는지 확인한 뒤 직접 정리하는 방법을 알린다.
- 자동 정리가 켜져 있으면 병합·PR을 확인하기 전에 필요한 파일을 작업 폴더 밖에 보관한다. 수동으로 정리할 때도 마찬가지다. Git이 무시하는 파일은 정리 중에 바뀌지 않으면 폴더와 함께 지워질 수 있다.
- 정리 명령이 실패하면 남은 변경을 폴더 밖에 보관하고 프로젝트의 `.devbox/devbox.toml`에서 해당 명령을 고친다. 새 파일을 남기는 명령은 저장 위치를 폴더 밖으로 바꾼다. 자동 정리가 멈춘 작업은 스쿼시·PR로 닫았어도 폴더가 깨끗하고 브랜치가 닫을 때와 같으면 정리 후보에 표시된다.
- `cleanup_after_close`와 상관없이, 초기화된 하위 모듈이나 그 저장소가 있는 작업 폴더는 [폐기]할 수 없다. 하위 모듈 상태를 확인할 수 없을 때도 폴더와 브랜치를 보존한다.

```toml
# config.toml
[projects]
roots = ["~/projects", "~/work"]

[pc]
name = "desk"

[[terminal.profiles]]
name = "로그인 셸"
command = "bash -l"

[agents]
cleanup_after_close = true

[notes]
vault = "~/notes"
daily_folder = "daily"
inbox = "inbox.md"
templates_folder = "templates"

[search]
exclude = ["**/dist/**", "**/node_modules/**"]

[conversations]
idle_stop_minutes = 60
```

### 에이전트 도구 프로필

기본 도구 6종(`codex`·`claude`·`antigravity`·`opencode`·`pi`·`omp`)은 설정 없이 쓸 수 있다. `antigravity`는 Antigravity CLI이고 명령은 `agy`다. `omp`는 Oh My Pi다. `[[agents.profiles]]`로 도구를 더하거나 기본 도구를 바꾼다.

| 키 | 필수 | 뜻 |
|---|---|---|
| `id` | 예 | 프로필 id |
| `label` | 예 | 화면에 보이는 이름 |
| `command` | 예 | 실행할 명령. 첫 단어가 이름이면 도구 경로 찾기로 찾고, 절대 경로면 그 파일만 확인한다. 나머지는 적힌 대로 붙인다. 첫 단어가 상대 경로이거나 셸 문법(`VAR=값`·따옴표·`$`·셸 내장 명령 등)이면 찾지 않고 적힌 대로 실행한다 |
| `hooks` | 예 | devbox가 작업 실행마다 붙이는 연결. 아래 표 |
| `waitingPatterns` | 아니요 | 입력 대기 화면을 알아볼 Rust 정규식 목록. `hooks`를 따라 붙는 기본 패턴에 더해진다. `waiting_patterns`로 써도 된다 |
| `promptArg` | 아니요 | `hooks`가 `none`이나 `omp`인 도구에 지시문을 명령 인자로 넘기는 방법. 아래 "지시문 인자". `prompt_arg`로 써도 된다 |
| `acp` | 아니요 | `hooks`가 `none`인 도구를 대화로 시작하는 명령. 프로그램과 인자를 배열이나 한 줄로 적는다. 아래 "대화로 쓸 ACP 도구" |

| `hooks` | 실행할 때 붙이는 것 | 지시문 | 재개 |
|---|---|---|---|
| `codex` | `-c notify=[…devbox agent event --from codex]` | `-- "<지시문>"` | `resume <id>` |
| `claude` | `--settings <devbox hook 설정 파일>` | `-- "<지시문>"` | `--resume <id>` |
| `antigravity` | `--add-dir <작업 폴더>.agy-hooks`(devbox가 만든 hook 폴더) | 인자로 넘기지 않는다. agy가 빈 입력창을 보이면 devbox가 한 번 보낸다(아래 "Antigravity") | `--conversation <id>` |
| `opencode` | `OPENCODE_CONFIG_CONTENT`에 이미 있는 값에 devbox 플러그인을 더한다. `opencode --help`에 `--standalone`이 있으면(2.x) 그것도 | `--prompt="<지시문>"` | `-s <id>`. id가 없으면 지시 없이 새 대화를 연다 |
| `pi` | `-e <devbox 확장>` | `--session-id <id> -- "<지시문>"` | `--session-id <id>` |
| `omp` | 없음. 터미널 작업의 상태를 듣지 않는다 | `none`과 같다 | `none`과 같다 |
| `none` | 없음 | 인자로 넘기지 않는다. `promptArg`가 있으면 그 형식으로 넘긴다 | 없음(명령을 다시 실행한다. `promptArg`가 있어도 지시문은 다시 넘기지 않는다) |

- 실행 환경에는 `DEVBOX_PROMPT_FILE`(지시문 파일 경로)·`DEVBOX_AGENT_ID`·`DEVBOX_INSTANCE` 등이 들어간다. `hooks`가 `none`이나 `omp`인 도구는 지시문을 이 파일에서 읽거나 `promptArg`로 인자로 받을 수 있다. opencode만 예외로, devbox 플러그인이 시작할 때 `DEVBOX_AGENT_ID`와 `DEVBOX_AGENT_LAUNCH`를 opencode의 환경에서 지우므로 opencode가 환경의 복사본으로 시작하는 프로세스(bash 도구로 실행한 명령 등)에는 이 둘이 보이지 않고(2.x에서는 명령에 빈 값으로 넘긴다) `DEVBOX_BIN`·`DEVBOX_INSTANCE`·`DEVBOX_PORT`·`DEVBOX_PROMPT_FILE`은 그대로 보인다(실제 opencode에서는 아직 확인하지 않았다).
- opencode의 터미널 작업이 준비에 실패했는데 화면에 까닭이 없으면 데몬 로그를 본다. devbox는 플러그인을 데이터 폴더의 `agent-hooks/opencode-plugin-<해시>/`에 놓고, 그 폴더의 내용이 바뀌었으면 쓰지 않는다. 그 폴더를 지우고 다시 시작하면 새로 만든다.
- devbox는 입력 대기를 확인할 때 터미널에 보이는 줄만 읽는다. 사용자가 정한 `waitingPatterns`는 입력창이 보여도 비어 있지 않은 마지막 6줄 전체를 줄바꿈으로 이어 맞춰 본다. 보이는 줄이 그보다 적으면 그 줄만 본다. Antigravity의 첫 지시가 예약된 동안에는 앞서 보낸 지시가 있는지 확인하려고 위쪽 기록을 최대 15줄 더 읽는다. 맞은 화면이 2초 넘게 그대로면 "입력 대기"로 표시한다. 화면이나 MCP에서 보내기를 할 때도 먼저 확인하고, 맞으면 보내지 않는다.
- 보낼 때 devbox는 도구 입력창에 남아 있는 글 뒤에 붙여 넣고 Enter를 누른다. Codex에서는 약 0.2초 간격으로 입력창을 두 번 확인한다. 입력 줄을 찾을 수 없거나 내용이 달라지면 보내지 않는다. 작성 중인 줄이 `!`·`/`·`@`·`?`로 시작하거나 외부 편집기 대기 안내가 보일 때도 보내지 않는다. 입력창이 여러 줄로 접히거나 가려졌다면 터미널에서 입력을 마치고 다시 보낸다. 마지막 확인 직후에도 입력 상태가 달라질 수 있으므로 보내는 중에는 터미널에 동시에 입력하지 않는다. `!`로 시작해 셸 모드가 된 Codex·opencode·Claude Code·Antigravity 입력창은 아래 기본 패턴이 알아보고 보내지 않는다. pi는 셸 모드에서 테두리 색만 바뀌어 알아보지 못한다. 보낸 글 자체가 `!`나 `/`로 시작해도 도구가 그것을 셸 명령이나 도구 명령으로 실행할 수 있다. 앱에서 보낸 그런 글은 쓴 그대로 넘기고, MCP로 보낸 그런 글은 보내지 않는다(아래 MCP 절).
- `hooks`가 `claude`·`codex`·`opencode`·`pi`·`antigravity`인 프로필에는 `id`와 상관없이 그 도구의 기본 대기 화면 패턴(폴더 신뢰 화면, Codex·Antigravity 승인·선택 화면, 보낸 글이 입력창 대신 들어가는 Codex 입력 상자·설정·목록, 보낸 글이 에이전트에게 지시로 가지 않는 입력창 상태 등)이 늘 붙고, `waitingPatterns`는 거기에 더해진다. 그 입력창 상태는 Codex 입력창 글이 `!`로 시작해 셸 모드(`Shell mode`)가 된 때(Enter가 붙여 넣은 글까지 셸 명령으로 실행한다), Codex에서 하위 에이전트 대화(`Viewing sub-agent — direct input is disabled`)나 `/side` 대화(`Side from main thread`)를 보는 때, opencode 입력창이 셸 모드(`esc exit shell mode`)인 때, Claude Code 입력창이 셸 모드(`! for shell mode`)인 때, Antigravity 입력창 첫 줄이 `!`(셸 모드)나 `/`로 시작하는 때다. 기본 패턴을 끄는 설정은 없다. Codex가 화면 가운데에 띄우는 확인 상자(멈춘 goal을 이어 갈지 묻는 상자 등)와 화면을 덮는 보기(대화 기록 보기 등)는 마지막 6줄이 아니라 읽은 줄 전부에서 찾는다. `hooks = "none"`인 프로필에는 `id`가 `codex`여도 도구 패턴이 하나도 붙지 않고 `waitingPatterns`만 쓴다.
- Codex 입력창이 온전히 보이면 그 위의 답에 선택지(`Yes, proceed` 등)나 힌트 줄(`enter select · esc back`, `enter submit  ⌃] skip`, `esc close` 등)이 인용돼도 보내기를 막지 않는다. 입력창을 알아보지 못하거나 질문·목록이 열려 있을 수 있으면 마지막 6줄 전체에서 찾는다. 이때는 인용한 줄에도 맞을 수 있다. 전체 화면 기록에서 활동을 살펴보는 동안(`enter details · esc back`)은 붙여 넣은 글이 입력창으로 가는데도 보내지 않는다.
- Codex 확인 상자의 제목만 있는 줄과 그 아래 그 상자의 번호 붙은 선택지 줄이 보이는 줄 안에 함께 있으면, 화면 어디에 있든 보내지 않는다. `/ T R A N S C R I P T`·`/ D I F F`처럼 Codex 전체 화면 보기의 이름으로 시작하고 나머지가 `/`와 빈칸뿐인 줄, `Keypress Inspector` 바로 아래에 `Press any key to see what Codex receives`가 오는 줄도 그렇다. Codex가 devbox 저장소의 `crates/agents/tests/fixtures/codex-0.166.0/dialog-*.txt`를 diff나 `cat` 출력으로, `overlay-keypress-inspector.txt`를 `cat` 출력으로 보여 줄 때가 그렇다. 할 일이 없는 화면은 스크롤되지 않으므로, 그 글이 읽은 줄 안에 있는 동안 계속 막힌다.
- Claude Code의 빈 입력창이 두 가로선 사이에 온전히 보이면 그 위의 답이나 `?` 도움말에 `! for shell mode`가 나와도 보내기를 막지 않는다. 입력창을 알아보지 못하면 마지막 6줄 안의 인용에도 맞을 수 있다.
- Antigravity의 폴더 신뢰·승인·목록 패턴(`Yes, I trust this folder`, `1. Yes, …`, `↑/↓ Navigate`)은 그 줄 아래에 입력창의 가로선이 없을 때만 맞는다. agy는 이런 화면을 입력창 자리에 그리기 때문이다. 그래서 답이 그런 줄을 인용해도 그 아래에 빈 입력창이 보이면 보낸다. 입력창이 마지막 6줄 밖으로 밀려난 화면(상태 줄이 긴 때)에서는 인용한 줄에도 맞을 수 있고, 그때는 보내지 않는 쪽으로 틀린다.
- 기본 도구와 같은 `id`를 쓰면 그 도구의 `label`·`command`·`hooks`는 이 프로필 값을 쓴다. 기본 대기 화면 패턴은 `id`가 아니라 이 프로필의 `hooks`를 따른다. Codex를 감싼 명령을 `hooks = "none"`으로 돌리면 Codex 기본 패턴이 붙지 않으므로, 필요한 패턴을 `waitingPatterns`에 직접 적는다.
- `id`가 `pi`가 아니고 `hooks = "pi"`인 프로필도 pi 확장이 준비됐다고 알릴 때까지 보내기를 미룬다(도구 시작 뒤 최대 30초). pi 폴더 신뢰 화면 패턴도 함께 붙는다.
- 대화를 할 수 있는 가장 낮은 버전은 Codex 0.180.0, Claude Code 2.1.357, Antigravity 1.6.3, OpenCode 2.6.3, Pi 1.10.0, omp 19.8.0이다. 더 낮으면 시작 창이 필요한 버전을 보인다. 지금 버전은 도구가 알려 주었을 때만 보인다.
- 기본 도구의 대화에서는 작업 폴더를 바꾸는 명령(`cd`, `env -C`, `--worktree` 등)과 상대 경로로 실행하는 프로그램(`./claude`, `bin/claude` 등)을 쓸 수 없다. 명령에서 `PATH`를 정하면 각 항목은 절대 경로, `$PATH`·`${PATH}` 또는 `~`·`$HOME`·`${HOME}` 아래의 경로여야 한다. 빈 항목도 허용하지 않는다. 환경 변수 대입, 선택지 없는 `env`, `exec`, `command`, `nice` 또는 `nice -n 5`를 앞에 붙일 수 있다.
- 기본 도구에서 `npx`, `npm`, `pnpm`, `pnpx`, `yarn`, `bunx`, `bun`, `deno`, `uvx`, `uv`, `pipx`로 시작하거나 `timeout`이나 셸 등으로 다른 프로그램을 실행하는 명령은 터미널로만 연다. 대화로 열려면 프로필의 `command`에 설치한 도구의 실행 파일을 직접 지정한다. `~/bin/my-claude --model opus`처럼 직접 만든 스크립트도 쓸 수 있다. 스크립트의 인자에 `PATH`·`HOME` 대입이나 도구·셸·다른 실행 프로그램 이름이 있으면 터미널로만 연다. Devbox는 스크립트 안에서 하는 일은 알 수 없다.
- Codex의 대화에서는 명령의 `-c`·`--config`, `--enable`, `--disable`, `--approve-for-me`만 쓰인다. 다른 선택지는 무시되고 시작 창이 이름을 보여 준다. 모델과 권한은 대화에서 고른다.
- Claude Code, Pi, omp의 시작 전 확인에는 설정 파일이나 확장을 미리 읽지 않도록 명령에 적은 선택지를 쓰지 않는다. `--settings` 파일에서 로그인 정보를 가져올 수 있으므로 이 선택지가 있으면 로그인 여부는 대화를 열 때 알린다. `--add-dir`의 경로에 공백이 있으면 따옴표로 감싼다. 경로를 확정하지 못하면 설정을 쓸지 열 때마다 묻는다.
- Claude Code의 대화에서는 명령의 선택지를 거의 그대로 쓴다. `--allowedTools`, `--settings`, `--add-dir`도 그렇다. `--add-dir`로 더한 폴더의 스킬·명령·에이전트와 플러그인을 켜는 설정 파일, 작업 폴더에 있는 `--agents`의 파일은 폴더의 도구 설정과 함께 먼저 묻는다. `--dangerously-skip-permissions`는 대화에서 권한을 고를 때까지 걸린다. 쓰지 않는 것은 `--permission-prompt-tool`, `--permission-mode auto`, 명령에 적은 지시 글이고 시작 창이 이름을 보여 준다. 대화에서 고른 모델·추론·권한은 명령에 적은 것보다 앞선다.
- Antigravity와 OpenCode의 명령에 폴더 경로를 인자로 적거나 `--dir` 등으로 작업 폴더를 바꾸면 터미널로만 연다. Antigravity의 `--add-dir`도 마찬가지다.
- Antigravity의 대화에서는 명령의 `--agent`, `--sandbox`, `--dangerously-skip-permissions`가 걸린다. `--model`, `--effort`, `--mode` 같은 다른 선택지는 무시되고 시작 창이 이름을 보여 준다. `--dangerously-skip-permissions`가 있으면 대화에서 권한을 고를 수 없다.
- OpenCode의 대화에서는 명령에 `--log-level`과 `--print-logs`만 적을 수 있다. 다른 선택지가 있으면 도구가 시작되지 않고 까닭이 보인다. `opencode` 앞에는 환경 변수 대입, 선택지 없는 `env`, `exec`, `command`, `nice`(숫자 조정 가능)를 쓸 수 있다. 직접 만든 스크립트로 감싸거나 명령에서 OpenCode의 설정 위치(`OPENCODE_CONFIG` 등)를 바꾸면 [실행 전에 묻기]와 [설정 없이 시작]이 없다. Devbox가 정한 것이 도구에 닿는지 알 수 없어서다.
- Pi의 대화에서는 명령의 선택지를 거의 그대로 쓴다. 쓰지 않는 것은 `--mode`, `--print`, `--approve`, `--no-approve`이고 시작 창이 이름을 보여 준다. 폴더의 설정을 쓸지는 시작할 때 묻는다. `--no-session`이 있으면 끝난 대화를 다시 열 수 없다.
- omp의 대화에서도 명령의 선택지를 거의 그대로 쓴다. 쓰지 않는 것은 `--mode`, `--print`이고 시작 창이 이름을 보여 준다. `--approval-mode`는 대화에서 권한을 고를 때까지 걸린다. `--yolo`나 `--auto-approve`가 있으면 권한은 [묻지 않고 실행]뿐이다. `--no-session`이 있으면 끝난 대화를 다시 열 수 없다.
- omp는 빈 폴더에서 시작할 수 있으므로 `--extension ./mine.ts`처럼 인자가 시작한 폴더에 따라 달라져도 대화를 열 수 없다. 전체 경로로 적는다. 터미널로는 상대 경로도 쓸 수 있다.
- omp의 명령에서 `OMP_DAEMON_DIR`이나 `OMP_DAEMON_TCP`를 정하면 대화를 할 수 있는지 확인할 때도 그 daemon을 쓴다.
- 대화를 시작할 때 도구에 물은 결과는 명령의 첫 단어가 도구 실행 파일(`codex`, `claude`, `agy`, `opencode`, `pi`, `omp`)이면 그 파일이 바뀔 때까지 기억한다. `env …`처럼 첫 낱말이 도구가 아니면 뒤의 실행 파일이 바뀐 것을 알 수 없어 5분만 기억하고, 버전을 따로 읽지 않는다. 그 전에 다시 확인하려면 [다시 확인]을 누른다.

#### 대화로 쓸 ACP 도구

표준 입출력으로 ACP(Agent Client Protocol)를 말하는 도구는 `acp`에 그 명령을 적으면 대화로도 쓴다. `acp`는 `hooks = "none"`인 도구에만 쓸 수 있다. `acp`가 없는 도구는 터미널로만 시작한다. 터미널 작업은 `acp`가 있어도 `command`로 시작한다.

- 같은 명령을 `acp = ["goose", "acp"]`, `acp = ["goose", ["acp"]]`, `acp = "goose acp"`로 적을 수 있다. 한 줄로 적으면 따옴표와 공백을 읽어 인자를 나눈다. 셸에서 명령을 잇거나 변수를 풀어 실행할 수 없다.
- `acp`의 첫째는 프로그램이다. 이름이면 도구 경로 찾기로 찾고, 절대 경로나 `~/…`이면 그 파일만 확인한다. 상대 경로는 쓸 수 없다. 나머지는 인자다.
- 셸을 거치지 않는다. 배열의 인자는 적힌 글자 그대로 넘기므로 `$HOME`이나 `*`도 그 글자다. devbox가 더하는 인자는 없다.
- 프로그램까지 32개, 하나에 4 KiB까지 적는다. 제어 문자는 쓸 수 없다. 어긋나면 그 프로필은 설정 오류로 빠진다.
- 새 작업 창에서 도구를 고르면 빈 폴더에서 이 명령을 띄워 `initialize`만 묻고 끝낸다(10초까지). 도구가 밝힌 이름과 버전, 기능이 창에 보인다. 이름을 밝히지 않는 도구도 있다. 밝히지 않은 것은 "확인 필요"나 "안 되는 것"이다. 답은 5분 동안 기억한다. 그 전에 다시 물으려면 [다시 확인]을 누른다.
- 도구가 지난 대화를 다시 여는 기능(`session/resume`이나 `session/load`)을 밝히지 않았으면, 도구가 끝난 뒤 그 대화를 이어 갈 수 없다. 그때는 [터미널에서 새로 시작]이나 [같은 지시로 새 작업]으로 새로 시작한다. 처음 지시를 저절로 다시 보내지 않는다.
- 권한은 도구 자신의 설정을 따른다. 대화에서 바꿀 수 없다.
- 직접 등록한 `acp`에는 `npx`를 쓸 수 있다. 작업 폴더에 같은 이름의 프로그램이 있으면 그것이 실행된다.
- 폴더에서 쓸지 물은 답은 프로필의 `id`와 `acp`의 프로그램과 인자로 기억한다. 프로그램 이름이나 인자가 바뀌면 폴더마다 다시 묻는다. 전에 답한 `acp`로 되돌리면 그때의 답을 쓴다.
- 대화를 확인한 버전은 `id`로만 기억한다. 같은 `id`에 다른 도구를 적으면 그 기억을 물려받으므로 새 `id`를 쓴다.

#### 지시문 인자

`hooks`가 `none`이나 `omp`인 프로필은 `promptArg`로 지시문을 명령 끝에 인자 하나로 받는다. 다른 `hooks`의 프로필에 쓰면 그 프로필은 설정 오류로 빠진다(그 도구들은 위 표의 방식으로만 넘긴다).

| `promptArg` | 명령 끝에 붙는 것 |
|---|---|
| `"--prompt"`·`"-p"` 같은 옵션 하나 | `--prompt "<지시문>"` |
| `=`로 끝나는 옵션(`"--prompt="`) | `--prompt="<지시문>"`(인자 하나) |
| `"--"` | `-- "<지시문>"` |
| `""`(빈 문자열) | `"<지시문>"`만 |

- 값은 빈 문자열, `--`, 또는 `-`나 `--` 뒤에 영문자·숫자로 시작하고 영문자·숫자·`-`·`_`만 쓰는 옵션 하나(끝에 `=`를 붙일 수 있다, 64바이트까지)여야 한다. 공백이나 다른 문자가 있으면 그 프로필은 설정 오류로 빠진다.
- 지시문은 다른 도구들처럼 `DEVBOX_PROMPT_FILE`의 내용을 큰따옴표 안에서 읽어 넘기므로, 따옴표·`$`·줄바꿈이 있어도 인자 하나로 그대로 간다(끝의 줄바꿈만 빠진다). 지시문이 비어 있거나 공백뿐이면 아무것도 붙이지 않는다.
- 빈 문자열과 `"--prompt"` 꼴에서는 지시문이 따로 인자 하나가 되므로, 도구가 `-`로 시작하는 지시문을 옵션으로 읽을 수 있다. 그래서 이 두 꼴의 프로필로는 앞의 공백·줄바꿈을 뺀 지시문이 `-`로 시작하면 작업을 만들지 않는다(`agents.prompt_option`, 새 작업 창·템플릿·`[launch]` `agents` 모두 아무것도 만들기 전에 거절한다. `[launch]`에서는 오류가 `projects.launch_failed`로 오고 그 메시지에 `agents.prompt_option`이 들어 있다). 그런 지시문은 앞에 다른 말을 붙이거나, 도구가 받는다면 `"--prompt="` 꼴이나 `"--"`를 쓴다.
- 지시문은 작업의 처음 시작에만 넘긴다. 재개는 명령을 지시문 없이 다시 실행한다. 도구가 그 지시문을 이미 실행했을 수 있기 때문이다.
- `promptArg`가 없으면 전과 같이 지시문을 인자로 넘기지 않는다.

#### Antigravity

`hooks = "antigravity"`는 Antigravity CLI(`agy`)의 연결이다. agy 1.5.17에서 연결 형식을 맞춰 봤다.

- 그 자리에 이 작업의 것이 아닌 `<작업 폴더>.agy-hooks`가 이미 있으면(지우지 못하고 남은 폴더, 사용자가 만든 폴더, 같은 이름의 파일이나 심볼릭 링크) 그것을 쓰지 않고 시작을 거절한다(`agents.hooks_folder_exists`, 오류가 그 경로를 알린다. 재개할 때도 같다). 그 폴더를 지우거나 이름을 바꾼 뒤 다시 시도한다.
- agy에는 hook을 넘기는 인자나 설정 키가 없어서, devbox는 작업 폴더 옆에 `<작업 폴더>.agy-hooks` 폴더를 만들고(`.agents/hooks.json` 하나와 작업 표시 파일 하나, 이 사용자만 읽고 쓴다) `agy --add-dir <그 폴더>`로 시작한다. 사용자의 agy 설정 파일은 고치지 않는다. 이 폴더는 작업이 있는 동안 작업 폴더 옆에 있고, agy의 작업 공간에 하나 더 들어가므로 에이전트가 읽고 쓸 수 있다. 작업 폴더를 지울 때(폐기, 병합·PR 뒤 자동 정리, 정리 후보) 함께 지운다. 다만 그 안에 작업 표시 파일과 `.agents/hooks.json` 말고 다른 것(에이전트가 쓴 파일이나 폴더, 심볼릭 링크)이 있으면 아무것도 지우지 않고 그대로 남기고, 로그에 작업 id와 함께 경고를 남긴다. 남은 폴더는 사용자가 안을 확인한 뒤 직접 지운다. 지울 때도 이름을 하나씩 지우고 링크는 따라가지 않으므로, 그사이에 새로 생긴 것은 지우지 않고 멈춘다.
- 그래서 hook은 작업 폴더가 있는 Antigravity 작업에만 붙는다. 작업 폴더 없이 시작하면 아무것도 만들지 않고 `agy`만 연다. devbox는 첫 지시를 넣지 않고(터미널에 직접 입력한다) 턴이 끝난 것을 알 수 없어 작업은 "실행 중"으로 남는다.
- hook은 `SessionStart`·`PreInvocation`·`Stop` 셋만 등록한다. `PreInvocation`은 실행 중, `Stop`은 턴 종료(다음 지시 대기)다. 사용자가 턴을 멈춘 때, 도구 승인 대기, 폴더 신뢰 대기, 종료는 알리는 이벤트가 없어서 터미널 화면과 프로세스 종료로 안다. 그래서 Esc로 멈춘 턴은 다음 지시를 보낼 때까지 "실행 중"으로 남는다.
- 폴더 신뢰는 사용자가 정한다. devbox는 agy의 폴더 신뢰 질문에 답하지 않고, 작업 폴더를 미리 신뢰하도록 넘기지도 않는다(저장소의 `.agents/hooks.json`이 사용자 결정 없이 실행되지 않게 하려는 것이다). 사용자가 신뢰 질문에 "Yes"로 답하면 agy가 그 경로를 사용자의 agy 설정(`trustedWorkspaces`)에 직접 적는다. devbox는 그 설정에 경로를 더하지도 빼지도 않는다. 닫거나 폐기한 작업의 기록도 그 브랜치 이름을 계속 차지하므로 한 프로젝트의 새 작업은 늘 새 브랜치 이름과 새 작업 폴더 경로를 받는다. 그래서 새 작업마다 신뢰 화면이 뜨고(그동안 작업은 "입력 대기"다), 사용자가 신뢰할 때마다 agy 설정의 `trustedWorkspaces`에 경로가 하나씩 늘며, devbox는 작업을 지워도 그 항목을 지우지 않는다. 항목을 줄이려면 agy 설정에서 직접 지운다. 전에 신뢰한 경로가 다시 쓰여 신뢰 질문 없이 시작하는 것은 프로젝트를 제거했다가 다시 등록한 뒤에만 봤다.
- 지시문은 인자로 넘기지 않고, agy가 빈 입력창을 보이면 devbox가 처음 지시로 한 번 보낸다. agy 1.5.17은 아직 신뢰하지 않은 폴더에서 `-i "<지시문>"`으로 시작하면 신뢰 화면이 떠 있는 동안 그 지시문의 턴을 돌리는데, 그 턴의 hook이 알리는 작업 공간은 hook 폴더 하나뿐이고 명령 실행 폴더(`cwd`)도 hook 폴더이며, 신뢰한 뒤의 턴에서도 `cwd`는 hook 폴더로 남는다(실제 도구의 hook 내용으로 확인했고, 그 폴더에서 실제로 명령을 실행시켜 보지는 않았다). 그래서 `-i`는 쓰지 않는다.
  - 보내는 때: 이 작업의 이번 시작이 아직 첫 지시를 받지 않았고, 화면에 빈 입력창이 보이고 대기 화면 패턴이 하나도 맞지 않으며, 그 화면이 2초 넘게 그대로일 때다. 빈 입력창으로 알아보는 꼴은 둘이다: 가로선 사이의 줄이 `>`뿐인 것, 그리고 `> `로 시작해 `(shift+tab to cycle)`로 끝나는 안내 글인 것(agy가 실행할 때마다 그 실행의 첫 지시 전에 권한 모드를 알리는 줄. 이어 연 대화에서도 나온다. `Auto mode`의 것만 실제로 봤고 다른 모드는 같은 끝맺음으로 알아본다). 다른 꼴의 입력창이면(사용자가 입력창에 글을 써 둔 때 등) 처음 지시는 기다리는 채로 남는다("지시" 탭에 "도구가 입력창을 보이면 보냅니다"로 보인다). 그동안 작업은 아무것도 돌지 않는데도 "실행 중"으로 보인다(알려진 한계). 사용자가 써 둔 글을 지워 빈 입력창이 되면 devbox가 처음 지시를 보내고(실제 agy 1.5.17에서는 지운 뒤 약 4.5초 뒤에 들어갔다), 사용자가 그 전에 자기 지시를 보내면 처음 지시는 "보내지 않음"이 된다. 보내기는 화면에서 보내는 지시와 같은 길을 거친다(보내기 직전에 화면을 다시 읽고, 제어 문자가 있는 지시문은 작업을 만들 때 거절한다).
  - 붙여 넣는 글: 처음 지시는 앞의 빈 줄(공백만 있는 줄 포함)과 끝의 공백·줄바꿈을 뺀 글이다. 첫 줄의 들여쓰기는 남기므로 들여 쓴 코드나 YAML로 시작하는 지시문도 줄이 맞은 채 들어간다. 그 글이 `\`로 끝나면 뒤에 빈칸 하나를 붙인다: `\` 다음의 Enter를 줄바꿈으로 읽는 도구가 있어서, 그러면 Enter가 지시를 보내지 않는다. 작업의 지시문 기록은 쓴 그대로 남는다.
  - Enter 규칙: 처음 지시는 Enter 없이 붙여 넣은 뒤 화면을 다시 읽어, 입력창(같은 길이의 가로선 두 줄 사이)의 첫 줄이 `> `와 붙여 넣은 글 첫 줄의 앞부분으로 시작할 때만 Enter를 누른다. 비교할 때는 이어진 빈칸을 빈칸 하나로, 끝의 빈칸은 없는 것으로 본다. 첫 줄이 들여쓰기로 시작하면 입력창 첫 줄도 `> ` 뒤에 그 들여쓰기(빈칸 하나 이상)를 보여야 한다(agy가 붙여 넣은 들여쓰기를 입력창에 그대로 보이는지는 실제로 확인하지 않았다. 보이지 않으면 Enter를 누르지 않는다). 보이는 앞부분은 16글자 이상이어야 한다(첫 줄이 그보다 짧으면 첫 줄 전체). 첫 줄 아래의 줄과 agy가 긴 줄을 접는 방식은 보지 않는다. 큰 붙여 넣기는 아래의 자리표시로 본다. 막으려는 것은 붙여 넣기 전에 사용자가 친 키다: 빈 입력창의 첫 글자로 친 `!`나 `/`는 입력창을 셸 모드나 `/` 명령으로 바꾸고, 그 밖의 글도 지시문 앞에 온다. 붙여 넣은 뒤에 친 키는 지시문 뒤에 붙을 뿐이다. 붙여 넣은 글이 아직 그려지지 않았거나 앞부분이 덜 보이면 2초까지 다시 읽는다. 다음 가운데 하나라도 있으면 Enter를 누르지 않는다: 대기 화면 패턴이 맞음, 턴이 도는 줄이나 이미 받은 지시가 보임, 입력창 첫 줄이 지시문이나 그 자리표시로 시작하지 않음(앞에 친 글, `!` 셸 모드, `/` 초안, 첫 줄 바로 뒤에 이어 친 글, 수가 다른 자리표시, agy가 긴 줄을 접지 않고 옆으로 밀어 앞부분을 감춘 때), 2초 안에 그려지지 않음, 화면을 읽지 못함. 그때 처음 지시는 "전달 확인 안 됨"이 되고 다시 보내지 않는다.
  - 큰 붙여 넣기: agy는 큰 붙여 넣기를 입력창에 글 대신 자리표시 한 줄로 보인다. 줄이 많으면 `[Pasted text #<번호> +<줄 수> lines]`, 한 줄이 길면 `[Pasted text #<번호> <글자 수> chars]`다. agy 1.5.17에서 실제로 본 것: 15줄, 1000글자 한 줄, 600글자 세 줄은 그대로 보였다. 16–20줄과 45줄은 줄 수로, 1500–2999글자 한 줄은 붙여 넣은 글의 정확한 글자 수로 보였다(이 수를 잰 것은 ASCII 글이다). 그래서 첫 줄이 `> ` 뒤에 그 자리표시 하나뿐이고(끝의 빈칸은 괜찮다) 그 수가 실제로 붙여 넣은 글(위의 붙여 넣는 글. 끝의 `\` 뒤에 붙인 빈칸도 센다)의 줄 수(줄바꿈 수 + 1)나 글자 수와 같을 때도 Enter를 누른다. 수와 번호는 앞에 0이 붙지 않아야 한다. 번호는 agy가 붙여 넣기마다 1부터 매기는 것이라 그 값은 보지 않는다. 자리표시는 수만 보이므로 내용은 확인하지 못한다. 자리표시 앞이나 뒤에 다른 글이 있거나, `!`로 시작하거나, 수가 다르면(agy가 devbox와 다르게 센 때 포함. 한글 말고 ASCII가 아닌 글(이모지 등)과 끝의 `\` 뒤에 붙인 빈칸을 agy가 어떻게 세는지는 확인하지 않았다) Enter를 누르지 않는다. 이 규칙은 실제 agy에서 45줄 지시를 보냈을 때 자리표시만 보여 Enter를 누르지 않은 것을 보고 넣었고, 고친 코드로 실제 agy에서 다시 확인했다(2026-11-26): 45줄, ASCII 1600글자, 한글 1520글자 지시가 각각 Enter 한 번으로 모두 들어갔다.
  - Enter를 누르지 않았을 때 그사이에 hook이 오지 않았으면 작업은 붙여 넣기 전처럼 지시를 기다리고, 무엇을 알릴지는 마지막으로 읽은 화면으로 정한다. 대기 화면과 턴 없이 agy 입력창이 보였으면 바로 "다음 지시 대기"가 된다. 그 입력창 첫 줄이 위 규칙대로 붙여 넣은 지시(자리표시 포함)로 시작했으면 "처음 지시를 입력창에 붙여 넣었지만 Enter는 누르지 않았습니다. 터미널에서 확인한 뒤 보내거나 지우세요" 알림이 붙는다(지시가 입력창에 있는데 Enter를 누르지 않는 것은 그 위에 이미 받은 지시가 보인 때뿐이다). 그 밖이면(2초가 지나도 빈 입력창, 앞에 친 글, 덜 보인 앞부분, 수가 다른 자리표시) "처음 지시를 붙여 넣었지만 입력창에서 확인하지 못해 Enter는 누르지 않았습니다. 터미널에서 입력창을 확인하세요" 알림이 붙는다. 대기 화면 패턴이 맞았거나(질문, `!`·`/` 초안 등) 턴이 보였거나 입력창이 없었거나 화면을 읽지 못했으면 알림 없이 "실행 중"으로 남아 화면 감시를 따른다(질문이나 `!`·`/` 초안이면 "입력 대기", 빈 입력창이면 "다음 지시 대기"). 사용자가 터미널에서 Enter를 누르면 그 턴은 hook으로 평소처럼 따른다. 입력창에 글이 남은 채 앱에서 이어서 보내면 그 글 뒤에 붙어 함께 보내진다.
  - "지시" 탭의 처음 지시에 상태가 붙는다: 도구가 입력창을 보이면 보냅니다 → 보내는 중 → 전달됨. 붙여 넣기가 도중에 실패해 들어갔는지 알 수 없거나 위 Enter 규칙으로 Enter를 누르지 않았으면 "전달 확인 안 됨"이고 다시 보내지 않는다. 데몬이 다시 시작하면 보내던 중이던 지시는 "전달 확인 안 됨"이 되고, 기다리던 지시는 아래 다시 시작 규칙을 따른다.
  - 처음 지시는 agy가 이번 실행에서 다른 지시를 받기 전에만 보낸다. 다음 가운데 하나라도 있으면 "보내지 않음"이 되고 그 뒤로는 화면이 어떻든 보내지 않는다: 이번 시작의 hook이 온 때(내용과 상관없다. 알 수 없는 이벤트, 대화 id가 없거나 형식에 맞지 않는 hook, 1 MiB를 넘거나 읽지 못한 hook도 처음 지시를 취소하고, 그런 hook은 그 밖에는 아무것도 바꾸지 않는다), 화면에 턴이 도는 줄이 보인 때, 입력창 위에 이미 받은 지시가 보이는 때(agy는 받은 지시를 짧은 가로선 아래 `> …` 줄로 남긴다. `(shift+tab to cycle)`로 끝나는 줄은 빈 입력창의 안내 글이라 치지 않는다. 답이 길어 그 줄이 읽는 범위 밖으로 올라가면 보이지 않는다), 작업 화면에서 지시를 보낸 때, 도구가 끝난 때(신뢰 화면에서 "No, exit"를 고른 때 등), 작업이 닫히거나 재개한 때. 기다리는 시간에는 제한이 없다.
  - 다시 시작 규칙: devbox 데몬이 꺼져 있던 동안 터미널에서 무슨 일이 있었는지는 알 수 없다(hook도 화면 관찰도 없다). 그래서 데몬이 시작할 때 아직 기다리던 처음 지시는, 데몬이 그 터미널을 처음 읽었을 때 agy가 어떤 지시도 받기 전의 화면(폴더 신뢰 질문, 로그인 선택)일 때만 계속 기다린다. 처음 읽은 화면이 그 밖의 것이면(빈 입력창, 도는 턴, 목록, 알 수 없는 화면) 또는 화면을 읽지 못하면 "보내지 않음"이 되고, "지시" 탭에 "Devbox가 꺼져 있던 동안의 입력을 알 수 없어 보내지 않았습니다. 필요하면 직접 보내세요."가 붙는다. 데몬이 시작할 때 도구가 아직 시작하지 않은 작업(준비 중)과 지금의 데몬 프로세스가 만든 작업은 이 규칙을 받지 않는다(만든 시각이 아니라 이 프로세스가 만든 작업 id의 목록으로 가리므로, 시계가 바뀌어도 앞 데몬의 작업이 규칙을 벗어나지 않는다). 데몬은 시작할 때 기다리던 지시를 이렇게 적어 두는 일을 마치기 전에는 어떤 터미널도 읽지 않는다. 그 일이 실패하면(저장 오류) 2초마다 다시 해 보고, 그동안은 처음 지시를 보내지 않으며 화면으로 아는 "입력 대기"도 바뀌지 않는다.
  - 지시문 없이 시작한 작업과 재개한 작업은 빈 입력창이 보이면 "다음 지시 대기"가 된다. 재개는 아무것도 보내지 않는다.
  - 처음 지시도 터미널에 붙여 넣으므로, 각 줄의 앞 공백을 빼고 `!`나 `/`로 시작하는 줄이 하나라도 있으면 agy가 셸 명령이나 agy 명령으로 실행할 수 있다. 그래서 그런 지시문으로는 Antigravity 작업을 만들지 않는다(`agents.first_instruction_command`, 새 작업 창·템플릿·`[launch]` `agents` 모두 아무것도 만들기 전에 거절한다. `[launch]`에서는 오류가 `projects.launch_failed`로 오고 그 메시지에 `agents.first_instruction_command`가 들어 있다). 해당 줄 앞에 설명을 붙이거나, 작업을 만든 뒤 터미널에서 직접 입력한다. 다른 도구는 처음 지시문을 인자로 받으므로 그대로 받고, 작업 화면에서 이어서 보내는 지시는 어느 도구든 전과 같이 쓴 그대로 넘긴다.
  - 화면이 2초 넘게 그대로여야 하므로, 매초 다시 그리는 상태 줄(시계 등)을 쓰면 처음 지시를 보내지 않고 신뢰 화면도 "입력 대기"로 바뀌지 않는다. 그때는 작업 화면에서 직접 보낸다.
- 세션 id는 agy의 대화 id(`conversationId`)이고 `SessionStart`와 `PreInvocation`에서 기록한다(이어 연 대화는 `PreInvocation`만 보낸다). agy는 모르는 id로 `--conversation`을 받으면 오류 없이 새 대화를 연다. 그래서 재개한 뒤 첫 hook의 대화 id가 작업의 것과 다르면 그 대화로 바꾸지 않고 작업을 "실패"로 표시한다(이유 `session_mismatch`). 도구는 터미널에서 계속 돌지만 그 대화의 턴은 이 작업의 상태·토큰 합계에 반영되지 않는다. 이어 가려면 [같은 지시로 새 작업]으로 다시 시작한다.
- 그 밖의 경우, 곧 처음 시작한 뒤 대화 id가 기록된 뒤나 재개한 뒤 첫 hook이 작업의 대화로 확인된 뒤에 같은 시작에서 다른 대화 id의 `SessionStart` hook이 오면, 작업의 세션 id와 기록 파일을 그 대화로 바꾼다. 상태와 [재개]는 그 대화를 따른다. 사용자가 agy 안에서 새 대화를 여는 경우를 위한 것이다: 실제 agy 1.5.17에서(2026-11-26) `/new`는 hook을 하나도 보내지 않았고, 그 뒤 첫 지시에서 agy가 새 대화 id의 `SessionStart`를 보내 작업이 새 대화를 따랐다. 그런 `SessionStart`가 오기 전의 다른 대화 id의 `PreInvocation`·`Stop`은 작업을 바꾸지 않고 로그에 작업·시작 id만 남긴다. 그래서 agy 안에서 기존 대화를 이어 열면(이어 연 대화는 `PreInvocation`만 보낸다) 작업은 앞 대화를 계속 따른다. 하위 에이전트가 자기 대화 id로 hook을 보내는 것은 보지 못했다(`SessionStart`를 보낸다면 작업이 그 대화로 옮겨 간다). 위의 재개 뒤 "실패" 표시는 시험으로만 확인했고 실제 도구와 함께 돌려 보지는 않았다(모르는 id로 agy가 새 대화를 여는 것까지만 실제로 봤다).
- 재개할 때 대화 id를 모르면 `--conversation` 없이 agy를 다시 시작한다(새 대화, 아무것도 보내지 않는다).
- 토큰 합계는 hook이 알려 준 그 대화의 기록 파일(`~/.gemini/antigravity-cli/` 아래 `transcript_full.jsonl`)에서 모델 호출(`PLANNER_RESPONSE`)마다의 입력(캐시에서 읽지 않은 것)·캐시 읽기·출력 토큰을 더한 값이다. Claude Code와 같이 모든 호출을 더하므로, agy 상태 줄의 "total input"보다 크다. 캐시 쓰기는 기록에 없어 0이다. 합계는 작업이 지금 따르는 대화 하나의 것이다: agy 안에서 대화를 바꾸면 바꾼 대화의 합계가 되고 앞 대화의 토큰은 더하지 않는다. 기록 파일은 128 MiB까지, 한 줄은 4 MiB까지만 읽고(넘는 줄은 건너뛰고 합계에 "일부만 읽음"을 표시한다), 그 폴더 밖의 경로나 심볼릭 링크는 읽지 않는다.
- 대기 화면 패턴은 폴더 신뢰 화면, 도구 승인 화면(셸 명령 승인만 실제로 확인했다), 화살표로 고르는 모든 목록(`↑/↓ Navigate`), 입력창의 셸 모드(`!`)와 `/` 초안, 실행 중인 턴 뒤에 대기 중인 지시(`alt+m to send immediately`)다. 이런 화면에서는 보내지 않는다(신뢰·승인 화면에서는 붙여 넣은 글이 버려지고 Enter가 "Yes"를 고른다). 대기 중인 지시가 있을 때 하나 더 보내면 어떻게 되는지는 확인하지 않아 막는다.
- 실제 데몬과 agy 1.5.17로 잰 시간(2026-11-26): 신뢰 화면은 뜬 지 약 7–11초 뒤에 "입력 대기"로 바뀌고, 처음 지시는 빈 입력창이 보인 지 약 5–10초 뒤에 들어간다(둘 다 화면 감시 주기에서 오는 시간이다). 이 확인은 그 뒤의 수정들을 넣기 전의 코드로 했다: 다시 시작 규칙, 입력창 위에 이미 받은 지시가 보이면 보내지 않는 것, 시작할 때의 정리가 끝나기 전에는 터미널을 읽지 않는 것, 위 Enter 규칙, 어떤 hook이든 처음 지시를 취소하는 것, `SessionStart`에서만 대화를 바꾸는 것, 다른 것이 든 hook 폴더를 남기는 것 등이다. 같은 날 그 수정들을 넣은 코드로 실제 데몬과 agy를 다시 돌려 위의 써 둔 글·`/new` 동작을 봤고, 45줄 지시가 자리표시로만 보여 Enter를 누르지 않는 결함을 찾았다. 그 뒤에 넣은 자리표시 규칙은 고친 코드로 실제 agy에서 다시 확인했다(위의 큰 붙여 넣기). Enter를 누르지 않았을 때 알림을 고르는 것과 그 뒤에 고친 붙여 넣는 글(첫 줄 들여쓰기를 남기는 것, 끝의 `\` 뒤 빈칸)과 번호의 앞자리 0 거절은 시험으로만 확인했고, 지금의 코드 전체를 실제 agy와 함께 돌려 보지는 않았다. 시작할 때의 정리가 실패하는 경로와 첫 지시 전에 터미널 크기를 바꾼 때의 화면도 실제로 확인하지 않았다(크기를 바꿔 옛 입력창 조각이 남으면 안내 글 줄은 이미 받은 지시로 치지 않게 했는데, 그 화면은 시험에서 만든 것이다). 그 밖에 확인하지 않은 것은 [README](../README.md)의 Antigravity 확인 항목에 있다.
- 패턴은 비어 있지 않은 마지막 6줄에서 찾는데, agy는 사용자가 정한 상태 줄을 맨 아래에 그린다. 상태 줄이 2줄이면 모든 패턴이 맞고, 3줄이면 대기 중인 지시만 놓친다. 그보다 길면 화면을 놓칠 수 있으므로 필요한 패턴을 `waitingPatterns`에 더한다. 여러 줄 초안이 길어 입력창 윗선이 마지막 6줄 밖으로 나가면 셸 모드와 `/` 초안도 알아보지 못한다. 빈 입력창은 상태 줄이 3줄까지일 때 알아본다. 그보다 길면 처음 지시가 기다리는 채로 남으므로 작업 화면에서 직접 보낸다(그러면 처음 지시는 "보내지 않음"이 된다).

아래 예시는 여러 경우를 한데 모은 것이다. 필요한 프로필만 옮겨 적는다.

```toml
# config.toml
[[agents.profiles]]
id = "my-agent"
label = "내 에이전트"
command = "my-agent --verbose"
hooks = "none"
waitingPatterns = ['(?m)^Continue\? \[y/N\]\s*$']

[[agents.profiles]]
id = "claude-work"
label = "Claude (작업용)"
command = "claude"
hooks = "claude"

[[agents.profiles]]
id = "codex-local"
label = "Codex (직접 설치)"
command = "/opt/codex/bin/codex"
hooks = "codex"

[[agents.profiles]]
id = "opencode-alt"
label = "opencode"
command = "opencode"
hooks = "opencode"

[[agents.profiles]]
id = "pi-alt"
label = "pi"
command = "pi"
hooks = "pi"
# pi 폴더 신뢰 화면 패턴은 hooks = "pi"를 따라 붙으므로 옮겨 적지 않는다

[[agents.profiles]]
id = "agy-local"
label = "Antigravity (직접 설치)"
command = "/opt/antigravity/bin/agy"
hooks = "antigravity"

# 지시문을 `my-cli --prompt="<지시문>"`으로 넘긴다
[[agents.profiles]]
id = "my-cli"
label = "내 CLI"
command = "my-cli"
hooks = "none"
promptArg = "--prompt="

# 터미널 작업은 `goose`로, 대화는 `goose acp`로 시작한다
[[agents.profiles]]
id = "goose"
label = "Goose"
command = "goose"
hooks = "none"
acp = ["goose", "acp"]
```

### MCP

`devbox mcp`와 위임 전용 서버는 `initialize`로 시작하는 2025-06-18·2025-11-25 연결과, 각 요청의 `params._meta`에서 버전과 클라이언트 기능을 확인하는 2026-07-28 연결을 받는다. 후자는 `server/discover`로 지원 버전을 먼저 확인할 수 있다. 버전과 기능 선언으로 쓰기 도구나 앱 전용 동작을 허용할 수 없다. [두 방식으로 연결하기](guide-work.md#mcp-연결과-응답-확인)

`devbox mcp`의 읽기 도구(`devbox_projects`·`devbox_agents`·`devbox_runs`·`devbox_logs`·`devbox_problems`·`devbox_notes_search`·`devbox_note_read`)는 늘 켜져 있다. 쓰기 도구(`devbox_agent_send`·`devbox_run_task`·`devbox_note_add`)는 `[mcp] write = true`일 때만 목록에 나오고 실행된다. 이 값 말고 쓰기 도구를 켜는 방법은 없다.

`devbox_agent_send`는 각 줄의 앞 공백을 빼고 `!`나 `/`로 시작하는 줄이 하나라도 있으면 도구가 셸 명령이나 도구 명령으로 실행할 수 있어 보내지 않는다. 해당 줄 앞에 설명을 붙여 다시 보낸다. 앱에서 이어서 보내는 지시에는 이 제한이 없다. opencode 작업에서는 앱과 MCP 모두 `exit`·`quit`·`:q` 중 하나만 적힌 줄이 있으면 보내지 않는다.

```toml
# config.toml
[mcp]
write = true
```

`config.local.toml`에 `write = false`를 두면 이 PC에서만 끈다.

### 활동 기록

`[activity]`는 활동 기록에 남길 앱 이름·창 제목의 개인정보 규칙이다. 설정 → 활동에서 고쳐도 같은 곳에 저장된다.

| 키 | 기본값 | 뜻 |
|---|---|---|
| `excluded_processes` | 없음 | 제외할 앱 이름. 대소문자를 가리지 않고 이름이 같으면 그 앱 사용을 기록하지 않는다 |
| `excluded_title_patterns` | 없음 | 제목 제외 정규식. 맞으면 제목만 비운다 |
| `redact_title_patterns` | 없음 | 제목 가림 정규식. 맞은 부분을 `[redacted]`로 바꾼다 |
| `mask_all_titles` | `false` | 모든 창 제목 숨기기 |
| `idle_threshold_ms` | `300000` | 마지막 입력 뒤 이 시간(ms)이 지나면 자리를 비운 것으로 보고 기록을 끊는다. 60000–86400000 밖이면 기본값을 쓴다 |

- 목록마다 64개, 규칙 하나에 512자까지다.
- 규칙 하나라도 맞지 않거나(빈 규칙, 너무 긴 규칙, 컴파일되지 않는 정규식) `[activity]`를 읽지 못하면 고칠 때까지 활동을 기록하지 않는다. 제외할 앱도 그 규칙에 들어 있어 가려낼 수 없기 때문이다. 어느 경우든 경고 배너에 그 파일이 나온다. 파일을 고친 뒤 [다시 설정]을 누르면 다시 기록한다. 규칙만 맞지 않을 때는 설정 → 활동에서 고쳐 저장해도 바로 다시 기록한다. 그 규칙이 `config.local.toml`에 있으면 다음 시작 때 다시 그 규칙을 쓰므로 그 파일을 고친다. `[activity]`를 읽지 못하는 동안에는 설정 → 활동에서 저장할 수 없다. 그때 화면의 규칙은 파일에 적은 것이 아니어서, 저장하면 그 내용을 덮어쓰기 때문이다.

```toml
# config.toml
[activity]
excluded_processes = ["KeePassXC.exe"]
excluded_title_patterns = ['(?i)private']
redact_title_patterns = ['[\w.+-]+@[\w-]+\.[\w.]+']
mask_all_titles = false
idle_threshold_ms = 300000
```

## config.local.toml

`config.toml`과 같은 영역을 쓸 수 있고, 같은 키는 이 파일 값이 이긴다. `[windows]`는 이 파일에만 둔다.

| 영역 | 키 | 뜻 |
|---|---|---|
| `[windows]` | `root` | Windows 작업(`target = "windows"`)이 쓸 프로젝트 사본을 만들 Windows 폴더. `C:\…`처럼 드라이브 문자와 `:\`로 시작하고 `\`로 나눈다(`/`는 쓸 수 없다). Windows 작업을 시작할 때 확인한다. 사본은 `<root>\.devbox-v1\` 아래에 만든다 |

`root`가 없으면 Windows 작업을 시작하지 않는다. TOML에서 역슬래시를 그대로 쓰려면 작은따옴표 문자열을 쓴다.

```toml
# config.local.toml
[pc]
name = "laptop"

[windows]
root = 'C:\devbox'

[mcp]
write = false
```

## .devbox/devbox.toml

프로젝트 저장소의 `.devbox/devbox.toml`(256 KiB 이하)이다. 이 파일의 명령은 앱의 "프로젝트 명령 실행 승인" 창에서 내용을 확인하고 [명령 실행 승인]을 누른 뒤에만 실행한다. 승인은 그때의 파일 내용 그대로에 대한 것이라 내용이 바뀌면 다시 승인한다.

| 영역 | 키 | 뜻 |
|---|---|---|
| `[agent]` | `copy` | 작업 폴더를 만든 직후 저장소에서 복사할, Git이 추적하지 않는 파일(무시된 파일 포함, 예: `.env.local`). 표 아래 참고 |
| `[agent]` | `setup` | 작업 폴더 준비 명령. 에이전트 도구를 시작하기 전에 작업 폴더에서 차례로 실행하고, 하나라도 실패하면 도구를 시작하지 않는다 |
| `[agent]` | `test` | 테스트 명령 |
| `[agent]` | `teardown` | 작업 폴더 정리 명령 |
| `[launch]` | `services`·`terminals`·`agents` | 프로젝트 카드의 [시작 구성 실행]이 시작할 서비스 id, 열 터미널(`name`, 선택 `command`), 시작할 에이전트 작업(`tool`은 프로필 id, `worktree`는 작업 폴더를 만들지 여부로 기본 `false`, 선택 `prompt`) |
| `[[task]]` | 아래 표 | 작업 |
| `[[service]]` | 아래 표 | 서비스 |
| `[[schedule]]` | 아래 표 | 예약 |

`copy`의 경로는 저장소 안 상대 경로다. 폴더면 안의 파일을 모두 복사하고, 저장소에 없는 경로는 건너뛴다. 복사할 파일이 작업 폴더에 이미 있거나(Git이 추적하는 파일은 작업 폴더를 만들 때 이미 생긴다) 심볼릭 링크·특수 파일이면 작업 준비가 실패해 도구를 시작하지 않는다. 작업 폴더 없이 시작한 작업에는 복사하지 않는다.

`[launch]`의 `agents`에서 Antigravity 작업(`hooks = "antigravity"`인 도구, 기본 `antigravity`)은 `worktree = true`가 없으면 hook과 첫 지시 없이 `agy`만 연다([에이전트 도구 프로필](#antigravity)). Codex 작업(`hooks = "codex"`인 도구, 기본 `codex`)에는 `worktree = true`를 권장한다. 작업 폴더 없이 시작하면 현재 실행의 완료 보고와 대화 기록이 일치할 때에만 처음 대화를 연결한다. 연결되기 전에 도구를 닫거나 보고가 오지 않으면 [재개]를 할 수 없다. 작업 폴더가 있으면 보고를 받지 못해도 그 폴더에서 실행 이후 시작한 턴이 있는 대화가 하나뿐일 때 찾을 수 있다. Codex 안에서 `/resume`·`/new`로 대화를 바꾸면 같은 경로에서 새 턴을 마치고 현재 실행의 보고와 기록을 확인한 뒤 새 대화를 따른다. 그전까지는 원래 대화를 유지한다([README 알려진 제한](../README.md#알려진-제한)).

`[[task]]`와 `[[service]]`의 키:

| 키 | 기본값 | 뜻 |
|---|---|---|
| `id` | 필수 | 1–128바이트, NUL 없음. 작업·서비스·예약 사이에서 겹치면 안 된다 |
| `command` | 필수 | 실행할 명령 |
| `cwd` | `"."` | 실행 폴더. 저장소(또는 `worktree`의 작업 폴더) 기준 상대 경로 |
| `env` | 없음 | 환경 변수 표. 키는 영문자·숫자·`_`이고 숫자로 시작하지 않는다. `HOME`·`XDG_CONFIG_HOME`·`XDG_DATA_HOME`·`XDG_STATE_HOME`·`XDG_RUNTIME_DIR`·`DEVBOX_INSTANCE`·`DEVBOX_RUN_ATTEMPT`·`DEVBOX_RUN_FOLDER`·`INVOCATION_ID`·`NOTIFY_SOCKET`·`LISTEN_FDS`·`LISTEN_PID`는 쓸 수 없다. 값에는 제어 문자를 쓸 수 없고, `{{secret:이름}}`으로 비밀 값을 넣을 수 있다 |
| `target` | `"linux"` | `"linux"` 또는 `"windows"` |
| `dependsOn` | 없음 | 먼저 실행할 작업·서비스 id. `depends_on`으로 써도 된다 |
| `worktree` | 없음 | 실행할 작업 폴더. 없거나 `"main"`이면 저장소에서 실행한다. 그 밖에는 같은 프로젝트에서 작업 폴더가 있고 준비가 끝난, 닫히지 않은 에이전트 작업의 id다. 이때 `env`의 `DEVBOX_PORT`와 `portsHint`가 없으면 그 작업의 포트를 `DEVBOX_PORT`로 넘긴다 |
| `secrets` | 없음 | 같은 이름의 환경 변수로 넘길 비밀 이름. 개인 작업과 프로젝트 작업 모두 `DEVBOX_RUN_FOLDER`는 실행 폴더 확인용이라 환경 변수나 비밀 이름으로 쓸 수 없다. 개인 작업은 `env`와 `secrets`에 같은 이름을 둘 수 없다 |

위 `env`·`worktree` 규칙은 대부분(빈 키, 키의 `=`, NUL 말고) 파일을 읽을 때가 아니라 실행을 시작할 때 확인한다. 맞지 않으면 그 실행을 시작하지 않는다.

`[[service]]`만 받는 키:

| 키 | 기본값 | 뜻 |
|---|---|---|
| `restart` | `"no"` | 끝났을 때 다시 시작할지: `"no"`·`"onFailure"`·`"always"`. `"on-failure"`·`"on_failure"`도 받는다 |
| `restartSec` | `1` | 다시 시작하기 전에 기다리는 초. 되풀이되면 30초까지 늘어난다 |
| `startLimit` | `{ burst = 5, intervalSec = 60 }` | `intervalSec`초 안에 `burst`번 넘게 시작하면 더 시작하지 않는다 |
| `portsHint` | 없음 | 서비스가 열 포트. 준비 확인에 쓰고 첫 포트를 `DEVBOX_PORT`로 넘긴다. Windows 서비스에는 1–65535 사이의 포트를 중복을 빼고 최대 64개까지 지정할 수 있다 |
| `readyTimeoutSec` | `60` | 준비를 기다리는 최대 초. 넘으면 준비되지 않은 것으로 끝난다 |

`[[schedule]]`의 키:

| 키 | 기본값 | 뜻 |
|---|---|---|
| `id` | 필수 | 예약 id. 빠지면 파일을 읽지 못한다 |
| `task` | 필수 | 실행할 작업 id |
| `cron` | 필수 | 5칸 또는 초를 더한 6칸 cron. `@daily` 같은 별칭과 `+`는 받지 않는다 |
| `tz` | WSL 시간대 | `"Asia/Seoul"` 같은 IANA 시간대 |
| `missed` | `"skip"` | 놓친 시각 처리: `"skip"` 또는 `"runOnce"`(`"run_once"`·`"run-once"`도 받는다) |

snake_case 별칭(`restart_sec`·`start_limit`·`interval_sec`·`ports_hint`·`ready_timeout_sec`)도 받는다.

```toml
# .devbox/devbox.toml
[agent]
copy = [".env.local"]
setup = ["pnpm install --frozen-lockfile"]
test = "pnpm test"
teardown = []

[launch]
services = ["web"]
terminals = [{ name = "shell" }, { name = "logs", command = "tail -f log/dev.log" }]
agents = [{ tool = "claude", worktree = true, prompt = "README를 읽고 할 일을 정리해 줘" }]

[[task]]
id = "build"
command = "pnpm build"

[[task]]
id = "report"
command = "pnpm report"
dependsOn = ["build"]
env = { REPORT_DIR = "out" }

[[service]]
id = "web"
command = "pnpm dev"
restart = "onFailure"
portsHint = [5173]

[[schedule]]
id = "nightly-report"
task = "report"
cron = "0 3 * * *"
tz = "Asia/Seoul"
missed = "runOnce"
```

### 지시문 템플릿 (`.devbox/prompts/*.md`)

프로젝트 저장소의 `.devbox/prompts/` 폴더에 `.md` 파일(UTF-8 일반 파일, 심볼릭 링크 제외)을 두면 새 에이전트 작업 창의 템플릿 버튼으로 나타난다. 파일 이름에서 `.md`를 뺀 이름이 버튼 이름이 된다.

본문에서는 아래 변수를 쓸 수 있고, 버튼을 누를 때 현재 입력값으로 바뀐다.

| 변수 | 바뀌는 값 |
|---|---|
| `{{title}}` | 입력한 작업 제목 |
| `{{branch}}` | 입력한 기준 브랜치 또는 작업 브랜치 이름 |
| `{{project}}` | 선택한 프로젝트 이름 |

```markdown
<!-- .devbox/prompts/bugfix.md -->
프로젝트 {{project}}의 브랜치 {{branch}}에서 "{{title}}" 문제를 재현하고 수정해 주세요.
```

## Windows settings.json

Windows 앱이 쓰는 파일이다. 앱은 같은 폴더의 임시 파일에 쓴 뒤 바꿔 넣는다. 형식이 맞지 않으면 앱은 이 파일을 덮어쓰지 않고 설정 저장을 거절한다. 앱을 시작할 때 이 파일을 읽지 못하면 연결 화면에서 멈추고 "앱 설정 파일을 읽지 못했습니다"와 파일 경로를 보인다. 앱은 이 파일을 옮기거나 지우지 않는다. 파일을 지우거나 이름을 바꾼 뒤 [다시 시도]하면 기본 설정으로 시작한다.

| 키 | 기본값 | 뜻 |
|---|---|---|
| `distro` | 없음 | devbox가 쓸 WSL 배포판 |
| `autostart_asked` | `false` | Windows 시작 시 실행 여부를 물었는지 |
| `autostart` | `true` | Windows 시작 시 실행 |
| `tray_notice_shown` | `false` | 트레이 안내를 보였는지 |
| `global_shortcuts.palette` | 없음(`Ctrl+Alt+Space`) | 명령 팔레트 전역 단축키 |
| `global_shortcuts.capture` | 없음(`Ctrl+Alt+N`) | 빠른 캡처 전역 단축키 |
| `global_shortcuts.bottom_terminal` | 없음 | 하단 터미널 전역 단축키. 없으면 쓰지 않는다 |
| `activity.consent` | `false` | 활동 기록 동의 |
| `activity.paused` | `false` | 활동 기록 일시중지 |

괄호 안 값은 키가 없을 때 쓰는 단축키다. 전역 단축키에는 Ctrl·Alt·Shift 가운데 하나가 있어야 한다. 화면에서는 설정 → 단축키에서 바꾼다.

```json
{
  "distro": "Ubuntu",
  "autostart_asked": true,
  "autostart": true,
  "tray_notice_shown": true,
  "global_shortcuts": {
    "capture": "Ctrl+Alt+N",
    "palette": "Ctrl+Alt+Space",
    "bottom_terminal": null
  },
  "activity": { "consent": false, "paused": false }
}
```
