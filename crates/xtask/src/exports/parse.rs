//! Reads the items of one file from its tokens: what is `pub`, what each public
//! item names in its signature, and which modules the file declares. Function
//! bodies are never entered.

use super::lex::{Lexed, Tok};

pub(crate) struct Item {
    pub kind: &'static str,
    pub name: String,
    pub line: usize,
    /// The names in the part of the item a user of it can see.
    pub sig: Vec<String>,
}

pub(crate) struct Module {
    pub name: String,
    /// The files its attributes name, and whether the file named after the
    /// module is read too (it is, unless a plain `#[path]` replaces it).
    pub paths: Vec<String>,
    pub default: bool,
    pub test: bool,
    /// The inline modules around the declaration, outermost first.
    pub inside: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Parsed {
    pub items: Vec<Item>,
    /// `pub use`: (the name of the thing, the name it is offered under, line).
    pub reexports: Vec<(String, String, usize)>,
    pub modules: Vec<Module>,
    /// Names inside `macro_rules!` bodies and item-level macro calls. What a
    /// macro makes cannot be seen, so everything it mentions counts as needed.
    pub macro_names: Vec<String>,
    /// (a type, the names in its associated types in a trait implementation).
    pub assoc: Vec<(String, Vec<String>)>,
}

#[derive(Clone)]
struct Scope {
    test: bool,
    inside: Vec<String>,
    /// The type of the trait implementation being read.
    implements: Option<String>,
}

struct Parser<'a> {
    tokens: &'a [(Tok, usize)],
    at: usize,
    out: Parsed,
}

pub(crate) fn parse(lexed: &Lexed, test_file: bool) -> Parsed {
    let mut parser = Parser {
        tokens: &lexed.tokens,
        at: 0,
        out: Parsed::default(),
    };
    let scope = Scope {
        test: test_file,
        inside: Vec::new(),
        implements: None,
    };
    parser.items(&scope);
    parser.out
}

/// The names a user of an item sees: not what a parameter or field is called.
fn signature(tokens: &[(Tok, usize)]) -> Vec<String> {
    let colon = |at: usize| matches!(tokens.get(at), Some((Tok::Punct(':'), _)));
    tokens
        .iter()
        .enumerate()
        .filter_map(|(at, (t, _))| match t {
            Tok::Ident(name) if !(colon(at + 1) && !colon(at + 2)) => Some(name.clone()),
            Tok::Ident(_) | Tok::Punct(_) | Tok::Lit(_) => None,
        })
        .collect()
}

/// Whether an attribute, from its `[` to its `]`, limits what follows to test
/// builds: a `cfg` whose condition cannot hold without `test`.
pub(crate) fn test_only(attribute: &[(Tok, usize)]) -> bool {
    matches!(attribute.get(1), Some((Tok::Ident(w), _)) if w == "cfg")
        && needs_test(attribute, &mut 3)
}

/// Reads one `cfg` condition, moving `at` past it. `any(test, …)` of something
/// else and `not(test)` are built without tests too.
fn needs_test(tokens: &[(Tok, usize)], at: &mut usize) -> bool {
    let punct = |at: usize, c: char| matches!(tokens.get(at), Some((Tok::Punct(p), _)) if *p == c);
    let word = match tokens.get(*at) {
        Some((Tok::Ident(word), _)) => word.as_str(),
        Some((Tok::Punct(_) | Tok::Lit(_), _)) | None => "",
    };
    *at += 1;
    if punct(*at, '=') {
        *at += 2;
        return false;
    }
    if !punct(*at, '(') {
        return word == "test";
    }
    *at += 1;
    let mut parts = Vec::new();
    while *at < tokens.len() && !punct(*at, ')') {
        if punct(*at, ',') {
            *at += 1;
        } else {
            parts.push(needs_test(tokens, at));
        }
    }
    *at += 1;
    match word {
        "all" => parts.contains(&true),
        "any" => !parts.is_empty() && !parts.contains(&false),
        _ => false,
    }
}

/// What the attributes before an item say.
#[derive(Default)]
struct Attributes {
    /// The item is built for tests only.
    test: bool,
    /// So is everything in the block around it (`#![cfg(test)]`).
    block_test: bool,
    paths: Vec<String>,
    /// A `#[path]` that always applies.
    replaced: bool,
}

fn names(tokens: &[(Tok, usize)]) -> Vec<String> {
    tokens
        .iter()
        .filter_map(|(t, _)| match t {
            Tok::Ident(name) => Some(name.clone()),
            Tok::Punct(_) | Tok::Lit(_) => None,
        })
        .collect()
}

