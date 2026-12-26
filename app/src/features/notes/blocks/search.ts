/** Finding a block in the list by its name or by another word for it, also while a syllable is composed. */
import { type BlockEntry, blockEntries } from "./entries";

const FIRST = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
const LAST =
  " ㄱ ㄲ ㄱㅅ ㄴ ㄴㅈ ㄴㅎ ㄷ ㄹ ㄹㄱ ㄹㅁ ㄹㅂ ㄹㅅ ㄹㅌ ㄹㅍ ㄹㅎ ㅁ ㅂ ㅂㅅ ㅅ ㅆ ㅇ ㅈ ㅊ ㅋ ㅌ ㅍ ㅎ".split(" ");

/**
 * The letters of the syllables in the order they are typed in. What stands there while `제목` is typed, `ㅈ`, `제`
 * and `젬`, is the start of it then.
 */
const letters = (text: string) =>
  text
    .toLowerCase()
    .replace(/\s/g, "")
    .replace(/[가-힣]/g, (syllable) => {
      const at = syllable.charCodeAt(0) - 0xac00;
      const vowel = String.fromCharCode(0x314f + (Math.floor(at / 28) % 21));
      return `${FIRST[Math.floor(at / 588)]}${vowel}${LAST[at % 28]}`;
    });

/** From the start of any of its words. */
const begins = (name: string, wanted: string) =>
  name.split(" ").some((_, index, words) => letters(words.slice(index).join("")).startsWith(wanted));

/** The blocks that begin with what is typed: first those by their name, each kind in the order of the list. */
export function searchEntries(query: string): BlockEntry[] {
  const wanted = letters(query);
  const named = blockEntries.filter(({ name }) => begins(name, wanted));
  const others = blockEntries.filter((entry) => !named.includes(entry));
  return [...named, ...others.filter(({ words }) => words.some((word) => begins(word, wanted)))];
}
