import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import * as diagrams from "./diagram";
import { Preview } from "./Preview";
import { holdNote, NotesWire } from "./test-wire";

const fetchAttempt = vi.fn();
const imageUrls: string[] = [];
let xhrAttempt: ReturnType<typeof vi.spyOn>;

function watchNetwork() {
  imageUrls.length = 0;
  class TrackedImage {
    naturalWidth = 10;
    naturalHeight = 10;
    set src(url: string) {
      imageUrls.push(url);
    }
    async decode() {}
  }
  vi.stubGlobal("Image", TrackedImage);
  fetchAttempt.mockReset();
  vi.stubGlobal("fetch", fetchAttempt.mockRejectedValue(new Error("unexpected resource request")));
  xhrAttempt = vi.spyOn(XMLHttpRequest.prototype, "open").mockImplementation(() => {
    throw new Error("unexpected XHR");
  });
}

function checkNetwork() {
  try {
    expect(imageUrls).toEqual([]);
    expect(fetchAttempt).not.toHaveBeenCalled();
    expect(xhrAttempt).not.toHaveBeenCalled();
  } finally {
    xhrAttempt.mockRestore();
    vi.unstubAllGlobals();
  }
}

beforeEach(watchNetwork);
afterEach(() => {
  try {
    cleanup();
  } finally {
    checkNetwork();
  }
});

test.each([
  'flowchart TD\nA@{ img: "https://example.invalid/tracker.png", label: "image", h: 60 }',
  'sequenceDiagram\nparticipant A\nproperties A: {"icon":"https://example.invalid/tracker.png"}\nA->>A: hi',
  'sequenceDiagram\nparticipant A\nproperties A: {"icon":"tracker.png"}\nA->>A: hi',
])("real Mermaid cannot load or insert resource images: %s", async (source) => {
  const wire = new NotesWire();
  wire.handlers["notes.render"] = () => ({
    html: '<div class="mermaid-block" data-idx="0"></div>',
    mermaid: [source],
  });
  holdNote("a.md", "diagram");
  render(
    <RpcProvider client={wire.client}>
      <Preview path="a.md" onOpenNote={() => {}} />
    </RpcProvider>,
  );
  await screen.findByText("외부 리소스 차단을 위해 이 다이어그램 종류나 문법은 표시하지 않습니다.");
  expect(imageUrls).toEqual([]);
});

describe("allowed diagrams", () => {
  // Check module evaluation separately so a cold import does not consume a preview hook.
  beforeAll(async () => {
    watchNetwork();
    try {
      await import("mermaid");
    } finally {
      checkNetwork();
    }
  }, 60_000);

  test.each(["flowchart TD; A-->B", "sequenceDiagram\nparticipant A\nA->>A: hi"])(
    "ordinary vector Mermaid still renders: %s",
    async (source) => {
      const original = Object.getOwnPropertyDescriptor(SVGElement.prototype, "getBBox");
      const textLength = Object.getOwnPropertyDescriptor(SVGElement.prototype, "getComputedTextLength");
      Object.defineProperty(SVGElement.prototype, "getComputedTextLength", { configurable: true, value: () => 10 });
      Object.defineProperty(SVGElement.prototype, "getBBox", {
        configurable: true,
        value: () => ({ x: 0, y: 0, width: 10, height: 10 }),
      });
      try {
        const wire = new NotesWire();
        wire.handlers["notes.render"] = () => ({
          html: '<div class="mermaid-block" data-idx="0"></div>',
          mermaid: [source],
        });
        holdNote("a.md", "diagram");
        const draw = vi.spyOn(diagrams, "drawDiagram");
        const view = render(
          <RpcProvider client={wire.client}>
            <Preview path="a.md" onOpenNote={() => {}} />
          </RpcProvider>,
        );
        // Mermaid loads its diagram and layout lazily. Await the preview's own
        // render, including its deadline, before checking the resulting DOM.
        await waitFor(() => expect(draw).toHaveBeenCalledExactlyOnceWith(source, expect.any(AbortSignal)));
        expect(await draw.mock.results[0]!.value).toHaveProperty("svg");
        await waitFor(() => expect(view.container.querySelector("svg")).not.toBeNull());
        const svg = view.container.querySelector("svg");
        const labels = [...(svg?.querySelectorAll("text,tspan") ?? [])].map((el) => el.textContent).join(" ");
        expect(labels).toContain("A");
        expect(labels).toContain(source.startsWith("flowchart") ? "B" : "hi");
        expect(svg?.querySelector("path,line,rect")).not.toBeNull();
        expect(svg?.querySelector("image,use,foreignObject,[href],[src]")).toBeNull();
        expect(svg?.outerHTML).not.toMatch(/url\(\s*["']?(?:https?:|\/\/)|@import/i);
      } finally {
        if (textLength) Object.defineProperty(SVGElement.prototype, "getComputedTextLength", textLength);
        else Reflect.deleteProperty(SVGElement.prototype, "getComputedTextLength");
        if (original) Object.defineProperty(SVGElement.prototype, "getBBox", original);
        else Reflect.deleteProperty(SVGElement.prototype, "getBBox");
      }
    },
  );
});
