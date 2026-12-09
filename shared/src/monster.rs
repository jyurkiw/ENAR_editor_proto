//! Monster files: a `<monsters>` family (name, shortNoun, lore, lairs) holding one or
//! more `<monster>` stat blocks. This first pass edits elements as raw XML (see
//! [`crate::element`]) and adds, deletes and reorders the stat blocks.

use serde::{Deserialize, Serialize};

use crate::edit::{self, escape_attr, escape_text, Anchor};
use crate::xml::parse;
use crate::StructNode;

/// The elements the monster tree opens; every other element is a leaf there.
pub const TREE_OPEN: &[&str] =
    &["monsters", "monster", "lair", "effects", "traits", "actions", "bonusActions", "reactions", "legendaryActions", "formulas"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum MonsterEdit {
    /// A new stat block after the one with id `after` (or after the last).
    Add { after: Option<String>, id: String, name: String },
    Delete { id: String },
    /// Move a stat block before another, or to the end when `before` is None.
    Move { id: String, before: Option<String> },
    /// A copy of stat block `id`, right after it, as `new_id` named `new_name`. Its own
    /// entry parts (brief, habitats, lore: ids unique across the file) get fresh ids.
    Copy { id: String, new_id: String, new_name: String },
}

fn attr(source: &str, n: &StructNode, name: &str) -> Option<String> {
    edit::start_tag(source, n.start)?.value(name)
}

/// The `<monster>` nodes, in file order.
pub fn monster_nodes(nodes: &[StructNode]) -> Vec<usize> {
    nodes.first().map(|r| r.children.iter().copied().filter(|c| nodes[*c].tag == "monster").collect()).unwrap_or_default()
}

/// (id, name) of each stat block, in file order.
pub fn stat_blocks(source: &str, nodes: &[StructNode]) -> Vec<(String, String)> {
    monster_nodes(nodes)
        .into_iter()
        .map(|i| {
            let n = &nodes[i];
            let name = n.children.iter().map(|c| &nodes[*c]).find(|c| c.tag == "name").map(|c| edit::text_of(source, c));
            (attr(source, n, "id").unwrap_or_default(), name.unwrap_or_default())
        })
        .collect()
}

/// A template stat block (`template="true"`): the forms leave it to the raw editor.
pub fn is_template(source: &str, n: &StructNode) -> bool {
    attr(source, n, "template").as_deref() == Some("true")
}

pub fn find_monster(source: &str, nodes: &[StructNode], id: &str) -> Option<usize> {
    monster_nodes(nodes).into_iter().find(|i| attr(source, &nodes[*i], "id").as_deref() == Some(id))
}

/// A new, schema-valid stat block: a Medium creature with every stat 10, CR 0.
/// `unit` is one level of indentation; lines after the first are indented relative to it.
pub fn new_monster_xml(id: &str, name: &str, unit: &str) -> String {
    let stats: String = ["str", "dex", "con", "int", "wis", "cha"]
        .iter()
        .map(|s| format!("\n{unit}{unit}<stat name=\"{s}\" value=\"10\"/>"))
        .collect();
    let u = |n: usize| unit.repeat(n);
    format!(
        "<monster id=\"{id}\">\n\
         {u1}<name>{name}</name>\n\
         {u1}<heading>\n\
         {u2}<sizes>\n{u3}<size>Medium</size>\n{u2}</sizes>\n\
         {u2}<type>Humanoid</type>\n\
         {u2}<alignment>Neutral</alignment>\n\
         {u2}<armorClass>10</armorClass>\n\
         {u2}<initiativeBonus/>\n\
         {u2}<hitDice>1</hitDice>\n\
         {u2}<proficiencyBonus>2</proficiencyBonus>\n\
         {u2}<speeds>\n{u3}<speed id=\"ground\" name=\"ground\" value=\"30\"/>\n{u2}</speeds>\n\
         {u1}</heading>\n\
         {u1}<statBlock>{stats}\n{u1}</statBlock>\n\
         {u1}<attributes>\n\
         {u2}<challengeRatings>\n{u3}<challengeRating value=\"0\"/>\n{u2}</challengeRatings>\n\
         {u1}</attributes>\n\
         </monster>",
        id = escape_attr(id, '"'),
        name = escape_text(name),
        u1 = u(1),
        u2 = u(2),
        u3 = u(3),
    )
}

/// The text of a new monster file: the family and one stat block.
pub fn skeleton(schema_location: &str, family: &str, short_noun: &str, id: &str, name: &str) -> String {
    let unit = "    ";
    let block: String = new_monster_xml(id, name, unit).lines().map(|l| format!("{unit}{l}\n")).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <monsters xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:noNamespaceSchemaLocation=\"{loc}\">\n\
         {unit}<name>{family}</name>\n\
         {unit}<shortNoun>{noun}</shortNoun>\n\
         {block}</monsters>\n",
        loc = escape_attr(schema_location, '"'),
        family = escape_text(family),
        noun = escape_text(short_noun),
    )
}

