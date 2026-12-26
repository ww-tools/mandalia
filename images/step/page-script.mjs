// Makes a built script need no other file, as far as that is certain: a text that is the name of a
// picture, font, sound or film in the finished pages becomes the file itself. Whether the page then
// works as one page is not read from the script. open-page.mjs opens it in a browser and sees.
import { createRequire } from "node:module";

/** From the step image, or in mandalia's own tests from its browser app. */
function parser() {
  for (const at of [import.meta.url, new URL("../../web/package.json", import.meta.url)]) {
    try {
      return createRequire(at)("acorn");
    } catch (e) {
      if (e.code !== "MODULE_NOT_FOUND") throw e;
    }
  }
  throw new Error("acorn is not installed");
}
const acorn = parser();

export function makeWhole(code, from, { types, lookup, dataUrl, unfit, elsewhere, inside }) {
  const split = () => unfit("The page's script is split into several files that load each other. An artifact needs it in one.");
  const media = `\\.(?:${Object.keys(types).join("|")})`;

  /** The file itself in place of its name, when the name is one of a picture, font, sound or film. */
  function put(ref) {
    if (/\s/.test(ref) || inside(ref) || elsewhere(ref)) return;
    const file = lookup(ref, from);
    if (file && types[file.slice(file.lastIndexOf(".") + 1).toLowerCase()]) return dataUrl(file) + (ref.match(/#.*$/)?.[0] ?? "");
  }

  /** Names inside a longer text: CSS, a list of pictures, or HTML. */
  const within = (s) =>
    s
      .replace(/url\(\s*(["']?)([^"'()\s]+)\1\s*\)/g, (all, q, ref) => (put(ref) ? `url(${q}${put(ref)}${q})` : all))
      .replace(new RegExp(`(^|,\\s*)(\\.{0,2}/[^\\s,]+|[^\\s,:]+${media})(?=\\s+[\\d.]+[wx]\\b)`, "gi"), (all, before, ref) =>
        put(ref) ? before + put(ref) : all,
      )
      .replace(/(\s(?:src|poster)=)(["'])([^"']+)\2/g, (all, k, q, ref) => (put(ref) ? k + q + put(ref) + q : all));

  let tree;
  try {
    tree = acorn.parse(code, { ecmaVersion: "latest", sourceType: "module" });
  } catch {
    try {
      tree = acorn.parse(code, { ecmaVersion: "latest", sourceType: "script", allowReturnOutsideFunction: true });
    } catch {
      unfit("The page's script could not be read, so it cannot be put into one page.");
    }
  }

  function* children(node) {
    for (const [k, v] of Object.entries(node)) {
      if (Array.isArray(v)) for (const one of v) one?.type && (yield [one, k]);
      else if (v?.type) yield [v, k];
    }
  }
  const isText = (n) => (n.type === "Literal" && typeof n.value === "string") || (n.type === "TemplateLiteral" && n.expressions.length === 0);
  const textOf = (n) => (n.type === "Literal" ? n.value : n.quasis[0].value.cooked);
  const keyed = (n) => n.type === "Property" || n.type === "PropertyDefinition" || n.type === "MethodDefinition";

  // A text that is also a key of an object is what something is looked up with, not a file.
  const keys = new Set();
  const texts = [];
  (function walk(node, parent, k) {
    if (/^(Import|Export\w*)Declaration$/.test(node.type) && node.source) split();
    if (node.type === "ImportExpression" && isText(node.source) && !/^(data|blob):/i.test(textOf(node.source) ?? "")) split();
    const key = parent && keyed(parent) && k === "key";
    if (key && isText(node)) keys.add(textOf(node));
    const name = key || (parent?.type === "MemberExpression" && k === "property");
    if (!name && (isText(node) || node.type === "TemplateElement")) texts.push([node, parent]);
    for (const [one, at] of children(node)) walk(one, node, at);
  })(tree);

  const quoted = (s, q) => q + inner(s, q) + q;
  const inner = (s, q) =>
    s
      .replaceAll("\\", "\\\\")
      .replaceAll(q, `\\${q}`)
      .replaceAll("\n", "\\n")
      .replaceAll("\r", "\\r")
      .replaceAll("${", q === "`" ? "\\${" : "${");
  const edits = [];
  for (const [node, parent] of texts) {
    if (node.type === "TemplateElement") {
      // Between the parts of a text that is put together while the page runs. One written whole is taken above.
      const s = node.value.cooked;
      if (parent.expressions.length && s != null && within(s) !== s) edits.push([node.start, node.end, inner(within(s), "`")]);
      continue;
    }
    const s = textOf(node);
    if (s == null || keys.has(s)) continue;
    const now = put(s) ?? within(s);
    if (now !== s) edits.push([node.start, node.end, quoted(now, "'\"`".includes(code[node.start]) ? code[node.start] : '"')]);
  }

  let out = code;
  for (const [start, end, text] of edits.sort((a, b) => b[0] - a[0])) out = out.slice(0, start) + text + out.slice(end);
  return out;
}
