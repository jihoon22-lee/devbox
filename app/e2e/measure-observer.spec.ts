import { expect, test } from "@playwright/test";
import { installSeen } from "./measure";

test("paint sampling checks the last marker across text nodes without joining the log", async ({ page }) => {
  await page.setContent("<main></main>");
  await page.evaluate(installSeen);
  const result = await page.evaluate(async () => {
    const root = document.querySelector("main")!;
    const text = "⟦한글😀⟧";
    const earlier = document.createElement("span");
    earlier.textContent = text;
    const end = document.createElement("strong");
    for (let i = 0; i < text.length; i++) end.append(document.createTextNode(text[i]!));
    root.append(earlier, " 앞 ", end);
    const read = Object.getOwnPropertyDescriptor(Node.prototype, "textContent")!.get!;
    let joins = 0;
    Object.defineProperty(root, "textContent", {
      get() {
        joins++;
        return read.call(this);
      },
    });
    const drawn = await window.seen(() => ({ root, text }));
    end.hidden = true;
    const hidden = await window.seen(() => ({ root, text }), 200);
    const automatic = joins;
    const first = await window.seen(() => ({ root, text, offset: 0 }));
    return { drawn, hidden, automatic, first };
  });
  expect(result.drawn).not.toBeNull();
  expect(result.hidden).toBeNull();
  expect(result.automatic).toBe(0);
  expect(result.first).not.toBeNull();
});
