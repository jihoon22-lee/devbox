# AGENTS.md

Devbox는 Windows 11 + WSL의 개인 개발 허브다. Rust 데몬이 상태·작업을 소유하고 단일 Windows Tauri 앱이 화면·트레이·단축키·알림을 맡는다.

- 공통 규약의 원장은 [CONVENTIONS.md](CONVENTIONS.md)다. 변경 전 §1·3·5·8·9·11과 대상 디렉터리 지침을 읽는다.
- 규칙 [CONVENTIONS.md](CONVENTIONS.md) · 현재 [PROGRESS](docs/PROGRESS.md)(진행 유일 원장) · [이전 기록](docs/history.md). 착수 범위는 사용자 지시와 PROGRESS §1을 확인한다. 설계는 [01-design](docs/01-design.md).
- 사용자 지시와 승인된 미완료 계획만 구현한다. 실행 하네스가 제공하는 하위 에이전트를 사용한다(과제마다 구현 → 별도 검토). 하위 에이전트가 없는 하네스는 같은 순서(구현 → 새 맥락에서 검토 → 커밋)를 직접 지킨다. 특정 모델만 쓰라는 규칙은 없다(사용자 결정 2026-10-13, 2026-10-14 재확인).
- pnpm 9, Rust 사용 전 `source ~/.cargo/env`; 실제 Windows 앱 실행·배포 빌드는 Windows에서만 한다.
- 과제마다 좁은 실패 테스트부터 시작한다. 로컬에서는 `pnpm verify:local`로 변경·직접 영향 범위를 확인하고 완료 커밋·push 전 `pnpm exec biome ci .`를 실행한다. 전체 Clippy·워크스페이스 테스트·빌드·E2E는 PR의 GitHub Actions가 맡는다. 로컬에서 `pnpm check`를 자동 실행하지 않는다.
- 과제별 영어 Conventional Commit, 전체 브랜치 검토와 로컬 검증 뒤 push, 해당 SHA의 실제 WSL·Windows 수용 뒤 PR 한 번(§5 예외 적용). main은 squash만, `Frontend (pnpm)`·`Rust (Cargo workspace)`·`Rust (Windows)`·`ci-ok` 필수 CI 성공과 보호 규칙을 유지한다.
- 작업 브랜치는 백업으로 push해도 PR은 그 작업의 마무리 과제에서 한 번만 연다(하네스의 push 뒤 PR 생성 기본값보다 우선). 1.0.0 뒤의 작업은 CONVENTIONS §8의 브랜치 모델(작업 하나 = 브랜치 하나 = PR 하나)을 따른다. PR 리뷰는 CONVENTIONS §8(사용자 결정 2026-10-27)을 따른다: PR을 연 뒤 10분 안에 자동 리뷰 요약 댓글(한도 안내 제외)이 오면 켜짐이라 최대 3회 반영하고(4회째부터는 실제 데이터 손실·비밀 유출·승인하지 않은 실행만 고치고 나머지는 GitHub 이슈로 적는다. PROGRESS §4에는 [차단] 항목과 이슈 링크만 둔다), 아니면 꺼짐이라 하네스의 독립 코드·보안 검토를 PR마다 한 번만 한다.
- 로컬은 직렬로 Cargo jobs·workers·test threads 각 1, CPU 2개·nice +10, 지원 cgroup 6GiB/8GiB·swap 1GiB를 적용한다. 무거운 검사는 §5의 메모리·PSI 확인과 Git common-dir 비차단 잠금(exit 75), Windows 수용은 `windows-acceptance` 잠금을 지킨다.
- 기존 서비스·Docker·방화벽·공유 네트워크를 테스트로 변경하지 않는다. 소유 자원만 정리하고 공유 cache·사용자 자료·활성/dirty/호스트 소유 worktree는 보존한다.
- 실패·미실행 Windows 실기·수동 유보는 PASS로 보고하지 않는다. PROGRESS와 PR·검증 artifact에 근거를 기록한다.
