//! Importing a chapter, or one paragraph, from another supplement.
//!
//! The text comes over with its relative file paths rewritten for its new home. What it
//! points at (reference entries, global values, treasure parcels, tables, other chapters)
//! may not be in the destination: [`check`] lists those, and each is either brought along
//! or replaced with a `<placeholder kind="…"/>` of the same kind, which prints "TBD".
//!
//! Something with the same kind and id already in the destination is used as it is there.
//! An id the destination uses for something else is changed as it comes in.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::block::{self, Container};
use crate::edit::{self, Anchor, Splice};
use crate::reference::{self, RefEdit};
use crate::statblock::fresh;
use crate::xml::{parse, parse_all};
use crate::{chapter, prose, DocKind, OpenedDoc, StructNode, Validation};

/// The file imported from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    /// Its absolute path, and the destination's (for the relative paths inside).
    pub path: String,
    pub to: String,
    pub text: String,
}

/// Something pointed at: its kind (as `<placeholder kind>` says it) and id.
pub type Key = (String, String);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum ImportEdit {
    /// Add chapter `name` of the origin after the last chapter, called `new_name`, without
    /// the children in `skip`: each `[child]` of the chapter or `[child, grandchild]`.
    Chapter { from: Origin, name: String, new_name: String, skip: Vec<Vec<usize>>, placeholders: Vec<Key> },
    /// Add the paragraph at `path` (child indexes from the origin's root) after child
    /// `after` of `at`, or first in its body.
    Paragraph { from: Origin, path: Vec<usize>, at: Container, after: Option<usize>, placeholders: Vec<Key> },
}

/// Something the imported text needs that the destination doesn't have.
#[derive(Clone, Debug, PartialEq)]
pub struct Need {
    pub kind: String,
    pub id: String,
    /// What it is, for the list ("Goblin (CR 1/4)").
    pub label: String,
    /// False for a chapter or figure, which can't come along with text that names it.
    pub can_import: bool,
    /// False where only the real thing is valid (a figure's contents, a parcel's items).
    pub can_placeholder: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub needs: Vec<Need>,
    /// In both files under the same id, but not the same: the destination's is used.
    pub differs: Vec<Key>,
}

/// A chapter, or a child or grandchild of one, for the lists to pick from.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Its index among its parent's children.
    pub child: usize,
    pub tag: String,
    /// The chapter's or section's name, a sidebar's or table's id.
    pub key: String,
    pub label: String,
    pub items: Vec<Item>,
}

/// A paragraph's text with its refs as the file itself can say them: a monster's or
/// spell's name is in its own file, so its id stands in.
fn preview(d: &Doc, p: &str) -> String {
    let inner = p.find('>').zip(p.rfind("</")).and_then(|(a, b)| p.get(a + 1..b)).unwrap_or_default();
    let Ok(toks) = prose::tokenize(inner) else { return String::new() };
    let mut out = String::new();
    for t in &toks {
        match t {
            prose::Tok::Text(s) => out.push_str(s),
            prose::Tok::Tag { tag, .. } => {
                let kind = ["monsterRef", "nounRef", "spellRef", "itemRef", "dataRef"].contains(&tag.as_str()).then(|| tag.trim_end_matches("Ref"));
                let said = kind.and_then(|k| d.target(k, t.attr("ref"))).and_then(|i| {
                    let a = |n: &str| d.get(i, n).filter(|v| !v.is_empty());
                    a(t.attr("value")).or_else(|| a("name")).or_else(|| a("value"))
                });
                match (said, kind) {
                    (Some(s), _) => out.push_str(&s),
                    (None, Some(_)) => out.push_str(t.attr("ref")),
                    (None, None) if tag == "chapterRef" => {
                        out.push_str(&d.target("chapter", t.attr("name")).map(|c| d.label(c)).filter(|s| !s.is_empty()).unwrap_or_else(|| t.attr("name").into()))
                    }
                    (None, None) => out.push_str(&prose::label(t)),
                }
            }
            _ => {}
        }
    }
    edit::snippet(&words(&out), 90)
}

