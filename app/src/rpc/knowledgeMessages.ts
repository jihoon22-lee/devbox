import type { ChangedPart, DefinitionProblem, FrontProblem, RowProblem, ValueProblem } from "./gen/rpc";
import { field, type Message, type Messages, names, restart } from "./messageDetail";
import { responseExportMessage } from "./responseExportMessage";

type Domain = "documents" | "search" | "notes";

/** What was shown and is not so any more. */
const stateChanged = (detail: unknown): Message => {
  switch (field(detail, "what") as ChangedPart | undefined) {
    case "definition":
      return {
        title: "속성이나 선택지가 그사이 바뀌어 저장하지 않았습니다.",
        action: "새 정의를 확인한 뒤 다시 시도해 주세요.",
      };
    case "row":
      return {
        title: "이 노트가 옮겨졌거나 더는 이 데이터베이스의 행이 아닙니다.",
        action: "목록을 확인한 뒤 다시 시도해 주세요.",
      };
    case "value":
      return {
        title: "다른 곳에서 이 값을 먼저 바꿨습니다.",
        action: "지금 값을 확인한 뒤 다시 시도해 주세요.",
      };
    default:
      return { title: "그사이 바뀌어 저장하지 않았습니다.", action: "지금 내용을 확인한 뒤 다시 시도해 주세요." };
  }
};
const fixInSource = "원문에서 고쳐 주세요.";
const twice = (key: string, first: number, second: number) =>
  `\`${key}\` 속성이 두 번 있습니다(${first}번째 줄, ${second}번째 줄).`;
const rowProblem = (detail: unknown): Message => {
  const problem = field(detail, "problem") as RowProblem | undefined;
  switch (problem?.kind) {
    case "twice":
      return { title: twice(problem.key, problem.first, problem.second), action: fixInSource };
    case "uncertain":
      return { title: `속성 이름을 확인할 수 없습니다(${problem.line}번째 줄).`, action: fixInSource };
    case "bad_row_id":
      return { title: "행 ID에 쓸 수 없는 글자가 있습니다.", action: fixInSource };
    default:
      return {
        title: "같은 행 ID를 쓰는 노트가 또 있습니다.",
        action: "[새 행으로 만들기]로 하나에 새 ID를 붙여 주세요.",
      };
  }
};
const frontTitle = (problem: FrontProblem | undefined): string => {
  switch (problem?.kind) {
    case "open":
      return "맨 앞의 `---`가 닫히지 않아 속성을 고칠 수 없습니다.";
    case "too_large":
      return "속성이 64 KiB를 넘어 고칠 수 없습니다.";
    case "twice":
      return twice(problem.key, problem.first, problem.second);
    case "unread":
      return `이 값은 여기서 고칠 수 없는 모양입니다(${problem.line}번째 줄).`;
    case "not_properties":
      return `맨 앞 \`---\` 사이에 \`이름: 값\`이 아닌 줄이나 겹친 구조가 있어 속성을 더할 수 없습니다(${problem.line}번째 줄).`;
    default:
      return "이 노트의 속성은 여기서 고칠 수 없습니다.";
  }
};
const invalidValue = (problem: ValueProblem | undefined): string => {
  switch (problem?.kind) {
    case "number":
      return "숫자만 적을 수 있습니다. 예: 12, -3.5";
    case "date":
      return "있는 날짜를 YYYY-MM-DD로 적어 주세요.";
    case "option":
      return "없는 선택지입니다.";
    case "long":
      return "1,000자까지 적을 수 있습니다.";
    default:
      return "이 속성에 쓸 수 없는 값입니다.";
  }
};
const definitionSentence = ({ kind, at, found }: DefinitionProblem): string => {
  const place = at ? ` \`${at}\`` : "";
  switch (kind) {
    case "open_fence":
      return "`devbox-db` 블록이 닫히지 않았습니다.";
    case "two_blocks":
      return "이 페이지에 데이터베이스 블록이 둘 이상 있습니다. 하나만 남겨 주세요.";
    case "bad_json":
      return "JSON으로 읽을 수 없습니다.";
    case "repeated":
      return `같은 이름이나 ID가 두 번 있습니다:${place} "${found}"`;
    case "unknown_version":
      return `이 앱이 모르는 판입니다: ${found}. 앱을 업데이트해 주세요.`;
    case "unknown_type":
      return `모르는 종류입니다:${place} "${found}"`;
    case "wrong_shape":
      return place ? `값의 모양이 맞지 않습니다:${place}` : "값의 모양이 맞지 않습니다.";
    case "bad_name":
      return `쓸 수 없는 이름입니다:${place} "${found}"`;
    case "unknown_name":
      return `없는 속성이나 선택지를 가리킵니다:${place} "${found}"`;
    case "limit":
      if (at === "devbox-db")
        return `데이터베이스 정의가 한 페이지에 들어가지 않습니다(${found}). 속성이나 선택지를 줄여 주세요.`;
      return `한도를 넘었습니다:${place} ${found}`;
    // The screen that lists `paths` says which ones.
    case "same_id":
      return "같은 ID의 데이터베이스가 또 있습니다.";
  }
};
/** What is wrong with the definition of a database, and in which line of its page. */
export const definitionText = (problem: DefinitionProblem): string =>
  definitionSentence(problem) + (problem.line ? ` (${problem.line}번째 줄)` : "");
