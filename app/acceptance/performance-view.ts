// Used only after the isolated Windows terminal measurements and cleanup.
// The native owner verifies PID, executable, port and origin before evaluating this.
const wait = () => new Promise<void>((resolve) => setTimeout(resolve, 100));

function requireVisible(element: Element) {
  if (element.closest('[hidden], [inert], [aria-hidden="true"]')) throw Error("Hidden element");
  if (typeof element.checkVisibility === "function") {
    if (!element.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) throw Error("Hidden element");
    return;
  }
  for (let current: Element | null = element; current; current = current.parentElement) {
    const css = getComputedStyle(current);
    if (css.display === "none" || css.visibility === "hidden" || css.visibility === "collapse" || css.opacity === "0")
      throw Error("Hidden element");
  }
}

function controls(selector: string, text?: string) {
  if (document.querySelector('[role="dialog"], [role="alertdialog"]')) throw Error("Modal open");
  const buttons = Array.from(document.querySelectorAll<HTMLButtonElement>(selector)).filter(
    (button) => !button.disabled && (!text || button.textContent?.trim() === text),
  );
  if (buttons.length > 1) throw Error("Ambiguous control");
  if (buttons[0]) requireVisible(buttons[0]);
  return buttons[0];
}

function value(area: Element, label: string, unit: string) {
  const title = Array.from(area.querySelectorAll("dt")).find((dt) => dt.textContent === label);
  const cell = title?.nextElementSibling;
  if (!title || !cell) return;
  const number = cell.lastElementChild ?? cell;
  requireVisible(title);
  requireVisible(number);
  const text = number.textContent?.trim();
  if (!text?.endsWith(unit)) return;
  const digits = text.slice(0, -unit.length).trim().replaceAll(",", "");
  if (/^\d+(\.\d+)?$/.test(digits)) return Number(digits);
}

function readPanel() {
  const panel = document.querySelector('[role="tabpanel"][aria-label="성능"]');
  if (!panel || panel.querySelector('[role="status"]')) return;
  requireVisible(panel);
  if (panel.querySelector('[role="alert"]')) throw Error("Diagnostic failure");
  const count = Array.from(panel.querySelectorAll('section[aria-label="연결과 구독"] span')).find((s) =>
    /^활성 \d+개$/.test(s.textContent ?? ""),
  );
  if (!count) return;
  requireVisible(count);
  const active = count.textContent?.match(/^활성 (\d+)개$/)?.[1];
  const numbers = {
    cpuPercent: value(panel, "CPU", "%"),
    rssMiB: value(panel, "메모리 (RSS)", "MiB"),
    p50Ms: value(panel, "중앙값 (p50)", "ms"),
    p95Ms: value(panel, "p95", "ms"),
    bridgeMs: value(panel, "브리지 연결", "ms"),
    firstMs: value(panel, "에이전트 목록 첫 표시", "ms"),
    active: Number(active),
  };
  if (Object.values(numbers).every(Number.isFinite)) return numbers;
}

export async function performanceView() {
  const native = (
    window as unknown as {
      __TAURI_INTERNALS__?: {
        metadata?: { currentWindow?: { label?: string } };
        invoke: (command: string) => Promise<string>;
      };
    }
  ).__TAURI_INTERNALS__;
  if (
    native?.metadata?.currentWindow?.label !== "main" ||
    (await native.invoke("plugin:app|identifier")) !== "io.github.jihoon22lee.devbox.accept"
  )
    throw Error("Expected the accept main window");
  const settings = controls('nav[aria-label="섹션"] button[aria-label="설정"]');
  if (!settings) throw Error("Settings unavailable");
  settings.click();
  let opened = false;
  for (let i = 0; i < 100; i++) {
    await wait();
    if (!opened) {
      const tab = controls('[role="tablist"][aria-label="설정 탭"] button[role="tab"]', "성능");
      if (!tab) continue;
      tab.click();
      opened = true;
      continue;
    }
    const row = readPanel();
    if (row) return row;
  }
  throw Error("No complete performance panel");
}
