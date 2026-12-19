# Devbox 화면

WSL에서 Node 24·pnpm 9·Rust 1.98.1을 사용한다.

```bash
source ~/.cargo/env
pnpm install --frozen-lockfile
pnpm dev
```

저장소 루트에서 `pnpm dev`를 실행한다. Rust 빌드만 공유 자원 제한·잠금 아래 실행하며,
그 뒤 dev 데몬에 Hello로 연결하거나 소유 포그라운드 데몬을 시작한다.
화면은 `http://localhost:1450`, gateway는 1451이다. 기존 서비스는 변경하지 않는다.
종료 시 이번 실행이 시작한 자식 프로세스만 정리한다.

`pnpm gen`은 RPC 타입을 생성한다.

`pnpm --filter app e2e`는 같은 supervisor 아래 Chromium 시나리오를 실행한다.
먼저 `pnpm --filter app exec playwright install chromium`으로 브라우저를 준비한다.
최대 두 워커가 파일별로 병렬 실행한다. 워커마다 `127.0.0.1`의 화면·gateway 포트(1460·1461 또는 1462·1463)와 Vite 의존성 캐시를 따로 쓴다.
`--workers=1` 또는 `DEVBOX_VERIFY_WORKERS=1`이면 1460·1461만 쓴다. 테스트마다 임시 HOME/XDG, 고유 인스턴스, 데몬, gateway와 Vite 서버를 새로 만들고 정리한다.
점유 포트의 프로세스를 종료하거나 재사용하지 않는다. 실패 로그·trace와 성공한 프로젝트 여정의 MainFrame·전환기·제거 확인 화면은 `test-results/`에 남는다.
CI의 `e2e-diagnostics` 산출물에서도 확인한다.

전체 검사는 PR의 모든 과제를 마친 뒤 `pnpm check`로 한 번 실행한다.
Python·화면 용어·Biome 검사를 마치면 같은 자원 제한과 잠금 안에서 Rust 검사와 화면 검사(타입 → 테스트 → 빌드)를 병행한다.
메모리 cgroup을 쓸 수 없거나 `UPDATE_REVIEW_CONTRACT=1`로 Rust와 공유하는 시험 파일을 갱신할 때는 순차로 실행한다.
내부 E2E는 양쪽이 끝난 뒤 잠금을 다시 얻지 않고 한 번 실행한다.
명령마다 시작·종료 시각을 검사 시작 후 경과 초로 표시하고, 실패한 명령을 마지막에 모아 출력한다.
다른 worktree의 검증이 진행 중이면 최대 60분 기다리고, 대기 시간이 초과되면 exit 75로 종료한다.
자원 사용 근거는 Git common-dir의 `devbox-verification/latest.json`에 남는다.

저장소 루트에서 `pnpm perf`로 합성 입력의 성능과 검색 정답률을 재측정한다.
`--suite ui`, `--suite search`, `--suite terminal`로 나눠 실행할 수 있고,
`--output <새 파일 경로>`를 붙이면 원본 표본과 요약을 JSON으로 보관한다.
편집기·로그는 Node에서 15회 준비 후 100회, 파일 검색은 검색 crate를 최적화해 3회 준비 후 30회 측정한다.
화면 그리기와 파일 목록 읽기는 제외한다. 파일명은 고정 경로와 정답 집합, 노트는 임시 색인에 넣은 한글 문서로 검증한다.
터미널은 격리한 Linux 데몬·PTY·tmux에서 10회 준비 후 50회씩 세 번 측정하고 각 백분위의 중앙값을 낸다.
Windows 전체 경로는 아래 수용 계측 안내를 따른다.

판정 기준과 개선 직후의 비교값은 `scripts/performance.py`에 있다. 로컬에서 목표를 넘으면 종료 코드가 0이 아니다.
CI는 UI·검색을 측정해 원본을 7일간 보관한다. 정답률 미달, 측정 누락, 중앙값 한도 초과는 실패로 처리한다.
공유 실행기에서 p95만 목표를 넘거나 비교값의 두 배를 넘으면 경고를 남긴다. 자동 재시도는 없다.

실제 앱 실행·설치 파일 빌드는 Windows에서 한다. 로컬 Windows 도구가 없으면 push한 브랜치의 Windows CI 설치 파일을
WSL에서 다음 명령으로 받아 Windows에서 직접 확인한다. 원격에 push된 브랜치를 지정하며,
생략하면 현재 브랜치를 쓴다. 채널 기본값은 prod이고 수용용 설치본은 `--channel accept`로 받는다.

```bash
bash scripts/dogfood.sh <push한 브랜치> [--channel accept]
```

