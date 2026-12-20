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
|06|터미널 크기 변경 실패 뒤 끊긴 연결로 보내는 입력 0/100.|[#745](https://github.com/jihoon22-lee/devbox/pull/745) `bee42a9c` 병합·별도 지연 시험 미달|
|07|실행 화면 재진입 시 최신 표시, 로그 회전 중복 0건, 1만 행 처리 p95 150ms 이하.|[#746](https://github.com/jihoon22-lee/devbox/pull/746) `9d8fb0b6` 완료|
|08|혼합 문구 제목·본문 적중 각 12/12, 편집권 해제 뒤 분리 창 요청 p95 50ms 이하.|보완 수용 통과·PR 검증 중|
|09|명령 목록 갱신 시 상태 발행 2회 이하, 작업 500·1,000건 p95 각각 3·5ms 이하.|과제 검토 승인|
|10|검색·PTY·Git·유휴 자원 재검증, 필수 검사를 유지하며 전체 로컬 검사를 1차 900초·최종 600초 이내로 단축.|검증·자원 과제 승인, 통합 측정 예정|
|11|v1.0.5 버전·고지·태그, 최종 main Windows 설치와 업데이트 확인 뒤 정식 공개·운영 배포.|승인·10 완료 대기|
|12|공개·운영 상태, 설치 결과와 남은 목표를 기록하고 소유 자원 정리.|승인·11 완료 대기|

**현재 작업** · `fix/mixed-note-search-handoff`에서 08의 PR 검토 보완 수용을 마치고 필수 검사를 확인한다. 전용 작업 폴더는 CONVENTIONS §8을 따른다. 다음은 `fix/agent-command-updates`의 명령 목록 갱신과 선택 보존이다.

**검증 기록** · PR 전 전체 브랜치 검토, 전체 검사와 Windows 수용, PR 필수 CI·검토 결과는 아래와 각 PR에 구분하여 남긴다.

01~03의 과제 검토, 변경 내용과 실측, 최초 실패와 보완, 미실행 범위, Windows 수용·정리 및 PR 결과는 [04 병합 시점 원장](https://github.com/jihoon22-lee/devbox/blob/951d75e0f34c4b941c8cd2b61b394361b626c1db/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md)에 보존했다. 개별 PR과 근거 경로는 위 표와 §6을 따른다.

- **01~02** 외부 편집 12/12 보존. 저장·자동 기록 뒤 보관 초안 손실 각 0/100. Vite 개발 서버 패치 7.3.8. 명시적 폐기, 정리 직전의 마지막 외부 쓰기, 이미 제거된 과거 기록의 한계는 위 링크에 있다.
- **03** 캡처 변경 후 재확인·분리 창 단축키 전달 등 Windows 전용 11항목 PASS. API 저장 응답 유실 후 미승인 종료 허용 200 → 0건, 재시도 중복 생성 80 → 0건, 동시 탭·확인 순서 화면 대조 140건 PASS. Windows에서 응답 유실을 직접 주입하는 시험과 운영 업데이트 설치는 NOT_RUN.

04~05의 과제 검토, 변경 내용과 실측, 최초 실패와 보완, 미실행 범위, Windows 수용·정리 및 PR 결과는 [06 병합 시점 원장](https://github.com/jihoon22-lee/devbox/blob/bee42a9cef0e362d5615c52485dfb54bd8074712/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md)에 보존했다.

- **04** 고정 질의의 화면 상위 다섯 적중 87 → 192/200, Linux CI 데몬과 화면의 문서 열기 0 → 309/309. 보조 합성 2,000건에서 상위 다섯 7건 이탈, 공백 영문 검색의 추가 비용 확인.
- **05** 고유 완료 42 → 80/80. 예약 승인 복구 전송 4조건 각 100/100, 미승인 실행 0/600. 미해결 2,048개와 최근 승인 100개를 넘어선 중복 가능성과 구버전 기록 모호함이 남는다. PR 검토에서 찾은 추가 지시 처리·창 간 경합의 첫 실패와 보완 검증은 위 링크에 있다.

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
  - [#745](https://github.com/jihoon22-lee/devbox/pull/745) 개설 후 10분 동안 정규 자동 리뷰 요약이 없어 자동 검토는 NOT_RUN(꺼짐)이다. 독립 검토 1회에서 처음 배정한 검토자의 응답은 자동 안전 검토로 중단돼 판정에 사용하지 않았다. 구현을 맡지 않은 책임자가 입력 경계, 연결과 종료 순서, 편집 내용 보호를 정적으로 검토했고 별도 검토자가 변경 계약과 기존 시험 근거를 대조했다. 변경 지적 0건이다. 일반 설치 시험 9건은 통과했으며 별도 SC10 8회는 모두 실패했다. 10단계에서 실패 원인과 지연을 더 확인한다. 필수 CI·E2E PASS(최종 CI 571초), `bee42a9c` 병합.

- **07** 기록기와 구독기에 회전된 파일의 복사 위치를 검증하도록 했다. 552행에서 중복 238 → 0·누락 0, 추가 3,600개 데이터 행의 순서와 회전·시도 안내 건수 일치, 표식 중간 읽기 노출 144 → 0. 대조 읽기는 구독자별 기본 최대 약 64MiB로 일반 읽기 계수에서 제외되며 이미 사라진 중간 파일의 행은 복구할 수 없다.
  - 최대 1만 행·UTF-16 코드 단위 합계 4,194,304 제한을 유지하고 첫 행을 즉시 반영한다. 181바이트씩 한 행 전달 20회 React 훅의 1만 행 p95 3,895.24 → 17.13ms. 독립 검토 뒤 동일 데몬 재연결 시 30/30 구독 재개도 확인했다.
  - 로그 서버에서 전송 허용량을 지키며 후속 행을 묶는다. 수신 정지 중에도 종료된 모의 자식 회수. Rust 40·CLI 4·독립 검사 4건 PASS. 모의 수신기로 같은 조건 20회씩 3세트 대조한 1만 행 p95 중앙값 170.29 → 43.71ms. 별도 RPC 클라이언트 재생 p95 146.32 → 23.26ms. 1,810,000바이트와 행 순서 일치. Windows 화면 그리기 제외.
  - 04의 PID 게시 방식과 통합 후 컴파일 오류 2건 보완. 격리 자식 9건·추가 반복 50건 통과. 두 번째 행에 32ms 경과를 모의하자 EOF 확인 전 수신 대기로 3초 초과. 시험에만 두 행과 셋째 행 첫 바이트의 전송량을 주고 정상·지연 모두 통과, 임시 자식 7개·폴더 제거를 확인했다. 제품의 16ms 기준과 전송 상한 유지. 두 보완 모두 과제 검토 승인.
  - 첫 측정에서 실제 React 목록과 Chromium을 격리해 전송 단위를 재생했다. 20회 p95 한 행 반영 1.3 → 1.6ms, 1만 행 마지막 표시 1,110.3 → 31.9ms(목표 20·150ms). 두 화면 캡처 일치. 모니터·Windows 실기 시간 제외.
  - 실행·문제·노트 9개 조회의 5초 재진입·첫 응답과 구독 확인 사이 변경·늦은 응답 오류 각각 900 → 0건. 구독을 공유해 소비자가 바뀌어도 변경을 수신한다. 31초·변경 없음 대조군은 각 0건 유지. 질의당 재조회 1회 추가. 새 응답 전 직전 값이 잠시 보일 수 있다.
  - 정리 대상의 취소·갱신·제외 시 모의 요청 400 → 0건, 유효할 때 100/100. 겹친 알림 사이 강제 확인도 6/32 → 0/32. 실제 삭제 없음. 5천 항목에서 확인용 동기 조회 두 건의 p95 중앙값 7.573 → 0.011ms. 노트 시험의 기존 React act 경고 31건 별도 보존. 07d~g 독립 과제 검토 승인.
  - 브랜치 검토에서 실행 선택 30개 조회 누락과 목록에서 빠진 항목의 잘못된 추가를 보완했다. 5초 재진입·활성·재열기 각 100건씩 오표시 300 → 0건, 사라진 실행·컨테이너 추가 호출 200 → 0건, 유효 선택·수동 입력 400/400 유지. 31초 대조 100건 정상. 라우터 대조 6/8 → 0/8 불일치. 직접 영향 71건과 독립 7건 통과, 07h 별도 검토 승인. 실제 Docker·사용자 로그 제외.
  - 06 병합과 실행 선택 보완을 반영한 `69bcbd50`에서 목록을 다시 검증했다. Chromium 각 20회 p95는 첫 행 1.40 → 1.30ms, 1만 행 마지막 표시 1,121.90 → 22.90ms다. 두 경우 캡처가 일치했다. 실제 모니터 시간 제외.
  - 07 PR 전 브랜치 전체 코드·안전 검토(`69bcbd50`, 31파일) 승인. 원본 로그 3,600행의 순서와 안내 건수 대조 범위, 화면의 UTF-16 길이 단위를 분리해 기록했다.
  - 07 jsdom 미지원 안내 51건, React act 경고 0건, Vite 큰 청크 경고 1건. 정적 진입 JS 2,739,156바이트. 원자료 `07/checks-extras.json`.
  - 07 전체 `pnpm check` 1,601.6초 FAIL(cgroup 적용). 관찰 모듈 줄바꿈 비교의 Clippy 표기 지적 한 건. Python 387건·Tauri 265건·Rust 2,753건·Vitest 2,896건·E2E 40건과 생성 일치·타입·빌드 PASS, Python 1건과 Rust 44건 제외.
  - 07 한 줄 표기 보완으로 바이트 256개 판정 일치. 서식·연관 관찰 시험 21건과 중단된 전 대상 Clippy 87.5초 PASS. 무관한 로컬 검사는 반복하지 않았다.
  - 07 한 줄 보완 `5b6afcd8`의 과제 검토와 PR 전 누적 재검토 승인. 미해결 지적 없음. 데이터 행의 내용·스트림·순서와 회전·실행 시도 안내의 개수를 구분해 기록했다.
  - 07 코드 `ae3f332d` [CI 설치본 50599841109](https://github.com/jihoon22-lee/devbox/actions/runs/50599841109), Windows `accept` 신규 설치 `ae3f332d-103bd8cc` 9/9 PASS, 첫 데이터 표시 2,340ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 1,700ms(별도 관측 1회). 로그 회전은 격리 Rust 서비스, 화면 반영과 구독 경합은 Chromium·모의 전송에서 확인했다. Windows 일반 수용은 로그 회전·실시간 표시·정리 대상 선택을 직접 다루지 않는다. 실제 Docker·사용자 자료 정리 미실행.
  - [#746](https://github.com/jihoon22-lee/devbox/pull/746) 개설 후 10분 동안 자동 검토 요약이 없어 자동 검토는 NOT_RUN(꺼짐)이다. 개설 후 독립 코드·보안 검토 1회에서 승인을 받았다. 지적·차단·이월 0건. 로그 회전, 재조회와 정리 대상 선택의 동작을 정적으로 확인하고 시험 기록을 대조했다. 이 검토에서 실제 파일 삭제, Docker와 Windows 실기를 다시 실행하지 않았다. 필수 CI·E2E PASS(최종 CI 714초), `9d8fb0b6` 병합.

- **08** 한글·영문이 붙은 제목·본문 적중 각각 0/12 → 12/12, 역순·공백·하이픈 36/36 유지, 비대상 0/12. 검색 색인만 경계를 나누고 원문의 UTF-16 위치를 보존한다. 과제 검토에서 재색인 중 단절·읽기 실패를 보완해 재시작 27회에서 54/54개, 마지막 독립 대조 18회에서 36/36개 적중. 합성 혼합 노트 512개 색인 사용 페이지 2,514,944 → 1,458,176바이트.
  - 노트를 분리할 때 저장과 해제 응답 뒤 새 창을 요청한다. 모의 데몬 30회에서 수정 없는 노트 요청 p95 5,040.55 → 0.18ms. 18ms 해제 지연 중 조기 요청 30/30 → 0/30, 실패 시 잘못 연 창 3/3 → 0/3. Windows 창 생성·표시 제외.
  - 과제 검토 중 해제 응답 유실·갱신·다른 문서 대기, 읽기 전용·이미지 첨부 경합과 편집권 복원 실패를 보완했다. 관련 322건·갱신 보완 후 97건·독립 6건 PASS(일부 중복). 60초 가상 시간 새 임대 갱신 3회, 늦은 이전 요청이 새 잠금을 풀지 않음. React act 경고와 jsdom scrollTo 안내가 있다.
  - 03과 통합한 뒤 취소된 종료 응답이 인계를 재개하는 등 세 가지 경합을 보완했다. 화면 302건·독립 61건·종료 중복 대조 23건 PASS. 분리 요청 p95 재측정은 수정 없는 노트 0.12ms, 수정한 노트 0.26ms, 18ms 해제 지연 18.65ms. 실패 후 잘못 연 창 0/3.
  - 04가 바꾼 검색 서비스 및 시험과의 통합에서 작업별 검색 범위와 노트 검색 비활성화, 한글 색인 재개와 정리의 직접 영향 10건 통과.
  - 08 기존 분리 창으로 재인계한 다음 편집 가능한 창이 사라진 경우 50/50 → 0/50, 상대 초안과 주 창 유지 25/25. 늦은 임대·파일 복원 등 지적 4건 보완. 직접 448건, 독립 모의 102건, 격리 Chromium 두 창 18조건 PASS. 최종 응답 유실 시 약 60초 읽기 전용 가능. Windows 실사용 조작 NOT_RUN.
  - 일부 노트를 읽지 못할 때 삭제한 노트의 경로·본문이 재시작 후 검색된 횟수 3/3 → 0/3. 파일·폴더 재등장 2/2 복구. 검토 중 찾은 257회 저장 지연 시 최신 본문 누락은 중간안 4/4 → 0/4. 참조 확인 전 이동을 보류하며 접근 복원이나 20,001 → 20,000개 뒤 재작성 확인. 1차 66건·보완 64건·별도 Rust 대조 11조건 PASS(일부 중복). 일반 재스캔에서 권한이 달라진 파일의 즉시 제외는 보장하지 않는다.
  - 링크 전체 확인이 어려워 이동을 보류할 때 일반 오류 2/2 → 0/2. 전용 코드와 점검 안내를 함께 추가했다. 노트 45건·프로토콜 11건·화면 76건과 라우터 응답 6회, 생성 일치 PASS. 예전 태그 8개의 CLI·MCP는 정적 확인. 앱·데몬은 한 쌍으로 배포한다. 버전만 같은 미배포 중간 빌드 혼합은 미지원.
  - 07 통합 때 자동 생성 파일에 main 판만 남아 이름 변경 보류가 연결 끊김으로 잘못 표시됐다. 재생성 전 일치 검사·화면 1건 실패, `pnpm gen` 뒤 생성 일치와 화면·RPC 97건 PASS. 예약 승인 조회와 노트 오류가 함께 유지됨을 독립 검토했다.
  - 07 병합 뒤 `fef42ed6`에서 혼합 제목·본문 각각 12/12, 비대상 적중 0/12. 노트 분리 요청 각 30회 p95는 변경 없음 0.14ms, 수정 0.38ms, 18ms 해제 지연 18.66ms였다. 기존 분리 창으로 다시 보낸 뒤 편집기 소실 0/50, 종료 경합 23건 통과.
  - 07 통합 검토 보완 `325890a2`에서 상대 창이 다른 노트를 보고 있을 때 원래 탭이 잘못 닫힌 경우 4/4 → 0/4. 반환 거절·연결 단절 후 189초 시점에 편집 가능한 창이 없는 경우 8/8 → 0/8. 모의 시계 32건, 64초 전후 응답 4/10 → 10/10, 독립 추가 38건 PASS. 창 간 요청은 3초 제한. 갱신 중 단절되면 첫 거절 후 최대 121초에 한 번 재확인한다. 실패하면 읽기 전용 유지.
  - 직접 475건, 모의 Tauri 19건, Chromium 두 창 22조건과 100회, 종료 경합 23건 PASS(일부 중복). 분리 요청 각 30회 p95는 변경 없음 0.20ms, 수정 0.28ms, 18ms 해제 지연 18.71ms였다. 이전 모의 3세트는 60/78 → 72/78, 61초의 모든 타이머 실행 뒤 수동 만료한 6건 FAIL 유지. Rust처럼 취득 시 60초 초과 임대를 만료시키는 대조군 54/54 PASS. Rust 서비스의 59초 거절·61초 재취득 시험도 PASS. `08/08f-verified-owner08f1.json` 참조. Windows 해당 조작 NOT_RUN.
  - 편집권 복구 중 다시 열 때 원래 탭이 닫히거나 표시 확인으로 복구가 중단되는 문제를 보완했다. `752f462c`에서 5초·60초 재시도 후 자동 회복 0/6 → 18/18(3세트). 대조 포함 매회 16/16, 직접 261건·모의 Tauri 19건·기존 32건과 경계 10건·종료 23건 PASS. Chromium 재인계 중 편집기 소실 0/50. 분리 요청 각 30회 p95는 변경 없음 0.11ms, 수정 0.35ms, 18ms 해제 지연 18.54ms였다.
  - 3초 응답 경계·중복 클릭 독립 12건 PASS. 모의 RPC와 실제 시계로 Chromium 두 창에서 임시 편집권이 생긴 뒤 5초에 재시도한 경우 61.003초, 60초에 재시도하고 표시 응답이 유실된 경우 63.030초에 주 창이 한 번만 다시 취득했다. 강제 취득과 저장 손실은 없었다. 가상 시계로 실행한 두 묶음은 마지막 조건에서 7초 초과 FAIL. 시계 차이로 같은 현상 재현, 처음 두 중단의 원인은 미확정. 공유 시계 재시도 4건과 기존 마지막 조건 별도 PASS.
  - 08 PR 전 브랜치 전체 코드·안전 검토(`752f462c`, 43파일) 승인. 앞선 브랜치 검토에서 확인한 노트 색인·분리 창의 다섯 조건과 통합 시 생성 파일을 다시 대조했다.
  - 08 `pnpm check` 출력 연결이 끊겨 소유 검사만 중지했다(exit 143). 완료 근거가 있는 4개 명령은 보존하고 11개를 재개했다. 전체 1,719.8초(중단 간격 약 119.1초 포함) FAIL. Rust 2,774건 통과·44건 제외, 일일 노트 동시 응답 추가 1건 실패. Python 387건 통과·1건 제외, Tauri 265건, 화면 3,100건, E2E 40건, Clippy·생성 일치·타입·빌드 통과. E2E 준비 중 Rust 수정이 겹쳐 응답 추가는 보완판으로 별도 대조했다.
  - 08 보완 `15f65beb`에서 같은 일일 노트의 동시 추가·이동·재시도 판정을 고쳤다. 보완 중 실패한 서로 다른 13조건 정상, 직접 35건, 노트 168건·데몬 4건, 3조건×20세트, 서식·대상 Clippy와 API 응답 붙이기 E2E 1건 PASS(범위 중복). 2차 검토의 자동 안전 중단은 승인에서 제외하고 최종판 47파일의 기능·통합 및 커밋 일치를 독립 검토해 승인받았다. 보완 전 Windows 빌드는 사용하지 않았다.
  - 08 중단 전후 자원 표본 사이 183.0초 공백. 원본과 재개 결과는 각각 `08/interrupted`, `08/continue08`에 분리했다. jsdom 미지원 안내 51건, React act 경고 86건, Vite 큰 청크 경고 1건. 정적 진입 JS 2,749,880바이트. 원자료 `08/checks-extras.json`.
  - 08 코드 `15f65beb` [CI 설치본 50613257108](https://github.com/jihoon22-lee/devbox/actions/runs/50613257108), Windows `accept` 신규 설치 `15f65beb-9a0c1834` 9/9 PASS, 첫 데이터 표시 2,113ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 1,374ms(별도 관측 1회). 혼합 검색·동시 응답 추가는 Rust, 분리 창 편집권은 Chromium·모의 통신에서 대조했다. 설치본 일반 수용은 같은 조작을 다루지 않아 해당 Windows 실기는 NOT_RUN이다.
  - 08 [#747](https://github.com/jihoon22-lee/devbox/pull/747) 개설 후 10분간 자동 요약 없음, 자동 검토 NOT_RUN(꺼짐). 독립 검토 1회 지적 2건 채택·차단 0·이월 0. 첫 [CI 50615458763](https://github.com/jihoon22-lee/devbox/actions/runs/50615458763)에서 05의 완료 판정 시험 1건 FAIL. `a3c0e505`에서 수집 성공·만료를 분리하고 실제 수집부터 확인한다. 라이브러리 564건과 해당 사례 24회 PASS. 같은 모의 파일 4조합 중 이전 완료가 새 작업을 끝낸 조합은 표본 없음과 2099년 고정이 겹친 1건. 새 알림은 모두 1회. 제품의 25ms 기준 유지, 최초 CI의 표본 유무는 미확인.
  - 08 `df966e2d`에서 원본 이동이나 동일한 내용의 다른 파일로의 교체를 감지하면 응답 저장을 중단한다. 이전 폴더를 다시 만들지 않는다. 다른 파일에 붙은 응답 2 → 0/2, 재시작 뒤 두 요청도 거절. 문서 95·노트 170·데몬 4건, 11조건×20세트·API E2E 1건 PASS. `aafbdfca`에서 분리 창이 열린 뒤 마지막 읽기 중 다시 선택한 노트를 유지한다. 화면 269건, 이전 재인계 32건·재시도 48건 등 PASS(중복). 세 과제 독립 검토 승인 및 수정 소스 필수 CI·E2E PASS. Windows에서 위 조작 자체는 NOT_RUN.
  - 08 코드 `aafbdfca` [CI 설치본 50620202592](https://github.com/jihoon22-lee/devbox/actions/runs/50620202592), Windows `accept` 신규 설치 `aafbdfca-150210d9` 9/9 PASS, 첫 데이터 표시 2,183ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 1,380ms(별도 관측 1회). 창 재선택과 일일 노트 교체는 합성 입력으로 별도 검증했다.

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
| 2026-12-20 | Codex · 독립 검토 | 안정화 02 PR 검토 보완 · 초안 연동 780/780 PASS | `655982a8` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 최종 문서 커밋 후 PR 필수 검사 확인, 다음은 03 종료 보호. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 03 빠른 캡처 종료·업데이트 보호와 분리 창 탐색 | `746363c2` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 별도 초안 보호 6/6 PASS. PR 검토 뒤 04 빠른 열기 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 03 PR 검토 보완 · API 응답 유실과 재시도 연동 480/480 PASS | `6fc29353` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 별도 초안 보호 6/6 PASS. PR 필수 검사 뒤 04 빠른 열기 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 04 빠른 열기 검색 결과·문서 키·추천 정확도 | `507b3dfb` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 04 PR의 필수 검사·검토와 05의 통합을 확인한다. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 04 PR 보완 · 검색 범위와 편집기·목록 선택, 로그 시험 | `ddadfb7b` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 같은 PR의 최종 필수 검사 확인 후 05 알림 복구 통합. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 05 고유 턴 완료·미해결 예약 안내 복구 | `dea7da48` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 05 PR 검토·필수 검사 확인 뒤 06 터미널 통합. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 05 PR 보완 · 고유 턴과 창 간 알림 저장, 구형 수신 순번 | `14adf7e9` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 같은 PR의 최종 필수 검사 확인 뒤 06 터미널 복구 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 06 터미널 크기 변경 실패 복구와 붙여넣기 보호 | `568f49d9` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 별도 SC10 FAIL 원인 구분은 10에서 계속한다. PR 뒤 07 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 07 로그 회전·실시간 처리와 재진입 갱신, 정리 대상 재검사 | `ae3f332d` Windows 수용과 정리 각 9/9 PASS. 운영 불변. PR 후 08 혼합 검색과 편집권 인계 통합. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 08 혼합 문구 검색과 노트 분리 창 편집권 인계 | `aafbdfca` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 첫 CI 실패와 독립 검토 두 건을 고쳤다. 필수 검사 뒤 09 명령 목록 갱신과 선택 보존을 통합한다. |
