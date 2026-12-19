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

사용자가 2026-12-19에 기준 코드 마지막 커밋 `6973664a`의 리뷰에 따른 안정화 작업을 승인했다. 작업별 브랜치와 PR 하나, 구현 후 독립 검토를 거친다. 새 기능 제안은 이후 후보이며 이번 작업에서 구현하지 않는다. 정식 태그와 공개 배포는 릴리스별 별도 승인 대상이다.

|순서|작업과 완료 기준|상태|
|---|---|---|
|01|작업 폴더 정리 중 외부 편집 보존 12/12. 미확인 변경은 되돌리지 않는다.|[#740](https://github.com/jihoon22-lee/devbox/pull/740) `2dce635b` 완료|
|02|편집권을 다시 가져올 때 보관 초안 손실 0건. 저장·자동 기록 각 100건.|[#741](https://github.com/jihoon22-lee/devbox/pull/741) `611e6842` 완료|
|03|종료·업데이트·분리 창 전환 중 미승인 초안 손실 0건.|[#742](https://github.com/jihoon22-lee/devbox/pull/742) `a6ac3169` 완료|
|04|빠른 열기 첫 요청 100/100, 상위 다섯 적중 191/200 이상.|보완 수용 통과·PR 검증 중|
|05|Codex 고유 턴 완료와 미해결 예약 승인 안내 복구 100%, 중복·미승인 실행 0건.|과제 검토 승인|
|06|터미널 크기 변경 실패 뒤 끊긴 연결로 보내는 입력 0/100.|과제 검토 승인|
|07|실행 화면 재진입 시 최신 표시, 로그 회전 중복 0건, 1만 행 처리 p95 150ms 이하.|회전·화면·전송 승인, 재진입 보완 예정|
|08|혼합 문구 제목·본문 적중 각 12/12, 편집권 해제 뒤 분리 창 요청 p95 50ms 이하.|과제 검토 승인|
|09|명령 목록 갱신 시 상태 발행 2회 이하, 작업 500·1,000건 p95 각각 3·5ms 이하.|과제 검토 승인|
|10|검색·PTY·Git·유휴 자원 재검증, 필수 검사를 유지하며 전체 로컬 검사를 1차 900초·최종 600초 이내로 단축.|검증·자원 과제 승인, 통합 측정 예정|

**현재 작업** · `fix/quick-open-results`에서 04의 PR 검토 보완 수용을 마치고 필수 검사를 확인한다. 전용 작업 폴더는 CONVENTIONS §8을 따른다. 다음은 `fix/attention-delivery`의 고유 턴 완료와 예약 승인 안내 복구다.

**검증 기록** · PR 전 전체 브랜치 검토, 전체 검사와 Windows 수용, PR 필수 CI·검토 결과는 아래와 각 PR에 구분하여 남긴다.

- **01** 승인한 명령이 남긴 파일과 외부 편집을 구별할 수 없어 자동·수동 정리에서 추적 파일 복원과 미추적 파일 삭제를 중단했다. 명령 전후 Git이 무시하는 파일까지 메타데이터로 비교하고, 확인 실패 시에도 폴더와 브랜치를 보존한다. 명시적 폐기는 재확인을 유지한다. 병합·PR·수동 × 성공·실패의 추적·신규 파일 보존 0/12 → 12/12. Rust 81건, CLI 3건, UI 82건, 하네스 83건 PASS. 과제 검토의 권고 1건에 따라 정리 후보·삭제 확인·하위 모듈 제거에 무시 파일 보관 안내를 추가했다. 관련 UI 67건 PASS, 원본과 같은 act 경고 7건.
  - 과제 보완과 PR 전 브랜치 전체 30파일의 독립 검토 승인. 첫 병합·PR의 자동 정리 경고와 실패 후 후보 복귀 조건에 관한 권고 2건도 반영했다. 관련 UI 4건 선행 실패, 수정 후 84건 PASS. 무시 파일 검사는 명령 전후 비교로, 마지막 비교와 실제 폴더 제거 사이의 새 외부 쓰기까지 막지는 않는다.
  - 01 전체 `pnpm check` 2,177.5초 PASS(cgroup 적용, 600초 목표 초과). Python 370건 통과·1건 제외, Tauri 250건, Rust 2,653건 통과·44건 제외, Vitest 2,356건, E2E 40건 통과. Clippy·생성 일치·타입·빌드 포함.
  - 01 코드 `15c98f17` [CI 설치본 50489661133](https://github.com/jihoon22-lee/devbox/actions/runs/50489661133), Windows `accept` 신규 설치 `15c98f17-f23744e9` 9/9 PASS, 첫 데이터 표시 3,287ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. WSL 별도 수용 `15c98f17-4d700e30` CL1·CL2 및 해당 정리 3건 PASS, M4는 WSL 절반만 확인해 NOT_RUN. C1은 설정 오류 안내·파일 보존과 복원 후 정상화 기준이다. 손상된 시험 설정의 단순 재실행에서는 60.1초 안에 첫 표시 기록을 얻지 못했다(별도 관측 실패, 10에서 재확인).
  - [#740](https://github.com/jihoon22-lee/devbox/pull/740) 개설 후 10분 동안 자동 검토 요약이 없어 자동 검토는 NOT_RUN(꺼짐)이다. 개설 후 독립 코드·보안 검토 1회에서 승인을 받았다. 지적·차단·이월 0건. 필수 CI·E2E PASS(653초), `2dce635b` 병합, main CI·Windows PASS.

- **02** 편집 임대와 별도인 저널 출처로 순번을 비교하고, 보관·복구·폐기와 연결 복원 사이의 뒤늦은 응답을 구별한다. 이전 버전의 남은 삭제 표시로 출처를 모르는 초안을 지우지 않는다. 이전에 버렸던 구형 초안이 한 번 더 나타날 수 있다. 소스 탭이나 파일·창을 닫는 확인 도중 문서·임대·편집·복구 대상이 바뀌면 다시 선택한다.
  - Rust 문서 서비스와 창별 상태 저장소 2개를 합성 전송으로 연결했다. 저장·자동 기록 각각 보관본 손실 55/100 → 0/100, 즉시 저장 대조 0/100 유지. 오래된 확인으로 후임자 저널 삭제 20/20 → 0/20, 다시 확인한 폐기 20/20. 외부 삭제 뒤 첫 열기·인계·반복 보관의 자동 재생성 0/100, 명시 저장 100/100. 파일 삭제와 의도적으로 비운 초안도 구분했다(40건). 최종 연동 580/580 PASS. 실제 Windows 창 조작은 이 수치에 포함하지 않는다.
  - 과제 검토에서 구형 기록·응답 유실·폐기·공유 기록·삭제 상태를 보완했다. PR 전 브랜치 검토 두 지적(승인 대상 변경과 외부 삭제 뒤 첫 열기)도 재현 후 반영했다. 빈 초안 보완 후 별도 과제·PR 전 브랜치 전체 26파일 검토 승인, 관련 Vitest 134건 PASS. 직접 영향 Rust 35건·Vitest 252건, 타입·생성·형식 검사 PASS. 기존 React act 경고 39건은 동일하고 새 화면 시험 두 건에서 jsdom의 scrollTo 미구현 안내가 추가됐다.
  - [개발 서버 보안 권고](https://github.com/advisories/GHSA-p4f5-76q4-ffq7)와 Dependabot #30에 따라 Vite 잠금 버전을 7.3.7 → 7.3.8로 조정했다(CONVENTIONS §11). 나머지 481개 패키지와 고지 본문은 그대로다. 설치·독립 검토·고지 49건·화면 41건 PASS.
  - 02 CLI 시험 보완은 별도 과제 검토와 PR 전 최종 30파일 코드·보안 검토에서 승인받았다. 전체 확인 도중 Rust 검사 후, 화면 검사 시작 전에 빈 초안 보완을 마쳤다. 전체 확인에서 실패한 CLI 시험은 아래 직접 검증으로 판정한다.
  - 02 전체 `pnpm check` 2,594.8초 FAIL(cgroup 적용). Rust 2,653건 통과·2건 실패·44건 제외. Python 370건 통과·1건 제외, Tauri 250건, Vitest 2,415건, Clippy·타입·생성·빌드 PASS. E2E 39건 통과·1건 실패.
  - 02 터미널 분할 E2E는 첫 화면 로딩 중 localhost 요청 17건에서 Chromium `ERR_NETWORK_CHANGED`가 나서 데몬 WebSocket 연결 전 중단됐다. 같은 조건에서 해당 한 건을 따로 실행해 PASS. 네트워크·브라우저 설정과 재시도 횟수는 바꾸지 않았다.
  - 02 API·로그 시험은 300ms·40ms에 각각 164,336·106,496바이트만 도착한 시점에 최초 전송량을 판정했다. 지연 조건에서 재현 후 허용량을 정확히 받을 때까지 제한 시간 안에서 기다리고, 추가 전송 중단·다른 요청 응답·재개와 본문을 확인한다. 지연 2건·원래 조건 8건 PASS, 기존 1건 제외, 대상 Clippy·형식 검사 PASS. 제품의 전송 제한은 그대로다.
  - 02 코드 `34cb94ab` [CI 설치본 50498286798](https://github.com/jihoon22-lee/devbox/actions/runs/50498286798), Windows `accept` 신규 설치 `34cb94ab-c855662a` 9/9 PASS, 첫 데이터 표시 7,369ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변.
  - 02 C1 설정 오류 안내·보존·복구는 PASS. 단순 재실행의 별도 관측에서는 배포판 선택(112ms) 이후 60.1초 안에 첫 표시 기록이 없었다. 신규 설치와 재실행 기록을 10에서 따로 분석한다.
  - 02 [#741](https://github.com/jihoon22-lee/devbox/pull/741)의 처음 CI는 623초 PASS. 개설 뒤 10분간 자동 요약이 없어 자동 검토 NOT_RUN(꺼짐). PR 독립 코드·보안 검토 1회에서 재인계 뒤 이전 로컬 보관 상태와 [초안 유지]의 전송 전 실패 처리 두 지적을 받았다.
  - 02 같은 Rust 서비스와 화면 저장소 두 개를 연결해 첫 후보의 재인계·폐기 네 경로와 전송 직전 실패를 각 10회 재현했다. 수정 후 다섯 경로 0/50 → 50/50 정상화, 타 창 초안·출처 불일치·응답만 유실 대조 30/30 유지. 추가 검토 중 로컬 교체·삭제 표시와 보관 타이머 90건의 실패를 확인했고 대조 30건을 포함해 120/120 PASS. 이전 580건과 함께 같은 수정본 780/780 PASS.
  - 02 요청 중 임대 상실·지연 응답·경로 이동, 전송 전 중단·응답 유실, 폐기 표시의 출처·순번과 이전 복구본의 본문·기준 파일을 검증한다. 미저장 편집만 다시 기록하며 조회 실패로 남은 초안을 버리지 않는다. 과제 검토의 추가 지적 세 경로와 이미 저장된 문서 대조도 보완 후 승인. 문서 227건(선행 실패 27건·대조 12건 추가)과 관련 화면 88건·타입·형식 검사 PASS. 화면 8파일에서 React act 경고 49건·jsdom scrollTo 미구현 안내 32건. 독립 추가 대조 14건 PASS.
  - 02 코드 `655982a8` [CI 설치본 50504054878](https://github.com/jihoon22-lee/devbox/actions/runs/50504054878), Windows `accept` 신규 설치 `655982a8-77fa5df3` 9/9 PASS, 첫 데이터 표시 2,462ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 1,631ms(별도 관측 1회). 수정 코드 PR 필수 CI·E2E PASS(613초). 설치 전 PowerShell 추가 호출 1회에서 WSL UtilAcceptVsock 110 오류가 났다. WSL·서비스 설정을 바꾸지 않고 잠금 안의 통신 진단과 배치 사전 점검이 통과한 뒤 검증했다.
  - [#741](https://github.com/jihoon22-lee/devbox/pull/741) 개설 후 10분 동안 자동 검토 요약이 없어 자동 검토는 NOT_RUN(꺼짐)이다. 개설 후 독립 코드·보안 검토 1회에서 편집권 재인계 시 과거 로컬 상태와 닫기 중 보관 실패의 두 지적을 받았다. 두 건 모두 별도 과제 검토에서 보완 후 승인받았다. 연동 780/780, 관련 문서 227건과 화면 88건, 수정본 Windows 수용·정리 각각 9/9가 통과했다. 미해결 검토 지적과 이월은 0건이다. 필수 CI·E2E PASS(최종 CI 555초), `611e6842` 병합. main CI·Windows PASS, Dependabot #30 해결(fixed) 확인.

- **03** 빠른 캡처의 편집권·수정 순번·종료 차수를 확인한다. 분리 창 탐색은 주 창으로 보내며 도구·설정과 주 창 입력 변경도 확인한다. 첫 보고를 유실한 100회 입력에서 마지막 순번을 복구했다. 실제 Rust 종료 처리와 화면을 합성 전송으로 연결해 이전 확인·초안이 있는 업데이트·미보고 수정·승인 뒤 편집의 허용을 각 0/100, 조합·저장 중 거절 100/100, 정상 확인·빈 초안 업데이트 허용 각 100/100으로 검증했다.
  - 과제 검토에서 통신 지연·취소와 주 창 입력 손실 가능성을 보완했다. 관련 화면 114건·103건, Rust 종료 31건 PASS. 수용 절차의 사전 화면·편집기 포커스 검사도 보완해 15건, PowerShell·JavaScript 구문 검사, React 합성 화면 4건과 검토자 독립 11건 PASS. 실제 키보드·운영 업데이트 설치는 NOT_RUN.
  - 기존 분리 창은 재표시 오류에도 강제 종료하지 않는다. 주 창·캡처가 WebView2 설정 콜백에서 창 표시 이벤트를 보내며 Wry 잠금을 다시 얻으려는 문제도 보완했다. Rust 25건과 모의 19건, 검토자의 스레드 모의 8건 PASS. 모의 시험 생성기의 누락 필드를 보완해 실패한 모형을 다시 확인했다. Windows COM 장애 주입 NOT_RUN.
  - 선행 검토에서 네 지적을 확인해 기존 분리 창의 강제 종료와 세 가지 종료 경합을 보완했다. 창별 닫기 소유권을 구별하고 실제 저장과 앱 응답 대기를 분리했다. 종료 취소가 다른 창의 잠금을 풀어 미승인 수정을 허용한 경우 100 → 0건. 응답 유실 뒤 다음 종료 0/100 → 100/100.
  - 종료를 승인한 뒤 API 요청과 환경 입력을 잠근다. 편집·조합·저장과 확인 대상 변경을 확인하고 취소하면 편집을 재개한다. 빈 요청·기존 초안에서 승인 뒤 새 입력을 허용한 경우 20 → 0건, 취소 후 재개 20/20. 과제 검토에서 저장 이름과 후속 확인·지연 읽기·취소 후 재시도의 경합을 보완했다. 쓰기 성공 뒤 검토만 실패한 경우 저장 기준과 미검토 상태를 보존해 재시도 중 중복 생성을 막았다. 관련 Vitest 중복 제외 295건·제한 타입·서식·마지막 독립 대조 7건 PASS. 기존 React act 경고와 jsdom scrollTo 미구현 안내가 있다.
  - 03 과제 보완 후 PR 전 누적 77파일 검토 승인. 이전 네 지적 해소·새 차단 0건. 독립 회귀 8건 PASS. 조기 취소 뒤에도 응답을 기대했던 모의 시험 2건은 취소 순서를 구별해 바로잡았다.
  - 03 전체 `pnpm check` `417811e6` 2,463.0초 FAIL(cgroup 적용). Python 381건 통과·1건 제외, Tauri 262건, Rust 2,655건 통과·44건 제외, Vitest 2,563건, E2E 40건, Clippy·생성 일치 PASS. 분리 창 분기에서 실행 화면의 `view` 타입을 잃어 타입 검사와 빌드가 같은 TS2339로 실패했다.
  - 03 `a4f5fe44`에서 주 창 경로 목록을 구분해 타입 추론을 복구했다. 분리 창에 허용하는 경로는 유지했다. 같은 시험의 이전·변경 라우터 대조와 수정 후 타입 검사, 직접 영향 Vitest 42건, 앱 빌드, 실행 화면·분리 창 E2E 3건 PASS. 과제와 PR 전 누적 변경의 보완 검토 승인. 무관한 전체 검사는 반복하지 않았다.
  - 03 첫 후보 `5fc4c83e` [CI 설치본 50518119829](https://github.com/jihoon22-lee/devbox/actions/runs/50518119829) 기본 9/9 PASS(`5fc4c83e-0a5a88be`, 첫 표시 2,756ms·설정 복구 시 1,529ms 각 1회). 별도 `5fc4c83e-c4f5d824` DRAFT는 첫 확인 전 중단해 FAIL, 나머지 5건 PASS. 양쪽 정리 각 9/9 PASS, 임시 디버그 포트 닫힘·잔여 0개·운영 불변.
  - 03 `9c998587`에서 확인 중단 단계와 고정 사유만 남기는 부가 진단을 보완했다. 창·포트 소유권과 사용자 입력 감지, 11개 성공 조건 유지. 하네스 관련 42건·화면 모의 4건·PowerShell 및 JS 구문 PASS. 화면 모의는 React act 경고 80건. 작업 폴더에서 검증 도구 직접 호출은 실행 사본 제한으로 중단돼 순수 정적 검사와 별도 실행 사본 검증을 구별한다. 과제 및 PR 전 누적 변경 재검토 승인.
  - 03 `b6f7260a` [CI 50521450296](https://github.com/jihoon22-lee/devbox/actions/runs/50521450296)의 별도 `b6f7260a-f0ee6900`에서 첫 입력 전 주 창 과거 활성화 검사로 DRAFT 중지(FAIL). 나머지 5건·정리 9/9 PASS, 포트 닫힘·잔여 0개·운영 불변. 이 후보의 기본 9건은 NOT_RUN. 격리 Chromium 156에서 호스트의 스크립트 평가로도 입력 없이 활성화 상태가 바뀌었다. 클릭·키보드·문자 입력·터치는 신뢰 이벤트와 횟수가 함께 변했다. 실제 Windows의 활성화 원인은 단정하지 않는다.
  - 03 `3feb4854`에서 승인된 DRAFT 전용 설치본 실행에만 새 문서 생성 시점부터 입력 감시를 추가했다. 초기 비활성·신뢰 입력 횟수·다른 창의 최신 응답을 확인하고, 사용자 입력이나 근거 누락 때 중지한다. 창 간 전달은 비동기다. 원문·키·좌표를 기록하지 않는다. Rust 3건·하네스 43건·등록 모의 9건 PASS. 격리 브라우저의 정상 흐름 2개는 각 16단계 완료. 같은 창·다른 창 입력 32건과 이상 상태 28건 모두 중지.
  - 03 과제 검토에서 포트 계산이 실행 식별자와 임시 자료의 소유 표식을 혼동한 오류를 확인해 고쳤다. 세션·경로·승인을 대조한다. 보완 후 하네스 37건, Python 모의 10건, PowerShell 사전 검사 대조 2건 및 차단 23건 PASS. 모의 도구의 경로·초기화 오류와 WSL 연동 시간 초과가 있어 이를 구분해 다시 확인했다. 과제 재검토 승인.
  - 03 누적 검토에서 노트 창이 로딩 중이면 오탐할 수 있는 경합을 발견했다. `8a0624f6`에서 처음 나타난 문서 루트를 고정해 로딩 중인 실제 문서와 교체된 문서를 구별했다. 격리 Chromium에서 스크립트 로딩을 지연했을 때 정상 실행 0/2 → 2/2. 입력·문서 교체·프레임 삽입 5/5 중단. 보완 후 하네스 17건, 독립 합성 대조 100건 PASS. 보완 과제 및 누적 변경 독립 재검토 승인.
  - 03 Windows 실행 사본 76개 파일을 원본과 대조하고 갱신 후 실행 사본 시험 340건 PASS·실물 자료 전용 1건 제외. 설치 파일과 영수증은 실제 CI 자료로 별도 대조했다.
  - 03 코드 `746363c2` [CI 설치본 50526755677](https://github.com/jihoon22-lee/devbox/actions/runs/50526755677), Windows `accept` 신규 설치 `746363c2-44b9efc8` 9/9 PASS, 첫 데이터 표시 2,194ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 1,401ms(별도 관측 1회). 별도 승인한 설치본 `746363c2-95780ecb` DRAFT 포함 6/6·정리 9/9 PASS, 디버그 포트 닫힘·잔여 0개·운영 불변. 계측 시작 시간은 제외. 추가 입력 뒤 재확인과 초안 유지·취소, 노트 편집기에 보낸 합성 Ctrl+6으로 주 창만 도구로 이동 등 11개 확인. 실제 키보드·업데이트 설치 NOT_RUN.
  - 03 [#742](https://github.com/jihoon22-lee/devbox/pull/742) 첫 CI 543초 PASS. 개설 후 10분간 자동 요약이 없어 자동 검토는 NOT_RUN(꺼짐). 독립 PR 코드·보안 검토 1회에서 API 저장 응답이 끊어지면 초안을 확인 없이 버릴 수 있는 차단 지적 1건을 받았다. 첫 후보 근거는 `v105/03/before-742-repair`, `v105/fresh03-746363c2`, `v105/draft03-746363c2`에 보관했다.
  - 03 `3b09c006`에서 API 요청·환경의 저장 중 상태와 불명 결과를 메모리에 표시한다. 같은 이름으로 다시 저장할 때 최초 경로를 확인해 중복 생성과 검토 처리를 방지한다. 사용자가 다른 이름을 선택하는 동작은 유지한다. 저장이나 열기가 끝나기 전에 바뀐 입력은 이전 확인으로 닫거나 덮지 않는다.
  - 03 `746363c2`의 CI Linux 데몬을 임시 자료에만 연결했다. 파일 쓰기 후 화면 쪽에 응답을 주지 않는 시험과 정상 대조 등 각 판 480건. 변경 중 원래 값으로 되돌린 뒤 미승인 종료 허용 200/200 → 0/200, 같은 이름 재시도 시 중복 생성 80/80 → 0/80. 전송 전 유실도 불명으로 보아 40/40건에 확인을 요구했다. 데몬·소켓·임시 폴더 정리 PASS.
  - 03 첫 보완본에서 다른 열린 탭과 저장 경로가 겹치면 미승인 입력이 사라지는 경우, 지연된 읽기로 미검토 요청에 이전 확인이 적용되는 경우, 원본과 같은 경로로 생성한 파일의 중복을 확인했다. 외부 삭제 조합과 읽기 순서를 바꾼 화면 모의 140건에서 탭 손실 40 → 0건, 의도하지 않은 검토 기록 12 → 0건, 추가 중복 12 → 0건. 송신 0건.
  - 03 보완 전 신규 15건 및 오래된 확인 2건 실패, 첫 보완 후 경로·순서 관련 7건과 이름 입력 중 자료 교체 1건 추가 실패. 수정 후 API 21파일 222건(신규 42건·기존 180건), 대상 8파일 타입과 Biome 검사 PASS. 기존 화면 시험의 React act 경고 13건. 독립 대조 32건 PASS. 확인 도중 송신 상태만 바뀐 경우에도 저장을 다시 눌러야 할 수 있다. PR 재현 6건 PASS. 보완 과제 독립 검토 승인. Windows에서 쓰기 응답 유실 주입은 NOT_RUN.
  - 03 API 보완판 `529f4cba`의 [PR CI 50532927648](https://github.com/jihoon22-lee/devbox/actions/runs/50532927648)에서 Rust 포트 시험 1건 FAIL(`AddrInUse`). 화면·E2E·Windows 검사는 통과했다. [설치본 빌드 50532921277](https://github.com/jihoon22-lee/devbox/actions/runs/50532921277)는 PASS, 이 후보의 Windows 실기는 NOT_RUN. 최종 변경 SHA로 진행한다.
  - 03 `662d74a1`에서 사용 가능 여부를 확인하고 포트를 다시 열던 시험을 보완했다. 기존 시험의 틈에 별도 소유 리스너로 같은 실패를 재현했다. CI의 선점 주체는 미확인이다. 이제 처음 확보한 열 개 중 네 번째 리스너를 유지한다. 제품 코드 불변. 대상 1건·두 프로세스씩 50회 모두 100/100 PASS. 앞 세 포트만 확인하는 오류를 넣은 모형은 예상대로 실패했다. 대상 형식 검사·독립 과제 검토 승인.
  - 03 코드 `6fc29353` [CI 설치본 50534510113](https://github.com/jihoon22-lee/devbox/actions/runs/50534510113), Windows `accept` 신규 설치 `6fc29353-b67fe468` 9/9 PASS, 첫 데이터 표시 2,548ms(1회). 정리 9/9 PASS, 잔여 0개·운영 불변. 설정 오류 복구 C1의 단순 재실행 첫 표시는 1,920ms(별도 관측 1회). 별도 승인한 설치본 `6fc29353-1b6cc69e` DRAFT 포함 6/6·정리 9/9 PASS, 디버그 포트 닫힘·잔여 0개·운영 불변. 계측 시작 시간은 제외. 추가 입력 뒤 재확인과 초안 유지·취소, 노트 편집기에 보낸 합성 Ctrl+6으로 주 창만 도구로 이동 등 11개 확인. 실제 키보드·업데이트 설치 NOT_RUN.
  - 03 같은 PR의 수정 코드 `6fc29353` 필수 CI·E2E 628초 PASS. 이후 결과 기록은 문서 전용으로 확인한다.
  - 03 PR 후 기준판과 확인창 대조를 추가했다. 확인 후 재편집에도 이전 승인으로 종료 요청 100/100 → 0/100, 첫 보고 유실·다음 글자 입력 뒤 초안 경고 누락 100/100 → 0/100. 초안 불변이면 두 판 모두 정상 요청 100/100. 실제 화면 코드·모의 통신 기준이다.
  - [#742](https://github.com/jihoon22-lee/devbox/pull/742) 개설 후 10분 동안 자동 검토 요약이 없어 자동 검토는 NOT_RUN(꺼짐)이다. PR 독립 코드·보안 검토 1회에서 API 저장 응답 유실에 따른 초안 손실 지적 1건을 받았다. 별도 과제 검토에서 확인한 탭 충돌·늦은 읽기·중복 생성도 보완해 재검토 승인을 받았다. 기존 포트 시험의 선점 경합도 재현해 시험만 고쳤고 독립 검토와 100회 대조가 통과했다. API 보완판의 Linux 저장소 연동 480건과 화면 대조 140건, 최종 코드의 Windows 일반 9건·별도 초안 6건, 정리 각 9건이 통과했다. 남은 지적과 이월은 0건이다. 필수 CI·E2E PASS(최종 CI 639초), `a6ac3169` 병합.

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
| 2026-12-16 | Codex · 독립 검토 | 10단계 로컬 성능 진단. 브랜치 3건 및 명령 목록 시험 1건 수정, 설치·성능 탭 대조·정리 PASS. 상세 근거 `devbox-verification/v104/{10,fresh10,perf10}`. | `feat/local-performance` PR 검토와 필수 CI 후 릴리스 전용 PR. |
| 2026-12-16 | Codex · 독립 검토 | 1.0.4 버전·고지와 10개 PR 수치 확인. `d3ea3a8d` 브랜치 검토·전체 검사 통과. | `release/1.0.4`의 필수 CI·검토 후 main 수용, 태그·운영 배포, 기록과 정리. |
| 2026-12-16 | Codex · 독립 검토 | 1.0.4 정식 공개·운영 1.0.1→1.0.4 업데이트, 설치본과 데몬 해시·백업·트레이 확인. 중간 설치본 17세트 제거. | `docs/record-v1.0.4`의 독립 검토 승인. 기록 병합 뒤 전용 자원 정리, 추가 구현은 새 사용자 지시 기준. |
| 2026-12-19 | Codex · 독립 검토 | 안정화 01 정리 중 편집 12/12 보존, 무시 파일 보호와 재시도 안내 | `15c98f17` WSL CL1·CL2, Windows 수용과 정리 각 9/9 PASS. PR 뒤 편집권 인계 검증. |
| 2026-12-19 | Codex · 독립 검토 | 안정화 02 편집권 인계와 종료 확인 보호 580건·개발 도구 패치 | `34cb94ab` 전체 검사 CLI 2건·E2E 1건 FAIL 후 관련 8건·1건 PASS, Windows 수용과 정리 각 9/9 PASS. 다음은 종료·업데이트 보호. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 02 PR 검토 보완 · 초안 연동 780/780 PASS | `655982a8` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 최종 문서 커밋 후 PR 필수 검사 확인, 다음은 03 종료 보호. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 03 빠른 캡처 종료·업데이트 보호와 분리 창 탐색 | `746363c2` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 별도 초안 보호 6/6 PASS. PR 검토 뒤 04 빠른 열기 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 03 PR 검토 보완 · API 응답 유실과 재시도 연동 480/480 PASS | `6fc29353` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 별도 초안 보호 6/6 PASS. PR 필수 검사 뒤 04 빠른 열기 검증. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 04 빠른 열기 검색 결과·문서 키·추천 정확도 | `507b3dfb` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 04 PR의 필수 검사·검토와 05의 통합을 확인한다. |
| 2026-12-20 | Codex · 독립 검토 | 안정화 04 PR 보완 · 검색 범위와 편집기·목록 선택, 로그 시험 | `ddadfb7b` Windows 수용과 정리 각 9/9 PASS. 운영 불변. 같은 PR의 최종 필수 검사 확인 후 05 알림 복구 통합. |
