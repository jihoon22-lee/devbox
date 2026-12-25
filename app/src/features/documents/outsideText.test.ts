import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { history, undo } from "@codemirror/commands";
import { ChangeSet, EditorState, type Extension, StateField, type Text } from "@codemirror/state";
import { Decoration, EditorView } from "@codemirror/view";
import { act, cleanup, render, screen } from "@testing-library/react";
import { createElement } from "react";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test, vi } from "vitest";
import type { DocKey } from "../../rpc/gen/rpc";
import { rowNote } from "../notes/editor/drawn/properties";
import { composing, quiet, watchComposition } from "./composition";
import { EditorHost, type EditorHostProps } from "./EditorHost";
import { editorStates, failedLayers } from "./editorStates";
import { keyId, memoryJournal } from "./offlineJournal";
import { bringIn, flushOutside, fullText, outsideChanges, outsideText, settled } from "./outsideText";
import { useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

/** The same numbers in every run. */
function numbers(seed: number) {
  let a = seed;
  const next = () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const below = (n: number) => Math.floor(next() * n);
  return { below, pick: <T>(list: readonly T[]) => list[below(list.length)] as T, chance: (p: number) => next() < p };
}
type Numbers = ReturnType<typeof numbers>;

const LINES = ["가", "나다", "a b", "\n", "\n\n", "😀", "😁", "👨‍👩‍👧", "🇰🇷", "e\u0301", "한글 단어", "- [ ] 일"];
const PIECES = [...LINES, "\r\n", "\r"];
const writing = (random: Numbers, pieces = PIECES, most = 12) =>
  Array.from({ length: random.below(most) }, () => random.pick(pieces)).join("");
/** `at`, or the place behind the surrogate pair it is in the middle of. */
const whole = (text: string, at: number) => (/[\uDC00-\uDFFF]/.test(text.charAt(at)) ? at + 1 : at);
const place = (random: Numbers, text: string, end = text.length) =>
  whole(text, random.below(Math.min(end, text.length) + 1));
/** The text with up to three places changed. */
function changed(random: Numbers, text: string, pieces = PIECES): string {
  let out = text;
  for (let i = random.below(3); i >= 0; i--) {
    const from = place(random, out);
    const to = Math.max(from, place(random, out, from + 8));
    out = out.slice(0, from) + writing(random, pieces, 4) + out.slice(to);
  }
  return out;
}
const sameLines = (text: string) => text.replace(/\r\n?/g, "\n");
const WORDS =
  "그 이 하나 하고 하는 그린 그림 그리고 이름 이미 노트 노트를 노란 세션 세션을 세로 서로 문서 문서를 다시 다음 다른 고친 고르고 나누고";
/** An open syllable among Korean words, and what is around it after one word on each side of it was changed. */
function sentence(random: Numbers) {
  const word = () => random.pick(WORDS.split(" "));
  const some = () => Array.from({ length: 1 + random.below(4) }, word);
  const other = (list: string[], at: number) =>
    list.toSpliced(at, random.below(2), ...(random.chance(0.6) ? [word()] : []));
  const [before, behind] = [some(), some()];
  const [apart, on] = [random.pick(["", " "]), random.pick(["", " "])];
  const syllable = random.pick([..."그이하다노세서고"]);
  return {
    left: before.join(" ") + apart,
    right: on + behind.join(" "),
    syllable,
    newLeft: other(before, before.length - 1 - random.below(Math.min(2, before.length))).join(" ") + apart,
    newRight: on + other(behind, random.below(2)).join(" "),
    // The same syllable with a final consonant, or none: the user took it away.
    last: random.chance(0.8) ? String.fromCharCode(syllable.charCodeAt(0) + 21) : "",
  };
}
/** Every text in which one open syllable of `text`, and no more than one, became `last`. */
const ended = (text: string, syllable: string, last: string) =>
  [...text.matchAll(new RegExp(syllable, "g"))].map(({ index }) => text.slice(0, index) + last + text.slice(index + 1));

/** An edit view that throws when `breaks` says so: while the state is computed, or while it is drawn. */
const failing = {
  "in its state": (breaks: (doc: Text) => boolean): Extension =>
    StateField.define<null>({
      create: () => null,
      update(_, tr) {
        if (breaks(tr.newDoc)) throw new Error("broken on purpose");
        return null;
      },
    }),
  "in its drawing": (breaks: (doc: Text) => boolean): Extension =>
    EditorView.decorations.of((view) => {
      if (breaks(view.state.doc)) throw new Error("broken on purpose");
      return Decoration.none;
    }),
};

describe("outsideChanges", () => {
  const applied = (from: string, to: string, open?: number) =>
    ChangeSet.of(outsideChanges(from, to, open), from.length)
      .apply(EditorState.create({ doc: from }).doc)
      .toString();

  test("changes far apart stay apart", () => {
    const from = "첫 문단\n\n둘째\n\n셋째";
    const to = "첫 문단 위\n\n둘째\n\n셋째 아래";
    expect(outsideChanges(from, to)).toEqual([
      { from: 4, to: 4, insert: " 위" },
      { from: 12, to: 12, insert: " 아래" },
    ]);
  });

  test("always leads to the new text and splits no surrogate pair", () => {
    const random = numbers(7);
    const half = /^[\uDC00-\uDFFF]|[\uD800-\uDBFF]$/;
    for (let i = 0; i < 2000; i++) {
      const from = writing(random, LINES, 40);
      const to = random.chance(0.1) ? writing(random, LINES, 40) : changed(random, from, LINES);
      const open = place(random, from);
      expect(applied(from, to, open)).toBe(to);
      for (const change of outsideChanges(from, to, open)) {
        expect(change.insert).not.toMatch(half);
        expect(from.slice(change.from, change.to)).not.toMatch(half);
      }
    }
  });

  test("a long repeated middle is replaced once without splitting the emoji at either end", () => {
    const repeated = "abc\n".repeat(25_000);
    const from = `앞😀${repeated}😀뒤`;
    const to = `앞😁${repeated}😁뒤`;
    const changes = outsideChanges(from, to);
    expect(changes).toHaveLength(1);
    expect(changes[0]).toEqual({ from: 1, to: from.length - 1, insert: to.slice(1, -1) });
    expect(applied(from, to)).toBe(to);
  });

  test("a text that shares nothing is replaced whole", () => {
    const from = "가나다라\n".repeat(20_000);
    const to = "abcdefg ".repeat(20_000);
    expect(applied(from, to)).toBe(to);
  });

  test("a syllable between distant changes stays outside even a coarse replacement", () => {
    const side = "abcd\n".repeat(4_000);
    const from = `a${side}한\n${side}b`;
    const to = `aa${side}한\n${side}bb`;
    const open = from.indexOf("한") + 1;
    const edits = outsideChanges(from, to, open);
    expect(edits.some((e) => e.from < open && e.to >= open)).toBe(false);
    expect(applied(from, to, open)).toBe(to);
  });

  test("neighbouring lines distinguish the second open syllable between two renamed links", () => {
    const from = "[[Old]]\n" + "abc\n".repeat(4100) + "가\n\n둘째\n가\n[[Old]]";
    const to = from.replaceAll("Old", "New");
    const open = from.lastIndexOf("가") + 1;
    expect(outsideChanges(from, to, open).some((c) => c.from < open && c.to >= open)).toBe(false);
    expect(applied(from, to, open)).toBe(to);
  });
});

describe("text held during a composition", () => {
  let view: EditorView;
  const compose = (type: "compositionstart" | "compositionend") =>
    view.contentDOM.dispatchEvent(new CompositionEvent(type, { bubbles: true }));
  const type = (insert: string, event = "input.type.compose", at = view.state.selection.main.head) =>
    view.dispatch({ changes: { from: at, insert }, selection: { anchor: at + insert.length }, userEvent: event });
  function open(marked: string) {
    const at = marked.indexOf("¦");
    view = new EditorView({
      parent: document.body,
      state: EditorState.create({
        doc: marked.replace("¦", ""),
        selection: { anchor: at },
        extensions: [history(), watchComposition, outsideText],
      }),
    });
  }
  const text = () => view.state.doc.toString();
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => {
    view.destroy();
    vi.useRealTimers();
  });

  test("goes in at once when nothing is composed", () => {
    open("위\n글¦\n아래");
    bringIn(view, "위쪽\n글\n아래쪽");
    expect(text()).toBe("위쪽\n글\n아래쪽");
    undo(view);
    expect(text()).toBe("위\n글\n아래");
  });

  test.each([
    ["above and below", "위\n글 ¦\n아래", "위쪽\n글 하\n아래쪽", "위쪽\n글 하나\n아래쪽"],
    ["right behind the cursor", "글 ¦", "글 하\n끝에 붙인 줄", "글 하나\n끝에 붙인 줄"],
    ["right before the word", "글 ¦", "글 앞하", "글 앞하나"],
    ["on both sides in the line", "왼쪽 글 ¦ 오른쪽", "왼쪽의 글 하 그 오른쪽", "왼쪽의 글 하나 그 오른쪽"],
  ])("waits for the end of the word: %s", (_, before, outside, after) => {
    open(before);
    const start = text();
    compose("compositionstart");
    type("하", "input.type.compose.start");
    const word = text();
    bringIn(view, outside);
    expect(text()).toBe(word);
    expect(fullText(view.state)).toBe(outside);
    type("나");
    expect(fullText(view.state)).toBe(after);
    compose("compositionend");
    vi.runAllTimers();
    expect(text()).toBe(after);
    // The word and what came from outside are never undone in one step.
    undo(view);
    expect(text()).toBe(word.replace("하", "하나"));
    undo(view);
    expect(text()).toBe(start);
  });

  test.each([
    ["the noun before its particle", "이 세션¦ 닫는다", "으", "이 대화으 닫는다", "을", "이 대화을 닫는다"],
    ["the end of a long noun", "프로젝트¦ 확인", "르", "프로그램르 확인", "를", "프로그램를 확인"],
    ["marks around the noun", "문서¦ 보기", "르", "[문서](a.md)르 보기", "를", "[문서](a.md)를 보기"],
    ["both sides of the syllable", "(¦)", "하", "[하]", "한", "[한]"],
    ["the noun, and the syllable is deleted", "이 세션¦ 닫는다", "으", "이 대화으 닫는다", "", "이 대화 닫는다"],
    ["the word before one that begins alike", "그린 ¦", "그", "그", "긍", "긍"],
    ["the words on both sides", "세션 이름¦ 세션 순서", "으", "노트으 이름 순서", "을", "노트을 이름 순서"],
    ["the order of words", "파일과 폴더¦ 지운다", "르", "폴더르 파일과 함께 지운다", "를", "폴더를 파일과 함께 지운다"],
  ])("a change in the word itself does not double the syllable: %s", (_, before, syllable, outside, last, after) => {
    open(before);
    const start = text();
    const at = view.state.selection.main.head;
    compose("compositionstart");
    type(syllable, "input.type.compose.start");
    bringIn(view, outside);
    view.dispatch({
      changes: { from: at, to: at + 1, insert: last },
      selection: { anchor: at + last.length },
      userEvent: "input.type.compose",
    });
    const word = text();
    expect(fullText(view.state)).toBe(after);
    compose("compositionend");
    vi.runAllTimers();
    expect(text()).toBe(after);
    undo(view);
    expect(text()).toBe(word);
    undo(view);
    expect(text()).toBe(start);
  });

  test.each([
    ["이 세션¦을 닫는다", "이 대화을 닫는다", "이 대화¦을 닫는다"],
    ["const user¦Name = 1;", "const userLabel = 1;", "const user¦Label = 1;"],
  ])("the cursor keeps its place in a word that is changed when nothing is composed: %s", (before, outside, after) => {
    open(before);
    bringIn(view, outside);
    const { head } = view.state.selection.main;
    expect(`${text().slice(0, head)}¦${text().slice(head)}`).toBe(after);
  });

  test("three changes that come one after the other go in as one step", () => {
    open("앞\n글 ¦");
    compose("compositionstart");
    type("하", "input.type.compose.start");
    bringIn(view, "앞 1\n글 하");
    type("나");
    bringIn(view, "앞 1 2\n글 하나");
    type("의");
    bringIn(view, "앞 1 2 3\n글 하나의");
    // The same text again changes nothing.
    bringIn(view, "앞 1 2 3\n글 하나의");
    expect(text()).toBe("앞\n글 하나의");
    const steps = vi.spyOn(view, "dispatch");
    compose("compositionend");
    vi.runAllTimers();
    expect(steps).toHaveBeenCalledTimes(1);
    expect(text()).toBe("앞 1 2 3\n글 하나의");
    undo(view);
    expect(text()).toBe("앞\n글 하나의");
  });

  test("can be put in before the end, in the editor or in a state that leaves it", () => {
    open("앞\n글 ¦");
    compose("compositionstart");
    type("하", "input.type.compose.start");
    bringIn(view, "앞쪽\n글 하");
    const left = settled(view.state);
    expect(left.doc.toString()).toBe("앞쪽\n글 하");
    expect(settled(left)).toBe(left);
    flushOutside(view);
    expect(text()).toBe("앞쪽\n글 하");
    expect(composing(view)).toBe(true);
    flushOutside(view);
    compose("compositionend");
    vi.runAllTimers();
    expect(text()).toBe("앞쪽\n글 하");
  });

  test("a CR of the store is a line break and no difference", () => {
    open("하나\n둘\n셋¦");
    const steps = vi.spyOn(view, "dispatch");
    bringIn(view, "하나\r둘\r\n셋");
    expect(steps).not.toHaveBeenCalled();
    bringIn(view, "하나\r둘\r\n셋 넷");
    expect(text()).toBe("하나\n둘\n셋 넷");
  });
});