GitHub CLI 인증이 필요하다. 그 브랜치의 정확한 원격 SHA에 대한 `windows.yml` 실행(수동 실행, prod는 push 실행도)을 먼저 찾고,
없으면 기본 브랜치에 워크플로가 있는지 확인한 뒤 수동 실행한다. PR은 Windows 컴파일·시험을 하고, accept 설치본은 수동 실행에서 만든다. 실패한 실행은 다운로드하지 않는다.
실제 Windows Downloads 위치에 SHA·run ID·고유 접미사가 있는 새 폴더를 만들며 기존 자료는 보존한다.
설치 파일의 SHA256과 `receipt.json`의 원본 SHA·run ID·저장소·워크플로·채널을 검사하고 경로를 출력한다. 설치는 자동 실행하지 않는다.
Windows 쪽 Rust·MSVC·pnpm 없이 이 NSIS 설치 파일을 사용할 수 있다. public RC나 Release는 만들지 않는다.
최종 변경의 필수 CI 성공 근거를 확인한 뒤 PR을 squash 머지한다. 실사용은 사용자가 원할 때 하며 개발·머지의 대기 조건이 아니다.

앱 시작과 팔레트 표시 시간, 개발 중 변경 반영 시간, 터미널 응답 시간의 측정 절차는 [수용 계측 안내](acceptance/README.md)를 따른다.

Windows 개발 도구가 이미 준비된 환경에서는 WSL 저장소의 스크립트를 PowerShell에서 호출한다.
Node 24·pnpm 9·Rust 1.98.1·MSVC 및 Windows SDK가 필요하며 스크립트가 전역 도구를 설치하지 않는다.
WSL에는 musl target과 linker가 준비돼 있어야 한다. 다음 경로는 실제 WSL 배포판·저장소 위치에 맞춘다.

```powershell
& "\\wsl.localhost\<배포판>\<저장소 경로>\scripts\win-dev.ps1" -Distro <배포판> -WinRoot C:\dev\devbox-build
& "\\wsl.localhost\<배포판>\<저장소 경로>\scripts\win-build.ps1" -Distro <배포판> -WinRoot C:\dev\devbox-build
```

`win-dev.ps1`은 dev 채널로 `tauri dev`를, `win-build.ps1`은 prod 채널 릴리스 빌드를 실행한다. `win-dev.ps1`·`win-build.ps1`은 accept 채널을 만들지 않으며 accept 설치본은 CI에서 받는다.

`-WinRoot`을 생략하면 LocalAppData 아래에 고유한 빌드 폴더를 만든다. 지정한 폴더가 이미 있다면
동일한 원본·목적지에 결합된 `.devbox-win-owner.json`이 있어야 한다. 소유 표시가 없는 기존 폴더,
드라이브·프로필 루트·UNC 목적지·경로 중첩·junction은 거부한다. `.git`·`node_modules`·`target`·`dist`는
동기화에서 제외하고 Windows 의존성은 frozen lockfile로 설치한다.
WSL 빌드는 공유 supervisor 제한·잠금을 따르고 Cargo metadata에서 실제 musl 바이너리 위치를 읽는다.
Windows Cargo 산출물은 채널마다 소유 트리의 `app/src-tauri/target/<채널>`에 둔다.
빌드는 실제 리소스가 실행 파일 옆에 있는지 확인하고 `Devbox.exe --self-check --channel <채널>` 종료 코드를 기다린 뒤
`app/src-tauri/target/<채널>/release/bundle/nsis`에 `receipt.json`을 쓰고 설치 파일 경로를 출력한다.

전체 WSL 검사는 workspace와 별도로 앱 자체 Cargo.lock의 fmt·순수 core 테스트도 포함한다.
Windows 네이티브 fmt·clippy·테스트·NSIS 빌드·self-check는 `Rust (Windows)` CI가 실행한다.
WSL 검사 성공은 Windows 네이티브 실행 성공을 뜻하지 않는다.

`windows.yml`의 release job은 `v*` 태그 push에서 실행되고, `scripts/release.py`는 `vX.Y.Z`(정식)와 `vX.Y.Z-rc.N`(릴리스 후보, N은 1 이상) 형식의 주석 태그만 공개한다(형식이 다른 `v*` 태그나 주석 없는 태그는 공개 전에 실패한다). `-rc.N` 태그는 GitHub prerelease로 공개한다. release.py는 태그와
네 manifest 버전·원본 SHA·원격 주석 태그를 대조하고, 검증된 prod 설치 파일 하나를 `devbox-<버전>-setup.exe`로 올린 뒤 draft를 공개한다.
태그·공개는 사용자의 별도 명시 승인 뒤에만 만든다.