const notDefined = "정의에 문제가 있어 바꾸지 않았습니다.";
/** Messages for documents, search and notes. */
export const KNOWLEDGE_MESSAGES: Messages<Domain> = {
  "documents.not_empty": { title: "빈 폴더만 삭제할 수 있습니다." },
  "documents.conflict": {
    title: "다른 곳에서 이 문서를 고쳤습니다.",
    action: "디스크 내용과 비교한 뒤 어느 쪽을 남길지 골라 주세요. 편집 내용은 보존했습니다.",
  },
  "documents.lease_lost": (d) =>
    d && typeof d === "object" && "reason" in d && d.reason === "taken"
      ? { title: "다른 창이 이 문서를 가져갔습니다.", action: "[여기로 가져오기]로 편집을 이 창으로 옮길 수 있습니다." }
      : { title: "이 창의 편집 권한이 만료되었습니다.", action: "문서를 다시 열어 주세요. 편집 내용은 보존했습니다." },
  "documents.out_of_scope": {
    title: "등록한 프로젝트·에이전트 작업 폴더·노트 폴더 안의 문서만 열거나 저장할 수 있습니다.",
  },
  "documents.not_found": { title: "문서를 찾을 수 없습니다." },
  "documents.exists": { title: "같은 이름의 파일이 이미 있습니다.", action: "다른 이름을 골라 주세요." },
  "documents.too_large": { title: "문서가 허용 크기를 넘었습니다.", action: "내용을 줄인 뒤 다시 시도해 주세요." },
  "documents.stale_journal": { title: "더 새로운 임시 저장본이 이미 있습니다." },
  "documents.unsupported": {
    title: "이 폴더의 파일 시스템은 안전한 저장을 지원하지 않습니다.",
    action: "WSL 안의 폴더(/home/...)에 문서를 두어 주세요.",
  },
  "documents.invalid_input": { title: "문서 요청 입력값을 확인해 주세요." },
  "notes.not_found": { title: "노트를 찾을 수 없습니다." },
  "notes.exists": { title: "같은 이름의 노트나 파일이 이미 있습니다.", action: "다른 이름을 골라 주세요." },
  "notes.out_of_vault": { title: "노트 폴더 안의 파일만 다룰 수 있습니다." },
  "notes.invalid_name": { title: "노트 이름으로 쓸 수 있는 글자가 없습니다.", action: "다른 제목을 입력해 주세요." },
  "notes.invalid_template": {
    title: "템플릿을 적용하지 못했습니다.",
    action: "템플릿 파일과 변수 이름을 확인해 주세요.",
  },
  "notes.invalid_image": {
    title: "이미지를 첨부하지 못했습니다.",
    action: "2MB 이하의 PNG·JPEG·GIF·WebP만 첨부할 수 있습니다.",
  },
  "notes.invalid_input": { title: "노트 요청 입력값을 확인해 주세요." },
  "notes.busy": { title: "노트 링크를 고치는 중입니다.", action: "잠시 뒤 다시 시도해 주세요." },
  "notes.target_unsaved": {
    title: "새 이름의 노트에 저장하지 않은 편집이 있습니다.",
    action: "그 노트를 열어 저장하거나 버린 뒤 다시 시도해 주세요.",
  },
  "notes.link_scan_incomplete": {
    title: "링크를 모두 확인하지 못해 노트를 옮기거나 이름을 바꾸지 않았습니다.",
    action: "파일과 폴더의 읽기 권한, 노트 수(최대 20,000개)를 확인한 뒤 다시 시도해 주세요.",
  },
  "notes.stale_cursor": { title: "노트 목록이 바뀌었습니다.", action: "목록을 처음부터 다시 불러와 주세요." },
  "notes.scanning": { title: "노트를 아직 읽는 중이라 확인하지 못했습니다.", action: "잠시 뒤 다시 시도해 주세요." },
  "notes.state_changed": stateChanged,
  "notes.row_problem": rowProblem,
  "notes.front_problem": (d) => ({ title: frontTitle(field(d, "problem") as FrontProblem), action: fixInSource }),
  "notes.invalid_value": (d) => ({ title: invalidValue(field(d, "problem") as ValueProblem) }),
  "notes.definition_problem": (d) => {
    const problem = field(d, "problem") as DefinitionProblem | undefined;
    // The page is right and what was asked for is not: there is nothing to do in the source.
    if (problem && !problem.line) return { title: "이렇게 바꿀 수 없습니다.", action: definitionText(problem) };
    return { title: problem ? `${notDefined} ${definitionText(problem)}` : notDefined, action: fixInSource };
  },
  "notes.field_in_use": (d) => {
    const views = names({ names: field(d, "views") });
    return {
      title: `이 속성으로 묶은 보드가 있어 지우지 않았습니다${views && `: ${views}`}.`,
      action: "보드의 묶음을 바꾸거나 보드를 지운 뒤 다시 시도해 주세요.",
    };
  },
  "notes.id_taken": (d) => {
    const [path, free] = [field(d, "path"), field(d, "free")];
    // The free ID is the used one with a number after it.
    const used = path && free ? `: ${String(free).replace(/-\d+$/, "")}(${path})` : "";
    return { title: `이미 쓰는 ID입니다${used}.`, action: "다른 ID를 적어 주세요." };
  },
  // The screen that adds the row shows the values.
  "notes.row_has_values": {
    title: "이 노트에 이미 값이 있어 아직 추가하지 않았습니다.",
    action: "값을 확인한 뒤 [그대로 추가]를 눌러 주세요.",
  },
  "notes.already_row": (d) => {
    const database = field(d, "database");
    return {
      title: `이미 다른 데이터베이스의 행입니다${database ? `: ${database}` : ""}.`,
      action: "그 노트의 devbox-row를 지운 뒤 다시 추가해 주세요.",
    };
  },
  "notes.too_large": {
    title: "노트가 너무 크거나 복잡해 처리하지 못했습니다.",
    action: "내용을 줄이거나 나눈 뒤 다시 시도해 주세요.",
  },
  "notes.open_unsaved": {
    title: "노트에 저장하지 않은 편집이 있어 쓰지 않았습니다.",
    action: "그 노트를 저장하거나 버린 뒤 다시 시도해 주세요.",
  },
  "notes.summary_broken": {
    title: "일일 기록의 요약 표시가 깨져 있습니다.",
    action: "<!-- devbox:summary:… --> 줄과 <!-- /devbox:summary --> 줄이 짝을 이루는지 확인해 주세요.",
  },
  "notes.response_unavailable": responseExportMessage,
  "notes.response_target_changed": {
    title: "선택한 노트나 보관함이 바뀌었습니다.",
    action: "현재 보관함에서 대상을 다시 선택해 주세요.",
  },
  "notes.append_uncertain": {
    title: "노트에 붙였는지 아직 확인할 수 없습니다.",
    action: "노트 창의 저장 상태를 확인한 뒤 같은 작업을 다시 확인하세요. 같은 작업을 다시 붙이지 않습니다.",
  },
  "notes.append_operation_mismatch": {
    title: "노트 추가 작업의 대상이나 글이 처음과 다릅니다.",
    action: "대상을 다시 선택해 주세요.",
  },
  "notes.insert_target_changed": {
    title: "넣을 노트가 그사이 바뀌었습니다.",
    action: "지금 내용을 확인하고 다시 넣어 주세요.",
  },
  "notes.insert_title_has_secret": {
    title: "제목이나 파일 이름에 비밀 값이 있어 제목을 가렸습니다.",
    action: "다른 제목을 입력해 주세요.",
  },
  "notes.insert_vault_changed": {
    title: "노트 보관함을 다시 확인해야 합니다.",
    action: "넣을 곳을 다시 선택해 주세요.",
  },
  "notes.insert_has_secret": {
    title: "넣을 글에 비밀 값이 있어 쓰지 않았습니다.",
    action: "가린 글을 확인하고 다시 넣어 주세요.",
  },
  "notes.through_link": {
    title: "심볼릭 링크를 거치는 곳에는 글을 넣을 수 없습니다.",
    action: "링크가 가리키는 실제 위치에서 노트나 폴더를 골라 주세요.",
  },
  "notes.not_writable": {
    title: "노트 폴더에 쓸 수 없습니다.",
    action: "폴더의 권한과 남은 공간을 확인해 주세요.",
  },
  "notes.conflict": { title: "노트가 계속 바뀌고 있어 쓰지 못했습니다.", action: "잠시 뒤 다시 시도해 주세요." },
  "notes.disabled": {
    title: "노트 설정을 읽지 못해 노트를 껐습니다.",
    action: `config.toml·config.local.toml의 [notes] 항목이나 설정 파일 형식을 고친 뒤 ${restart}`,
  },
  "search.invalid_regex": { title: "정규식이 올바르지 않습니다.", action: "괄호와 특수 문자를 확인해 주세요." },
  "search.invalid_input": { title: "검색 입력값을 확인해 주세요.", action: "검색어 길이와 결과 개수를 줄여 보세요." },
  "search.project_not_found": {
    title: "검색할 프로젝트를 찾을 수 없습니다.",
    action: "프로젝트 목록을 다시 확인해 주세요.",
  },
  "search.not_found": { title: "저장된 검색을 찾을 수 없습니다." },
  "search.stream_unsupported": { title: "이 연결에서는 통합 검색을 쓸 수 없습니다.", action: "앱에서 검색해 주세요." },
  "search.disabled": {
    title: "검색 설정을 읽지 못해 검색을 껐습니다.",
    action: `config.toml·config.local.toml의 [search] 항목이나 설정 파일 형식을 고친 뒤 ${restart}`,
  },
  "search.notes_disabled": {
    title: "노트 설정을 읽지 못해 노트 검색을 껐습니다.",
    action: `config.toml·config.local.toml의 [notes] 항목이나 설정 파일 형식을 고친 뒤 ${restart}`,
  },
};