/// The file's chapters, with their sections, and the blocks in those.
pub fn outline(source: &str) -> Vec<Item> {
    let Ok(p) = parse(source) else { return Vec::new() };
    let nodes = &p.nodes;
    let Ok(doc) = Doc::new(source.to_string()) else { return Vec::new() };
    let blocks = |i: usize| {
        block::read(source, nodes, i)
            .1
            .into_iter()
            .map(|b| {
                let label = if b.tag == "p" { {
                    let n = &nodes[nodes[i].children[b.child]];
                    preview(&doc, &source[n.start..n.end])
                } } else { b.text };
                Item { child: b.child, tag: b.tag, key: String::new(), label, items: Vec::new() }
            })
            .collect::<Vec<_>>()
    };
    let Some(root) = nodes.first() else { return Vec::new() };
    root.children
        .iter()
        .enumerate()
        .filter(|(_, c)| nodes[**c].tag == "chapter")
        .map(|(child, c)| {
            let m = chapter::read(source, nodes, *c);
            let items = nodes[*c]
                .children
                .iter()
                .enumerate()
                .filter(|(_, k)| nodes[**k].tag != "chapterTitle")
                .map(|(j, k)| {
                    let (key, label, _) = chapter::summarize(source, nodes, &nodes[*k]);
                    let tag = nodes[*k].tag.clone();
                    let items = if tag == "section" || tag == "sidebar" { blocks(*k) } else { Vec::new() };
                    Item { child: j, tag, key, label, items }
                })
                .collect();
            Item { child, tag: "chapter".into(), key: m.name, label: m.title, items }
        })
        .collect()
}

/// Can `from` be imported into `into`? Both must be supplements using the same schema.
pub fn compatible(from: &OpenedDoc, into: &OpenedDoc) -> Result<(), String> {
    if from.kind != DocKind::Supplement {
        return Err(format!("{} is a {} file. Only a supplement can be imported from.", from.name, from.kind.noun()));
    }
    match (&from.validation, &into.validation) {
        (Validation::Valid { schema: a }, Validation::Valid { schema: b }) if !a.eq_ignore_ascii_case(b) => {
            Err(format!("{} uses a different schema ({a}) from this supplement's ({b}).", from.name))
        }
        _ => Ok(()),
    }
}

fn attr(s: &str, n: &StructNode, name: &str) -> Option<String> {
    edit::start_tag(s, n.start)?.value(name)
}

/// A parsed file, inline tags and all.
struct Doc {
    s: String,
    nodes: Vec<StructNode>,
    parent: Vec<Option<usize>>,
}

/// One element pointing at something.
struct Ptr {
    node: usize,
    kind: &'static str,
    attr: &'static str,
    id: String,
    /// Stands between paragraphs, not in one.
    block: bool,
    /// Nothing else is valid in its place.
    forced: bool,
}

impl Doc {
    fn new(s: String) -> Result<Doc, String> {
        let nodes = parse_all(&s).map_err(|e| e.message)?.nodes;
        let mut parent = vec![None; nodes.len()];
        for (i, n) in nodes.iter().enumerate() {
            for c in &n.children {
                parent[*c] = Some(i);
            }
        }
        Ok(Doc { s, nodes, parent })
    }

    fn get(&self, i: usize, name: &str) -> Option<String> {
        attr(&self.s, &self.nodes[i], name)
    }

    fn tag(&self, i: usize) -> &str {
        &self.nodes[i].tag
    }

    fn parent_tag(&self, i: usize) -> &str {
        self.parent[i].map(|p| self.tag(p)).unwrap_or("")
    }

    fn text(&self, i: usize) -> &str {
        &self.s[self.nodes[i].start..self.nodes[i].end]
    }

    /// The nodes at a path of tags below the root.
    fn at(&self, path: &[&str]) -> Vec<usize> {
        path.iter().fold(vec![0], |level, tag| {
            level.iter().flat_map(|i| self.nodes[*i].children.iter().copied()).filter(|c| self.tag(*c) == *tag).collect()
        })
    }

    /// `i` and everything inside it, in file order.
    fn within(&self, i: usize) -> Vec<usize> {
        let mut out = vec![i];
        let mut k = 0;
        while k < out.len() {
            out.extend(self.nodes[out[k]].children.iter().copied());
            k += 1;
        }
        out.sort_by_key(|n| self.nodes[*n].start);
        out
    }

    fn follow(&self, path: &[usize]) -> Option<usize> {
        path.iter().try_fold(0, |i, k| self.nodes[i].children.get(*k).copied())
    }

    /// What `(kind, id)` names, and the id attribute it goes by.
    fn target(&self, kind: &str, id: &str) -> Option<usize> {
        let named = |path: &[&str], a: &str| self.at(path).into_iter().find(|i| self.get(*i, a).as_deref() == Some(id));
        match kind {
            "chapter" => named(&["chapter"], "name"),
            "figure" => named(&["chapter", "section", "figure"], "id"),
            "table" | "sidebar" => named(&["chapter", kind], "id"),
            "parcel" => named(&["treasure", "parcel"], "number"),
            "data" => named(&["reference", "data"], "id").or_else(|| named(&["data", "global", "value"], "name")),
            _ => named(&["reference", kind], "id"),
        }
    }