pub fn plan(source: &str, e: &MonsterEdit) -> Result<String, String> {
    let nodes = parse(source).map_err(|e| e.message)?.nodes;
    let mons = monster_nodes(&nodes);
    let find = |id: &str| find_monster(source, &nodes, id).ok_or_else(|| format!("no stat block \"{id}\" any more"));
    let splices = match e {
        MonsterEdit::Add { after, id, name } => {
            let id = id.trim();
            if id.is_empty() {
                return Err("a stat block needs an id".into());
            }
            if find_monster(source, &nodes, id).is_some() {
                return Err(format!("there's already a stat block \"{id}\" in this file"));
            }
            let anchor = match after {
                Some(a) => find(a)?,
                None => *mons.last().ok_or("the file has no stat block to add after")?,
            };
            let xml = new_monster_xml(id, name.trim(), edit::indent_unit(source));
            vec![edit::insert_child(source, Anchor::After(&nodes[anchor]), &xml).ok_or("can't place the stat block")?]
        }
        MonsterEdit::Delete { id } => {
            if mons.len() <= 1 {
                return Err("a monster file needs at least one stat block".into());
            }
            vec![edit::remove_element(source, &nodes[find(id)?])]
        }
        MonsterEdit::Move { id, before } => {
            let n = find(id)?;
            let pos = mons.iter().position(|m| *m == n).unwrap();
            let target = match before {
                Some(b) => Some(find(b)?),
                None => None,
            };
            let unchanged = match target {
                Some(t) => t == n || mons.get(pos + 1) == Some(&t),
                None => pos + 1 == mons.len(),
            };
            if unchanged {
                return Ok(source.to_string());
            }
            edit::move_element(source, &nodes[n], target.map(|t| &nodes[t]), mons.last().map(|l| &nodes[*l]))?
        }
        MonsterEdit::Copy { id, new_id, new_name } => {
            let new_id = new_id.trim();
            if new_id.is_empty() {
                return Err("the copy needs an id".into());
            }
            if find_monster(source, &nodes, new_id).is_some() {
                return Err(format!("there's already a stat block \"{new_id}\" in this file"));
            }
            let n = find(id)?;
            // The stat block renamed in place first (its id, its name, its parts' ids), so
            // its text can be lifted out whole.
            let mut taken: Vec<String> = nodes.iter().filter_map(|x| attr(source, x, "id")).collect();
            taken.push(new_id.to_string());
            let mut renames = vec![edit::set_attr(source, &nodes[n], "id", Some(new_id)).ok_or("can't rename the copy")?];
            let kids = || nodes[n].children.iter().map(|c| &nodes[*c]);
            if let Some(name) = kids().find(|k| k.tag == "name") {
                renames.extend(edit::set_text(source, name, new_name.trim()));
            }
            for part in kids() {
                let Some(old) = attr(source, part, "id").filter(|i| !i.is_empty()) else { continue };
                let fresh = crate::statblock::fresh(&format!("{old}-copy"), &taken);
                taken.push(fresh.clone());
                renames.extend(edit::set_attr(source, part, "id", Some(&fresh)));
            }
            let renamed = edit::apply(source, &renames)?;
            let rnodes = parse(&renamed).map_err(|e| e.message)?.nodes;
            let r = &rnodes[find_monster(&renamed, &rnodes, new_id).ok_or("can't copy the stat block")?];
            // Lines after the first, relative to the element's own indentation.
            let indent = edit::line_indent(&renamed, r.start).to_string();
            let xml = renamed[r.start..r.end]
                .split('\n')
                .enumerate()
                .map(|(i, l)| if i == 0 { l } else { l.strip_prefix(indent.as_str()).unwrap_or(l) })
                .collect::<Vec<_>>()
                .join("\n");
            vec![edit::insert_child(source, Anchor::After(&nodes[n]), &xml).ok_or("can't place the copy")?]
        }
    };
    edit::apply(source, &splices)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"<?xml version="1.0"?>
<monsters>
    <name>Gnolls</name>
    <shortNoun>gnoll</shortNoun>
    <monster id="a">
        <name>A</name>
    </monster>
    <monster id="b">
        <name>B</name>
    </monster>
</monsters>
"#;

    fn ids(s: &str) -> Vec<String> {
        stat_blocks(s, &parse(s).unwrap().nodes).into_iter().map(|(i, _)| i).collect()
    }

    #[test]
    fn copy_a_stat_block() {
        let src = r#"<?xml version="1.0"?>
<monsters>
    <name>Gnolls</name>
    <shortNoun>gnoll</shortNoun>
    <monster id="a">
        <name>A</name>
        <brief id="a-brief">The first.</brief>
        <actions>
            <action id="bite" name="Bite">It bites.</action>
        </actions>
    </monster>
    <monster id="b">
        <name>B</name>
    </monster>
</monsters>
"#;
        let out = plan(src, &MonsterEdit::Copy { id: "a".into(), new_id: "a-copy".into(), new_name: "A (copy)".into() }).unwrap();
        assert_eq!(ids(&out), ["a", "a-copy", "b"]);
        // Laid out like the original; its own part id is fresh, its actions' ids stay (they're
        // the stat block's own).
        assert!(out.contains(concat!(
            "    </monster>\n",
            "    <monster id=\"a-copy\">\n",
            "        <name>A (copy)</name>\n",
            "        <brief id=\"a-brief-copy\">The first.</brief>\n",
            "        <actions>\n",
            "            <action id=\"bite\" name=\"Bite\">It bites.</action>\n",
            "        </actions>\n",
            "    </monster>\n",
            "    <monster id=\"b\">",
        )), "{out}");
        // The original is untouched.
        assert!(out.contains("<monster id=\"a\">\n        <name>A</name>\n        <brief id=\"a-brief\">"), "{out}");
        // A second copy gets ids of its own; a taken id or an empty one is refused.
        let again = plan(&out, &MonsterEdit::Copy { id: "a".into(), new_id: "a-copy-2".into(), new_name: "A again".into() }).unwrap();
        assert!(again.contains("<brief id=\"a-brief-copy-2\">"), "{again}");
        assert!(plan(&out, &MonsterEdit::Copy { id: "a".into(), new_id: "b".into(), new_name: "x".into() }).is_err());
        assert!(plan(src, &MonsterEdit::Copy { id: "a".into(), new_id: " ".into(), new_name: "x".into() }).is_err());
    }

    #[test]
    fn tree_stops_at_entries() {
        let s = r#"<monsters><name>F</name><monster id="m"><name>M</name><heading><sizes><size>Medium</size></sizes></heading>
            <traits><trait name="Keen"><description>x</description></trait></traits></monster></monsters>"#;
        let p = parse(s).unwrap();
        let tags: Vec<_> = p.nodes.iter().map(|n| n.tag.as_str()).collect();
        assert_eq!(tags, ["monsters", "name", "monster", "name", "heading", "traits", "trait"]);
        assert!(p.nodes[4].leaf && p.nodes[6].leaf);
        assert_eq!(p.nodes[2].label, "M · m");
        assert_eq!(p.nodes[6].label, "Keen");
    }

    #[test]
    fn add_move_delete() {
        let out = plan(SRC, &MonsterEdit::Add { after: Some("a".into()), id: "c".into(), name: "C & D".into() }).unwrap();
        assert_eq!(ids(&out), ["a", "c", "b"]);
        assert!(out.contains("    <monster id=\"c\">\n        <name>C &amp; D</name>\n        <heading>"), "{out}");
        assert!(plan(SRC, &MonsterEdit::Add { after: None, id: "a".into(), name: String::new() }).is_err());
        let out = plan(SRC, &MonsterEdit::Move { id: "b".into(), before: Some("a".into()) }).unwrap();
        assert_eq!(ids(&out), ["b", "a"]);
        let out = plan(SRC, &MonsterEdit::Move { id: "a".into(), before: None }).unwrap();
        assert_eq!(ids(&out), ["b", "a"]);
        let out = plan(SRC, &MonsterEdit::Delete { id: "a".into() }).unwrap();
        assert_eq!(ids(&out), ["b"]);
        assert!(plan(&out, &MonsterEdit::Delete { id: "b".into() }).is_err());
    }

    #[test]
    fn skeleton_parses() {
        let s = skeleton("../schemas/monster-template-schema.xsd", "Rats", "rat", "giant-rat", "Giant Rat");
        let p = parse(&s).unwrap();
        assert_eq!(p.root_tag, "monsters");
        assert_eq!(ids(&s), ["giant-rat"]);
    }
}
