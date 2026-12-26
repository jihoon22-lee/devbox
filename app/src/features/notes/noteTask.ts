const LIMIT = 64 * 1024;
export function noteTaskPrompt(text: string, selected: string): { prompt: string; truncated: boolean } {
  const prompt = selected || text;
  const bytes = new TextEncoder().encode(prompt);
  if (bytes.length <= LIMIT) return { prompt, truncated: false };
  let end = LIMIT;
  while (end > 0 && (bytes[end]! & 0xc0) === 0x80) end -= 1;
  return { prompt: new TextDecoder().decode(bytes.subarray(0, end)), truncated: true };
}

/** What a draft says of the note it came from; `line` and `lines` count in the text that was taken. */
export interface NoteTaskInfo {
  title: string;
  /** Nothing was selected. */
  whole: boolean;
  cut?: { line: number; lines: number };
}
export function noteTaskInfo(title: string, text: string, selected: string): NoteTaskInfo {
  const whole = !selected;
  const { prompt, truncated } = noteTaskPrompt(text, selected);
  if (!truncated) return { title, whole };
  const count = (part: string) => part.split("\n").length;
  // A cut right behind a line break ends in the line before it.
  return { title, whole, cut: { line: count(prompt.replace(/\n$/, "")), lines: count(selected || text) } };
}
