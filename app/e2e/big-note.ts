/** A long note with every kind of block, for the measuring specs and the later editor tests. */

/** The picture the note shows, from the vault's root. A spec that wants it to load writes it there. */
export const PICTURE = "attachments/0123456789ab-picture.png";

const FRONT = "---\ntags: [측정]\n---\n\n# 큰 노트\n\n";

const paragraph = (n: number) =>
  `절 ${n}의 문단이다. 긴 노트에서 글을 칠 때 화면이 얼마나 빨리 따라오는지 보려고 둔 글이며 **굵은 글**과 [링크](https://example.invalid/${n})가 있다.`;

function section(n: number) {
  const diagram = n % 8 === 0 ? `\`\`\`mermaid\ngraph TD\n  A${n}[시작] --> B${n}[끝]\n\`\`\`\n\n` : "";
  return [
    `## 절 ${n}`,
    paragraph(n),
    "- 첫 항목\n  - 안쪽 항목\n    - 더 안쪽 항목\n- [ ] 남은 일\n- [x] 끝낸 일",
    "| 이름 | 값 |\n| --- | ---: |\n| 하나 | 1 |\n| 둘 | 2 |",
    "> [!note]- 접는 안내\n> 안내 안에 둔 글이다.",
    `![그림](${PICTURE})`,
    `\`\`\`rust\nfn section_${n}() -> u32 {\n    ${n}\n}\n\`\`\``,
    "",
  ]
    .join("\n\n")
    .concat(diagram);
}

const encoder = new TextEncoder();
const size = (text: string) => encoder.encode(text).length;

/** Exactly `bytes` long in UTF-8: whole sections, then one line of filler. */
export function bigNote(bytes: number): string {
  const parts = [FRONT];
  let left = bytes - size(FRONT);
  for (let n = 1; ; n++) {
    const next = section(n);
    if (size(next) > left) break;
    parts.push(next);
    left -= size(next);
  }
  if (left < 0) throw new Error(`A note needs at least ${size(FRONT)} bytes`);
  if (left) parts.push(`${"x".repeat(left - 1)}\n`);
  return parts.join("");
}

/** The end of the paragraph of the middle section, away from its list and table. */
export function typingPlace(note: string): number {
  const headings = [...note.matchAll(/^## .*\n\n/gm)];
  const middle = headings[Math.floor(headings.length / 2)];
  if (!middle) throw new Error("The note has no section");
  return note.indexOf("\n", middle.index + middle[0].length);
}
