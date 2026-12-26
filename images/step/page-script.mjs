// Makes a built script need no other file. It is read as a program, not searched as text: whether
// "./a.png" is a file, a key to look something up with or words to show depends on where it stands,
// and what a picture loads may be written far from the picture.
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

/** Stands for a part of a text that is only known while the page runs. */
const HOLE = "\0";
const LOADS = new Set(["src", "srcset", "poster"]);
const PICTURE = /^(image|img|photo|icon)$/;
const WORDS = /^(children|alt|title|download|placeholder|className|id|key|aria-?label|textContent|innerText)$/i;
const LOOKUPS = /^(startsWith|endsWith|includes|indexOf|lastIndexOf|replace|replaceAll|split|match|has|get|getItem|setItem|localeCompare)$/;
const EACH = /^(map|forEach|flatMap|filter|find|some|every)$/;
const COMPARES = /^([!=]==?|in)$/;
const FUNCTION = /Function/;
const PART = "\\.(?:json|csv|txt|xml|pdf|wasm|webmanifest|m?js|css|html)";

export function makeWhole(code, from, { files, types, lookup, dataUrl, unfit, elsewhere, inside }) {
  const media = `\\.(?:${Object.keys(types).join("|")})`;
  const isMedia = (ref) => new RegExp(`${media}(?:[?#]|$)`, "i").test(ref);
  const isFile = (ref) => isMedia(ref) || new RegExp(`${PART}(?:[?#]|$)`, "i").test(ref);
  const rooted = (ref) => /^\.{0,2}\/[^/]/.test(ref);
  const folders = new Set([...files].flatMap((f) => f.split("/").slice(0, -1).map((_, i, all) => all.slice(0, i + 1).join("/"))));

  const outside = (ref) => unfit(`The page loads something from elsewhere (${ref.split(HOLE)[0].slice(0, 80)}), which an artifact cannot do.`);
  const missing = (ref) => unfit(`A file the page needs is missing: ${ref.slice(0, 120)}`);
  const together = () => unfit("The page puts file names together while it runs, so the files cannot be put into one page.");
  const split = () => unfit("The page's script is split into several files that load each other. An artifact needs it in one.");
  const server = () => unfit("The page reads from a server while it runs, and an artifact has none.");

  /** The file itself, in place of its name. */
  function put(ref) {
    const file = lookup(ref, from);
    const end = file.slice(file.lastIndexOf(".") + 1).toLowerCase();
    if (["js", "mjs"].includes(end)) split();
    if (!types[end]) unfit(`The page reads the file ${file} while it runs, which does not fit into one page.`);
    return dataUrl(file) + (ref.match(/#.*$/)?.[0] ?? "");
  }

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

  // First every name and what it is given, so that a picture's address can be followed to where it
  // is written.
  const scopes = new Map();
  const keys = new Set();
  const given = new Map();
  const nameOf = (n, computed) => (n.type === "Identifier" && !computed ? n.name : n.type === "Literal" && typeof n.value === "string" ? n.value : undefined);
  const callee = (n) => (n.type === "SequenceExpression" ? callee(n.expressions.at(-1)) : n.type === "ChainExpression" ? callee(n.expression) : n);
  const called = (n) => {
    const c = callee(n.callee);
    return c.type === "MemberExpression" ? nameOf(c.property, c.computed) : c.name;
  };

  function* children(node) {
    for (const [k, v] of Object.entries(node)) {
      if (Array.isArray(v)) for (const one of v) one?.type && (yield [one, k]);
      else if (v?.type) yield [v, k];
    }
  }
  const newScope = (up, whole) => ({ up, whole: whole ?? up.whole, names: new Map() });
  const bind = (scope, name, what) => {
    const b = scope.names.get(name) ?? [];
    scope.names.set(name, b);
    if (what) b.push(what);
  };
  const known = (scope, name) => {
    for (let s = scope; s; s = s.up) if (s.names.has(name)) return s.names.get(name);
  };
  const UNKNOWN = { unknown: true };
  function declare(p, scope, what) {
    if (p.type === "Identifier") bind(scope, p.name, what);
    else if (p.type === "AssignmentPattern") {
      declare(p.left, scope, what);
      declare(p.left, scope, { node: p.right, scope });
    } else if (p.type === "RestElement") declare(p.argument, scope, UNKNOWN);
    else if (p.type === "ObjectPattern")
      for (const one of p.properties) {
        const key = one.type === "Property" && nameOf(one.key, one.computed);
        declare(one.value ?? one, scope, key ? { key } : UNKNOWN);
      }
    else if (p.type === "ArrayPattern")
      p.elements.forEach((one, i) => {
        // const [photo, setPhoto] = useState("/a.png")
        const state = i === 0 && what?.node?.type === "CallExpression" && called(what.node) === "useState" && what.node.arguments[0];
        if (one) declare(one, scope, state ? { node: state, scope, first: true } : UNKNOWN);
      });
  }
  const later = [];
  function learn(node, scope, parent) {
    let here = scope;
    if (FUNCTION.test(node.type)) {
      if (node.id && node.type === "FunctionDeclaration") bind(scope, node.id.name, UNKNOWN);
      here = newScope(scope, null);
      here.whole = here;
      // In list.map((photo) => …) the first name is each entry of the list.
      const list = parent?.type === "CallExpression" && parent.arguments[0] === node && EACH.test(called(parent) ?? "") && callee(parent.callee).object;
      for (const [i, p] of node.params.entries()) declare(p, here, list && i === 0 ? { each: list, scope } : UNKNOWN);
    } else if (/^(BlockStatement|For\w*Statement|SwitchStatement|CatchClause|StaticBlock)$/.test(node.type)) {
      here = newScope(scope);
      if (node.type === "CatchClause" && node.param) declare(node.param, here, UNKNOWN);
      if (node.type === "ForOfStatement" && node.left.type === "VariableDeclaration") node.left.each = node.right;
    } else if (node.type === "VariableDeclaration") {
      const at = node.kind === "var" ? scope.whole : scope;
      for (const d of node.declarations) declare(d.id, at, d.init ? { node: d.init, scope } : node.each ? { each: node.each, scope } : /^For/.test(parent?.type) ? UNKNOWN : undefined);
    } else if (node.type === "ClassDeclaration" && node.id) bind(scope, node.id.name, UNKNOWN);
    else if (/^Import\w*Specifier$/.test(node.type)) bind(scope, node.local.name, UNKNOWN);
    else if (node.type === "UpdateExpression" && node.argument.type === "Identifier") later.push(() => known(scope, node.argument.name)?.push(UNKNOWN));
    else if (node.type === "AssignmentExpression" && node.left.type === "Identifier")
      later.push(() => known(scope, node.left.name)?.push({ node: node.right, scope }, ...(node.operator === "+=" ? [UNKNOWN] : [])));
    else if (node.type === "ObjectExpression")
      for (const p of node.properties) {
        const name = p.type === "Property" && nameOf(p.key, p.computed);
        if (!name) continue;
        if (p.key.type === "Literal") keys.add(name);
        given.set(name, [...(given.get(name) ?? []), { node: p.value, scope }]);
      }
    scopes.set(node, here);
    for (const [one] of children(node)) learn(one, here, node);
  }
  const top = newScope(null, {});
  top.whole = top;
  learn(tree, top);
  for (const f of later) f();

  /** A text or texts put together, in order. `undefined` for anything else. */
  function parts(node) {
    if (node.type === "Literal") return typeof node.value === "string" ? [node.value] : undefined;
    if (node.type === "TemplateLiteral") return node.quasis.flatMap((q, i) => [q.value.cooked ?? HOLE, ...(node.expressions[i] ? [node.expressions[i]] : [])]);
    if (node.type !== "BinaryExpression" || node.operator !== "+") return;
    const [a, b] = [parts(node.left), parts(node.right)];
    return a || b ? [...(a ?? [node.left]), ...(b ?? [node.right])] : undefined;
  }
  /** The same as one text, with a hole for what is not known. */
  function joined(node, scope, depth = 0) {
    const all = parts(node);
    if (all) return all.map((p) => (typeof p === "string" ? p : (joined(p, scope, depth) ?? HOLE))).join("");
    if (node.type === "Literal" && typeof node.value === "number") return String(node.value);
    if (node.type !== "Identifier" || depth > 8) return;
    const b = known(scope, node.name);
    return b?.length === 1 && b[0].node && !b[0].first ? joined(b[0].node, b[0].scope, depth + 1) : undefined;
  }

  /** Every text a value can be, and the names of the fields it is taken from. */
  function flow(node, scope, out = { texts: [], fields: new Set() }, seen = new Set()) {
    if (!node || seen.has(node)) return out;
    seen.add(node);
    const go = (n, s = scope) => flow(n, s, out, seen);
    const t = joined(node, scope);
    if (t !== undefined) out.texts.push(t);
    else if (node.type === "ConditionalExpression") [node.consequent, node.alternate].forEach((n) => void go(n));
    else if (node.type === "LogicalExpression") [node.left, node.right].forEach((n) => void go(n));
    else if (node.type === "SequenceExpression") go(node.expressions.at(-1));
    else if (node.type === "AssignmentExpression") go(node.right);
    else if (node.type === "ChainExpression") go(node.expression);
    else if (node.type === "NewExpression" && node.callee.name === "URL") go(node.arguments[0]);
    else if (node.type === "Identifier") for (const b of known(scope, node.name) ?? []) follow(b, out, seen);
    else if (node.type === "MemberExpression") {
      const name = nameOf(node.property, node.computed);
      if (node.object.type === "NewExpression") go(node.object);
      else if (name) out.fields.add(name);
      else entries(node.object, scope, out, seen);
    }
    return out;
  }
  function follow(b, out, seen) {
    if (b.key) out.fields.add(b.key);
    else if (b.each) entries(b.each, b.scope, out, seen);
    else if (b.node) flow(b.node, b.scope, out, seen);
  }
  /** The same for each entry of a list. */
  function entries(node, scope, out, seen, depth = 0) {
    if (depth > 8) return;
    if (node.type === "ArrayExpression") for (const n of node.elements) flow(n, scope, out, seen);
    else if (node.type === "ObjectExpression") for (const p of node.properties) flow(p.value, scope, out, seen);
    else if (node.type === "Identifier") for (const b of known(scope, node.name) ?? []) b.node && entries(b.node, b.scope, out, seen, depth + 1);
    else if (node.type === "CallExpression" && /^(filter|slice|sort|toSorted|reverse|toReversed|concat)$/.test(called(node) ?? "")) entries(callee(node.callee).object ?? node, scope, out, seen, depth + 1);
  }

  /** One address that is loaded. */
  function loaded(ref) {
    const [start, ...holes] = ref.split(HOLE);
    if (elsewhere(start)) outside(ref);
    if (!start || inside(start)) return;
    if (holes.length) {
      if (rooted(start) && !/[?#]/.test(start)) together();
      return;
    }
    const file = lookup(ref, from);
    if (file && /\.html?$/i.test(file)) unfit(`The page shows another page inside it (${file}), which does not fit into one page.`);
    if (!file && (rooted(ref) || isMedia(ref))) missing(ref);
  }
  const each = (set) => set.trim().split(/,\s+|,(?=\S+\s)/).map((one) => one.trim().split(/\s/)[0]);
  const loads = [];
  const links = new Set();
  /** What a picture, sound or frame shows, wherever that is written. */
  function check({ node, scope, set, html }) {
    const one = (t) => {
      if (!html) return (set ? each(t) : [t]).forEach(loaded);
      for (const [tag] of t.matchAll(/<[a-z][^>]*>/gi)) for (const [, k, , v] of tag.matchAll(/\s(src|poster|srcset)\s*=\s*(["']?)([^"'>]+)\2/gi)) (k.toLowerCase() === "srcset" ? each(v) : [v]).forEach(loaded);
    };
    const first = flow(node, scope);
    first.texts.forEach(one);
    const [seen, fields] = [new Set(), new Set(first.fields)];
    // A set takes in what is added while it is gone through.
    for (const field of fields)
      for (const g of given.get(field) ?? []) {
        const more = flow(g.node, g.scope, undefined, seen);
        // The same field may hold an ordinary link elsewhere, which is allowed.
        for (const t of more.texts) if (html || !links.has(field) || isMedia(t)) one(t);
        for (const f of more.fields) fields.add(f);
      }
  }

  const edits = [];
  const quoted = (s, q) => q + s.replaceAll("\\", "\\\\").replaceAll(q, `\\${q}`).replaceAll("\n", "\\n").replaceAll("\r", "\\r").replaceAll("${", q === "`" ? "\\${" : "${") + q;

  /** Addresses inside a longer text: CSS, a list of pictures, or HTML. */
  function within(s) {
    const carry = (all, ref, build) => {
      if (inside(ref)) return all;
      if (elsewhere(ref)) outside(ref);
      if (lookup(ref, from)) return build(put(ref));
      return rooted(ref) || isMedia(ref) ? missing(ref) : all;
    };
    return s
      .replace(/url\(\s*(["']?)([^"'()\s]+)\1\s*\)/g, (all, q, ref) => carry(all, ref, (d) => `url(${q}${d}${q})`))
      .replace(new RegExp(`(^|,\\s*)(\\.{0,2}/[^\\s,]+|[^\\s,:]+${media})(?=\\s+[\\d.]+[wx]\\b)`, "gi"), (all, before, ref) => carry(all, ref, (d) => before + d))
      .replace(/(\s(?:src|poster|href)=)(["'])([^"']+)\2/g, (all, k, q, ref) => (!inside(ref) && !elsewhere(ref) && isMedia(ref) && lookup(ref, from) ? k + q + put(ref) + q : all));
  }

  function whole(node, s, link) {
    const q = "'\"`".includes(code[node.start]) ? code[node.start] : '"';
    let now = s;
    if (!/\s/.test(s) && !inside(s) && !elsewhere(s)) {
      const file = lookup(s, from);
      if (keys.has(s)) return;
      if (file && /\.html?$/i.test(file)) {
        if (link && file !== "index.html") another(file);
      } else if (file) now = put(s);
      else if (rooted(s) && isFile(s)) missing(s);
      else if (!link && s.endsWith("/") && folders.has(s.replace(/^\.?\//, "").slice(0, -1))) together();
    }
    if (now === s) now = within(s);
    if (now !== s) edits.push([node.start, node.end, quoted(now, q)]);
  }
  const another = (file) => unfit(`The product has more than one page (${file}), and an artifact is only one.`);

  function pieces(node, scope, s, link) {
    const start = s.split(HOLE)[0];
    const named = /^[^?#]*[?#]/.test(start) && !elsewhere(start) && lookup(start, from);
    const [before, after] = [s.slice(0, s.indexOf(HOLE)), s.slice(s.lastIndexOf(HOLE) + 1)];
    const lookedUp = [...keys].some((k) => isFile(k) && k.length >= before.length + after.length && k.startsWith(before) && k.endsWith(after) && before + after !== "");
    if (!named && !lookedUp && !/\s/.test(s) && !elsewhere(start) && !/^(data|blob):/.test(start)) {
      if (s.includes("/") && isFile(s.split(/[?#]/)[0])) together();
      if (!link && [...folders].some((f) => s.replace(/^\0?\.?\/?/, "").startsWith(`${f}/`) && start !== "")) together();
    }
    const all = parts(node);
    all.forEach((p, i) => {
      const before = i > 0 && typeof all[i - 1] === "string" ? all[i - 1] : "";
      if (typeof p !== "string" && /url\(\s*["']?$/.test(before)) loads.push({ node: p, scope });
      if (typeof p !== "string" && /\s(src|poster)=["']?$/.test(before)) loads.push({ node: p, scope });
    });
    if (/url\(\s*["']?(https?:)?\/\//i.test(s)) outside(s.match(/url\(\s*["']?([^"')]+)/i)[1]);
    // The written pieces, each where it stands.
    let first = true;
    const piece = (n) => {
      if (n.type === "BinaryExpression" && parts(n)) return [n.left, n.right].forEach(piece);
      const one = (at, end, text, wrap) => {
        let now = first && named ? text.replace(/^[^?#]+/, () => put(start.split(/[?#]/)[0])) : within(text);
        first = false;
        if (now !== text) edits.push([at, end, wrap(now)]);
      };
      if (n.type === "Literal" && typeof n.value === "string") one(n.start, n.end, n.value, (t) => quoted(t, code[n.start]));
      else if (n.type === "TemplateLiteral") {
        for (const quasi of n.quasis) one(quasi.start, quasi.end, quasi.value.cooked ?? "", (t) => quoted(t, "`").slice(1, -1));
        for (const e of n.expressions) visit(e, n, {});
      } else {
        first = false;
        visit(n, node, {});
      }
    };
    piece(node);
  }

  /** `at.words`: shown or compared, not loaded. `at.link`: where a link leads. */
  function visit(node, parent, at) {
    const scope = scopes.get(node);
    const s = parts(node) && joined(node, scope);
    if (s !== undefined) {
      if (at.words) for (const [one] of children(node)) visit(one, node, at);
      else if (s.includes(HOLE)) pieces(node, scope, s, at.link);
      else whole(node, s, at.link);
      return;
    }
    let inner = {};
    const load = (n, more) => loads.push({ node: n, scope, ...more });
    if (/^(ConditionalExpression|LogicalExpression|SequenceExpression|ArrayExpression|ChainExpression)$/.test(node.type)) inner = at;
    if (node.type === "ImportExpression" || /^(Import|Export\w*)Declaration$/.test(node.type)) {
      const ref = node.source && joined(node.source, scope);
      if (ref && elsewhere(ref)) outside(ref);
      if (ref && !inside(ref)) split();
    }
    if (/^(New|Call)Expression$/.test(node.type)) {
      const name = called(node);
      const [a, b] = node.arguments;
      if (node.type === "NewExpression") {
        if (name === "WebSocket" || name === "EventSource") unfit("The page talks to a server while it runs, and an artifact has none.");
        if (name === "Audio" && a) load(a);
        if (name === "URL" && b && /^import\.meta\.url$/.test(code.slice(b.start, b.end)) && a) load(a);
      } else if (name === "fetch" && a) {
        for (const t of flow(a, scope).texts) if (t.replaceAll(HOLE, "") && !/^(data|blob):/.test(t) && (elsewhere(t) || !lookup(t, from))) server();
        if (/^(window\.|document\.)?location\b/.test(code.slice(a.start, a.end))) server();
      } else if (name === "open" && b && /^(GET|POST|PUT|DELETE|PATCH|HEAD)$/i.test(joined(a, scope) ?? "") && flow(b, scope).texts.length) server();
      else if (name === "setAttribute" && b && LOADS.has((joined(a, scope) ?? "").toLowerCase())) load(b, { set: joined(a, scope).toLowerCase() === "srcset" });
      else if (name === "insertAdjacentHTML" && b) load(b, { html: true });
    }
    if (node.type === "AssignmentExpression" && node.left.type === "MemberExpression") {
      const name = nameOf(node.left.property, node.left.computed) ?? "";
      if (LOADS.has(name.toLowerCase())) load(node.right, { set: name.toLowerCase() === "srcset" });
      if (/^(inner|outer)HTML$/.test(name)) load(node.right, { html: true });
    }
    if (node.type === "ObjectExpression") {
      const element = parent?.type === "CallExpression" && parent.arguments[1] === node ? joined(parent.arguments[0], scope) : undefined;
      for (const p of node.properties) {
        const name = (p.type === "Property" && nameOf(p.key, p.computed)) || "";
        const k = name.toLowerCase();
        if (LOADS.has(k)) load(p.value, { set: k === "srcset" });
        if (name === "__html") load(p.value, { html: true });
        if (PICTURE.test(name)) for (const t of flow(p.value, scope).texts) if (!elsewhere(t) && !t.includes(HOLE) && isMedia(t) && !/\s/.test(t)) loaded(t);
        if (k === "href" || k === "xlinkhref") {
          if (element === "use") for (const t of flow(p.value, scope).texts) if (!inside(t)) drawing(unfit);
          const sheet = element === "link" && node.properties.some((o) => o.type === "Property" && nameOf(o.key, o.computed) === "rel" && /stylesheet|icon/.test(joined(o.value, scope) ?? ""));
          if (element === "image" || element === "feImage" || sheet) load(p.value);
          else for (const f of flow(p.value, scope).fields) if (f !== "href") links.add(f);
        }
      }
    }
    for (const [one, k] of children(node)) {
      let next = inner;
      if (node.type === "Property" || /^(Property|Method)Definition$/.test(node.type)) {
        if (k === "key" && !node.computed) continue;
        const name = nameOf(node.key, node.computed) ?? "";
        next = k === "key" ? { words: true } : { words: WORDS.test(name), link: name === "href" };
      } else if (node.type === "MemberExpression" && k === "property") next = { words: true };
      else if (node.type === "BinaryExpression" && COMPARES.test(node.operator)) next = { words: true };
      else if (node.type === "SwitchCase" && k === "test") next = { words: true };
      else if (/^(Import|Export)/.test(node.type) && k === "source") continue;
      else if (node.type === "CallExpression" && k === "arguments") {
        const name = called(node) ?? "";
        next = { words: LOOKUPS.test(name) || (name === "createElement" && node.arguments.indexOf(one) > 1) };
      } else if (node.type === "AssignmentExpression" && k === "right" && node.left.type === "MemberExpression") {
        const name = nameOf(node.left.property, node.left.computed) ?? "";
        next = { words: WORDS.test(name) && node.left.object.name !== "exports", link: name === "href" };
      }
      visit(one, node, next);
    }
  }
  visit(tree, undefined, {});
  loads.forEach(check);

  let out = code;
  for (const [start, end, text] of edits.sort((a, b) => b[0] - a[0])) out = out.slice(0, start) + text + out.slice(end);
  return out;
}

export const drawing = (unfit) => unfit("The page takes a drawing out of another picture file (use href), which a browser does not do inside one page. Put the drawing into the page itself.");
