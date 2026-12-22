//! Changing a file in place: only the keys that changed, comments and key order kept, the whole
//! result validated, and either the new text or every problem against its key (A22, spec 11
//! section 5, "Saving").

use crate::def::{Block, Def, Edit, Form, Schema, Target};
use crate::parse::{Issue, read_table};
use crate::value::{check, json_to_toml, to_toml};
use serde_json::{Map, Value as Json};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike, Value};

/// One change the app (or setup) asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Set a plain key (`limits.max_parallel`) or a key of one block (`runtime_account.main.model`,
    /// `profiles.small.model`) to a value.
    Set { path: String, value: Json },
    /// Take the key out of the file, so it takes its default again.
    Reset { path: String },
    /// Add a block of a repeated kind. `fields` holds its keys, `id` among them.
    AddBlock {
        kind: String,
        fields: Map<String, Json>,
    },
    /// Remove the block with this id.
    RemoveBlock { kind: String, id: String },
}

fn problem(path: &str, message: impl Into<String>) -> Issue {
    Issue::new(path, message)
}

/// The value as the file would hold it, checked.
fn checked_value(def: &Def, path: &str, written: &Json) -> Result<Value, Issue> {
    let toml = json_to_toml(written)
        .ok_or_else(|| problem(path, "must be a plain value or a list of text"))?;
    let stored = check(def, &toml).map_err(|m| problem(path, m))?;
    let out = to_toml(def, &stored).ok_or_else(|| problem(path, "cannot be written"))?;
    out.to_string()
        .parse::<Value>()
        .map_err(|_| problem(path, "cannot be written"))
}

fn editable(def: &Def, path: &str) -> Result<(), Issue> {
    match def.edit {
        Edit::App => Ok(()),
        Edit::FileOnly(why) => Err(problem(path, format!("cannot be changed here. {why}"))),
    }
}

/// The table at a dotted path, made when `create` is set.
fn table_at<'a>(root: &'a mut Table, path: &str, create: bool) -> Option<&'a mut dyn TableLike> {
    let mut cur: &mut dyn TableLike = root;
    for part in path.split('.').filter(|p| !p.is_empty()) {
        if cur.get(part).is_none() {
            if !create {
                return None;
            }
            let mut t = Table::new();
            t.set_implicit(true);
            cur.insert(part, Item::Table(t));
        }
        cur = cur.get_mut(part)?.as_table_like_mut()?;
    }
    Some(cur)
}

/// Put a value under a key, keeping the comment that sat after the old value.
fn put(table: &mut dyn TableLike, key: &str, mut value: Value) {
    if let Some(Item::Value(old)) = table.get_mut(key) {
        *value.decor_mut() = old.decor().clone();
        *old = value;
    } else {
        table.insert(key, Item::Value(value));
    }
}

fn array_of_tables<'a>(
    doc: &'a mut DocumentMut,
    name: &str,
) -> Result<Option<&'a mut ArrayOfTables>, Issue> {
    match doc.as_table_mut().get_mut(name) {
        None => Ok(None),
        Some(Item::ArrayOfTables(a)) => Ok(Some(a)),
        Some(Item::None | Item::Value(_) | Item::Table(_)) => Err(problem(
            name,
            format!(
                "is not written as [[{name}]] blocks, so it cannot be changed here; edit the file"
            ),
        )),
    }
}

fn element_table<'a>(
    doc: &'a mut DocumentMut,
    block: &Block,
    id: &str,
    create: bool,
) -> Result<&'a mut dyn TableLike, Issue> {
    let path = format!("{}[{id}]", block.name);
    match block.form {
        Form::Array => {
            let list = array_of_tables(doc, block.name)?
                .ok_or_else(|| problem(&path, "does not exist"))?;
            let found = list
                .iter_mut()
                .find(|t| t.get("id").and_then(Item::as_str) == Some(id));
            found
                .map(|t| t as &mut dyn TableLike)
                .ok_or_else(|| problem(&path, "does not exist"))
        }
        Form::Map => table_at(doc.as_table_mut(), &format!("{}.{id}", block.name), create)
            .ok_or_else(|| problem(&path, "does not exist")),
    }
}

fn set(schema: &Schema, doc: &mut DocumentMut, path: &str, written: &Json) -> Result<(), Issue> {
    match schema
        .resolve(path)
        .ok_or_else(|| problem(path, "is not a key mandalia knows"))?
    {
        Target::Scalar(def) => {
            editable(def, path)?;
            let value = checked_value(def, path, written)?;
            let table = table_at(doc.as_table_mut(), def.table(), true)
                .ok_or_else(|| problem(path, "cannot be changed here; edit the file"))?;
            put(table, def.key(), value);
        }
        Target::Field { block, id, def } => {
            editable(def, path)?;
            let value = checked_value(def, path, written)?;
            put(
                element_table(doc, block, &id, block.form == Form::Map)?,
                def.key(),
                value,
            );
        }
    }
    Ok(())
}

