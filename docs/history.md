# 끝난 계획과 이전 기록

v1 재구축의 끝난 계획 문서와 줄이기 전 진행 원장 전문을 가리킨다. 현재 규칙은 [CONVENTIONS](../CONVENTIONS.md), 설계는 [01-design](01-design.md), 진행 상태는 [PROGRESS](PROGRESS.md)다. [v1.1.0 계획](superpowers/plans/2026-12-23-devbox-v1.1.0/00-roadmap.md)에 다음 버전의 설계와 실행 순서를 적었다. 현재 착수 범위는 PROGRESS §1과 [GitHub 이슈](https://github.com/jihoon22-lee/devbox/issues)에 있다(착수는 사용자 지시와 승인된 계획만).

- 아래 계획 문서 가운데 `00`·`02`–`09`는 S8-2(2026-11-03)가 트리에서 지웠다(사용자 결정 4). 내용은 S7 머지 커밋 `842fa82e`(#651)와 같다.
- 계획 10(`10-s7-s8-release.md`)은 1.0.0 공개 뒤 S8-6(2026-11-25)이 트리에서 지웠다. 내용은 `v1.0.0` 태그가 가리키는 main `a09a9966`(#656)과 같다. 위 `842fa82e`가 아니다.
- 원문은 고정 링크로 보거나 저장소에서 `git show <커밋>:<경로>`로 읽는다.
- 기록의 PASS·FAIL·NOT_RUN은 그 기록이 적은 source SHA의 결과다. 지금 상태로 읽지 않는다.

## v1.0.5 운영 확인과 원장 이동

2026-12-23에 현재 설계와 진행 원장을 `docs/`로 옮겼다. 이전 폴더의 마지막 두 문서는 [기록 PR #751](https://github.com/jihoon22-lee/devbox/pull/751) 병합본 `96ade088`에서 볼 수 있다.

- [v1 설계 원문](https://github.com/jihoon22-lee/devbox/blob/96ade0880b611f515b72c5291c966069a778ac53/docs/superpowers/plans/2026-10-08-devbox-v1/01-design.md)
- [v1.0.5 공개·운영 배포와 검증 기록 전문](https://github.com/jihoon22-lee/devbox/blob/96ade0880b611f515b72c5291c966069a778ac53/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) · [개선 결과와 남은 한계](https://github.com/jihoon22-lee/devbox/blob/96ade0880b611f515b72c5291c966069a778ac53/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md#1-현재-위치)

## v1 계획 문서

경로는 모두 `docs/superpowers/plans/2026-10-08-devbox-v1/` 아래다.

| 문서 | 내용 | 원문 |
|---|---|---|
| `00-roadmap.md` | 로드맵: 하위 프로젝트 순서, 검증과 실사용(§2.2), 실행 규칙(§3, 2026-10-27 CONVENTIONS로 옮김), v0.9.0 회피 목록(§4), 2026-10-08 결정(§5). §7 추적표는 01-design §9.4로 옮겼다 | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/00-roadmap.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/00-roadmap.md` |
| `02-s0a-spike.md` | S0a 구조 확인 실험 계획 | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/02-s0a-spike.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/02-s0a-spike.md` |
| `03-s0b-skeleton.md` | S0b 걷는 뼈대 1/2: 저장소·프로토콜·데몬(#638) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/03-s0b-skeleton.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/03-s0b-skeleton.md` |
| `03b-s0b-app.md` | S0b 걷는 뼈대 2/2: 화면 골격·Windows 껍데기(#638) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/03b-s0b-app.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/03b-s0b-app.md` |
| `04-s1-agents-terminal.md` | S1 에이전트·터미널·프로젝트 1/2: 데몬(#640) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/04-s1-agents-terminal.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/04-s1-agents-terminal.md` |
| `04b-s1-app.md` | S1 2/2: 화면·Windows 통합(#640) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/04b-s1-app.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/04b-s1-app.md` |
| `05-s2-runs.md` | S2 실행·관찰(#642) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/05-s2-runs.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/05-s2-runs.md` |
| `06-s3-knowledge.md` | S3 기록(#644) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/06-s3-knowledge.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/06-s3-knowledge.md` |
| `07-s4-s6.md` | S4 편집·Git, S5 개발 도구, S6 마무리·출시의 요약 계획 | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/07-s4-s6.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/07-s4-s6.md` |
| `07a-s4-editor-git.md` | S4 편집·Git 상세(#646) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/07a-s4-editor-git.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/07a-s4-editor-git.md` |
| `07b-s5-tools.md` | S5 개발 도구(#645) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/07b-s5-tools.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/07b-s5-tools.md` |
| `07c-s6-release.md` | S6 마무리·출시(#648, 임시 RC #649). §14 성공 기준 판정 원장, §16 S6-6c 공개 직전 13개 확인(PROGRESS §3으로 옮김) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/07c-s6-release.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/07c-s6-release.md` |
| `08-review-record.md` | 01-design 초안 검토와 세 계획 통합·검수(§8·§9) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/08-review-record.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/08-review-record.md` |
| `09-s0a-results.md` | S0a 구조 확인 결과(ADR 0017의 근거) | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/09-s0a-results.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/09-s0a-results.md` |
| `10-s7-s8-release.md` | S7 rc.2 과제, S8 1.0.0 준비, S8-4b 최종 교차 검토 수정, S8-5b rc.3 검토 수정, S8-5 공개, S7-14 Windows 수용 표. 이 행만 `a09a9966`(#656)의 내용이다 | [고정 링크](https://github.com/jihoon22-lee/devbox/blob/a09a9966602249e41bc25df8a094666746718241/docs/superpowers/plans/2026-10-08-devbox-v1/10-s7-s8-release.md) · `git show a09a9966:docs/superpowers/plans/2026-10-08-devbox-v1/10-s7-s8-release.md` |

## 줄이기 전 진행 원장

S8-2가 [PROGRESS](PROGRESS.md)를 200줄 이하로 줄였다(사용자 결정 4). 이전 전문은 아래에 있다.

- S0–S7-13: S7 머지 `842fa82e`. [고정 링크](https://github.com/jihoon22-lee/devbox/blob/842fa82e403231e67fc4dfb7e0d64b2ecc2af1d2/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) · `git show 842fa82e:docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md`
- S7-14–S7-16과 S8 착수(S8-0이 이 브랜치에 기록): S8-2a 첫 커밋 `71b42eb4`(전문을 담은 마지막 PROGRESS). [고정 링크](https://github.com/jihoon22-lee/devbox/blob/71b42eb44b663e193d32f49f5759d27771a05e25/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) · `git show 71b42eb4:docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md`. S8 PR은 squash로 머지했으므로 이 커밋은 PR [#653](https://github.com/jihoon22-lee/devbox/pull/653)(squash `08dffcd3`)에만 남는다.

- 1.0.3 공개 및 후속 시험 수정까지의 [진행 원장 전문](https://github.com/jihoon22-lee/devbox/blob/c06291eb2bc478fc79efcb2d0980ccaa20495341/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) (`c06291eb`, 2026-12-12).
- 1.0.4 보강과 활동 기록 판정까지의 [진행 원장 전문](https://github.com/jihoon22-lee/devbox/blob/c057fef275ac1f624cb74eaf5da3cb72ea1302f4/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) (c057fef2, #735).
- 1.0.4의 작업 환경 복원·성능 진단·정식판 준비까지의 [진행 원장 전문](https://github.com/jihoon22-lee/devbox/blob/b3962a284dd85bcd2561e2b83c0ad54b7dc73650/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) (`b3962a28`, [#738](https://github.com/jihoon22-lee/devbox/pull/738), 2026-12-16).
- 1.0.4 정식 공개, 운영 업데이트와 수용·성능 측정값을 담은 [진행 원장 전문](https://github.com/jihoon22-lee/devbox/blob/6973664a0eb6d7ea2d60a205fa1226c7e7085aa6/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) (`6973664a`, [#739](https://github.com/jihoon22-lee/devbox/pull/739), 2026-12-16).
- 1.0.5 안정화 01~03 PR 결과와 04 설치본 시험까지의 [진행 원장 전문](https://github.com/jihoon22-lee/devbox/blob/951d75e0f34c4b941c8cd2b61b394361b626c1db/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) (`951d75e0`).
- 1.0.5 안정화 04~05 PR 결과와 06 설치본 시험까지의 [진행 원장 전문](https://github.com/jihoon22-lee/devbox/blob/bee42a9cef0e362d5615c52485dfb54bd8074712/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) (`bee42a9c`).
- 1.0.5 안정화 06~07 PR 결과와 08 설치본 시험까지의 [진행 원장 전문](https://github.com/jihoon22-lee/devbox/blob/5372474369c19010ab246b619561145f6d3c3c29/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) (`53724743`).
- 1.0.5 안정화 08 PR 결과와 09 설치본 시험까지의 [진행 원장 전문](https://github.com/jihoon22-lee/devbox/blob/a7b224eddcacc4d400fecb704fa6a6de4d93804e/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) (`a7b224ed`).
- 1.0.5 안정화 09 PR 결과와 최종 코드 후보 검증까지의 [진행 원장 전문](https://github.com/jihoon22-lee/devbox/blob/8012969522e712793b0de0ce5ba837d1b5c341b9/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) (`80129695`).
- 1.0.5 안정화 10 PR 결과와 버전·고지 변경, 로컬 전체 검사까지의 [진행 원장 전문](https://github.com/jihoon22-lee/devbox/blob/34ec44e9ce140a83f637061a2f0ede4a5745ee25/docs/superpowers/plans/2026-10-08-devbox-v1/PROGRESS.md) (`34ec44e9`, [#750](https://github.com/jihoon22-lee/devbox/pull/750), 2026-12-21).

## v0.9 기록

- `72ff50c7`(#637, 2026-10-06): `v0.9.0` 태그(`bc48a839`, #636) 다음의 main 커밋이고 v1 계획의 기준이다. v0.9 네 제품의 코드, v0.9의 `docs/history.md`(그 이전 계획·감사 목록), 2026-10-03 계획과 추적표(`docs/superpowers/plans/2026-10-03-product-readiness/`)가 있다. [고정 링크](https://github.com/jihoon22-lee/devbox/tree/72ff50c7d992fccb54ca51d796cfa7f5b29c7caa) · `git show 72ff50c7:docs/history.md`

## 이 PC에만 있는 근거

- 기록이 가리키는 `devbox-verification/…`(Git common-dir `.git/devbox-verification/`)과 그 압축 보관(`.git/devbox-archive/`), 과제 기록 `.superpowers/sdd/`는 작성자의 PC에만 있다. 저장소와 GitHub에는 없다. 위치와 보관 해시는 [PROGRESS §6](PROGRESS.md#6-근거-보관)에 있다.
