# 진행 원장

devbox의 진행 상태를 적는 **유일한 원장**이다. 계획 문서의 체크박스와 상태 줄은 보조다. 세션을 시작하고 끝낼 때 [CONVENTIONS §11](../CONVENTIONS.md#11-기록과-인계)대로 이 파일을 읽고 고친다.

## 0. 읽는 법

- 이 파일은 지금 상태만 적고 **200줄을 넘기지 않는다**(사용자 결정 4, S8-2). 줄이기 전 전문(S0–S8-0의 결정 표·과제 기록·계획 대비 편차·세션 기록)과 끝난 계획은 [docs/history.md](history.md)의 고정 링크로 본다. 지난 결과·근거 경로·Ruling은 거기서 찾는다.
- 구성: 0 읽는 법 · 1 현재 위치 · 2 열린 결정 · 3 1.0.0 공개 게이트 · 4 열린 후속 · 5 유효한 결정 · 6 근거 보관 · 7 최근 세션.
- 이 파일은 PR과 함께 main에 들어간다. 작업 중인 브랜치가 있으면 **그 브랜치의 이 파일이 더 최신**이다(CONVENTIONS §11 세션 시작 2).
- 판정은 PASS·FAIL·NOT_RUN이다. 실행하지 않은 확인은 PASS로 쓰지 않는다. 결과는 그 결과를 낸 source SHA의 것이다.
- 날짜는 `YYYY-MM-DD`, 시각은 KST다. 근거 경로 `devbox-verification/…`은 이 PC에만 있다(§6).
- **세션 규칙:** 세션이 끝날 때 §7에 한 줄을 더하고 최근 10줄만 남긴다. 밀려난 줄은 이 파일의 git 이력에 남는다. 이 규칙이 "오래된 줄은 지우지 않는다"를 대신한다(근거: 결정 4).

## 1. 현재 위치

### v1.1.0 개발 · 2026-12-23

- 사용자가 2026-12-23에 계획 문서(PR01, DOC-01)의 병합과 PR02부터의 개발 시작을 지시했다. 순서와 범위는 [로드맵](superpowers/plans/2026-12-23-devbox-v1.1.0/00-roadmap.md)이 정한다. 2026-12-24에 계획을 끝까지 진행하고 v1.1.0의 태그 전송, 정식 공개와 이 PC의 운영 배포까지 마치라고 지시했다(승인은 v1.1.0에만, 계획한 수용과 검사가 통과한 뒤에 적용한다). 계획과 달라 확인이 필요한 점은 신중히 검토해 프로젝트의 본질에 맞게 정하고 끝에 보고한다.
- PR01(DOC-01)은 2026-12-23에 [#752](https://github.com/jihoon22-lee/devbox/pull/752)로 병합했다(`4e186d53`).
- PR02(TM-01, 프로젝트 독립 터미널)는 2026-12-24에 [#758](https://github.com/jihoon22-lee/devbox/pull/758)로 병합했다(`004aa4aa`). 이슈 [#753](https://github.com/jihoon22-lee/devbox/issues/753), 과제는 [상세화](superpowers/plans/2026-12-23-devbox-v1.1.0/03-workspace-terminal.md)의 Task 2.0–2.15다. 검토, 측정과 고친 오류의 전문은 [PR #758](https://github.com/jihoon22-lee/devbox/pull/758)과 `8b56f541`의 이 파일에 있다.
  - 새 셸이 첫 입력을 받을 때까지 p50 257 ms·p95 351 ms(바꾸기 전 211–216·247–367 ms), PC가 바쁠 때 p95 942 ms. 목표는 p95 1초다. 터미널 시험은 tmux 3.2a·3.4·3.5a·3.6a에서 모두 통과했다.
  - Windows 수용(`accept`, 소스 `2568d14e`) 13가지 모두 PASS(실행 `c84ed508`·`7c16fc32`·`bc85658c`·`244488ea`). 앞 후보의 UP1은 첫 실행(`f3604151`)에서 FAIL이었다: WSL 커널에 연속 메모리가 없어 앱이 WSL에 연결하지 못했다. 앱이 스스로 다시 부르는 일은 PR16에서 다룬다.
- PR03(WS-01, 프로젝트 없는 작업 위치)은 2026-12-24에 [#759](https://github.com/jihoon22-lee/devbox/pull/759)로 병합했다(`2bf57232`). 이슈 [#754](https://github.com/jihoon22-lee/devbox/issues/754), 과제는 [상세화](superpowers/plans/2026-12-23-devbox-v1.1.0/03-workspace-terminal.md)의 Task 3.1–3.14다. 전문은 [PR #759](https://github.com/jihoon22-lee/devbox/pull/759)와 `8b56f541`의 이 파일에 있다.
  - 등록하지 않은 폴더에서 새 작업까지 3번(바꾸기 전 10번), 만들어지는 프로젝트 없음. DB는 스키마 4다. 옮긴 뒤에는 1.0.5로 열 수 없다.
  - Windows 수용(`accept`, 소스 `c56d5bfc`) 모두 PASS(실행 `f56a270a`·`81435521`·`6e672a78`·`b7292dcb`). DRAFT의 첫 실행(`b7ce3022`)은 PR02 때와 같은 까닭으로 FAIL이었다.
  - 남은 한계: 작업 폴더를 지우기 전의 "쓰는 중" 확인은 두 번째 확인과 지우는 순간 사이에 들어온 프로그램, 편집기와 Windows 프로그램이 연 폴더, 셸 뒤에서 도는 프로그램의 폴더를 보지 못한다. 1.0.5부터의 오류(프로젝트의 `.git`이 없거나 커밋이 없으면 작업을 끝낼 수 없음)는 이슈 [#760](https://github.com/jihoon22-lee/devbox/issues/760)이다.
- PR04(UI-01, 공통 탭과 분할)는 2026-12-24에 [#761](https://github.com/jihoon22-lee/devbox/pull/761)로 병합했다(`8b56f541`). 이슈 [#756](https://github.com/jihoon22-lee/devbox/issues/756)·[#757](https://github.com/jihoon22-lee/devbox/issues/757), 과제는 [상세화](superpowers/plans/2026-12-23-devbox-v1.1.0/tasks/pr04-ui-01.md)의 Task 4.0–4.19다.
  - 셸, 에이전트 작업, 노트, 코드, 실행 로그를 한 탭 줄에 열고 칸으로 나눈다. 두 작업을 나란히 보기는 마우스 3번이나 키 13번, 실행과 문서를 두 칸에 두기는 마우스 5번이나 키 15번이다(1.0.5에서는 할 수 없음). 마우스 횟수는 화면에서 센 것이고 키 횟수는 브라우저 시험으로 확인했다.
  - 열린 탭으로 바꿀 때 내용이 그려지기까지(브라우저 시험, 개발용 빌드, 전과 후를 번갈아 30회씩 3세트, p95의 중앙값): 로그 1,632 → 72 ms, 노트 92 → 62 ms, 셸 181 → 214 ms, 에이전트 189 → 202 ms. p50은 로그 1,183 → 56 ms, 노트 63 → 49 ms, 셸 152 → 165 ms, 에이전트 163 → 147 ms다. 셸과 에이전트는 목표 100 ms에 못 미친다. 배포용 빌드에서 다시 재고 줄이는 일은 PR17(PF-01)에서 한다. 첫 "전" 세트를 잴 때 PC가 바빴다(부하 17).
  - 과제마다 구현과 검토를 나눴다. 저장하지 않은 글이 걸린 과제(4.14·4.15 등)는 고친 뒤 다시 검토했다. 브랜치 전체 검토(`2dc2dbfd`)는 차단 0건, 중요 0건, 사소 5건이었고 모아 둔 사소한 점과 함께 열 가지를 한 번에 고쳤다(`132726fa`).
  - 검사(`fac0cf8f`): 로컬 전체 검사(`pnpm check`)에서 형식, 정적 검사, clippy, 생성물, 빌드와 브라우저 시험 66개(통과 64, 건너뜀 2)가 통과했다. PC가 바쁠 때 시간 제한이나 환경에 걸린 시험 5개(Rust 2개, 앱 3개)는 실패했고, 따로 다시 돌려 모두 통과했다. CI [51552467161](https://github.com/jihoon22-lee/devbox/actions/runs/51552467161)과 Windows 빌드 [51552471652](https://github.com/jihoon22-lee/devbox/actions/runs/51552471652) 성공. 앞 커밋의 CI [51549226246](https://github.com/jihoon22-lee/devbox/actions/runs/51549226246)은 브라우저 시험 하나가 이름이 비슷한 단추 넷을 함께 찾아 실패했고, 찾는 조건을 좁혔다. PR 검토 뒤의 고침(`115f4d81`)은 앱 시험 전체 1,872개, 직접 영향받는 Rust 시험과 브라우저 시험 66개(통과 64, 건너뜀 2)로 확인했고 CI [51574806223](https://github.com/jihoon22-lee/devbox/actions/runs/51574806223)과 Windows 빌드 [51574799262](https://github.com/jihoon22-lee/devbox/actions/runs/51574799262)가 성공했다.
  - Windows 수용(`accept`, 소스 `115f4d81`): 업데이트 UP1·UP2, 새 설치 A1·A2·W1-AB·W1-G·N1-ACCEPT·C1, 초안 보호 DRAFT, 터미널 응답 SC10(입력 왕복 p95 3.9 ms, 출력 중 p95 9.9 ms), 정리 A6·A7과 운영 불변 M4 모두 첫 실행에서 PASS(실행 `0b29505a`·`733b517d`·`d907d50b`·`9fac5f80`). PR 검토 전의 후보 `fac0cf8f`에서도 같은 항목이 모두 첫 실행에서 PASS였다(`0ed65893`·`3116d6e4`·`bc60fbdc`·`9d05510a`).
  - [PR #761](https://github.com/jihoon22-lee/devbox/pull/761)의 자동 리뷰는 연 뒤 10분 안에 반응이 없어 NOT_RUN(꺼짐)이다. 독립 코드·보안 검토를 한 번 했다(`49b61760`): 차단 1건(떼어 낸 창과 메인 창이 보내지 않은 지시를 서로 지우거나 두 번 보낼 수 있음, 1.0.5부터 있던 오류), 중요 0건, 사소 4건. 같은 PR의 첫 CI [51567101556](https://github.com/jihoon22-lee/devbox/actions/runs/51567101556)은 시험용 저장소에서 Git 2.56의 뒷정리가 끼어들어 시험 하나가 실패했다. 여섯 가지를 모두 고쳤다(`115f4d81`). 실제 창 두 개로 해 보는 확인은 NOT_RUN이고 PR17에 넣는다.
  - 설치본 화면에서 직접 해 보는 확인은 NOT_RUN이고 PR17의 실사용 확인에 넣는다: 셸 안에서 Ctrl+Tab과 Ctrl+Alt+화살표, 노트와 탭 끌기, 탐색기에서 끌어온 파일의 거절, 한글을 조합하는 중의 칸 이동, UI 배율 150%, 오른쪽 단추를 누르는 차례, 메뉴 키와 Shift+F10.
  - 남은 한계: 아래쪽 셸이 준비되기 전에 이미 활성인 칸을 누르면, 그 셸에 첫 글자를 친 때부터 활성으로 센다. 브라우저 시험이 [설계 §11](01-design.md)의 "40개 이하"를 넘는다(66개, CI에서 5분 30초).
- PR05(AG-01, 통합 대화 기반과 Codex)는 2026-12-25에 [#768](https://github.com/jihoon22-lee/devbox/pull/768)로 병합했다(`2aa3289b`). 이슈 [#755](https://github.com/jihoon22-lee/devbox/issues/755), 과제는 [상세화](superpowers/plans/2026-12-23-devbox-v1.1.0/tasks/pr05-ag-01.md)의 Task 5.0–5.20이다.
  - 에이전트 작업을 셸 대신 대화로 시작한다. 도구는 데몬과 따로 사는 작은 호스트 프로세스 안에서 돌아, 앱을 닫거나 데몬이 다시 시작돼도 이어진다. 지시 예약, 승인과 질문 카드, 중단, 끝내기, 이어서 하기와 최소 대화 화면이 들어갔다. 첫 도구는 Codex이고, 공통 규약(이벤트, 요청 카드, 전달 확인)은 PR07–PR09가 그대로 쓴다.
  - 지키는 것: 지시 하나는 많아야 한 번 나간다. 전달됐는지 모르면 "전달 확인 안 됨"으로 두고 사용자가 정한다. 승인은 화면에 전부 보인 것에만 통한다. 도구가 띄워 둔 프로그램은 끝내기 전에 이름을 보이고 묻는다.
  - DB는 스키마 5다. 옮긴 뒤에는 1.0.5로 열 수 없다. 옮기기 전의 사본에서 되돌리는 방법을 [안내서](guide.md)에 적었고, 실제 1.0.5 실행 파일로 되돌리는 시험을 넣었다.
  - 쉬는 도구 끄기는 넣었지만 Codex는 다시 열기를 실제 계정으로 확인하기 전이라 끄지 않는다(PR17에서 확인한 뒤 켠다).
  - 과제마다 구현과 검토를 나눴다. 승인, 전달, 저장과 이전이 걸린 과제는 고친 뒤 다시 검토했다. 브랜치 전체 검토는 둘로 나눠 했다(`88634c20`): 차단 0건, 중요 1건(이유가 사라진 뒤에도 예약한 지시가 멈춘 채 남음), 사소 8건. 모아 둔 점과 함께 열 가지를 한 번에 고치고 그 수정만 다시 검토했다(`efd7a6ae`, 모두 해결, 새 사소 2건).
  - 검사: CI [51620370221](https://github.com/jihoon22-lee/devbox/actions/runs/51620370221)과 Windows 빌드 [51620376216](https://github.com/jihoon22-lee/devbox/actions/runs/51620376216) 성공(`9d5f337a`). 전체 검사는 CI의 것이다. 이 PC의 전체 검사는 같은 검사가 겹쳐 Rust 시험 1,599개를 통과한 뒤 멈췄다(실패 0, 나머지는 이 PC에서 NOT_RUN). 앞 후보 `efd7a6ae`의 CI [51618030031](https://github.com/jihoon22-lee/devbox/actions/runs/51618030031)은 시험용 유닛이 CI의 `XDG_CONFIG_HOME`을 물려받아 시험 하나가 실패했고, 시험을 고쳤다(`12046bec`).
  - Windows 수용(`accept`, 소스 `9d5f337a`): 업데이트 UP1·UP2, 새 설치 A1·A2·W1-AB·W1-G·N1-ACCEPT·C1, 초안 보호 DRAFT, 터미널 응답 SC10(입력 왕복 p95 5.0 ms, 출력 중 p95 4.6 ms), 정리 A6·A7과 운영 불변 M4 모두 첫 실행에서 PASS(실행 `766ea4c9`·`a71c19fb`·`a583535e`·`73a30577`).
  - PR 검토: 자동 리뷰는 11분 안에 오지 않아 NOT_RUN(꺼짐)이다. 독립 코드·보안 검토 한 번(9d5f337a): 차단 0건, 중요 0건, 사소 1건. 답을 잃은 지시를 100줄 넘게 지난 뒤 같은 글로 다시 보내면 이미 보낸 것으로 다룰 수 있다. 입력창을 다시 만드는 PR06에서 고친다.
  - 설치본 화면에서 하는 확인은 NOT_RUN이고 PR17의 실사용 확인에 넣는다: 실제 Codex 계정으로 하는 대화(모델 호출), 설치본의 대화 화면, Windows 알림에서 요청으로 가기, 완전히 가려진 창의 승인 카드, 실제 설치본에서 1.0.5로 되돌리기.
  - 남은 한계: 도구가 두 번의 10초 대기를 모두 넘겨 살아 있는 경우의 쉬는 끄기, 대화 화면의 긴 기록·Markdown·명령 자동 완성·대화 중 설정 변경은 PR06에서 다룬다.
- PR06(UX-01, 대화 화면)은 2026-12-25에 [#771](https://github.com/jihoon22-lee/devbox/pull/771)로 병합했다(`f35505d3`). 이슈 [#763](https://github.com/jihoon22-lee/devbox/issues/763), 과제는 [상세화](superpowers/plans/2026-12-23-devbox-v1.1.0/tasks/pr06-ux-01.md)의 Task 6.0–6.19다.
  - 답변을 자라는 동안에도 제목·목록·표·코드로 그리고, 긴 대화는 보이는 줄만 그리면서 읽던 자리를 지킨다. 요청 카드, 예약한 지시 고치기, `/` 명령과 `@` 파일 후보, 대화 중 모델·추론·권한 변경, 문맥 사용량과 압축, [Enter로 보내기] 설정이 들어갔다. 도구마다 다른 화면은 없다: PR07–PR09는 자기 도구의 말만 더한다.
  - 지키는 것: 보내지 못한 글은 늘 작성칸, 예약 목록, 확인 안 된 지시 가운데 하나에 있다. 허용은 화면에 0.5초 넘게 그대로 있던 요청에만 통하고, 카드 안에서 스크롤되는 명령은 끝까지 본 뒤에 허용할 수 있다. 넓은 권한은 데몬이 다시 확인한다. 도구의 글은 HTML이 되지 않고 주소와 이미지를 스스로 불러오지 않는다.
  - 측정(개발용 빌드, 조용한 PC, `08e06f37`에서 두 번): 답 넷이 함께 자라는 동안의 입력이 p95 영문 42–43 ms·한글 32 ms다(목표 50 ms, 고치기 전 229·282 ms). 100 KiB로 자라는 답은 데몬이 받은 뒤 보이기까지 p95 71–89 ms이고(목표 100 ms), 표만 있는 답은 155–199 ms로 넘는다. 줄 10,000개의 대화 열기 p50 42–99·p95 80–157 ms(고치기 전 111·178), `/` 후보 p95 46–50 ms, `@` 후보 82–132 ms(첫 번째 240–305 ms), 새 요청이 카드에 p95 163–245 ms·종에 117–151 ms. 대화 탭으로 바꾸기는 p50 83·p95 170 ms라 목표 100 ms를 넘는다(PR17)
  - 비교 과제: 요청이 왔을 때 답하기(B3)는 알림에서 마우스 3번, 목록에서 2번, 키보드로 19번이고 `Ctrl+Shift+J`로는 3번이다. 요청이 생기고 화면에 알려지기까지 중앙값 177 ms, 최대 955 ms. 지시를 예약하고 고쳐 보내기(B4)는 마우스 11번, 키보드 18번이다.
  - 검토: 과제마다 구현과 검토를 나눴다. 브랜치 전체 검토는 둘로 나눠 했다(`4dae8c26`): 차단 0건, 중요 1건, 사소 13건. 완성한 화면 50장에서 찾은 22가지 가운데 18가지를 Task 6.19로 고쳤고 나머지는 PR16에 넣었다. 늦게 들어온 커밋과 수정을 한 번 더 검토했다(`87e03add`): 차단 0건, 중요 1건(배율 150%의 반쪽 칸에서 요청의 단추에 마우스가 닿지 않음), 사소 4건, 모두 고쳤다(`08e06f37`).
  - 검사: CI [51749846404](https://github.com/jihoon22-lee/devbox/actions/runs/51749846404)와 Windows 빌드 [51749851519](https://github.com/jihoon22-lee/devbox/actions/runs/51749851519) 성공(`08e06f37`). 전체 검사는 CI의 것이고, 이 PC에서는 앱 시험 5,895개(`9de3d421`)와 그 뒤에 바뀐 곳의 시험 2,225개를 돌렸다.
  - Windows 수용(`accept`, 소스 `08e06f37`): 업데이트 UP1·UP2, 새 설치 A1·A2·W1-AB·W1-G·N1-ACCEPT·C1, 초안 보호 DRAFT, 터미널 응답 SC10(입력 왕복 p95 20.6 ms, 출력 중 p95 18.8 ms. 한도 25·100 ms), 정리 A6·A7과 운영 불변 M4 모두 첫 실행에서 PASS(실행 `6112d335`·`e1403c66`·`2ddd8492`·`b1422a94`). SC10은 앞 PR들(3.9–8.2 ms)보다 느렸다. 같은 양의 출력도 두 배 걸린 PC 상태였고 이 PR은 터미널을 바꾸지 않았다. PR07의 수용과 PR17에서 다시 잰다.
  - PR 검토: 자동 리뷰는 11분 안에 오지 않아 NOT_RUN(꺼짐)이다. 독립 코드·보안 검토 한 번(`08e06f37`): 차단 0건, 중요 0건, 사소 2건. PR 글에 없는 기능이 적힌 것은 고쳤고, 지금 추론값을 쓸 수 없는 모델로 바꾸는 도중에 끊기면 추론만 "도구 설정대로"가 되는 것은 PR10에서 고친다.
  - 설치본에서 하는 확인은 NOT_RUN이고 PR17에 넣는다: 실제 모델과 하는 대화, Windows 한글 입력기의 실제 키 순서와 한자 고르기, 큰 글 붙이기와 여러 행 복사, 내레이터, 화면 배율과 실제 고대비, Windows 알림을 눌러 요청으로 가기, 최소화·트레이·재시작 뒤의 자리와 멈춘 예약, WebView2에서의 시간.
  - 남은 한계: 아주 긴 답 넷이 함께 자라는 동안의 입력은 목표 50 ms를 지킨다고 보이지 못했고, 1 MiB로 자라는 답의 탭에 돌아오는 데 1.4–4.8초가 걸린다(PR17). 창 둘에서 같은 글을 같은 순간에 예약하면 둘 다 예약될 수 있다. 떼어 낸 창에는 [실행 보기]가 없다. 다시 불러온 뒤 줄 하나가 보이지 않은 일이 한 번 있었고 까닭을 찾지 못했다.
- PR07(AG-02, Claude Code의 대화)은 구현과 검토를 마쳤다. Windows 수용은 SC10만 FAIL이고 나머지는 PASS다(브랜치 `feat/claude-chats`, [#773](https://github.com/jihoon22-lee/devbox/pull/773)). 이슈 [#772](https://github.com/jihoon22-lee/devbox/issues/772), 과제는 [상세화](superpowers/plans/2026-12-23-devbox-v1.1.0/tasks/pr07-ag-02.md)의 Task 7.0–7.9다.
  - Claude Code 2.1.357 이상을 Codex와 같은 화면에서 대화로 쓴다. 폴더의 설정 파일을 열기 전에 묻고, 대화 도중에 생긴 설정은 다시 열 때까지 쓰지 않는다. 시험은 모두 고정 자료와 가짜 도구로 했다. 실제 `claude`와 모델은 부르지 않았다.
  - 여는 시간과 메모리: 가짜 도구로만 쟀다(이 PC, 개발 빌드, 다른 빌드가 도는 중, 20번). 시작 요청부터 도구가 열릴 때까지 p50 183 ms·p95 294 ms, 첫 답이 끝날 때까지 p50 204 ms·p95 318 ms다. 대화 하나에 Devbox가 더 쓰는 메모리는 약 12 MiB다(호스트 프로세스). 같은 방법으로 가짜 Codex는 140 ms·210 ms, 약 12 MiB다. 실제 Claude Code가 여는 시간과 쓰는 메모리는 NOT_RUN이다.
  - **실제 도구와 로그인으로만 확인할 것**은 모두 NOT_RUN이고 PR17에서 한다. 자세한 목록은 상세화의 같은 이름의 절에 있다.
    - 로그인: 구독 로그인, 만료된 로그인, 다른 계정, 사용량 한도. 아무도 정하지 않았는데 자동 안전 검사로 열리는지. 그 검사를 쓸 수 있는 계정에서 계획 모드의 명령을 묻는지.
    - 이어 열기: 새 대화 → 후속 지시 → 도구를 끈 뒤 같은 대화 다시 열기. 그때까지 쉬는 Claude Code를 끄지 않는다.
    - 실제 모델: 스스로 하는 질문·계획·하위 작업·예약·스킬. 문맥의 크기, 압축, 캐시의 수. 대신 쓴 모델이 다음 답에도 남는지. 모르는 모델의 오류 글.
    - 오래 걸리는 것: 몇 시간 열어 둔 승인과 질문. MCP 서버의 로그인과 입력 폼. 가끔 5초 걸리는 시작. 설정과 플러그인이 많을 때의 여는 시간.
    - 본 적 없는 것: 안내에만 있는 줄의 종류. 압축이나 명령이 도는 동안 도구가 말하는 상태와 글 조각. 2.1.357보다 새 버전, 특히 대화 도중에 생긴 설정을 막는지.
  - 검토: 과제마다 구현과 검토를 나눴다. 브랜치 전체 검토는 둘로 나눠 했다: 차단 0건, 중요 1건(프로필의 명령이 `--add-dir`로 더한 폴더의 스킬·명령·에이전트를 묻지 않음), 사소 8건, 모두 고쳤다(`71c7585f`).
  - 검사: CI [51809757095](https://github.com/jihoon22-lee/devbox/actions/runs/51809757095) 성공(`e829a069`), Windows 빌드 [51806939026](https://github.com/jihoon22-lee/devbox/actions/runs/51806939026) 성공(`24aa3da9`. 차이는 브라우저 시험 하나의 줄뿐). 전체 검사는 CI의 것이다. 이 PC에서는 바뀐 곳의 시험과 브라우저 여정 셋(전달·설정·키보드)을 가짜 Claude Code로 돌렸다.
  - Windows 수용(`accept`, 소스 `24aa3da9`): 업데이트 UP1·UP2(`2e4bb83a`), 새 설치 A1·A2·W1-AB·W1-G·N1-ACCEPT·C1(`0499341b`), 초안 보호 DRAFT(`0e430abd`), 정리 A6·A7과 운영 불변 M4 PASS. 업데이트의 첫 실행 `1431aac7`은 다른 빌드와 겹쳐 600초 안에 끝나지 않아 FAIL이다. **SC10은 FAIL**(`b41f56cc`, 키 응답 p95 36.6 ms, 한도 25 ms. 앞의 빌드 `4c8f9046`도 세 번 FAIL). 같은 때 통과했던 PR05의 빌드도 두 번에 한 번 FAIL이고 Windows `wslhost.exe`가 CPU 코어 여섯 개를 쓰고 있었다. 태그 전에 다시 통과해야 한다.
  - PR 검토: 자동 리뷰: 꺼짐(NOT_RUN). 독립 코드·보안 검토 한 번: 차단 1건, 중요 5건, 사소 3건. 고친 뒤의 확인에서 나온 것까지 세 차례에 모두 고쳤다(`4c8f9046`). 큰 것은 프로필의 명령이 작업 폴더에 든 프로그램을 대신 실행할 수 있던 것(그런 명령은 이제 터미널에서만 쓴다), 답을 잃은 카드가 옮긴 뒤 사라지던 것, 노트북 칸 지우기가 허용 카드로 보이던 것이다.
- 설치된 Windows 앱에서 끌어 놓기(노트 이동, 코드 탭 나누기)가 되지 않던 원인은 Tauri의 기본 끌어 놓기 처리가 WebView2의 처리를 대신하는 것으로 보고 PR04에서 껐다(소스로 확인, 실기 NOT_RUN, 이슈 [#757](https://github.com/jihoon22-lee/devbox/issues/757)).
- [변경 설계](superpowers/plans/2026-12-23-devbox-v1.1.0/02-architecture.md)에 프로젝트 선택 해제, 활성 탭 폴더 우선, 공통 분할, 하네스 6종 통합 대화, 선택적 이전 대화 가져오기와 대화별 위임, 이 PC·WSL 운영, Markdown 페이지 표·보드의 기준을 정리했다.
- 문서 독립 검토에서 위임 재개 시 동시 한도, 승인·설정 요청 주체, 실행 이력 조회 범위, 오프라인 편집 보존, 합성 보관함과 프로젝트 미연결 표기 등 6개 지적을 반영했다. 과제 검토 뒤 브랜치 전체 독립 검토에서 추가로 수정할 중대한 불일치가 없음을 확인했다.
- Claude Code로 두 번째 검토를 했다. 코드, 설치된 CLI와 공식 문서에 대조해 연결 조건을 고쳤다: OMP의 `rpc-ui`, Codex의 `config` 전달과 `-c` 폐기 예정, ACP 질문 양식과 실행 중 지시의 차이. 기존 기준에 필요한 세 가지를 더했다: 실행 프로세스의 통신 버전, Claude Code의 중단·수락 확인, PR별 상세화 과제. 별도 하위 에이전트 검토의 지적 8건을 원문과 코드로 확인해 반영했다.
- 그 검토에서 물은 네 가지에 사용자가 답해(§5) 문서에 반영했다. PR은 19개가 됐다. 프로젝트 없는 에이전트(WS-01)가 PR03, 공통 탭(UI-01)이 PR04, 대화 화면의 핵심(UX-01)이 Codex 바로 뒤 PR06이고, 나머지 대화 기능은 새 ID UX-02(PR10)다. 행의 속성은 `이름: 값`으로 저장한다. 추가 기능 일곱 가지의 실패 시험, 도구별 연결 방법과 수용 항목을 담당 문서에 넣었다.
- 그 변경을 별도 하위 에이전트가 검토해 12건을 지적했고, 고친 뒤 다시 검토해 남은 6건을 더 찾았다. 코드·공식 문서와 대조해 모두 반영했다. 주요 내용은 다시 열 때 배경 서버가 꺼지는 문제와 지시가 저절로 다시 나가는 문제, 보관 기간을 이 PC의 DB에 두는 것, 속성의 따옴표 규칙, 전용 폴더의 위치(`~/devbox-work`), 폴더 보기의 Git 조회 방법, 써 보기 설치본의 보관함 분리다. Git 조회는 임시 저장소에서 지금의 `git diff --name-status`가 색인을 고치고 hook과 하위 모듈의 필터를 실행하는 것을 재현한 뒤, 필터·hook·받아 오기가 실행되지 않는 명령으로 바꿨다(Git 2.53.0).
- 문서 범위·내부 링크·절 제목·요구 ID·과거 원문과 DB 저장 예시 검사, `git diff --check`와 Biome CI PASS. 로컬 검증 도구는 CPU·스레드·우선순위 제한을 적용했고 메모리 cgroup 제한은 미적용이다.
- PR을 열기 전 브랜치 전체를 새 맥락의 하위 에이전트가 검토했다(`96ade088..bb8ca29f`, 앞의 수정 6건 포함). 차단 0건, 중요 6건, 사소 12건이었고 코드·공식 문서와 대조해 모두 반영했다. 주요 내용은 통합 대화를 열기 전의 폴더 신뢰 확인, 다른 작업이나 셸이 쓰는 작업 폴더의 제거 방지, 프로젝트 없는 작업을 끝내는 `agents.close`, 끝난 작업의 [이어서 하기], 도구별로 설정이 적용되는 때, 부모·자식 조건을 PR11에서 연결하는 것이다. 이때 확인한 설치본은 Codex CLI 0.180.0이다.
- [PR #752](https://github.com/jihoon22-lee/devbox/pull/752)의 자동 리뷰는 연 뒤 10분 안에 반응이 없어 NOT_RUN(꺼짐)이다. 독립 코드·보안 검토를 한 번 했다(`96ade088..95ffc147`). 차단 0건, 중요 2건, 사소 7건이었고 코드와 공식 문서로 확인해 모두 반영했다. 중요 2건은 대화를 다시 열 때 폴더 신뢰의 답을 받을 길이 없던 것과, Codex의 `disableImplicitProjectTrust`를 켜면 확인받은 대화도 시작하지 못하는 것이다.
- PR01은 문서 전용이라 제품 시험, Windows 수용과 모델 호출은 NOT_RUN(문서 전용)이다.

### [Devbox v1.0.5 정식 공개](https://github.com/jihoon22-lee/devbox/releases/tag/v1.0.5) · 2026-12-21

- 확인된 최근 공개본은 main `34ec44e9`의 v1.0.5다. 이 PC 한 대에서 앱과 데몬의 1.0.4 → 1.0.5 업데이트를 확인했다. 당시 수용·첫 실패·운영 확인과 복구 제한은 [기록 PR #751 시점 원장 §1](https://github.com/jihoon22-lee/devbox/blob/96ade0880b611f515b72c5291c966069a778ac53/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md#1-현재-위치)에 보관했다.
- 남은 후보는 회차 완료 오판, 대기 판정과 활동 귀속, 빠른 열기 순위 이탈, 검증 시간·동시 부하, CI 경고 및 일부 미실행 Windows 실기다. [안정성 계획](superpowers/plans/2026-12-23-devbox-v1.1.0/10-reliability.md)과 [성능 계획](superpowers/plans/2026-12-23-devbox-v1.1.0/11-performance.md)에서 구분해 다룬다.
- 1.0.5 변환 이후 DB를 1.0.4로 바로 열 수 없다. 이전 전 백업은 그 뒤의 변경을 포함하지 않는다. v1.1.0에서도 업데이트와 복구를 별도로 검증한다.

## 2. 열린 결정

사용자만 정할 수 있는 것이다. 답이 오면 여기서 지우고 §3·§4에 반영한다. 승인 원문과 닫힌 결정은 이전 전문 §2([docs/history.md](history.md))에 있다.

- **① WSL→Windows interop(W1):** 2026-11-06까지(마지막 확인 17:36 KST) `cmd.exe /c ver`가 `UtilAcceptVsock:273: accept4 failed 110`으로 실패했다(VM 전체, 2026-10-21 S2 설치 수용 때와 같은 증상). 멈춘 WSL `Relay` 프로세스가 VMBus relid를 다 쓴 탓이었고, 2026-11-07 사용자가 그 프로세스를 sudo로 끝내 WSL 재시작 없이 돌아왔다(`devbox-verification/s8/interop-diagnosis-2026-11-07-recovery.md`). 메모리 조각화로 다시 끊길 수 있어 Windows 배치마다 VMBus 채널 수와 멈춘 `Relay`를 확인한다. 사용자 지시(2026-11-02): WSL 재시작을 요청하지 않는다(Q0 철회). `70b1b4f6`에서 한 Windows 확인은 §3 1·I1에 있다. W1 (다)(빌드 서버) 자료가 나오면 Fix C의 "사용자 확인 뒤 남은 프로세스 끝내기"를 사용자가 정한다(Ruling 47).
- **③ S7-14 Q6:** opencode는 "This API key has expired…", pi는 모델 "Muse Spark 1.3 Free"의 "Model is unavailable"로 멈췄다(도구 자신의 인증·모델 오류). 에이전트 작업은 셸의 API 키 변수를 받지 않는다([README "에이전트 도구"](../README.md#에이전트-도구)). 사용자가 본인 터미널에서 같은 프롬프트로 재현하는지 확인하기 전에는 원인을 단정하지 않는다(Ruling 87 보정).
- **S5 수용 3·6(2026-10-21, S5-9 수용에만 걸림):** 외부 서비스의 웹훅 수신(LAN 노출·포트 전달·방화벽)과 빠진 도구의 실제 설치(`sudo apt`·`npm -g`·`winget`). 기본안만 확인하고 실제 실행은 사용자 승인 뒤에만 한다(07b).

## 3. 1.0.0 공개 게이트

`v1.0.0`은 2026-11-25에 공개됐다. 아래는 공개 시점의 판정이고, NOT_RUN·FAIL 행은 릴리스 노트에 확인하지 못했거나 목표에 못 미친 것으로 적었다. S8-5에서 사용자에게 제시했다(계획 10 S8-5). 사용자는 2026-11-25에 [ADR 0018](adr/0018-v1-release-gate-and-scope.md)의 조건으로 공개를 승인했다: 코드 후보 `cc704e6f`의 결과를 인정하고, 버전만 바뀐 SHA의 설치 스모크가 통과하면 태그를 만든다. 기록된 판정만 옮기고 올리지 않는다. 사용자는 목록을 모두 직접 실행하지 않고도 승인할 수 있고, 사용자 몫은 결과가 없으면 NOT_RUN이다([07c S6-6c](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/07c-s6-release.md#s6-6c-공개-직전-단-한-번의-명시-승인)). 실측이 미달이면 원인·최소 수정/재측정 또는 명시적 미달·다음 patch 계획을 적고, 근거 없는 목표 완화·측정 생략은 하지 않는다([07c §14 SC 원장](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/07c-s6-release.md#sc별-판정-원장)). `40d97a83-…`·`400a737f-…`·`19cff21e-…`·`70b1b4f6-…`·`cc704e6f-…`는 수용 harness 실행 ID다(§6).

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
| S8-4b-10 업데이트 중 WSL 유지 (Windows) | NOT_RUN | accept 채널에서 tmux 작업이 도는 동안 fixture 업데이트를 실행해, 배포판이 멈추지 않는지(tmux 세션 유지)와 연결 공백 시간을 잰다(계획 10 S8-4b-10, 코드 `70310423`). `70b1b4f6`에서는 harness에 fixture 업데이트 실행이 없어 하지 않았다(2026-11-07). S8-5 0의 SHA에서도 못 하면 공개 질문에 NOT_RUN으로 낸다. 2026-11-25에도 하지 못했다: fixture 업데이트는 accept 빌드에 들어 있지만(`build.rs` `devbox_update_fixture`) 띄우고 [업데이트]를 누르는 검토된 harness 경로가 없다. [ADR 0018](adr/0018-v1-release-gate-and-scope.md) 결정 3: 1.0.0은 미확인으로 공개하고 1.0.1 전에 실행한다. 1.0.1 태그 게이트의 `update` 실행(2026-11-26, `9183f529-16949c91`, §1. 이 표의 판정은 1.0.0 공개 시점 그대로다): 실행기가 유지 연결(`wsl.exe … sleep 900`)을 띄웠고, 같은 tmux 서버의 터미널이 그대로 running, 연결 공백 14.533 s. 시험 도구가 WSL 안에서 돌고 prod 앱도 연결해 있었으므로 유지 연결만으로 배포판이 멈추지 않는지는 확인하지 못했다(NOT_RUN) |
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

열린 후속은 GitHub 이슈로 관리한다(사용자 결정 2026-11-25, [ADR 0018](adr/0018-v1-release-gate-and-scope.md) 결정 5). 여기에는 [차단] 항목과 이슈 링크만 둔다. 2026-11-25에 옮기기 전의 전문은 `a09a9966`의 이 파일 §4에 있고, 그 전의 출처·근거·검토 판정은 [docs/history.md](history.md)가 가리킨다.

- [#657](https://github.com/jihoon22-lee/devbox/issues/657) · [#658](https://github.com/jihoon22-lee/devbox/issues/658) · [#659](https://github.com/jihoon22-lee/devbox/issues/659) · [#663](https://github.com/jihoon22-lee/devbox/issues/663)
- [#667](https://github.com/jihoon22-lee/devbox/issues/667) · [#678](https://github.com/jihoon22-lee/devbox/issues/678) · [#683](https://github.com/jihoon22-lee/devbox/issues/683) · [#760](https://github.com/jihoon22-lee/devbox/issues/760)

## 5. 유효한 결정

- 사용자 결정 1–6(2026-10-27): [계획 10 §1](https://github.com/jihoon22-lee/devbox/blob/a09a9966602249e41bc25df8a094666746718241/docs/superpowers/plans/2026-10-08-devbox-v1/10-s7-s8-release.md#1-사용자-결정-2026-10-27)
- PR 리뷰(결정 5)·릴리스(main에서, 2026-10-26)·브랜치와 커밋: [CONVENTIONS §8](../CONVENTIONS.md#8-git)
- 검증·자원 제한·target 정리(결정 6)·Windows 수용(2026-10-13·14): [CONVENTIONS §5](../CONVENTIONS.md#5-검증)
- 인계·먼저 물을 것·과제 검토 기준: [CONVENTIONS §11](../CONVENTIONS.md#11-기록과-인계) · [AGENTS](../AGENTS.md)
- v1.1.0 계획의 답(2026-12-23): 작업 순서는 대화 화면을 앞당긴다. 데이터베이스 행은 읽기 쉬운 속성으로 저장한다. 개발 중에는 써 볼 설치본을 내지 않고 마지막에 한 번 써 본다. 추가 기능은 명령·파일 자동 완성, 대화 중 모델·추론·권한 변경, 문맥 사용량과 압축, 지난 대화 찾기와 정리, 미등록 폴더의 파일·변경 보기, 쉬는 에이전트 자동 종료, Enter로 보내기 설정이다. 휴대폰·다른 기기 접속은 고르지 않아 범위 밖이다. 표의 구성(열·선택지·보기)은 [페이지 본문](superpowers/plans/2026-12-23-devbox-v1.1.0/09-databases.md#과제-1--원본과-식별자)에 둔다. 앞서 정한 범위는 [로드맵의 결정 표](superpowers/plans/2026-12-23-devbox-v1.1.0/00-roadmap.md#사용자-결정과-기본값)에 있다.
- 설계 결정 D1–D16과 설계 질문 Q1–Q4: [01-design §0](01-design.md#0-결정-요약) · 성공 기준 SC1–SC10: [01-design §1](01-design.md#1-목표와-성공-기준)
- 2026-10-08–11-03 결정 표의 원문(rc.2 공개와 S8 의존성 포함 승인 포함): 이전 전문 §2([docs/history.md](history.md))
- ADR: [목록](adr/README.md) · [0016 개인용 보안 범위](adr/0016-personal-security-scope.md) · [0017 v1 구조](adr/0017-rebuild-single-app-wsl-daemon.md) · [0018 1.0.0 공개 기준과 그 뒤의 범위·과정](adr/0018-v1-release-gate-and-scope.md)(사용자 결정 2026-11-25: 후보 근거 인정·harness 저장소 편입·업데이터 미확인 공개·F·G 동결·기록 간소화, `v1.0.0` 태그·Release 승인은 해당 버전 한 번)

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

최근 10줄만 둔다(§0). 그 전 줄은 이전 전문 §6([docs/history.md](history.md))에 있다. 줄 안의 § 번호는 그 줄을 쓸 때의 구성이다.

| 날짜 | 하네스 | 한 일 | 남긴 상태(브랜치·커밋·다음 단계) |
|---|---|---|---|
| 2026-12-23 | Codex · 문서 | v1.1.0 계획과 설계 원장 정리 | `docs/v1.1.0-plan` · DOC-01. 개발 미착수, 사용자 지시까지 대기. |
| 2026-12-23 | Claude Code · 문서 | v1.1.0 계획 검토와 사실 교정 | `docs/v1.1.0-plan`. 제품 시험·모델 호출은 NOT_RUN. 개발 지시까지 대기한다. |
| 2026-12-23 | Claude Code · 문서 | v1.1.0 계획에 사용자 답 반영(순서·저장 형식·써 보기·추가 기능 일곱 가지) | `docs/v1.1.0-plan`. 제품 시험·모델 호출은 NOT_RUN. |
| 2026-12-23 | Claude Code · 문서 | 개발 시작 지시와 표의 구성 저장 위치 반영, PR01 준비 | `docs/v1.1.0-plan` · PR #752. 필수 검사 뒤 병합하고 PR02(TM-01)를 새 브랜치에서 시작한다. |
| 2026-12-24 | Claude Code · 하위 에이전트 구현·검토 | v1.1.0 PR02(TM-01) 프로젝트 독립 터미널 | `feat/project-free-terminal` · `2568d14e` Windows 수용 13/13 PASS(초안 확인 1건은 두 번째 실행), 운영 불변. PR #758 검토의 지적 3건 반영. 필수 검사 뒤 병합하고 PR03(WS-01)을 main 위로 옮긴다. |
| 2026-12-24 | Claude Code · 하위 에이전트 구현·검토 | v1.1.0 PR03(WS-01) 프로젝트 없는 작업 위치 | `feat/work-locations` · `c56d5bfc` Windows 수용 PASS, 운영 불변. PR #759로 병합(`2bf57232`). |
| 2026-12-24 | Claude Code · 하위 에이전트 구현·검토 | v1.1.0 PR04(UI-01) 공통 탭과 분할 | `feat/tabs-and-panes` · `115f4d81` Windows 수용 PASS(`0b29505a`·`733b517d`·`d907d50b`·`9fac5f80`), 운영 불변. PR #761로 병합(`8b56f541`). |
| 2026-12-25 | Claude Code · 하위 에이전트 구현·검토 | v1.1.0 PR05(AG-01) 통합 대화 기반과 Codex | `feat/codex-chats` · `9d5f337a` Windows 수용 PASS(`766ea4c9`·`a71c19fb`·`a583535e`·`73a30577`), 운영 불변. PR #768로 병합(`2aa3289b`). |
| 2026-12-25 | Claude Code · 하위 에이전트 구현·검토 | v1.1.0 PR06(UX-01) 대화 화면 | `feat/chat-screen` · `08e06f37` Windows 수용 PASS(`6112d335`·`e1403c66`·`2ddd8492`·`b1422a94`), 운영 불변. PR #771로 병합(`f35505d3`). |
| 2026-12-26 | Claude Code · 하위 에이전트 구현·검토 | v1.1.0 PR07(AG-02) Claude Code의 대화 | `feat/claude-chats` · `24aa3da9` Windows 수용 PASS(`2e4bb83a`·`0499341b`·`0e430abd`), SC10만 FAIL(`b41f56cc`, 이 PC의 부하), 운영 불변. PR #773. 필수 검사 뒤 병합하고 PR08(AG-03)을 main 위로 옮긴다. PR08–PR15는 별도 브랜치에서 진행 중이다. 이때부터 하위 에이전트는 GPT-6.3-Astra다(사용자 지시). |
