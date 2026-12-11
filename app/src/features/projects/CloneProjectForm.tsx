import s from "./Projects.module.css";

export function CloneProjectForm({
  formId,
  pending,
  url,
  dir,
  valid,
  onUrl,
  onDir,
  submit,
}: {
  formId: string;
  pending: boolean;
  url: string;
  dir: string;
  valid: boolean;
  onUrl: (url: string) => void;
  onDir: (dir: string) => void;
  submit: (url: string, dir: string) => void;
}) {
  return (
    <form
      id={formId}
      className={s.cloneForm}
      onSubmit={(event) => {
        event.preventDefault();
        if (valid && dir.trim()) submit(url.trim(), dir.trim());
      }}
    >
      <label>
        Git 주소
        <input
          className={s.input}
          aria-label="Git 주소"
          value={url}
          disabled={pending}
          placeholder="https://example.com/team/repo.git"
          onChange={(event) => onUrl(event.target.value)}
        />
      </label>
      {url.trim() && !valid && <p role="alert">저장소 주소가 올바르지 않습니다. 인증 정보가 없는 주소를 입력하세요.</p>}
      <label>
        대상 폴더
        <input
          className={s.input}
          aria-label="대상 폴더"
          value={dir}
          disabled={pending}
          onChange={(event) => onDir(event.target.value)}
        />
      </label>
    </form>
  );
}
