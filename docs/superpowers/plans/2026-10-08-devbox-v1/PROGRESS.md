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

### v1.0.5 안정화 · 2026-12-19 착수

공개·운영 버전은 [v1.0.4](https://github.com/jihoon22-lee/devbox/releases/tag/v1.0.4)다. 배포와 검증 상세는 [#739 시점 원장](https://github.com/jihoon22-lee/devbox/blob/6973664a0eb6d7ea2d60a205fa1226c7e7085aa6/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md)에 있다.

사용자가 2026-12-19에 기준 코드 마지막 커밋 `6973664a`의 리뷰에 따른 안정화 작업을 승인했다. 작업별 브랜치와 PR 하나, 구현 후 독립 검토를 거친다. 새 기능 제안은 이후 후보이며 이번 작업에서 구현하지 않는다. 사용자가 같은 대화의 작업 목표에서 이 10단계와 완료 후 v1.0.5 정식 릴리스·운영 배포·작업 흔적 정리를 명시적으로 승인했다. 수용과 릴리스별 승인은 별개다. 최종 코드 검증과 버전 PR 병합 뒤 main의 해당 커밋 설치본을 확인한 다음 주석 태그를 발행한다.

|순서|작업과 완료 기준|상태|
|---|---|---|
|01|작업 폴더 정리 중 외부 편집 보존 12/12. 미확인 변경은 되돌리지 않는다.|[#740](https://github.com/jihoon22-lee/devbox/pull/740) `2dce635b` 완료|
|02|편집권을 다시 가져올 때 보관 초안 손실 0건. 저장·자동 기록 각 100건.|[#741](https://github.com/jihoon22-lee/devbox/pull/741) `611e6842` 완료|
|03|종료·업데이트·분리 창 전환 중 미승인 초안 손실 0건.|[#742](https://github.com/jihoon22-lee/devbox/pull/742) `a6ac3169` 완료|
|04|빠른 열기 첫 요청 100/100, 상위 다섯 적중 191/200 이상.|[#743](https://github.com/jihoon22-lee/devbox/pull/743) `951d75e0` 완료|
|05|Codex 고유 턴 완료와 미해결 예약 승인 안내 복구 100%, 중복·미승인 실행 0건.|[#744](https://github.com/jihoon22-lee/devbox/pull/744) `2a5960f8` 완료|
|06|터미널 크기 변경 실패 뒤 끊긴 연결로 보내는 입력 0/100.|기본 설치 통과·SC10 미달·PR 대기|
|07|실행 화면 재진입 시 최신 표시, 로그 회전 중복 0건, 1만 행 처리 p95 150ms 이하.|회전·화면·전송 승인, 재진입 보완 예정|
|08|혼합 문구 제목·본문 적중 각 12/12, 편집권 해제 뒤 분리 창 요청 p95 50ms 이하.|과제 검토 승인|
|09|명령 목록 갱신 시 상태 발행 2회 이하, 작업 500·1,000건 p95 각각 3·5ms 이하.|과제 검토 승인|
|10|검색·PTY·Git·유휴 자원 재검증, 필수 검사를 유지하며 전체 로컬 검사를 1차 900초·최종 600초 이내로 단축.|검증·자원 과제 승인, 통합 측정 예정|
|11|v1.0.5 버전·고지·태그, 최종 main Windows 설치와 업데이트 확인 뒤 정식 공개·운영 배포.|승인·10 완료 대기|
|12|공개·운영 상태, 설치 결과와 남은 목표를 기록하고 소유 자원 정리.|승인·11 완료 대기|

**현재 작업** · `fix/terminal-attachment-recovery`에서 06의 기본 설치 검증을 통과했다. 별도 터미널 지연 시험 실패를 기록하고 PR 검증을 진행한다. 전용 작업 폴더는 CONVENTIONS §8을 따른다. 다음은 `fix/live-logs-and-run-state`의 실시간 실행 상태와 로그 처리다.

**검증 기록** · PR 전 전체 브랜치 검토, 전체 검사와 Windows 수용, PR 필수 CI·검토 결과는 아래와 각 PR에 구분하여 남긴다.

01~03의 과제 검토, 변경 내용과 실측, 최초 실패와 보완, 미실행 범위, Windows 수용·정리 및 PR 결과는 [04 병합 시점 원장](https://github.com/jihoon22-lee/devbox/blob/951d75e0f34c4b941c8cd2b61b394361b626c1db/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md)에 보존했다. 개별 PR과 근거 경로는 위 표와 §6을 따른다.

- **01~02** 외부 편집 12/12 보존. 저장·자동 기록 뒤 보관 초안 손실 각 0/100. Vite 개발 서버 패치 7.3.8. 명시적 폐기, 정리 직전의 마지막 외부 쓰기, 이미 제거된 과거 기록의 한계는 위 링크에 있다.
- **03** 캡처 변경 후 재확인·분리 창 단축키 전달 등 Windows 전용 11항목 PASS. API 저장 응답 유실 후 미승인 종료 허용 200 → 0건, 재시도 중복 생성 80 → 0건, 동시 탭·확인 순서 화면 대조 140건 PASS. Windows에서 응답 유실을 직접 주입하는 시험과 운영 업데이트 설치는 NOT_RUN.

- **04** 검색 결과의 부가 필드를 문서 키에서 제거했고 서버의 퍼지 매치를 유지한다. 실제 Rust·화면 저장소 합성 연동에서 첫 편집권 요청 0/100 → 100/100, 대조 100/100. 최근 100건이 있는 정확 파일 선택도 과제 검토 지적 반영 뒤 10/100 → 100/100. 한글 조합·갱신 중 선택과 상위 다섯 경계를 보호한다.
  - 고정 파일 2,247개·검색어 200개, 최근 항목 없을 때 화면 첫 적중 61 → 140건·상위 다섯 87 → 192건·빈 결과 100 → 0건. 단어 중간까지 긴 구간을 건너뛴 파일명 매치에 최대 80점 감점. 같은 목록에서 겹치지 않는 합성 질의 2,000개의 첫 적중 809 → 868건(기존 정답 8건 이탈)·상위 다섯 1,387 → 1,479건(7건 이탈).
  - 앞 단계 설치 후보의 실제 파일 목록 2,310개·기존 질의 2,200개의 서버 상위 다섯 1,569 → 1,665건(신규 103, 이탈 7), 수정판 307,460개 강조 구간 복원 오류 0건. 한글·이모지 합성 파일 2,400개에서 네 확장자를 고르게 정답으로 둔 2,400건의 상위 다섯은 전후 모두 2,384건. 같은 이름의 확장자를 생략하면 짧은 이름이 먼저 온다.
  - 검증 준비 중 합성 Rust 프로젝트 두 곳에서 공유 빌드 결과를 재사용하면 실행·시험·Clippy가 각 2/4회 다른 폴더 소스를 썼다. 이후 검증은 직접 소유한 작업 폴더에서 차이 나는 Rust 입력의 커밋별 바이트를 먼저 대조하고 변경 시각만 갱신한다. 합성 대조는 세 경로 모두 4/4 일치. 공유 캐시·전역 설정은 유지한다.
  - 관련 화면 61건·보완 뒤 17건, 격리 Chromium 3건 PASS. React act 경고 2건·jsdom scrollTo 안내 27건. PR 전 검토에서 공백 포함 이름·경로·부분 문구 오선택을 재현해 전체 경로·파일명과 연속 문구를 우선했다. 첫 적중 0/320 → 320/320, 대조 120/120 유지. U+0085·U+FEFF까지 화면 28건·독립 79건과 12건 PASS.
  - 완성형 한글의 반복 소문자 변환을 줄였다. Rust 검색 38건, 3글자 부분 수열 367,927건, 유니코드 스칼라 1,112,064개 대조 PASS. 성능 전용 1건 별도 실행. 10만 경로 3×30회 p95 중앙값은 점수 합계 23.31ms(목표 50)·상위 50개 17.19ms(목표 25). 기준 6세트는 37.89·25.58ms, 부하 차이 포함.
  - 공백 질의 10만 경로 별도 대조. 공백 수정 전 → 수정 직후 → 한글 최적화, 세 판의 실행 순서를 바꾼 6×30회 p95 중앙값은 영문 유사 이름 20.02 → 21.85 → 20.64ms·한글 유사 이름 49.51 → 53.27 → 38.54ms·영문 유사 이름 2% 6.04 → 12.67 → 11.39ms. 첫 3세트 영문 유사 이름 20.19 → 30.16ms도 관측했다. 앞 단계 CI의 실제 Linux 문서 API에 현재 화면·순위 결과를 연결해 첫 편집권 요청과 대조 각 100/100 재확인.
  - 04 PR 전 브랜치 전체 코드·안전 검토(`980073fd`, 11파일) 승인. 공백 오선택 5건과 대소문자 처리 차이 6건을 보완했다. 최종 화면 독립 대조 25건, 마지막 과제 화면 32건, 대소문자 조합 5,952건 PASS. Rust와 Node의 유니코드 17.0 문자 1,112,064개 대조 일치. 한글·UTF-16 순위 독립 대조 44,688건 PASS. Windows WebView2 문자표 전수 대조 NOT_RUN.
  - 04 전체 `pnpm check` 1,592.9초 PASS(cgroup 적용, 600초 목표 초과). Python 387건 통과·1건 제외, Tauri 265건, Rust 2,663건 통과·44건 제외, Vitest 2,637건, E2E 40건 통과. Clippy·생성 일치·타입·빌드 포함. 전체 검사에서 jsdom 미구현 안내 46건, Vite의 혼합 가져오기·큰 묶음 경고. 첫 스크립트 2,724,014바이트.
  - 04 코드 `507b3dfb` [CI 설치본 50543391500](https://github.com/jihoon22-lee/devbox/actions/runs/50543391500), Windows `accept` 신규 설치 `507b3dfb-20833d60` 9/9 PASS, 첫 데이터 표시 2,235ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 1,419ms(별도 관측 1회). 일반 설치 시험은 빠른 열기 검색 순위 검증과 구분한다.
  - 04 최초 후보와 배포판의 Linux CI 데몬·실제 RPC·jsdom 화면 연동 3세트. 공백 문구 화면 첫 적중은 중간 구현 대비 0/320 → 320/320, 배포판 대비 300/320 → 320/320. 문서 열기 0/309 → 309/309. 입력 후 목록 준비 p95 중앙값 131.54 → 131.45ms, 선택 후 편집 준비 8.57ms(기존 성공 0건). 120ms 입력 지연 포함, Windows 그리기 제외.
  - 04 [#743](https://github.com/jihoon22-lee/devbox/pull/743)의 [첫 Linux CI](https://github.com/jihoon22-lee/devbox/actions/runs/50545737511)에서 컨테이너 로그 종료 시험 1건 FAIL. PID 기록 지연으로 같은 시간 초과를 재현했으나 CI의 대기 지점은 미확정이다. 모의 프로세스 번호를 한 번에 게시하고 종료 전 확인한다. 관련 7건과 반복 200/200 PASS. 실제 Docker 사용·시간 제한 변경 없음.
  - 04 자동 검토 NOT_RUN(꺼짐). 개설 후 독립 코드·보안 검토 1회에서 지적 4건. 지정 프로젝트의 파일 순위 계산 전 노트 경로를 제외해 파일 누락 6/12 → 0/12(전역 대조 12건 불변). 성공 시 편집기 표시 6/28 → 28/28, 복원 탭 검사 실패·사용자 패널 전환을 보호했다. Chromium 세 화면 폭에서 선택 행 표시 3/9 → 9/9, 나눠 받은 목록의 첫 Enter 0/12 → 12/12, 한 번에 받은 대조 12/12. 잘린 목록이 비어 있을 때 문구와 공백 표시도 보완했다. 보완한 화면 184건 PASS. 검색 미리보기 getClientRects 미지원 오류 출력은 이전 두 판과 보완판에서 각각 2건. CI와 네 지적의 보완 과제 검토 승인.
  - 04 코드 `ddadfb7b` [CI 설치본 50550305471](https://github.com/jihoon22-lee/devbox/actions/runs/50550305471), Windows `accept` 신규 설치 `ddadfb7b-825c3203` 9/9 PASS, 첫 데이터 표시 3,068ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 2,369ms(별도 관측 1회). 해당 코드의 Linux 데몬·화면 연동에서 문서 열기 0/309 → 309/309. 지정 검색의 정답 유지 8/24 → 24/24(노트 1,530개·최초 후보 2/24). 고정 200개 상위 다섯 신규 108·이탈 3. 세트 p95 중앙값(ms) 목록 139.87 → 135.42, 검색 RPC 3.48 → 4.04. Windows에서 검색 지연은 별도로 측정하지 않았다.
  - [#743](https://github.com/jihoon22-lee/devbox/pull/743) 개설 후 10분 동안 자동 검토 요약이 없어 자동 검토는 NOT_RUN(꺼짐)이다. 개설 후 독립 코드·보안 검토 1회에서 P2 지적 4건(다른 패널에서 파일 열기, 선택 행 스크롤, 분할 수신 중 첫 선택, 노트와 프로젝트의 범위 충돌)을 확인했다. 네 지적과 첫 Linux CI 실패를 보완했고 보완 과제의 별도 검토에서 승인받았다. 재검토는 해당 과제 범위에서 진행했다. 미해결 검토 지적·차단·이월 0건. 필수 CI·E2E PASS(최종 CI 538초), `951d75e0` 병합. 병합 후 [main CI](https://github.com/jihoon22-lee/devbox/actions/runs/50553196592) FAIL(격리 systemd 시험 중 모의 Windows 작업자 표준 출력 행 누락), [Windows](https://github.com/jihoon22-lee/devbox/actions/runs/50553196504) PASS. 실패 대응은 05에 기록한다.

- **05** Codex 송신과 판독의 순서·뒤늦은 보고·추가 지시를 구별했다. 합성 세션 기록과 실제 Rust 훅·메타데이터 판독에서 중간 조회 유무와 동일·상이한 완료문 네 조합의 완료 42/80 → 80/80, 재판독 중복 0/160. 실행별 직전 식별 정보 64건과 보류 안내 한 건을 보관한다. Rust 98건·CLI 15건 PASS, 실제 계정 호출 NOT_RUN.
  - 런타임 스키마 5에 최초 승인 누락 시각을 보존한다. v4의 같은 ID 즉시 재등록이나 놓친 시각 한 번 실행은 최초 시각에 모호함이 남는다. 오프라인 복구 0/100 → 100/100, 실시간 100/100 유지. 미승인 실행 0/600. 관련 Rust 72건·생성 확인 PASS.
  - 실제 Rust 응답·RPC·화면·알림 요청 연동에서 미연결·재동기화·재연결 각각 0/100 → 100/100, 실시간 100/100 유지. 재조회 중복·읽음 취소·오류 100건으로 밀린 뒤 재알림 0건. 사용자가 기록을 모두 지운 뒤 재시작하면 미해결 안내가 다시 뜰 수 있다. 관련 화면 131건, 검토 보완 뒤 60건·제한 타입 PASS. 기존 jsdom 경고. Windows 실제 배너는 별도다.
  - 보완 전 미해결 101·125·200건 재시작마다 1·25·100건 중복. 대기 회차 ID를 최근 표시 100건과 분리해 각 0건으로 줄였다. 빈 조회 뒤 복구·다른 창 저장 실패·같은 시각 새 알림 보호 등 시험 41건, 독립 모의 24건. 최종 4파일 제한 타입 PASS(첫 실행의 전역 타입 조회 경로 보완).
  - 대기 ID 2,048건 이내, 초과분은 최근 승인 ID 100칸을 공유한다. 합성 2,148건·무관 승인 0건에서 세 차례 재시작 중복 0, 2,149건 첫 재시작 1. 빈 조회 직후 종료하면 미해결 복원 전 최근 이력 밖의 회차가 재안내될 수 있다. 한 연결의 실행 키는 4,096개로 제한한다.
  - 03까지의 변경을 합친 뒤 `pnpm gen`으로 예약 알림 타입 4줄을 복원했다. 원래 05와 일치, 별도 검토 승인. 04 병합 후 생성물 해시 유지.
  - Dependabot #31과 [공식 보안 권고](https://github.com/advisories/GHSA-rfgr-cjwv-66j6)에 따라 Babel의 전이 의존성 semver 6.3.1 → 6.3.2(CONVENTIONS §11). 고정 설치·독립 검토, 고지 49건·화면 39건 PASS. 설치 경로 6개, 다른 패키지 481개와 고지 본문 불변. 앱의 제품 의존성만 조회하면 경로 0개다. 운영 설치본의 노출 확인 NOT_RUN.
  - 05 사전 전체 검토 지적 2건을 보완했다. 단축키 안내 없는 Codex 입력창에서 이전 턴의 지연된 완료가 다음 지시를 끝낸 6건 → 0건. 첫 수정의 인용 문구 오판도 보완했다. 모의 tmux 포함 Rust 40건·독립 대조 56건과 보완 과제 검토 PASS. 합성 세션 80/80·CLI 1건 재확인.
  - 05 PR 첫 제출 전 창별 저장 실패와 시간 역전 등 144건에서 과거 읽음 복구 오류 48 → 0·모의 배너 중복 24 → 0건. 추가 72건에서 각각 24·20 → 0건, 다음 회차 216/216. 알림 90건·독립 역방향 96건 PASS, 보완 과제 승인. 별도 경계는 54/56(저장 실패 28/28). 구형 무순번·동일 시각이 겹친 2건은 기존에도 구별하지 못했다. 저장 실패·다중 창에서는 대기 2,049·2,148개 중 각각 1·100건 재안내, 2,048개까지 중복 0건.
  - 05 `eb1b0771` 격리 CLI 도구와 데몬 20회. 입력 대기·턴 종료 이벤트 p95 30.29·70.52ms, 최대 33.49·144.45ms(목표 p95 100ms·최대 2초). 실제 계정과 Windows 배너 도착은 NOT_RUN.
  - [04 main의 Linux 실패](https://github.com/jihoon22-lee/devbox/actions/runs/50553196592/job/155986709014)와 같은 경로를 조사했다. CI의 쓰기 순서는 확인할 수 없다. 조각별 쓰기가 끝나기 전 종료하는 오류를 재현해 [채널마다 같은 핸들](https://docs.rs/tokio/1.53.2/tokio/io/struct.Stdout.html)을 쓰고 양쪽 쓰기 완료를 확인했다. `95c032b2` 별도 검토 승인, Rust 22건 PASS·네이티브 Windows 5건 제외.
  - 실제 CLI와 모의 RPC에서 분할 한 행의 표준 출력 일치 98/100 → 100/100, 교차 1,024행은 양 채널 각각 0/10 → 10/10. 파이프 단절 뒤 잘못된 종료 코드 기록 2/2 → 0/2. 격리 systemd와 모의 Windows 실행기의 3×128행에서 마스킹된 표준 출력 378 → 384/384행, 표준 오류 384/384 유지. 순서 일치는 표준 출력 1/3 → 3/3, 표준 오류 2/3 → 3/3, 모의 값과 양쪽 조각 모두 미검출 1 → 3회. 기존 단건 통합은 양쪽 PASS. 근거 `05/worker-ab.json`.
  - 05 PR 전 브랜치 전체 코드·안전 검토(`95c032b2`, 41파일) 승인. 첫 검토에서 지적된 진행 중 턴의 이전 완료 보고와 다른 창에서 읽은 알림의 상태 복원 2건을 수정해 재검토했다. 같은 비교에서 각각 6/10 → 0/10 오판, 스냅샷·실시간 각각 2/4 → 4/4 성공. 04 CI의 출력 경로 보완 포함, 추가 지적 없음.
  - 05 PR 첫 제출 전 전체 `pnpm check` 1,990.4초 PASS(cgroup 적용, 600초 목표 초과). Python 387건 통과·1건 제외, Tauri 265건, Rust 2,711건 통과·44건 제외, Vitest 2,695건, E2E 40건 통과. Clippy·생성 일치·타입·빌드 포함.
  - 05 전체 검사와 별도로 실행한 자원 기록기가 종료 코드 143으로 중단돼 같은 cgroup에서 이어 기록했다. 표본 사이 24.2초 공백이 있다. 51건의 jsdom 미지원 안내(스크롤 45·캔버스 6)와 Vite의 큰 번들 경고를 확인했다. 정적 진입 JS 2,729,248바이트. 근거 `05/observer-resume.json`·`05/bundle-overview.json`.
  - 05 최초 후보 코드 `dea7da48` [CI 설치본 50561020969](https://github.com/jihoon22-lee/devbox/actions/runs/50561020969), Windows `accept` 신규 설치 `dea7da48-7c890ebd` 9/9 PASS, 첫 데이터 표시 2,603ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 2,705ms(별도 관측 1회). 에이전트·예약 승인 알림의 Windows 실사용 배너, 실제 계정은 이 설치 시험에 포함하지 않았다.
  - 05 배포용 Linux 실행 파일에서 같은 중계 경로를 재검증했다. v1.0.4 → `dea7da48`(모의 RPC·임시 소켓) 분할 한 행 표준 출력 일치 96 → 100/100, 표준 오류 100/100 유지. 1,024행 교차 전송 시 두 채널 모두 0/10 → 10/10. 끊긴 파이프에 잘못된 종료 기록 2/2 → 0/2, 실패 대조군 양쪽 3/3 PASS. 근거 `05/cli-release-verified/summary.json`.
- 05 [#744](https://github.com/jihoon22-lee/devbox/pull/744) 최초 필수 CI·E2E PASS(해당 커밋 649초). 자동 검토 NOT_RUN(꺼짐), 독립 코드·안전 검토 1회에서 P2 4건. 두 보완 과제로 분리했다.
  - 05 `27594e3d` 입력창 인용과 늦은 직전 턴 구분. 첫 8·6건과 추가 독립 시험 19건 중 실패 12건을 수정. 준비 판독 74 → 140/140, 기존 고유 완료 80/80, Rust 83·CLI 12건과 패키지 Clippy 및 과제 재검토 PASS.
  - 05 전송 전 보조 표본 수집은 파일 0~2,048개 6조건 각 3×100회에서 p95 중앙값 최대 1.926ms. 식별값·길이 최대 24개(2,617바이트). 사용량만 추가된 이전 완료 오판 6 → 0/28건. 표본 누락과 같은 미래 시각(2099년)이 겹친 합성 4건은 계속 실패. `05/post744-codex-final.json`.
  - 05 `2f54aa95` 알림 경합·시계 역전과 저장 실패 보완. Vitest 131건·제한 타입 통과, jsdom 스크롤 미지원 안내 6회. 독립 검토 후 구형 발생 정보가 없는 경계까지 수정해 216건 오류 40 → 0건. 활성 창 대조 128건, 실제 탭 추가 16건과 읽음 변경 경합 96건, 과제 재검토 통과.
  - 05 Chromium의 2~3개 프레임에서 저장 순서를 주입한 오류 180 → 0/424. 독립 탭 동시 시작 한 건씩·다섯 건씩·100개 위 추가 오류 76·80·69 → 모두 0/80, 순차 240/240. 3×100회 동기 호출 p95 중앙값 최대는 대기 100건 0.50ms, 2,048건 2.40ms. 모의 저장 이벤트 전 강제 종료 8건은 모두 실패했고 이후 종료는 8건 통과. 최근 16개 작성 창 이력과 지속적 저장 오류에 한계가 있다.
  - 05 앞선 구형 알림 대조 54 → 56/56건, 두 창의 대기 2,049·2,148개에서 여유 이력 활용 시 재안내 1·100 → 각 0건. `5e807b48` 동일 시각 순번 확인 후 다음 회차 대조 20 → 36/36건, 반대 순서 혼용 대조 18/42 → 42/42건. 영향 시험 146건 및 과제 재검토 통과. 구형 첫 일치의 모호함과 2,149개에서 관측한 중복는 남는다. `05/post744-notices-final.json`, `05/post744-legacy-final.json`.
  - 05 코드 `14adf7e9` [CI 설치본 50572850229](https://github.com/jihoon22-lee/devbox/actions/runs/50572850229), Windows `accept` 신규 설치 `14adf7e9-199a59d0` 9/9 PASS, 첫 데이터 표시 4,197ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 1,687ms(별도 관측 1회). 최초 후보 이후 05의 독립 검토 지적 4건과 후속 호환성 보완 포함. 과제별 승인. 최초 근거 `05/initial-pr-744`와 `fresh05-dea7da48`. 설치 전 PowerShell 구문 검증 중 WSL 소켓 시간 초과로 중단한 `14adf7e9-c15e334f`는 9건 모두 미실행. `14adf7e9-69864d26`은 7/9, 같은 작업이 10.231초 만에 코드 1로 종료돼 W1-AB·W1-G 실패(할당 파일 없음). 당시 별도 연결 검사도 시간 초과. 해당 작업의 원인은 확정하지 못했다. 정리 9/9·잔여 0개·운영 불변 확인 후 연결 검사 2회 통과. `14adf7e9-a9a8e817`은 W1-G 4.399초 등 5건 통과, C1·종료 시 WSL 소켓 시간 초과로 C1·A6·M4 실패, A7 미실행. 보완 검토를 거쳐 소유 표식·프로세스·파일과 바로가기까지 대조한 후 시험 자원 23개 정리. 잔여 0개·운영 비교 5회 일치(`05/recovered-14adf7e9-a9a8e817.json`). 위 9건은 같은 입력의 새 실행 결과다.
  - [#744](https://github.com/jihoon22-lee/devbox/pull/744) 개설 후 10분 동안 자동 검토 요약이 없어 자동 검토는 NOT_RUN(꺼짐)이다. PR 독립 코드·보안 검토 1회의 P2 지적 4건을 모두 반영했다. 입력창 인용·직전 턴 지연 보고, 시계 역전 후 새 공지 손실·동시 저장 충돌을 두 과제로 보완하고 구형 수신 순번의 후속 누락도 수정했다. 각 과제의 별도 검토 승인, 직접 영향과 수용 재검증 완료. 차단·이월 0건. 표본 밖의 시계 불일치와 저장 이벤트 전 강제 종료 등은 본문의 한계에 기록했다. 필수 CI·E2E PASS(최종 CI 573초), `2a5960f8` 병합.

- **06** 크기 변경 확인 실패 시 데몬이 소유 스트림의 종료를 시작한다. 가득 찬 전송 대기열에 막히지 않고 같은 터미널의 새 쓰기와 읽기 전용 연결을 지킨다. 격리 tmux·Rust 18건, 데몬 8건 통과. 과제 검토에서 시험 시간 초과 시 정리를 보완했다.
  - RPC 클라이언트 합성 전송 6×100회에서 종료 신호가 누락돼도 끊긴 연결로 보낸 입력 100/100 → 0/100. 현재 크기로 한 번만 복구하며 중간 입력 재전송 0건. 응답·종료·연결 변화가 모두 없는 동안의 별도 기한은 두지 않았다.
  - 과제 검토에서 비동기 붙여넣기와 재시도 소진 안내를 보완했다. 실제 xterm·모의 클립보드·고정 시간 순서에서 중간본의 다른 연결 전송 300/300 → 0/300, 정상과 복구 후 새 붙여넣기 각 100/100 유지. 화면·스트림 98건과 제한 타입 PASS. 1바이트 Linux PTY 왕복 3세트 450회 p50·p95 중앙값 0.722·1.106ms(목표 1·2). 이전 6세트 1.294·3.973ms는 부하 차이를 포함한다. Windows 제외.
  - #744 통합 후 기존 연결 600건과 붙여넣기 700건을 재실행해 같은 결과 확인. 새 표본으로 합산하지 않는다. 개발 의존성 semver 6.3.2 여섯 경로 유지·경고 31 해결 확인.
  - 06 조합 입력 · 브랜치 검토에서 xterm이 자동 재접속 후 이전 입력을 보낸 문제, 첫 수정안에서 빠른 새 조합·Enter에 이전 문자열까지 전송한 문제를 재현해 보완했다. 격리 Chromium·합성 RPC에서 지연 입력 잘못된 전송 200 → 0건·정상 대조 150건 유지, 조합 경계 30 → 0건·정상 대조 30건 유지. 첫 수정안의 이전 문자열과 Enter 동시 전송 19/20 → 0/20, 혼합 입력 120건 및 추가 52건 정상. 공개판 소스에서 두 번째 글자 누락 뒤 부분 제출 35/40 → 0/40, 두 번째 보완안에서 재연결 후 부분 제출 14/16 → 0/16, Ctrl+M·J의 단독 줄바꿈 18 → 0건. 별도 합성 240건 중 전부 전달 145건·불확실한 제출 95건 보류(앞선 입력 경고 91건·제출 시 경고 4건)·부분 제출 0건. 재검토 승인 뒤 `f1f5d104`에서 기존 1,300건도 일치. 실제 Windows 한글 입력기 직접 조작은 NOT_RUN.
  - 06 PR 전 브랜치 전체 코드·안전 검토(`f1f5d104`, 11파일) 승인. 검토자 재현 16건에서 잘못된 전송 8 → 0건. 최종 코드로 별도 측정한 격리 Chromium 780건과 연결·붙여넣기 1,300건 모두 기대 일치. xterm 6의 키·타이머 순서에 의존한다. 합성 순서 중 확정 전에 프로그램이 붙여넣기로 조합을 비웠을 때는 미확정 글자에 대한 경고가 없었다.
  - 06 전체 `pnpm check` 1,900.1초 PASS(cgroup 적용, 600초 목표 초과). Python 387건 통과·1건 제외, Tauri 265건, Rust 2,735건 통과·44건 제외, Vitest 2,814건, E2E 40건 통과. Clippy·생성 일치·타입·빌드 포함.
  - 06 전체 검사와 별도인 자원 표본 기록기가 1회 중단(exit 143)돼 같은 cgroup에서 재개했다. 28.1초 간격의 공백을 포함하며 전체 경과 시간은 검사 자체 기록이다. jsdom 미지원 안내 51건, React act 경고 0건, Vite 큰 청크 경고 1건. 정적 진입 JS 2,736,136바이트. 원자료 `06/checks-extras.json`.
  - 06 코드 `568f49d9` [CI 설치본 50586356341](https://github.com/jihoon22-lee/devbox/actions/runs/50586356341), Windows `accept` 신규 설치 `568f49d9-f7c8f81e` 9/9 PASS, 첫 데이터 표시 3,398ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 1,849ms(별도 관측 1회). OS 한글 조합·직접 크기 변경 조작은 NOT_RUN. 설치본 성능은 아래 SC10 참조.
  - 06 별도 SC10 · FAIL 8/8. `568f49d9-443e3aac`은 200회 왕복 p50·p95 9.3·53.8ms(기준 10·25ms, 25ms 초과 23회), 100MB 출력 중 ping p95 18.2ms, 복구 100.5ms, 성능 화면 PASS. 나머지 7회는 왕복 중단·성능 화면 NOT_RUN. v1.0.4 재설치 대조 `b3962a28-328e9aa2`도 중단. 모든 회차 정리 9/9·포트 폐쇄·잔여 0·운영 불변.
  - 06 저부하 사전 조건이나 창 생성 순서를 달리해도 중단을 확인했다. 진단 시점 전후 끊김·재연결 각 0회. 한 바이트 대기 중 스트림 종료와 1초 제한은 현재 구분 불가. WSL 격리 데몬 각 6세트 ×50회 p95 중앙값 2.430 → 1.610ms, 2ms 목표 둘 다 3/6. 크기 변경·조합과 분리해 10에서 재확인. 원자료 `06/sc10-comparison.json`, `06/order-early-guard.json`.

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

최근 10줄만 둔다(§0). 그 전 줄은 이전 전문 §6([docs/history.md](../../../history.md))에 있다. 줄 안의 § 번호는 그 줄을 쓸 때의 구성이다.

| 날짜 | 하네스 | 한 일 | 남긴 상태(브랜치·커밋·다음 단계) |
|---|---|---|---|
| 2026-12-19 | Codex · 독립 검토 | 안정화 01 정리 중 편집 12/12 보존, 무시 파일 보호와 재시도 안내 | `15c98f17` WSL CL1·CL2, Windows 수용과 정리 각 9/9 PASS. PR 뒤 편집권 인계 검증. |
| 2026-12-19 | Codex · 독립 검토 | 안정화 02 편집권 인계와 종료 확인 보호 580건·개발 도구 패치 | `34cb94ab` 전체 검사 CLI 2건·E2E 1건 FAIL 후 관련 8건·1건 PASS, Windows 수용과 정리 각 9/9 PASS. 다음은 종료·업데이트 보호. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 02 PR 검토 보완 · 초안 연동 780/780 PASS | `655982a8` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 최종 문서 커밋 후 PR 필수 검사 확인, 다음은 03 종료 보호. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 03 빠른 캡처 종료·업데이트 보호와 분리 창 탐색 | `746363c2` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 별도 초안 보호 6/6 PASS. PR 검토 뒤 04 빠른 열기 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 03 PR 검토 보완 · API 응답 유실과 재시도 연동 480/480 PASS | `6fc29353` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 별도 초안 보호 6/6 PASS. PR 필수 검사 뒤 04 빠른 열기 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 04 빠른 열기 검색 결과·문서 키·추천 정확도 | `507b3dfb` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 04 PR의 필수 검사·검토와 05의 통합을 확인한다. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 04 PR 보완 · 검색 범위와 편집기·목록 선택, 로그 시험 | `ddadfb7b` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 같은 PR의 최종 필수 검사 확인 후 05 알림 복구 통합. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 05 고유 턴 완료·미해결 예약 안내 복구 | `dea7da48` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 05 PR 검토·필수 검사 확인 뒤 06 터미널 통합. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 05 PR 보완 · 고유 턴과 창 간 알림 저장, 구형 수신 순번 | `14adf7e9` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 같은 PR의 최종 필수 검사 확인 뒤 06 터미널 복구 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 06 터미널 크기 변경 실패 복구와 붙여넣기 보호 | `568f49d9` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 별도 SC10 FAIL 원인 구분은 10에서 계속한다. PR 뒤 07 검증. |
