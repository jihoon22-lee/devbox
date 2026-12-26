import { attachJson, sampleSets, summarize } from "./measure";
import { test } from "./support";

test.skip(process.env.DEVBOX_MEASURE !== "1", "측정할 때만 실행한다");

test("publish a changed command title", async ({ page, stack }, info) => {
  await page.goto("/e2e/commands.html?gateway=" + encodeURIComponent(stack.gatewayUrl));
  for (const size of [500, 1000]) {
    const sets = await sampleSets(() => page.evaluate((n) => window.publish(n), size));
    await attachJson(info, "commands-" + size, summarize(sets));
  }
});