fn reset(schema: &Schema, doc: &mut DocumentMut, path: &str) -> Result<(), Issue> {
    match schema
        .resolve(path)
        .ok_or_else(|| problem(path, "is not a key mandalia knows"))?
    {
        Target::Scalar(def) => {
            editable(def, path)?;
            if let Some(table) = table_at(doc.as_table_mut(), def.table(), false) {
                table.remove(def.key());
            }
        }
        Target::Field { block, id, def } => {
            editable(def, path)?;
            element_table(doc, block, &id, false)?.remove(def.key());
        }
    }
    Ok(())
}

fn new_block_table(block: &Block, kind: &str, fields: &Map<String, Json>) -> Result<Table, Issue> {
    let mut table = Table::new();
    for key in fields.keys() {
        if block.field(key).is_none() && !(block.form == Form::Map && key == "id") {
            return Err(problem(
                &format!("{kind}.{key}"),
                "is not a key mandalia knows",
            ));
        }
    }
    for def in block.fields {
        if let Some(written) = fields.get(def.key()) {
            let path = format!("{kind}.{}", def.key());
            editable(def, &path)?;
            table.insert(def.key(), Item::Value(checked_value(def, &path, written)?));
        }
    }
    Ok(table)
}

fn add_block(
    schema: &Schema,
    doc: &mut DocumentMut,
    kind: &str,
    fields: &Map<String, Json>,
) -> Result<(), Issue> {
    let block = schema
        .block(kind)
        .ok_or_else(|| problem(kind, "is not a kind of block mandalia knows"))?;
    let table = new_block_table(block, kind, fields)?;
    let id = fields
        .get("id")
        .and_then(Json::as_str)
        .ok_or_else(|| problem(&format!("{kind}.id"), "must be stated"))?;
    match block.form {
        Form::Array => {
            if let Some(list) = array_of_tables(doc, kind)? {
                list.push(table);
            } else {
                let mut list = ArrayOfTables::new();
                list.push(table);
                doc.as_table_mut().insert(kind, Item::ArrayOfTables(list));
            }
        }
        Form::Map => {
            let parent = table_at(doc.as_table_mut(), kind, true)
                .ok_or_else(|| problem(kind, "cannot be changed here; edit the file"))?;
            if parent.get(id).is_some() {
                return Err(problem(&format!("{kind}.{id}"), "already exists"));
            }
            let mut table = table;
            table.remove("id");
            parent.insert(id, Item::Table(table));
        }
    }
    Ok(())
}

fn remove_block(schema: &Schema, doc: &mut DocumentMut, kind: &str, id: &str) -> Result<(), Issue> {
    let block = schema
        .block(kind)
        .ok_or_else(|| problem(kind, "is not a kind of block mandalia knows"))?;
    let path = format!("{kind}[{id}]");
    match block.form {
        Form::Array => {
            let list =
                array_of_tables(doc, kind)?.ok_or_else(|| problem(&path, "does not exist"))?;
            let before = list.len();
            list.retain(|t| t.get("id").and_then(Item::as_str) != Some(id));
            let emptied = list.is_empty();
            if list.len() == before {
                return Err(problem(&path, "does not exist"));
            }
            if emptied {
                doc.as_table_mut().remove(kind);
            }
        }
        Form::Map => {
            let parent = table_at(doc.as_table_mut(), kind, false)
                .ok_or_else(|| problem(&path, "does not exist"))?;
            parent
                .remove(id)
                .ok_or_else(|| problem(&path, "does not exist"))?;
        }
    }
    Ok(())
}

fn apply_one(schema: &Schema, doc: &mut DocumentMut, change: &Change) -> Result<(), Issue> {
    match change {
        Change::Set { path, value } => set(schema, doc, path, value),
        Change::Reset { path } => reset(schema, doc, path),
        Change::AddBlock { kind, fields } => add_block(schema, doc, kind, fields),
        Change::RemoveBlock { kind, id } => remove_block(schema, doc, kind, id),
    }
}

const BOM: char = '\u{feff}';

/// Apply the changes to the text, keeping what else it says: comments, key order, the byte-order
/// mark a Windows editor writes and the line endings the file uses. Every change that cannot be
/// applied is reported; if any cannot, nothing is returned. The caller validates the result.
pub(crate) fn apply_changes(
    schema: &Schema,
    text: &str,
    changes: &[Change],
) -> Result<String, Vec<Issue>> {
    let (mark, body) = match text.strip_prefix(BOM) {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let crlf = body.contains("\r\n");
    let body = body.replace("\r\n", "\n");
    if let Err(problem) = read_table(&body) {
        return Err(vec![problem]);
    }
    let mut doc = body.parse::<DocumentMut>().map_err(|e| {
        vec![problem(
            "",
            format!("The file is not valid TOML: {}.", e.message()),
        )]
    })?;
    let problems: Vec<Issue> = changes
        .iter()
        .filter_map(|c| apply_one(schema, &mut doc, c).err())
        .collect();
    if !problems.is_empty() {
        return Err(problems);
    }
    let written = doc.to_string().replace("\r\n", "\n");
    let written = if crlf {
        written.replace('\n', "\r\n")
    } else {
        written
    };
    Ok(if mark {
        format!("{BOM}{written}")
    } else {
        written
    })
}
