import type { SendHow } from "./useSend";

export interface SentParts {
  images: string[];
  quotes: string[];
  edits?: Record<string, string | undefined>;
}
export interface Attempt {
  task: string;
  requestId: string;
  hash: string;
  how: SendHow;
  parts: SentParts;
  id: string;
  startedMs: number;
  renewedMs: number;
}

// Renewing a call must never overwrite another window's new attempt or cancellation.
export const SUBMISSIONS_KEY = "devbox.chatSubmits";
const PREFIX = "devbox.chatAttempt.";
const LEASE_MS = 30_000;
const RENEW_MS = 10_000;
const timers = new Map<string, ReturnType<typeof setInterval>>();
const listeners = new Set<() => void>();
let expires: ReturnType<typeof setTimeout> | undefined;

export function activeAttempts(prune = false): Attempt[] {
  const now = Date.now();
  const active: Attempt[] = [];
  try {
    for (const key of Object.keys(localStorage)) {
      if (!key.startsWith(PREFIX)) continue;
      let attempt: Attempt | null;
      try {
        attempt = JSON.parse(localStorage.getItem(key) ?? "null");
      } catch {
        continue;
      }
      if (
        !attempt ||
        key !== PREFIX + attempt.id ||
        !Array.isArray(attempt.parts?.images) ||
        !Array.isArray(attempt.parts?.quotes)
      )
        continue;
      if (attempt.renewedMs + LEASE_MS > now) active.push(attempt);
      else if (prune) localStorage.removeItem(key);
    }
  } catch {
    // Storage can be unavailable. A send with parts requires a successful write.
  }
  return active;
}

function schedule() {
  clearTimeout(expires);
  if (!listeners.size) return;
  const until = Math.min(...activeAttempts(true).map((a) => a.renewedMs + LEASE_MS));
  if (Number.isFinite(until)) expires = setTimeout(changed, Math.max(0, until - Date.now()));
}
export function changed() {
  schedule();
  for (const run of listeners) run();
}
window.addEventListener("storage", ({ key }) => {
  if (key === null || key === SUBMISSIONS_KEY || key.startsWith(PREFIX)) changed();
});
export function subscribeSubmissions(run: () => void) {
  listeners.add(run);
  schedule();
  return () => {
    listeners.delete(run);
    if (!listeners.size) clearTimeout(expires);
  };
}

export function startAttempt(request: Omit<Attempt, "startedMs" | "renewedMs" | "id">) {
  const now = Date.now();
  const id = crypto.randomUUID();
  const key = PREFIX + id;
  const attempt: Attempt = { ...request, id, startedMs: now, renewedMs: now };
  try {
    localStorage.setItem(key, JSON.stringify(attempt));
  } catch {
    return;
  }
  timers.set(
    id,
    setInterval(() => {
      try {
        if (localStorage.getItem(key) === null) {
          stopAttempt(id);
          return;
        }
        attempt.renewedMs = Date.now();
        localStorage.setItem(key, JSON.stringify(attempt));
      } catch {
        // Retry on the next tick while this window still has a call.
      }
    }, RENEW_MS),
  );
  return attempt;
}

export function stopAttempt(id: string) {
  clearInterval(timers.get(id));
  timers.delete(id);
  try {
    localStorage.removeItem(PREFIX + id);
  } catch {
    // Without renewal a record can only live for the remainder of its lease.
  }
}

export function forgetTimers() {
  clearTimeout(expires);
  for (const timer of timers.values()) clearInterval(timer);
  timers.clear();
}
