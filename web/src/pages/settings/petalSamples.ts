// What a sample of one of Petal's choices needs and Petal gives to the whole page only: read from the text of its
// tokens.css.

/** The declarations of every rule with this selector, the later ones over the earlier. Rules in @media are not
 *  read: they hold for some windows only. */
function declared(css: string, selector: string): Record<string, string> {
  const found: Record<string, string> = {};
  let depth = 0;
  let head = "";
  let body = "";
  for (const part of css.replace(/\/\*[\s\S]*?\*\//g, "").split(/([{}])/)) {
    if (part === "{") depth++;
    else if (part === "}") {
      depth--;
      if (
        depth === 0 &&
        head
          .split(",")
          .map((s) => s.trim())
          .includes(selector)
      )
        for (const [, name = "", value = ""] of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+)/g)) found[name] = value.trim();
      if (depth === 0) head = body = "";
    } else if (depth === 0) head = part;
    else body += part;
  }
  return found;
}

/** The three colors of a sample, in the usual theme. A theme may leave out any that is the same as this. */
export function usualColors(tokens: string, light: "day" | "lamplight"): Record<"--ground" | "--btn" | "--line", string> {
  const all = { ...declared(tokens, ":root"), ...declared(tokens, `:root[data-light="${light}"]`) };
  return { "--ground": all["--ground"] ?? "", "--btn": all["--btn"] ?? "", "--line": all["--line"] ?? "" };
}

/** The fonts of a typeface's headings. The usual typeface has no rule of its own. */
export function serifOf(tokens: string, type: string): string {
  return declared(tokens, `:root[data-type="${type}"]`)["--serif"] ?? declared(tokens, ":root")["--serif"] ?? "";
}
