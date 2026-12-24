/** Splits a text into the key steps of the Korean two-set input method. */

export interface Step {
  /** The physical key (`KeyboardEvent.code`) of a jamo, "" for a character that is not composed. */
  code: string;
  shift: boolean;
  /** The syllable this key makes final, "" when the composition only grows. */
  commit: string;
  /** What is being composed after this key, "" after a plain character. */
  preview: string;
  /** A character typed as it is (a space, a Latin letter), after `commit`. */
  plain: string;
}

const CHO = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
const JUNG = "ㅏㅐㅑㅒㅓㅔㅕㅖㅗㅘㅙㅚㅛㅜㅝㅞㅟㅠㅡㅢㅣ";
/** Index 0 is "no final". */
const JONG = " ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ";

/** The keys of the two-set layout. An upper-case letter is that key with Shift. */
const KEYS: Record<string, string> = Object.fromEntries(
  [..."ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎㅏㅐㅑㅒㅓㅔㅕㅖㅗㅛㅜㅠㅡㅣ"].map((jamo, i) => [
    jamo,
    "rRseEfaqQtTdwWczxvgkoiOjpuPhynbml"[i] as string,
  ]),
);

/** The jamo that take two keys, as vowels and as final consonants. */
const PAIRS: Record<string, string> = {
  ㅘ: "ㅗㅏ",
  ㅙ: "ㅗㅐ",
  ㅚ: "ㅗㅣ",
  ㅝ: "ㅜㅓ",
  ㅞ: "ㅜㅔ",
  ㅟ: "ㅜㅣ",
  ㅢ: "ㅡㅣ",
  ㄳ: "ㄱㅅ",
  ㄵ: "ㄴㅈ",
  ㄶ: "ㄴㅎ",
  ㄺ: "ㄹㄱ",
  ㄻ: "ㄹㅁ",
  ㄼ: "ㄹㅂ",
  ㄽ: "ㄹㅅ",
  ㄾ: "ㄹㅌ",
  ㄿ: "ㄹㅍ",
  ㅀ: "ㄹㅎ",
  ㅄ: "ㅂㅅ",
};
const joined = (first: string, second: string) => Object.keys(PAIRS).find((whole) => PAIRS[whole] === first + second);

/** The jamo of a character, one for each key; nothing for a character that is not Hangul. */
function jamoOf(char: string): string[] {
  const at = char.charCodeAt(0) - 0xac00;
  const parts =
    at >= 0 && at < 11172
      ? [CHO[Math.floor(at / 588)], JUNG[Math.floor(at / 28) % 21], at % 28 ? JONG[at % 28] : ""]
      : KEYS[char] || PAIRS[char]
        ? [char]
        : [];
  return parts.flatMap((jamo) => (jamo ? [...(PAIRS[jamo] ?? jamo)] : []));
}

interface Syllable {
  cho: string;
  jung: string;
  jong: string;
}
const EMPTY: Syllable = { cho: "", jung: "", jong: "" };

function show({ cho, jung, jong }: Syllable): string {
  if (!cho || !jung) return cho || jung;
  return String.fromCharCode(0xac00 + CHO.indexOf(cho) * 588 + JUNG.indexOf(jung) * 28 + JONG.indexOf(jong || " "));
}

/** What one jamo does to the syllable being composed: the text it makes final and what is composed next. */
function press(now: Syllable, jamo: string): [string, Syllable] {
  const { cho, jung, jong } = now;
  if (JUNG.includes(jamo)) {
    if (jong) {
      // The final consonant, or the second of two, starts the next syllable.
      const [kept, moved] = [...(PAIRS[jong] ?? ` ${jong}`)] as [string, string];
      return [show({ cho, jung, jong: kept.trim() }), { cho: moved, jung: jamo, jong: "" }];
    }
    if (!jung) return ["", { cho, jung: jamo, jong: "" }];
    const both = joined(jung, jamo);
    return both ? ["", { cho, jung: both, jong: "" }] : [show(now), { ...EMPTY, jung: jamo }];
  }
  if (cho && jung) {
    const final = jong ? joined(jong, jamo) : JONG.includes(jamo) ? jamo : undefined;
    if (final) return ["", { cho, jung, jong: final }];
  }
  return [show(now), { ...EMPTY, cho: jamo }];
}

export function hangulSteps(text: string): Step[] {
  const steps: Step[] = [];
  let now = EMPTY;
  for (const char of text) {
    const jamo = jamoOf(char);
    if (!jamo.length) {
      steps.push({ code: "", shift: false, commit: show(now), preview: "", plain: char });
      now = EMPTY;
      continue;
    }
    for (const one of jamo) {
      const [commit, next] = press(now, one);
      now = next;
      const key = KEYS[one] as string;
      steps.push({
        code: `Key${key.toUpperCase()}`,
        shift: key !== key.toLowerCase(),
        commit,
        preview: show(now),
        plain: "",
      });
    }
  }
  const typed = steps.map((step) => step.commit + step.plain).join("") + show(now);
  if (typed !== text) throw new Error(`The two-set keys type ${typed}, not ${text}`);
  return steps;
}
