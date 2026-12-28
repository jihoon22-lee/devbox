import { act, cleanup, render } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import type { RenderedNote } from "../../rpc/gen/rpc";
import { createSlot } from "./database/slot";
import { RenderedPreview } from "./RenderedPreview";

afterEach(cleanup);

// Each section has a task. Only the first and last also have links.
function note(fold = false): RenderedNote {
  const html = Array.from({ length: 288 }, (_, i) => {
    const mark = `<span data-at="${i * 100}"></span>\n`;
    if (!i) return mark + '<p><a href="a.md">처음</a></p>';
    if (i === 287) return mark + '<p><a data-wiki="b">끝</a></p>';
    if (i % 36 === 1) return mark + `<ul><li><span data-task="${i * 100 + 2}:0"></span>할 일 ${i}</li></ul>`;
    if (fold && i === 146) return mark + "<blockquote><p>[!TIP]- 제목<br>내용</p></blockquote>";
    return mark + `<p>${"본문 ".repeat(20)}</p>`;
  }).join("");
  return { html, mermaid: [] };
}

test.each(["locked", "no handler"])("Tab and Shift+Tab skip sections with only disabled tasks (%s)", async (why) => {
  const user = userEvent.setup();
  const props = why === "locked" ? { locked: "", onTask: () => true } : {};
  const view = render(<RenderedPreview result={note()} callouts {...props} />);
  view.getByRole("link", { name: "처음" }).focus();
  await user.tab();
  expect(view.getByRole("link", { name: "끝" })).toHaveFocus();
  await user.tab({ shift: true });
  expect(view.getByRole("link", { name: "처음" })).toHaveFocus();
});

test("two panes can share one drawing without sharing task stops", () => {
  const result = note();
  const pane = (locked?: string) => <RenderedPreview result={result} callouts onTask={() => true} locked={locked} />;
  const left = render(pane("읽기 전용"));
  const right = render(pane());
  const stops = (node: HTMLElement) => node.querySelectorAll('[data-resting][tabindex="0"]').length;
  const all = stops(right.container);
  expect(all).toBeGreaterThan(1);
  expect(stops(left.container)).toBe(1);
  right.rerender(pane("읽기 전용"));
  left.rerender(pane());
  expect(stops(left.container)).toBe(all);
  expect(stops(right.container)).toBe(1);
  expect(left.container.querySelector("input")).toBeEnabled();
  expect(right.container.querySelector("input")).toBeDisabled();
});

test("lock changes update resting tasks in place, including sections retired after the change", () => {
  const result = note(true);
  let show!: (at: number) => void;
  const preview = (locked?: string) => (
    <RenderedPreview
      result={result}
      callouts
      locked={locked}
      onTask={() => true}
      onDrawn={(_, prepare) => {
        show = prepare!;
      }}
    />
  );
  const view = render(preview("다른 창에서 편집 중"));
  const page = view.getByRole("region");
  const host = page.querySelector<HTMLElement>("[data-windowed]")!;
  const section = (i: number) => host.children[i] as HTMLElement;
  const first = section(0).querySelector("input")!;
  const second = section(1);
  const task = section(3);
  const fold = section(4);
  const link = view.getByRole("link", { name: "처음" });
  link.focus();
  page.scrollTop = 170;
  expect(first).toBeDisabled();
  expect(task).not.toHaveAttribute("tabindex");
  expect(fold.tabIndex).toBe(0);
  const scan = vi.spyOn(host, "querySelectorAll");
  view.rerender(preview());
  expect(first).toBeEnabled();
  expect(task.tabIndex).toBe(0);
  expect(second).not.toHaveAttribute("tabindex");
  view.rerender(preview("다시 잠김"));
  expect(scan).not.toHaveBeenCalled();
  expect(link).toHaveFocus();
  expect(page.scrollTop).toBe(170);
  expect(first).toBeDisabled();
  expect(task).not.toHaveAttribute("tabindex");
  act(() => show(28_700));
  expect(second).toHaveAttribute("data-resting");
  expect(second).not.toHaveAttribute("tabindex");
  expect(fold.tabIndex).toBe(0);
  fold.focus();
  expect(fold.querySelector("button")).toHaveFocus();
  view.rerender(preview());
  expect(second.tabIndex).toBe(0);
  second.focus();
  expect(second.querySelector("input")).toHaveFocus();
});

test.each([true, false])("a deferred drawing uses the latest task lock (%s) on database blur", (locked) => {
  const slot = createSlot();
  const result = note();
  const db = { html: '<pre><code class="language-devbox-db">definition</code></pre>', mermaid: [] };
  const preview = (drawing: RenderedNote, off: boolean) => (
    <RenderedPreview
      database={slot}
      result={drawing}
      callouts
      tabIndex={0}
      onTask={() => true}
      locked={off ? "" : undefined}
    />
  );
  const view = render(preview(db, false));
  const button = slot.host.appendChild(document.createElement("button"));
  button.focus();
  view.rerender(preview(result, !locked));
  view.rerender(preview(result, locked));
  expect(button).toHaveFocus();
  const page = view.getByRole("region");
  act(() => page.focus());
  expect(page.querySelector("input")!.disabled).toBe(locked);
  expect(page.querySelector<HTMLElement>("[data-resting]")!.tabIndex).toBe(locked ? -1 : 0);
});
