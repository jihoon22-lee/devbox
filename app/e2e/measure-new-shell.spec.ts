import { attachJson, livePane, outputShown, PANE, percentile, RUNS, sampleSets } from "./measure";
import { expect, test } from "./support";

// Compares builds, so it checks no limit and the normal E2E run skips it. Set DEVBOX_MEASURE=1 to run it.
test.skip(!process.env.DEVBOX_MEASURE, "측정할 때만 실행한다");

declare global {
  interface Window {
    newShellPressedAt: number;
  }
}

test("time from Ctrl+Shift+T to the first output of a new shell", async ({ page, stack }, info) => {
  test.setTimeout(20 * 60_000);
  await page.addInitScript(() => {
    window.newShellPressedAt = 0;
    window.addEventListener(
      "keydown",
      (event) => {
        if (event.ctrlKey && event.shiftKey && event.code === "KeyT") window.newShellPressedAt = performance.now();
      },
      true,
    );
  });
  await page.goto(`/terminal?gateway=${encodeURIComponent(stack.gatewayUrl)}&renderer=dom`);
  await expect(page.getByText("데몬 연결됨")).toBeVisible();
  await page.getByRole("button", { name: "새 터미널", exact: true }).click();
  // This shell stays open, so every measured request starts beside an active pane.
  const anchor = (await livePane(page, {})).session;
  let count = 1000;
  const measure = async () => {
    // A shell that ended leaves the keyboard on the next pane's frame, not in its terminal.
    await page.locator(`${PANE}[data-terminal-session="${anchor}"]`).click();
    await livePane(page, { id: anchor });
    count += 1;
    await page.evaluate(() => {
      window.newShellPressedAt = 0;
    });
    await page.keyboard.press("Control+Shift+T");
    const { session, at: readyAt } = await livePane(page, { not: anchor });
    // The typed text is not the output: the shell adds the numbers.
    const [outputAt] = await Promise.all([
      outputShown(page, session, `m${count}`),
      page.keyboard.type(`echo m$((${count - 1}+1))\n`),
    ]);
    const pressedAt = await page.evaluate(() => window.newShellPressedAt);
    if (!pressedAt) throw new Error("The shortcut was not seen");
    await stack.rpc("terminal.close", { id: session });
    await expect(page.locator(`${PANE}[data-terminal-session="${session}"]`)).toHaveCount(0);
    return { ready: readyAt - pressedAt, output: outputAt - pressedAt };
  };
  const sets = (await sampleSets(measure)).map((samples) => {
    const outputs = samples.map((sample) => sample.output);
    return { p50: percentile(outputs, 0.5), p95: percentile(outputs, 0.95), samples };
  });
  const summary = {
    runsPerSet: RUNS,
    medianP50: percentile(
      sets.map((set) => set.p50),
      0.5,
    ),
    medianP95: percentile(
      sets.map((set) => set.p95),
      0.5,
    ),
    sets,
  };
  await attachJson(info, "new-shell", summary);
});