impl<'a> Parser<'a> {
    fn punct(&self, ahead: usize, c: char) -> bool {
        matches!(self.tokens.get(self.at + ahead), Some((Tok::Punct(p), _)) if *p == c)
    }

    fn ident(&self, ahead: usize) -> Option<&'a str> {
        match self.tokens.get(self.at + ahead) {
            Some((Tok::Ident(name), _)) => Some(name),
            Some((Tok::Punct(_) | Tok::Lit(_), _)) | None => None,
        }
    }

    fn line(&self) -> usize {
        self.tokens.get(self.at).map_or(0, |(_, line)| *line)
    }

    fn done(&self) -> bool {
        self.at >= self.tokens.len()
    }

    /// Past the bracket that closes the one at the cursor.
    fn balanced(&mut self) {
        let mut depth = 0;
        while !self.done() {
            if self.punct(0, '(') || self.punct(0, '[') || self.punct(0, '{') {
                depth += 1;
            } else if self.punct(0, ')') || self.punct(0, ']') || self.punct(0, '}') {
                depth -= 1;
            }
            self.at += 1;
            if depth <= 0 {
                return;
            }
        }
    }

    /// Moves to the first of `stops` outside every bracket, or to a bracket
    /// that closes one opened before the cursor.
    fn until(&mut self, stops: &[char]) {
        let mut angle = 0;
        while !self.done() {
            if angle <= 0 && stops.iter().any(|c| self.punct(0, *c)) {
                return;
            }
            if self.punct(0, '(') || self.punct(0, '[') || self.punct(0, '{') {
                self.balanced();
                continue;
            }
            if self.punct(0, ')') || self.punct(0, ']') || self.punct(0, '}') {
                return;
            }
            if self.punct(0, '<') {
                angle += 1;
            } else if self.punct(0, '>') && !(self.at > 0 && self.tokens_before('-', '=')) {
                angle -= 1;
            }
            self.at += 1;
        }
    }

    /// Whether the token before the cursor makes the `>` here part of an arrow.
    fn tokens_before(&self, a: char, b: char) -> bool {
        matches!(self.tokens.get(self.at - 1), Some((Tok::Punct(p), _)) if *p == a || *p == b)
    }

    /// Past one whole item: its `;`, or the `}` of its first brace.
    fn skip_item(&mut self) {
        while !self.done() {
            if self.punct(0, ';') || self.punct(0, ',') {
                self.at += 1;
                return;
            }
            let brace = self.punct(0, '{');
            if brace || self.punct(0, '(') || self.punct(0, '[') {
                self.balanced();
                if brace {
                    return;
                }
                continue;
            }
            if self.punct(0, '}') {
                return;
            }
            self.at += 1;
        }
    }

    /// The attributes at the cursor.
    fn attributes(&mut self) -> Attributes {
        let mut found = Attributes::default();
        while self.punct(0, '#') {
            self.at += 1;
            let inner_attribute = self.punct(0, '!');
            if inner_attribute {
                self.at += 1;
            }
            let start = self.at;
            self.balanced();
            let inner = &self.tokens[start..self.at];
            let words = names(inner);
            let first = words.first().map(String::as_str);
            if test_only(inner) {
                found.test = true;
                found.block_test |= inner_attribute;
            }
            if matches!(first, Some("path" | "cfg_attr")) {
                let value = inner.windows(3).find_map(|w| match (&w[0].0, &w[2].0) {
                    (Tok::Ident(key), Tok::Lit(value)) if key == "path" => Some(value.clone()),
                    (Tok::Ident(_) | Tok::Punct(_) | Tok::Lit(_), _) => None,
                });
                found.replaced |= first == Some("path") && value.is_some();
                found.paths.extend(value);
            }
        }
        found
    }

    /// Reads items until the `}` that ends this block, or the end of the file.
    fn items(&mut self, scope: &Scope) {
        let mut scope = scope.clone();
        while !self.done() {
            if self.punct(0, '}') {
                self.at += 1;
                return;
            }
            let attributes = self.attributes();
            scope.test |= attributes.block_test;
            if self.done() || self.punct(0, '}') {
                continue;
            }
            let mut public = false;
            if self.ident(0) == Some("pub") {
                self.at += 1;
                public = !self.punct(0, '(');
                if !public {
                    self.balanced();
                }
            }
            let mut inner = scope.clone();
            inner.test |= attributes.test;
            self.item(&inner, public, attributes);
        }
    }

    fn item(&mut self, scope: &Scope, public: bool, attributes: Attributes) {
        loop {
            let next = self.ident(1);
            match self.ident(0) {
                Some("unsafe" | "async" | "default") => self.at += 1,
                Some("const") if matches!(next, Some("fn" | "unsafe" | "async")) => self.at += 1,
                Some("extern") if next != Some("crate") => {
                    self.at += 1;
                    if matches!(self.tokens.get(self.at), Some((Tok::Lit(_), _))) {
                        self.at += 1;
                    }
                }
                Some(_) | None => break,
            }
        }
        match self.ident(0) {
            Some("fn") => self.declared(scope, public, "fn", &['{', ';']),
            Some("struct" | "union") => self.structure(scope, public),
            Some("enum") => self.whole(scope, public, "enum"),
            Some("trait") => self.whole(scope, public, "trait"),
            Some("type") => self.alias(scope, public),
            Some("const") => self.declared(scope, public, "const", &['=', ';']),
            Some("static") => self.declared(scope, public, "static", &['=', ';']),
            Some("mod") => self.module(scope, public, attributes),
            Some("impl") => self.implementation(scope),
            Some("use") => self.uses(scope, public),
            Some("macro_rules") => self.invocation(scope, true),
            Some(_) if self.punct(1, '!') || self.punct(1, ':') => self.invocation(scope, false),
            Some(_) => self.skip_item(),
            None => self.at += 1,
        }
    }

    /// The name after the keyword (and after `mut`).
    fn name(&mut self) -> Option<(String, usize)> {
        self.at += 1;
        if self.ident(0) == Some("mut") {
            self.at += 1;
        }
        let line = self.line();
        let name = self.ident(0)?.to_string();
        self.at += 1;
        Some((name, line))
    }

    fn add(&mut self, scope: &Scope, kind: &'static str, name: (String, usize), sig: Vec<String>) {
        if !scope.test && name.0 != "_" {
            self.out.items.push(Item {
                kind,
                name: name.0,
                line: name.1,
                sig,
            });
        }
    }

    /// `fn`, `const` and `static`: the signature ends at the body or the value.
    fn declared(&mut self, scope: &Scope, public: bool, kind: &'static str, stops: &[char]) {
        let Some(name) = self.name() else {
            return self.skip_item();
        };
        let start = self.at;
        self.until(stops);
        if public {
            let sig = signature(&self.tokens[start..self.at]);
            self.add(scope, kind, name, sig);
        }
        if self.punct(0, '{') {
            self.balanced();
        } else if !self.done() {
            self.skip_item();
        }
    }

    /// `enum` and `trait`: everything in them is seen by a user.
    fn whole(&mut self, scope: &Scope, public: bool, kind: &'static str) {
        let Some(name) = self.name() else {
            return self.skip_item();
        };
        let start = self.at;
        self.until(&['{', ';']);
        if self.punct(0, '{') {
            self.balanced();
        } else {
            self.at += 1;
        }
        if public {
            let sig = signature(&self.tokens[start..self.at]);
            self.add(scope, kind, name, sig);
        }
    }

    /// A `struct`: its generics and its `pub` fields.
    fn structure(&mut self, scope: &Scope, public: bool) {
        let Some(name) = self.name() else {
            return self.skip_item();
        };
        let start = self.at;
        self.until(&['{', '(', ';']);
        let mut sig = signature(&self.tokens[start..self.at]);
        if self.punct(0, '{') || self.punct(0, '(') {
            let tuple = self.punct(0, '(');
            self.at += 1;
            self.fields(&mut sig);
            if tuple {
                self.until(&[';']);
                self.at += 1;
            }
        } else {
            self.at += 1;
        }
        if public {
            self.add(scope, "struct", name, sig);
        }
    }

    /// From inside the bracket to past the one that closes it.
    fn fields(&mut self, sig: &mut Vec<String>) {
        while !self.done() {
            if self.punct(0, '}') || self.punct(0, ')') {
                self.at += 1;
                return;
            }
            self.attributes();
            let start = self.at;
            self.until(&[',']);
            let field = &self.tokens[start..self.at];
            let public = matches!(field.first(), Some((Tok::Ident(w), _)) if w == "pub")
                && !matches!(field.get(1), Some((Tok::Punct('('), _)));
            if public {
                sig.extend(signature(field));
            }
            if self.punct(0, ',') {
                self.at += 1;
            }
        }
    }

    fn alias(&mut self, scope: &Scope, public: bool) {
        let Some(name) = self.name() else {
            return self.skip_item();
        };
        let start = self.at;
        self.until(&[';']);
        let sig = signature(&self.tokens[start..self.at]);
        self.at += 1;
        match &scope.implements {
            Some(owner) => self.out.assoc.push((owner.clone(), sig)),
            None if public => self.add(scope, "type", name, sig),
            None => {}
        }
    }

    fn module(&mut self, scope: &Scope, public: bool, attributes: Attributes) {
        let Some(name) = self.name() else {
            return self.skip_item();
        };
        if public {
            self.add(scope, "mod", name.clone(), Vec::new());
        }
        if self.punct(0, '{') {
            self.at += 1;
            let mut inner = scope.clone();
            inner.inside.push(name.0);
            inner.implements = None;
            self.items(&inner);
        } else {
            self.at += 1;
            self.out.modules.push(Module {
                name: name.0,
                default: !attributes.replaced,
                paths: attributes.paths,
                test: scope.test,
                inside: scope.inside.clone(),
            });
        }
    }

    fn implementation(&mut self, scope: &Scope) {
        self.at += 1;
        let start = self.at;
        self.until(&['{', ';']);
        let header = &self.tokens[start..self.at];
        let after_for = header
            .iter()
            .position(|(t, _)| matches!(t, Tok::Ident(w) if w == "for"));
        let owner = after_for.and_then(|at| {
            header[at + 1..]
                .iter()
                .take_while(|(t, _)| !matches!(t, Tok::Punct('<')))
                .filter_map(|(t, _)| match t {
                    Tok::Ident(w) if w != "where" => Some(w.clone()),
                    Tok::Ident(_) | Tok::Punct(_) | Tok::Lit(_) => None,
                })
                .last()
        });
        if self.punct(0, '{') {
            self.at += 1;
            let mut inner = scope.clone();
            inner.implements = owner;
            self.items(&inner);
        } else {
            self.at += 1;
        }
    }

    fn uses(&mut self, scope: &Scope, public: bool) {
        let line = self.line();
        self.at += 1;
        let start = self.at;
        self.until(&[';']);
        let tree = &self.tokens[start..self.at];
        self.at += 1;
        if !public || scope.test {
            return;
        }
        // Every name that ends a path of the tree; `a as b` offers `a` as `b`.
        for (i, (token, _)) in tree.iter().enumerate() {
            let Tok::Ident(word) = token else {
                continue;
            };
            let ends = matches!(tree.get(i + 1), None | Some((Tok::Punct(',' | '}'), _)));
            let renamed = i >= 2 && matches!(&tree[i - 1].0, Tok::Ident(w) if w == "as");
            if !ends || word == "self" || word == "_" {
                continue;
            }
            let original = match (renamed, i.checked_sub(2).map(|at| &tree[at].0)) {
                (true, Some(Tok::Ident(original))) => original.clone(),
                (true | false, _) => word.clone(),
            };
            self.out.reexports.push((original, word.clone(), line));
        }
    }

    /// `macro_rules! name { … }`, or a macro called where an item may stand.
    fn invocation(&mut self, scope: &Scope, definition: bool) {
        let start = self.at;
        while !self.done() && !self.punct(0, '!') && !self.punct(0, ';') {
            self.at += 1;
        }
        self.at += 1;
        if definition {
            self.at += 1;
        }
        self.balanced();
        let end = self.at.min(self.tokens.len());
        let body = &self.tokens[start..end];
        self.out.macro_names.extend(names(body));
        if !definition {
            self.modules_in_macro(scope, body);
        }
    }

    /// The files a macro call brings in: `include!("x.rs")`, and `mod x;`
    /// written among its arguments (`cfg_if!`).
    fn modules_in_macro(&mut self, scope: &Scope, body: &[(Tok, usize)]) {
        let mut add = |name: &str, paths: Vec<String>| {
            self.out.modules.push(Module {
                name: name.to_string(),
                default: paths.is_empty(),
                paths,
                test: scope.test,
                inside: scope.inside.clone(),
            });
        };
        if let [(Tok::Ident(call), _), _, _, (Tok::Lit(file), _), ..] = body
            && call == "include"
        {
            add("include", vec![file.clone()]);
        }
        for three in body.windows(3) {
            if let [
                (Tok::Ident(word), _),
                (Tok::Ident(name), _),
                (Tok::Punct(';'), _),
            ] = three
                && word == "mod"
            {
                add(name, Vec::new());
            }
        }
    }
}