describe("in the editor of the documents", () => {
  const docs = () => useDocuments.getState();
  const key = (path: string): DocKey => ({ root: "vault", path });
  let daemon: FakeDocumentsDaemon;
  let stop: () => void;
  const geometry = ["getClientRects", "getBoundingClientRect"] as const;
  const saved = geometry.map((name) => Object.getOwnPropertyDescriptor(Range.prototype, name));
  beforeAll(() => {
    // jsdom has no layout. Supply only Range geometry; the editor stays real.
    Object.defineProperties(Range.prototype, {
      getClientRects: { configurable: true, value: () => [] },
      getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
    });
  });
  afterAll(() => {
    geometry.forEach((name, i) => {
      const original = saved[i];
      if (original) Object.defineProperty(Range.prototype, name, original);
      else Reflect.deleteProperty(Range.prototype, name);
    });
  });
  beforeEach(() => {
    vi.useFakeTimers();
    daemon = new FakeDocumentsDaemon();
    stop = docs().connect(daemon, { journal: memoryJournal(), windowId: "main" });
  });
  afterEach(() => {
    cleanup();
    stop();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });
  async function open(texts: Record<string, string>) {
    for (const [path, text] of Object.entries(texts)) {
      daemon.write(key(path), text);
      docs().open(key(path), { kind: "note" });
    }
    await docs().settled();
  }
  let mounted: EditorView | undefined;
  const editor = () => {
    if (!mounted?.dom.isConnected)
      mounted = EditorView.findFromDOM(screen.getByRole("textbox", { name: "문서 편집기" })) as EditorView;
    return mounted;
  };
  const pass = (ms: number) =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(ms);
      await docs().settled();
    });
  const compose = (type: "compositionstart" | "compositionend") =>
    act(() => void editor().contentDOM.dispatchEvent(new CompositionEvent(type, { bubbles: true })));
  const disk = (path: string) => daemon.files.get(keyId(key(path)))?.text;
  const stored = (path: string) => docs().find(key(path))?.text ?? "";

  const host = (path: string, props: Partial<EditorHostProps> = {}) =>
    createElement(EditorHost, { docKey: key(path), ...props });

  test.each([
    ["", undefined],
    [", also when the edit view fails now and then", numbers(14_7)],
  ])(
    "the store always has the editor's text and what is held%s",
    async (_, failures) => {
      const errors = vi.spyOn(console, "error");
      const layer =
        failures &&
        Object.values(failing).map((make) => {
          // Decided once for each text: when CodeMirror measures by itself, only the net of `guard.ts` is there.
          const seen = new WeakSet<Text>();
          return make((doc) => !seen.has(doc) && !!seen.add(doc) && failures.chance(0.05));
        });
      if (failures) errors.mockImplementation(() => {});
      const failed = vi.fn();
      const random = numbers(14_8);
      const paths = ["a.md", "b.md", "c.md", "d.md"];
      const row = "---\ndevbox-row: ops/a\nstate: doing\n---\n";
      const extensions = rowNote;
      await open(Object.fromEntries(paths.map((path, i) => [path, (i % 2 ? row : "") + writing(random, PIECES, 30)])));
      let shown = "a.md";
      const rendered = render(host(shown, { extensions, layer, onLayerFailed: failed }));
      let held = 0;
      const check = (step: string) => {
        const view = editor();
        expect(fullText(view.state), step).toBe(sameLines(stored(shown)));
        if (quiet(view)) expect(view.state.doc.toString(), step).toBe(sameLines(stored(shown)));
        else if (view.state.doc.toString() !== fullText(view.state)) held++;
        for (const path of paths) {
          const state = path === shown ? undefined : editorStates.get(docs().find(key(path))?.id ?? "");
          if (state) expect(state.doc.toString(), step).toBe(sameLines(stored(path)));
        }
      };
      let right = 0;
      let rounds = 0;
      /** Composes a syllable while the words on both sides of it change, and ends it as another one or as none. */
      const word = async (step: string) => {
        if (composing(editor())) compose("compositionend");
        await pass(0);
        const text = editor().state.doc.toString();
        const { left, right: behind, syllable, newLeft, newRight, last } = sentence(random);
        const from = place(random, text);
        const head = `${text.slice(0, from)}\n`;
        const tail = `\n${text.slice(whole(text, Math.min(from + 60, text.length)))}`;
        act(() => docs().replace(key(shown), head + left + behind + tail));
        const at = head.length + left.length;
        const put = (to: number, insert: string) =>
          act(() =>
            editor().dispatch({
              changes: { from: at, to, insert },
              selection: { anchor: at + insert.length },
              userEvent: "input.type.compose",
            }),
          );
        compose("compositionstart");
        put(at, syllable);
        act(() => docs().replace(key(shown), head + newLeft + syllable + newRight + tail));
        put(at + 1, last);
        compose("compositionend");
        await pass(1500);
        // Text alone does not always tell which of two like syllables is the open one. None is there twice.
        const line = disk(shown)?.slice(head.length, -tail.length) ?? "";
        expect(ended(newLeft + syllable + newRight, syllable, last), step).toContain(line);
        rounds++;
        if (line === newLeft + last + newRight) right++;
      };
      for (let i = 0; i < (failures ? 1000 : 2000); i++) {
        const view = editor();
        const what = random.below(11);
        if (what < 4) {
          const now = view.state.doc.toString();
          // Composed text grows at the cursor; other changes of the user are anywhere.
          const from = composing(view) ? view.state.selection.main.head : place(random, now);
          const to = Math.max(from, place(random, now, from + 3));
          const insert = writing(random, LINES, 3);
          const userEvent = composing(view) ? "input.type.compose" : "input.type";
          act(() =>
            view.dispatch({ changes: { from, to, insert }, selection: { anchor: from + insert.length }, userEvent }),
          );
        } else if (what < 6) {
          const path = random.chance(0.7) ? shown : random.pick(paths);
          const next = changed(random, stored(path));
          act(() => docs().replace(key(path), i % 7 === 0 ? row + next : next));
        } else if (what === 6) {
          const path = random.pick(paths);
          // A change of the disk comes in by itself only while nothing waits for a save.
          if (docs().find(key(path))?.state !== "Clean") await pass(1500);
          const rev = daemon.write(key(path), changed(random, disk(path) ?? ""));
          act(() => daemon.emit("documents.changed", { key: key(path), rev }));
          await pass(0);
        } else if (what === 7) {
          compose(composing(view) ? "compositionend" : "compositionstart");
          if (random.chance(0.5)) await pass(0);
        } else if (what === 8) {
          if (random.chance(0.5)) act(() => void undo(view));
          else await pass(random.pick([0, 300, 1500]));
        } else if (what === 9) await word(`word ${i}`);
        else {
          shown = random.pick(paths);
          // The edit view gets another chance, to fail more than once in each document.
          failedLayers.clear();
          rendered.rerender(host(shown, { extensions, layer, onLayerFailed: failed }));
        }
        check(`step ${i}, ${what}`);
      }
      expect(held).toBeGreaterThan(failures ? 25 : 50);
      expect(right / rounds).toBeGreaterThan(0.95);
      if (composing(editor())) compose("compositionend");
      await pass(2000);
      check("the end");
      for (const path of paths) expect(sameLines(disk(path) ?? "")).toBe(sameLines(stored(path)));
      if (failures) expect(failed.mock.calls.length).toBeGreaterThan(25);
      // CodeMirror and React have nothing to say of it.
      expect(errors.mock.calls.filter(([first]) => first !== "note editor")).toEqual([]);
      expect(errors.mock.calls.length > 0).toBe(!!failures);
    },
    120_000,
  );

  describe.each(Object.entries(failing))("with an edit view that fails %s", (_, make) => {
    const layer = make((doc) => doc.toString().includes("!"));
    const failed = vi.fn();
    const show = (path = "a.md", props: Partial<EditorHostProps> = {}) =>
      host(path, { layer, onLayerFailed: failed, ...props });
    const type = (insert: string) => {
      const from = editor().state.doc.length;
      act(() =>
        editor().dispatch({
          changes: { from, insert },
          selection: { anchor: from + insert.length },
          userEvent: "input.type.compose",
        }),
      );
    };
    /** Composes `하`, and holds back `outside`. */
    async function hold(outside: string) {
      failed.mockClear();
      vi.spyOn(console, "error").mockImplementation(() => {});
      await open({ "a.md": "위\n글", "b.md": "다른 글" });
      const rendered = render(show());
      compose("compositionstart");
      type("하");
      act(() => docs().replace(key("a.md"), outside));
      expect(editor().state.doc.toString()).toBe("위\n글하");
      expect(failed).not.toHaveBeenCalled();
      return rendered;
    }

    test("as text is held, it goes in later even if the screen's callback throws", async () => {
      vi.spyOn(console, "error").mockImplementation(() => {});
      await open({ "a.md": "위\n글" });
      let now = false;
      const onLayerFailed = () => {
        throw new Error("callback");
      };
      render(show("a.md", { layer: make(() => now), onLayerFailed }));
      compose("compositionstart");
      type("하");
      now = true;
      expect(() => act(() => docs().replace(key("a.md"), "위쪽\n글하"))).toThrow("callback");
      if (composing(editor())) compose("compositionend");
      await pass(0);
      expect(editor().state.doc.toString()).toBe("위쪽\n글하");
    });

    test("in the middle of a word, the word goes on and what is held goes in", async () => {
      await hold("위쪽\n글하");
      type("!");
      expect(failed).toHaveBeenCalledTimes(1);
      expect(stored("a.md")).toBe("위쪽\n글하!");
      type("나");
      expect(stored("a.md")).toBe("위쪽\n글하!나");
      if (composing(editor())) compose("compositionend");
      await pass(2000);
      expect(editor().state.doc.toString()).toBe("위쪽\n글하!나");
      expect(disk("a.md")).toBe("위쪽\n글하!나");
    });

    test.each<[string, (rendered: ReturnType<typeof render>) => void]>([
      ["when the word ends", () => compose("compositionend")],
      ["when the editor is locked", (rendered) => rendered.rerender(show("a.md", { readOnly: true }))],
      ["when the note leaves the screen", (rendered) => rendered.rerender(show("b.md"))],
      ["when the editor is closed", (rendered) => rendered.unmount()],
    ])("on what is held, it goes in %s", async (_, end) => {
      const rendered = await hold("위쪽!\n글하");
      end(rendered);
      await pass(2000);
      expect(editorStates.get(docs().find(key("a.md"))?.id ?? "")?.doc.toString()).toBe("위쪽!\n글하");
      rendered.unmount();
      render(show());
      type("나");
      await pass(2000);
      expect(editor().state.doc.toString()).toBe("위쪽!\n글하나");
      expect(disk("a.md")).toBe("위쪽!\n글하나");
      expect(failed).toHaveBeenCalledTimes(1);
    });
  });

  test("what is held goes in right before the editor is locked", async () => {
    await open({ "a.md": "위\n글" });
    const rendered = render(createElement(EditorHost, { docKey: key("a.md") }));
    compose("compositionstart");
    act(() => editor().dispatch({ changes: { from: 3, insert: "하" }, userEvent: "input.type.compose" }));
    act(() => docs().replace(key("a.md"), "위쪽\n글하"));
    expect(editor().state.doc.toString()).toBe("위\n글하");
    rendered.rerender(createElement(EditorHost, { docKey: key("a.md"), readOnly: true }));
    expect(editor().state.readOnly).toBe(true);
    expect(editor().state.doc.toString()).toBe("위쪽\n글하");
  });

  test("a note with mixed line breaks is not changed by opening it, and by typing only at its lone CR", async () => {
    const bytes = resolve(__dirname, "../../../../crates/notes/tests/fixtures/awkward/mixed-eol.md");
    // What `decode_text` of the daemon gives: CRLF as LF, a CR that stands alone as it is.
    const text = readFileSync(bytes, "utf8").replaceAll("\r\n", "\n");
    expect(text).toContain("\r");
    await open({ "a.md": text, "b.md": "다른 글" });
    let changes = 0;
    const extensions = EditorView.updateListener.of((update) => {
      changes += update.transactions.filter((tr) => tr.docChanged).length;
    });
    const rendered = render(createElement(EditorHost, { docKey: key("a.md"), extensions }));
    await pass(2000);
    rendered.rerender(createElement(EditorHost, { docKey: key("b.md"), extensions }));
    rendered.rerender(createElement(EditorHost, { docKey: key("a.md"), extensions }));
    act(() => daemon.resync());
    await pass(2000);
    expect(changes).toBe(0);
    expect(disk("a.md")).toBe(text);
    expect(daemon.of("documents.save")).toEqual([]);

    act(() => editor().dispatch({ changes: { from: 0, insert: "글" }, userEvent: "input.type" }));
    await pass(2000);
    expect(changes).toBe(1);
    expect(disk("a.md")).toBe(`글${text.replaceAll("\r", "\n")}`);
  });
});