    /// The pointers in `i`, itself included.
    fn pointers(&self, i: usize) -> Vec<Ptr> {
        let mut out = Vec::new();
        for n in self.within(i) {
            let in_ref = self.parent_tag(n) == "reference";
            let (kind, attr, block) = match self.tag(n) {
                "monster" if in_ref => ("monster", "summonerRef", false),
                "monster" | "monsterRef" => ("monster", "ref", false),
                "nounRef" => ("noun", "ref", false),
                "spellRef" => ("spell", "ref", false),
                "itemRef" => ("item", "ref", false),
                "dataRef" => ("data", "ref", false),
                "chapterRef" => ("chapter", "name", false),
                "figureRef" => ("figure", "ref", false),
                "monsterStatblock" | "monsterEntry" => ("monster", "ref", true),
                "spellBlock" => ("spell", "ref", true),
                "magicItemBlock" => ("item", "ref", true),
                "item" if self.parent_tag(n) == "magicItems" => ("item", "ref", false),
                "image" if !in_ref && self.get(n, "src").is_none() => ("image", "id", true),
                "tableLink" => ("table", "id", true),
                "sidebarLink" => ("sidebar", "id", true),
                "parcelLink" => ("parcel", "number", true),
                _ => continue,
            };
            let Some(id) = self.get(n, attr).filter(|v| !v.is_empty()) else { continue };
            let forced = in_ref || matches!(self.parent_tag(n), "figure" | "magicItems");
            out.push(Ptr { node: n, kind, attr, id, block, forced });
        }
        out
    }

    /// (space, attribute) of the id node `i` declares, if it declares one. Tables,
    /// sidebars, reference entries, global values and images share a space.
    fn declares(&self, i: usize) -> Option<(&'static str, &'static str)> {
        match (self.parent_tag(i), self.tag(i)) {
            ("reference", _) | ("chapter", "table" | "sidebar") => Some(("id", "id")),
            ("global", "value") => Some(("id", "name")),
            (p, "image") if p != "reference" && self.get(i, "src").is_some() => Some(("id", "id")),
            (_, "figure") => Some(("figure", "id")),
            ("treasure", "parcel") => Some(("parcel", "number")),
            ("supplement", "chapter") => Some(("chapter", "name")),
            _ => None,
        }
    }

    /// The kind a declaring node is pointed at by.
    fn kind_of(&self, i: usize) -> &str {
        match (self.parent_tag(i), self.tag(i)) {
            ("global", _) => "data",
            (p, "image") if p != "reference" => "own-image",
            (_, t) => t,
        }
    }

    fn label(&self, i: usize) -> String {
        match self.tag(i) {
            "chapter" => self.nodes[i].children.iter().find(|c| self.tag(**c) == "chapterTitle").map(|c| edit::plain_text(&self.s, &self.nodes[*c])).unwrap_or_default(),
            "value" => format!("= {}", self.get(i, "value").unwrap_or_default()),
            "parcel" => edit::snippet(&edit::plain_text(&self.s, &self.nodes[i]), 60),
            "table" | "sidebar" => self
                .nodes[i]
                .children
                .iter()
                .find(|c| self.tag(**c) == "title")
                .map(|c| edit::plain_text(&self.s, &self.nodes[*c]))
                .unwrap_or_default(),
            "figure" => self.get(i, "name").unwrap_or_default(),
            _ => entry(self.text(i)).map(|e| e.label()).unwrap_or_default(),
        }
    }
}

/// One `<reference>` entry's XML, read.
fn entry(xml: &str) -> Option<reference::RefEntry> {
    let doc = format!("<supplement><reference>{xml}</reference></supplement>");
    let nodes = parse(&doc).ok()?.nodes;
    reference::read(&doc, &nodes).into_iter().next().map(|(_, e)| e)
}

