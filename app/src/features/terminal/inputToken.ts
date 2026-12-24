/**
 * A ticket for "typing into this shell right now". It becomes another object once the input loses
 * focus or the attachment changes, and there is none while nothing is attached.
 */
export interface InputToken {
  current(): object | undefined;
  dispose(): void;
}

export function trackInputToken(area: HTMLElement, attachment: () => object | undefined): InputToken {
  let owner: object | undefined;
  let token: object | undefined;
  const blur = () => {
    // The whole window losing focus (clipboard permission prompt, another app) does not count.
    if (document.hasFocus()) owner = undefined;
  };
  area.addEventListener("blur", blur);
  return {
    current() {
      const next = attachment();
      if (!next) return undefined;
      if (next !== owner) {
        owner = next;
        token = {};
      }
      return token;
    },
    dispose: () => area.removeEventListener("blur", blur),
  };
}