/// `rel` (as written in the file `from`) as the file `to` must write it.
fn rebase(rel: &str, from: &str, to: &str) -> String {
    let r = rel.replace('\\', "/");
    if r.is_empty() || r.starts_with('/') || r.contains(':') {
        return rel.to_string();
    }
    let from = from.replace('\\', "/");
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for p in r.split('/') {
        match p {
            "." | "" => {}
            ".." if parts.len() > 1 => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    prose::rel_path(to, &parts.join("/"))
}

/// Everything decided about an import, ready to write.
struct Work {
    src: Doc,
    /// The chapter or paragraph.
    main: usize,
    /// The parts of it left out, and all that stays.
    skip: Vec<usize>,
    inside: HashSet<usize>,
    report: Report,
    /// Pointers that become placeholders.
    held: HashSet<Key>,
    /// What comes along, in the order found.
    brought: Vec<(Key, usize)>,
}

fn words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl ImportEdit {
    fn from(&self) -> (&Origin, &[Key]) {
        match self {
            ImportEdit::Chapter { from, placeholders, .. } | ImportEdit::Paragraph { from, placeholders, .. } => (from, placeholders),
        }
    }
}

fn work(dest: &Doc, e: &ImportEdit) -> Result<Work, String> {
    let (from, asked) = e.from();
    let text = from.text.replace("\r\n", "\n");
    let src = Doc::new(text)?;
    let (main, skip) = match e {
        ImportEdit::Chapter { name, skip, .. } => {
            let ci = src.target("chapter", name).ok_or_else(|| format!("there's no chapter named \"{name}\" to import"))?;
            // A child left out takes its own children with it.
            let gone: Vec<usize> = skip
                .iter()
                .filter(|p| p.len() < 2 || !skip.contains(&p[..1].to_vec()))
                .filter_map(|p| p.iter().try_fold(ci, |i, k| src.nodes[i].children.get(*k).copied()))
                .collect();
            (ci, gone)
        }
        ImportEdit::Paragraph { path, .. } => {
            let p = src.follow(path).filter(|i| src.tag(*i) == "p").ok_or("there's no paragraph there to import")?;
            (p, Vec::new())
        }
    };
    let out: HashSet<usize> = skip.iter().flat_map(|i| src.within(*i)).collect();
    let inside: HashSet<usize> = src.within(main).into_iter().filter(|i| !out.contains(i)).collect();
    // Things only the real one can stand for: found as we go, so start over on finding one
    // that had been given a placeholder.
    let mut forced: HashSet<Key> = HashSet::new();
    'again: loop {
        let mut report = Report::default();
        let mut held = HashSet::new();
        let mut brought: Vec<(Key, usize)> = Vec::new();
        let mut queue = vec![main];
        let mut q = 0;
        while q < queue.len() {
            for p in src.pointers(queue[q]) {
                if queue[q] == main && out.contains(&p.node) {
                    continue;
                }
                let key: Key = (p.kind.into(), p.id.clone());
                let target = src.target(p.kind, &p.id);
                if target.is_some_and(|t| inside.contains(&t)) {
                    continue;
                }
                if let Some(d) = dest.target(p.kind, &p.id) {
                    let same = target.is_none_or(|t| same_thing(&src, t, dest, d, from));
                    // Parcel numbers say nothing about what's in them: only the same parcel counts.
                    if p.kind != "parcel" || same {
                        if !same && !matches!(p.kind, "chapter" | "figure" | "table" | "sidebar") && !report.differs.contains(&key) {
                            report.differs.push(key);
                        }
                        continue;
                    }
                }
                if p.forced && forced.insert(key.clone()) && held.contains(&key) {
                    continue 'again;
                }
                if held.contains(&key) || brought.iter().any(|(k, _)| *k == key) {
                    continue;
                }
                let can_import = target.is_some() && !matches!(p.kind, "chapter" | "figure");
                let must = forced.contains(&key);
                if must && !can_import {
                    return Err(format!("the {} \"{}\" it needs isn't in {}", p.kind, p.id, from.path));
                }
                report.needs.push(Need {
                    kind: p.kind.into(),
                    id: p.id.clone(),
                    label: target.map(|t| src.label(t)).unwrap_or_default(),
                    can_import,
                    can_placeholder: !must,
                });
                match target {
                    Some(t) if can_import && (must || !asked.contains(&key)) => {
                        brought.push((key, t));
                        queue.push(t);
                    }
                    _ => {
                        held.insert(key);
                    }
                }
            }
            q += 1;
        }
        for n in &mut report.needs {
            n.can_placeholder = !forced.contains(&(n.kind.clone(), n.id.clone()));
        }
        return Ok(Work { src, main, skip, inside, report, held, brought });
    }
}

/// Do two targets say the same, once the paths in the first are rewritten?
fn same_thing(a: &Doc, ai: usize, b: &Doc, bi: usize, from: &Origin) -> bool {
    match (entry(a.text(ai)), entry(b.text(bi))) {
        (Some(mut x), Some(mut y)) if a.parent_tag(ai) == "reference" && b.parent_tag(bi) == "reference" => {
            for (k, v) in &mut x.attrs {
                if k == "file" || (k == "src" && a.tag(ai) == "image") {
                    *v = rebase(v, &from.path, &from.to);
                }
            }
            x.attrs.sort();
            y.attrs.sort();
            x.attrs == y.attrs && words(&x.body) == words(&y.body)
        }
        _ if a.kind_of(ai) == "data" => a.get(ai, "value") == b.get(bi, "value"),
        _ => words(a.text(ai)) == words(b.text(bi)),
    }
}

/// What the import needs that `dest` doesn't have, given its placeholders so far.
pub fn check(dest: &str, e: &ImportEdit) -> Result<Report, String> {
    Ok(work(&Doc::new(dest.to_string())?, e)?.report)
}

impl Work {
    /// A node's XML as the destination takes it, its later lines indented from its first.
    fn write(&self, i: usize, names: &HashMap<usize, String>, from: &Origin) -> Result<String, String> {
        let src = &self.src;
        let mut splices: Vec<Splice> = Vec::new();
        let mut gone: Vec<(usize, usize)> = Vec::new();
        let mut set = |n: usize, a: &str, v: &str| splices.extend(edit::set_attr(&src.s, &src.nodes[n], a, Some(v)));
        let mut replaced = Vec::new();
        if i == self.main {
            for k in &self.skip {
                gone.push((src.nodes[*k].start, src.nodes[*k].end));
                replaced.push(edit::remove_element(&src.s, &src.nodes[*k]));
            }
        }
        for p in src.pointers(i) {
            let n = &src.nodes[p.node];
            if gone.iter().any(|(a, b)| n.start >= *a && n.end <= *b) {
                continue;
            }
            if self.held.contains(&(p.kind.to_string(), p.id.clone())) {
                let ph = format!("<placeholder kind=\"{}\"/>", p.kind);
                replaced.push(Splice { start: n.start, end: n.end, text: if p.block { format!("<p>{ph}</p>") } else { ph } });
                gone.push((n.start, n.end));
            } else if let Some(v) = src.target(p.kind, &p.id).and_then(|t| names.get(&t)) {
                set(p.node, p.attr, v);
            }
        }
        for k in src.within(i) {
            let n = &src.nodes[k];
            if gone.iter().any(|(a, b)| n.start >= *a && n.end <= *b) {
                continue;
            }
            if let (Some(v), Some((_, a))) = (names.get(&k), src.declares(k)) {
                set(k, a, v);
            }
            let path_attr = match src.tag(k) {
                "image" => "src",
                "chapterTitle" => "imgSrc",
                "monster" | "spell" | "item" if src.parent_tag(k) == "reference" => "file",
                _ => continue,
            };
            if let Some(v) = src.get(k, path_attr) {
                let new = rebase(&v, &from.path, &from.to);
                if new != v.replace('\\', "/") {
                    set(k, path_attr, &new);
                }
            }
        }
        splices.extend(replaced);
        let n = &src.nodes[i];
        for s in &mut splices {
            s.start -= n.start;
            s.end -= n.start;
        }
        let indent = edit::line_indent(&src.s, n.start);
        let out = edit::apply(src.text(i), &splices)?;
        Ok(out.lines().enumerate().map(|(k, l)| if k == 0 { l } else { l.strip_prefix(indent).unwrap_or_else(|| l.trim_start()) }).collect::<Vec<_>>().join("\n"))
    }
}

/// Puts `xml` last in the root's `path` (`["data", "global"]`), making what's missing before
/// the first of `next`.
fn put(source: &str, path: &[&str], xml: &str, next: &[&str]) -> Result<String, String> {
    let nodes = parse(source).map_err(|e| e.message)?.nodes;
    let unit = edit::indent_unit(source);
    let mut at = 0;
    let mut depth = 0;
    while let Some(c) = path.get(depth).and_then(|t| nodes[at].children.iter().copied().find(|c| nodes[*c].tag == *t)) {
        at = c;
        depth += 1;
    }
    let xml = path[depth..].iter().rev().fold(xml.to_string(), |x, t| {
        format!("<{t}>\n{}\n</{t}>", x.lines().map(|l| format!("{unit}{l}")).collect::<Vec<_>>().join("\n"))
    });
    let anchor = if depth == 0 {
        Anchor::Before(nodes[0].children.iter().map(|c| &nodes[*c]).find(|n| next.contains(&n.tag.as_str())).ok_or("the supplement has no <chapterOrder>")?)
    } else {
        // <global> comes before the per-chapter values.
        match nodes[at].children.iter().map(|c| &nodes[*c]).collect::<Vec<_>>().as_slice() {
            [] => Anchor::Into(&nodes[at]),
            [first, ..] if path[depth..].first() == Some(&"global") => Anchor::Before(first),
            [.., last] => Anchor::After(last),
        }
    };
    edit::apply(source, &[edit::insert_child(source, anchor, &xml).ok_or("can't place it")?])
}

pub fn plan(source: &str, e: &ImportEdit) -> Result<String, String> {
    let dest = Doc::new(source.to_string())?;
    let w = work(&dest, e)?;
    let (from, _) = e.from();
    let src = &w.src;

    // New names for whatever the destination already uses the name of.
    let mut taken: HashMap<&'static str, Vec<String>> = HashMap::new();
    for i in dest.within(0) {
        if let Some((space, a)) = dest.declares(i) {
            taken.entry(space).or_default().extend(dest.get(i, a));
        }
    }
    let mut names: HashMap<usize, String> = HashMap::new();
    for i in src.within(w.main).into_iter().filter(|i| w.inside.contains(i)).chain(w.brought.iter().map(|(_, i)| *i)) {
        let Some((space, a)) = src.declares(i) else { continue };
        let Some(id) = src.get(i, a) else { continue };
        let used = taken.entry(space).or_default();
        let new = match (space, e) {
            ("chapter", ImportEdit::Chapter { new_name, .. }) => {
                if new_name.trim().is_empty() {
                    return Err("the chapter needs a name".into());
                }
                if used.contains(new_name) {
                    return Err(format!("there's already a chapter named \"{new_name}\""));
                }
                new_name.clone()
            }
            ("parcel", _) if used.contains(&id) => (1..).map(|n: u32| n.to_string()).find(|n| !used.contains(n)).unwrap_or(id.clone()),
            _ => fresh(&id, used),
        };
        used.push(new.clone());
        if new != id {
            names.insert(i, new);
        }
    }

    let mut main = w.write(w.main, &names, from)?;
    let mut entries = Vec::new();
    let mut globals = Vec::new();
    let mut parcels = Vec::new();
    let mut boxes = Vec::new();
    for ((kind, _), i) in &w.brought {
        let xml = w.write(*i, &names, from)?;
        match kind.as_str() {
            "table" | "sidebar" => boxes.push(xml),
            "parcel" => parcels.push(xml),
            "data" if src.parent_tag(*i) == "global" => globals.push(xml),
            _ => entries.push(entry(&xml).ok_or("can't read a reference entry")?),
        }
    }
    let mut out = match e {
        ImportEdit::Chapter { new_name, .. } => {
            if !boxes.is_empty() {
                let unit = edit::indent_unit(&src.s);
                let body = main.strip_suffix("</chapter>").ok_or("the chapter is empty")?.trim_end().to_string();
                let more: String = boxes.iter().map(|b| b.lines().map(|l| format!("\n{unit}{l}")).collect::<String>()).collect();
                main = format!("{body}{more}\n</chapter>");
            }
            chapter::insert(source, new_name, &main)?
        }
        ImportEdit::Paragraph { at, after, .. } => block::insert(source, at, *after, &main)?,
    };
    for entry in entries {
        out = reference::plan(&out, &RefEdit::Add { entry })?;
    }
    for x in globals {
        out = put(&out, &["data", "global"], &x, &["reference", "chapterOrder"])?;
    }
    for x in parcels {
        out = put(&out, &["treasure"], &x, &["data", "reference", "chapterOrder"])?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FROM: &str = r#"<supplement type="adventure">
  <chapter name="forest">
    <chapterTitle imgSrc="art/top.png">The Forest</chapterTitle>
    <!-- The road -->
    <section name="road">
      <title>The Road</title>
      <p>A <nounRef ref="mill" value="name"/> in the <dataRef ref="place" value="value"/>, see <chapterRef name="other"/> and <chapterRef name="forest"/>.</p>
      <p>Pay <dataRef ref="toll" value="value"/>.</p>
      <monsterStatblock ref="spirit"/>
      <tableLink id="loot"/>
      <parcelLink number="1"/>
      <figure id="fig"><image id="map" src="map.png"/></figure>
      <figure id="fig2"><spellBlock ref="sleep"/></figure>
    </section>
    <section name="camp"><p>Cast <spellRef ref="sleep" value="name"/>.</p></section>
    <table id="loot"><tableBody><tr><td><itemRef ref="rope" value="name"/></td></tr></tableBody></table>
  </chapter>
  <chapter name="other"><chapterTitle>Other</chapterTitle></chapter>
  <treasure>
    <parcel number="1"><magicItems><item ref="rope"/></magicItems></parcel>
  </treasure>
  <data><global><value name="place" value="woods"/></global></data>
  <reference>
    <monster id="boss" file="../../m/boss.xml" monster="boss"/>
    <monster id="spirit" file="../../m/spirit.xml" monster="s" summonerRef="boss"/>
    <noun id="mill" name="Reed Mill"/>
    <spell id="sleep" file="sleep.xml"/>
    <item id="rope" name="Rope"/>
    <data id="toll" value="5 gp"/>
  </reference>
  <chapterOrder><ch name="forest"/><ch name="other"/></chapterOrder>
</supplement>"#;

    const INTO: &str = r#"<supplement type="adventure">
    <chapter name="intro">
        <chapterTitle>Intro</chapterTitle>
        <section name="s">
            <p>One.</p>
            <p>Two.</p>
        </section>
        <table id="toll"><tableBody><tr><td>x</td></tr></tableBody></table>
    </chapter>

    <reference/>

    <chapterOrder>
        <ch name="intro"/>
    </chapterOrder>
</supplement>
"#;

    fn origin() -> Origin {
        Origin { path: r"E:\d\adv\a\adventure.xml".into(), to: r"E:\d\adv\deep\b\adventure.xml".into(), text: FROM.into() }
    }

    fn chapter(skip: &[&[usize]], held: &[(&str, &str)]) -> ImportEdit {
        ImportEdit::Chapter {
            from: origin(),
            name: "forest".into(),
            new_name: "forest".into(),
            skip: skip.iter().map(|p| p.to_vec()).collect(),
            placeholders: held.iter().map(|(k, i)| (k.to_string(), i.to_string())).collect(),
        }
    }

    fn para(block: usize, held: &[(&str, &str)]) -> ImportEdit {
        ImportEdit::Paragraph {
            from: origin(),
            path: vec![0, 1, block],
            at: Container::Section { chapter: "intro".into(), name: "s".into(), nth: 0 },
            after: Some(0),
            placeholders: held.iter().map(|(k, i)| (k.to_string(), i.to_string())).collect(),
        }
    }

    fn needs(dest: &str, e: &ImportEdit) -> Vec<String> {
        check(dest, e).unwrap().needs.iter().map(|n| format!("{}:{}{}{}", n.kind, n.id, if n.can_import { "" } else { " -import" }, if n.can_placeholder { "" } else { " -hold" })).collect()
    }

    #[test]
    fn outlines() {
        let o = outline(FROM);
        assert_eq!(o.iter().map(|c| (c.child, c.key.as_str(), c.label.as_str())).collect::<Vec<_>>(), [(0, "forest", "The Forest"), (1, "other", "Other")]);
        let road = &o[0].items[0];
        assert_eq!((road.child, road.key.as_str(), road.label.as_str(), road.items.len()), (1, "road", "The Road", 7));
        assert_eq!((road.items[0].child, road.items[0].tag.as_str()), (1, "p"));
        assert_eq!(o[0].items[2].tag, "table");
        assert_eq!(road.items[0].label, "A Reed Mill in the woods, see Other and The Forest.");
        assert_eq!(o[0].items[1].items[0].label, "Cast sleep.");
    }

    #[test]
    fn a_whole_chapter() {
        let e = chapter(&[], &[]);
        assert_eq!(
            needs(INTO, &e),
            ["noun:mill", "data:place", "chapter:other -import", "data:toll", "monster:spirit", "parcel:1", "spell:sleep -hold", "item:rope -hold", "monster:boss -hold"]
        );
        let out = plan(INTO, &e).unwrap();
        crate::xml::parse(&out).unwrap();
        // After the last chapter, and in the order.
        assert!(out.find("name=\"intro\"").unwrap() < out.find("<chapter name=\"forest\">").unwrap());
        assert!(out.contains("<ch name=\"intro\"/>\n        <ch name=\"forest\"/>"), "{out}");
        assert!(out.contains("    <!-- The road -->"));
        // A chapter that isn't there is a placeholder; the chapter's own name isn't.
        assert!(out.contains("see <placeholder kind=\"chapter\"/> and <chapterRef name=\"forest\"/>"), "{out}");
        // Paths follow the file to its new folder.
        assert!(out.contains("imgSrc=\"../../a/art/top.png\"") && out.contains("src=\"../../a/map.png\""), "{out}");
        assert!(out.contains("file=\"../../../m/spirit.xml\"") && out.contains("file=\"../../a/sleep.xml\""), "{out}");
        // "toll" is a table here, so the data entry gets a new id, and its refs follow.
        assert!(out.contains("<data id=\"toll-2\" value=\"5 gp\"/>") && out.contains("<dataRef ref=\"toll-2\" value=\"value\"/>"), "{out}");
        assert!(out.contains("<global>") && out.contains("<value name=\"place\" value=\"woods\"/>"));
        assert!(out.contains("<parcel number=\"1\">"));
        let (t, d, r) = (out.find("<treasure>").unwrap(), out.find("<data>").unwrap(), out.find("<reference>").unwrap());
        assert!(t < d && d < r);
    }

    #[test]
    fn sections_and_paragraphs_left_out() {
        // Only the camp, and no table: just the spell.
        let e = chapter(&[&[1], &[1, 2], &[3]], &[]);
        assert_eq!(needs(INTO, &e), ["spell:sleep"]);
        let out = plan(INTO, &e).unwrap();
        assert!(!out.contains("The Road") && out.contains("<section name=\"camp\">"));
        // The first paragraph out; the table out but its link kept, so it's asked about.
        let e = chapter(&[&[1, 1], &[3]], &[]);
        assert!(needs(INTO, &e).contains(&"table:loot".to_string()));
        let out = plan(INTO, &e).unwrap();
        assert!(!out.contains("Reed Mill") && out.contains("<table id=\"loot\">"), "{out}");
        let out = plan(INTO, &chapter(&[&[1, 1], &[3]], &[("table", "loot")])).unwrap();
        assert!(out.contains("<p><placeholder kind=\"table\"/></p>") && !out.contains("<table id=\"loot\">"), "{out}");
    }

    #[test]
    fn placeholders() {
        // What only a placeholdered thing needs isn't asked about.
        let e = chapter(&[], &[("monster", "spirit"), ("noun", "mill"), ("spell", "sleep"), ("parcel", "1")]);
        let n = needs(INTO, &e);
        assert!(!n.iter().any(|x| x.contains("boss")), "{n:?}");
        let out = plan(INTO, &e).unwrap();
        assert!(out.contains("A <placeholder kind=\"noun\"/> in the") && out.contains("<p><placeholder kind=\"monster\"/></p>"), "{out}");
        // A figure can only hold the real spell, so the prose keeps it too.
        assert!(out.contains("<spellBlock ref=\"sleep\"/>") && out.contains("<spellRef ref=\"sleep\"") && out.contains("<spell id=\"sleep\""));
    }

    #[test]
    fn one_paragraph() {
        let e = para(2, &[]);
        assert_eq!(needs(INTO, &e), ["data:toll"]);
        let out = plan(INTO, &e).unwrap();
        assert!(out.contains("<p>One.</p>\n            <p>Pay <dataRef ref=\"toll-2\" value=\"value\"/>.</p>\n            <p>Two.</p>"), "{out}");
        let out = plan(INTO, &para(2, &[("data", "toll")])).unwrap();
        assert!(out.contains("<p>Pay <placeholder kind=\"data\"/>.</p>") && out.contains("<reference/>"), "{out}");
        assert!(plan(INTO, &para(3, &[])).is_err());
    }

    #[test]
    fn uses_what_is_there() {
        let into = INTO.replace("<reference/>", "<reference>\n        <noun id=\"mill\" name=\"Old Mill\"/>\n    </reference>");
        let r = check(&into, &para(1, &[])).unwrap();
        assert!(!r.needs.iter().any(|n| n.kind == "noun"));
        assert_eq!(r.differs, [("noun".to_string(), "mill".to_string())]);
        // Importing the chapter again needs nothing more, and a new name for what it declares.
        let once = plan(INTO, &chapter(&[], &[])).unwrap();
        assert!(plan(&once, &chapter(&[], &[])).unwrap_err().contains("already a chapter"));
        let mut again = chapter(&[], &[]);
        if let ImportEdit::Chapter { new_name, .. } = &mut again {
            *new_name = "forest-2".into();
        }
        let twice = plan(&once, &again).unwrap();
        assert!(twice.contains("<table id=\"loot-2\">") && twice.contains("<tableLink id=\"loot-2\"/>") && twice.contains("<figure id=\"fig-2\">"), "{twice}");
        assert!(twice.contains("<image id=\"map-2\"") && twice.contains("<chapterRef name=\"forest-2\"/>"));
        assert_eq!(twice.matches("<spell id=").count(), 1);
    }

    #[test]
    fn keeps_line_endings() {
        let out = plan(&INTO.replace('\n', "\r\n"), &chapter(&[], &[])).unwrap();
        assert_eq!(out.matches('\n').count(), out.matches("\r\n").count());
    }
}
