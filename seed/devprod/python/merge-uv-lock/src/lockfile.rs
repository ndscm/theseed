//! A uv.lock reduced to its tables, read and written with toml_edit like uv
//! does.

use ::toml_edit::Array;
use ::toml_edit::ArrayOfTables;
use ::toml_edit::DocumentMut;
use ::toml_edit::Item;
use ::toml_edit::Key;
use ::toml_edit::Table;
use ::toml_edit::Value;

/// A uv.lock: its top-level tables, then its [[package]] blocks.
#[derive(Clone, Debug, Default)]
pub struct Lockfile {
    /// The top-level tables in their original order, starting with the root
    /// table, whose header is "", if it has values.
    pub tables: Vec<Section>,

    /// The [[package]] blocks in their original order.
    pub packages: Vec<Pkg>,
}

/// A TOML table: its header, e.g. `[manifest]`, and its values.
#[derive(Clone, Debug)]
pub struct Section {
    pub header: String,

    /// The keys of the header, relative to the [[package]] block for the
    /// tables of a package, e.g. `["metadata", "requires-dev"]`.
    pub path: Vec<String>,

    pub values: Vec<KeyValue>,
}

/// A `key = value` of a table.
#[derive(Clone, Debug)]
pub struct KeyValue {
    pub key: String,

    /// The value, without the whitespace or comments around it.
    pub value: Value,

    /// The `key = value` text, to compare values.
    pub text: String,

    /// The items of a non-empty array that is not kept as a whole value.
    pub items: Vec<ArrayItem>,

    pub is_array: bool,

    /// Whether the array is written on a single line, e.g.
    /// `provides-extras = ["a", "b"]`, instead of one item per line.
    pub inline: bool,
}

/// An item of an array, e.g. `{ name = "idna" }`.
#[derive(Clone, Debug)]
pub struct ArrayItem {
    pub value: Value,

    /// The item as uv wrote it, to compare items.
    pub text: String,
}

/// A [[package]] block: the [[package]] table followed by its subtables,
/// e.g. [package.metadata].
#[derive(Clone, Debug)]
pub struct Pkg {
    pub sections: Vec<Section>,

    /// The block as written, to compare packages.
    pub text: String,
}

/// A dependency of a package on another package of the lockfile, e.g.
/// `{ name = "idna" }`. version and source are only written when the name is
/// ambiguous.
pub struct Ref {
    pub name: String,
    pub version: Option<String>,
    pub source: Option<String>,
    pub text: String,
}

/// Arrays that are kept as a whole value instead of a set of items. They
/// describe the forks of the resolution, which only make sense as a whole.
const WHOLE_VALUE_KEYS: &[&str] = &[
    "conflicts",
    "required-markers",
    "resolution-markers",
    "supported-markers",
];

/// The tables whose keys are names, e.g. of extras or dependency groups,
/// which uv sorts.
pub const SORTED_KEY_TABLES: &[&str] = &[
    "[manifest.dependency-groups]",
    "[package.dev-dependencies]",
    "[package.metadata.requires-dev]",
    "[package.optional-dependencies]",
];

/// Reports whether uv writes the array at key of the table with header
/// compactly: inline when it has at most one item, and one item per line
/// otherwise. Other arrays keep the style they are written in.
pub fn is_compact_array(header: &str, key: &str) -> bool {
    match header {
        "[manifest.dependency-groups]" | "[package.metadata.requires-dev]" => true,
        "[manifest]" => matches!(
            key,
            "build-constraints" | "constraints" | "overrides" | "requirements"
        ),
        "[package.metadata]" => key == "requires-dist",
        _ => false,
    }
}

/// Returns the key as uv writes it, quoted only if it has to be.
pub fn key_repr(key: &str) -> String {
    Key::new(key).display_repr().into_owned()
}

/// Returns value without the whitespace or comments around it.
pub fn bare(value: &Value) -> Value {
    let mut value = value.clone();
    value.decor_mut().clear();
    value
}

/// Returns the text of value as written, without the whitespace or comments
/// around it.
pub fn value_text(value: &Value) -> String {
    bare(value).to_string()
}

/// Returns the content of a string, or the text of any other value.
pub fn string_or_text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value_text(value), str::to_owned)
}

fn header_text(prefix: &str, path: &[String], array: bool) -> String {
    let keys: Vec<String> = prefix
        .split_terminator('.')
        .map(str::to_owned)
        .chain(path.iter().map(|k| key_repr(k)))
        .collect();
    if array {
        format!("[[{}]]", keys.join("."))
    } else {
        format!("[{}]", keys.join("."))
    }
}

impl ArrayItem {
    fn new(value: &Value) -> Self {
        let value = bare(value);
        let text = value.to_string();
        ArrayItem { value, text }
    }
}

impl KeyValue {
    pub fn scalar(key: &str, value: &Value) -> Self {
        let value = bare(value);
        KeyValue {
            text: format!("{} = {}", key_repr(key), value),
            key: key.to_owned(),
            value,
            items: Vec::new(),
            is_array: false,
            inline: false,
        }
    }

    pub fn array(key: &str, items: Vec<ArrayItem>, inline: bool) -> Self {
        let mut kv = KeyValue::scalar(key, &Value::Array(Array::new()));
        kv.items = items;
        kv.is_array = true;
        kv.inline = inline;
        kv.value = kv.format();
        kv.text = format!("{} = {}", key_repr(key), kv.value);
        kv
    }

    fn parse(key: &str, value: &Value) -> Self {
        let mut kv = KeyValue::scalar(key, value);
        if WHOLE_VALUE_KEYS.contains(&key) {
            return kv;
        }
        if let Value::Array(array) = &kv.value
            && !array.is_empty()
        {
            kv.inline = !kv.text.contains('\n');
            kv.items = array.iter().map(ArrayItem::new).collect();
            kv.is_array = true;
        }
        kv
    }

    /// Returns the value the way uv writes it: an array of items either
    /// inline or one item per line, any other value as written.
    fn format(&self) -> Value {
        if !self.is_array {
            return self.value.clone();
        }
        let mut array = Array::new();
        for item in &self.items {
            let mut value = item.value.clone();
            if !self.inline {
                value.decor_mut().set_prefix("\n    ");
            }
            array.push_formatted(value);
        }
        if !self.inline {
            array.set_trailing_comma(true);
            array.set_trailing("\n");
        }
        Value::Array(array)
    }
}

impl Section {
    pub fn value(&self, key: &str) -> Option<&KeyValue> {
        self.values.iter().find(|kv| kv.key == key)
    }
}

/// Collects the values of table.
fn parse_values(table: &Table) -> Vec<KeyValue> {
    table
        .iter()
        .filter_map(|(key, item)| item.as_value().map(|value| KeyValue::parse(key, value)))
        .collect()
}

/// Collects the explicit subtables of table, at any depth, with the position
/// they are written at.
fn collect_tables(
    table: &Table,
    prefix: &str,
    path: &mut Vec<String>,
    found: &mut Vec<(isize, Section)>,
) -> Result<(), String> {
    for (key, item) in table.iter() {
        path.push(key.to_owned());
        match item {
            Item::Table(t) => {
                if t.is_dotted() {
                    return Err(format!("dotted keys are not supported: {}", path.join(".")));
                }
                if !t.is_implicit() {
                    found.push((
                        t.position().unwrap_or_default(),
                        Section {
                            header: header_text(prefix, path, false),
                            path: path.clone(),
                            values: parse_values(t),
                        },
                    ));
                }
                collect_tables(t, prefix, path, found)?;
            }
            Item::ArrayOfTables(_) => {
                return Err(format!(
                    "arrays of tables other than [[package]] are not supported: {}",
                    header_text(prefix, path, true)
                ));
            }
            Item::Value(_) | Item::None => {}
        }
        path.pop();
    }
    Ok(())
}

/// Returns the explicit subtables of table in the order they are written.
fn subtables(table: &Table, prefix: &str) -> Result<Vec<Section>, String> {
    let mut found = Vec::new();
    collect_tables(table, prefix, &mut Vec::new(), &mut found)?;
    found.sort_by_key(|(position, _)| *position);
    Ok(found.into_iter().map(|(_, section)| section).collect())
}

pub fn parse_lockfile(text: &str) -> Result<Lockfile, String> {
    let mut lock = Lockfile::default();
    if text.is_empty() {
        return Ok(lock);
    }
    let mut doc: DocumentMut = text.parse().map_err(|err| format!("{err}"))?;

    if let Some(item) = doc.remove("package") {
        let Item::ArrayOfTables(packages) = item else {
            return Err("package is not an array of tables".to_owned());
        };
        for table in packages.iter() {
            let mut sections = vec![Section {
                header: "[[package]]".to_owned(),
                path: Vec::new(),
                values: parse_values(table),
            }];
            sections.extend(subtables(table, "package")?);
            let pkg = Pkg::new(sections);
            if pkg.name().is_empty() {
                return Err(format!("[[package]] without name:\n{}", pkg.text));
            }
            lock.packages.push(pkg);
        }
    }

    let values = parse_values(doc.as_table());
    if !values.is_empty() {
        lock.tables.push(Section {
            header: String::new(),
            path: Vec::new(),
            values,
        });
    }
    lock.tables.extend(subtables(doc.as_table(), "")?);
    Ok(lock)
}

/// Returns the table at path under base, creating the missing ones.
fn table_at<'a>(base: &'a mut Table, path: &[String]) -> Result<&'a mut Table, String> {
    let mut table = base;
    for key in path {
        let item = table.entry(key).or_insert_with(|| {
            let mut t = Table::new();
            t.set_implicit(true);
            Item::Table(t)
        });
        table = item
            .as_table_mut()
            .ok_or_else(|| format!("{key} is both a value and a table"))?;
    }
    Ok(table)
}

/// Adds the sections to base, the way uv writes them: one table per
/// section, under its path, with a header even if it has no values.
fn add_sections(base: &mut Table, sections: &[Section]) -> Result<(), String> {
    for section in sections {
        let table = table_at(base, &section.path)?;
        if !section.path.is_empty() {
            table.set_implicit(false);
        }
        for kv in &section.values {
            table.insert(&kv.key, Item::Value(kv.format()));
        }
    }
    Ok(())
}

fn package_table(pkg: &Pkg) -> Result<Table, String> {
    let mut table = Table::new();
    add_sections(&mut table, &pkg.sections)?;
    Ok(table)
}

/// Formats the lockfile the way uv writes it. Every table and value is new,
/// so toml_edit writes them in its default style, which is the one uv uses,
/// and in the order they are added.
pub fn format_lockfile(lock: &Lockfile) -> Result<String, String> {
    let mut doc = DocumentMut::new();
    add_sections(doc.as_table_mut(), &lock.tables)?;
    if !lock.packages.is_empty() {
        if doc.contains_key("package") {
            return Err("package is both a table and the [[package]] blocks".to_owned());
        }
        let mut packages = ArrayOfTables::new();
        for pkg in &lock.packages {
            packages.push(package_table(pkg)?);
        }
        doc.insert("package", Item::ArrayOfTables(packages));
    }
    Ok(doc.to_string())
}

impl Pkg {
    pub fn new(sections: Vec<Section>) -> Self {
        let mut pkg = Pkg {
            sections,
            text: String::new(),
        };
        // A package that does not format, e.g. with a key that is both a
        // value and a table, is reported by format_lockfile.
        let mut packages = ArrayOfTables::new();
        packages.push(package_table(&pkg).unwrap_or_default());
        let mut doc = DocumentMut::new();
        doc.insert("package", Item::ArrayOfTables(packages));
        pkg.text = doc.to_string();
        pkg
    }

    /// Returns a value of the [[package]] table that is not an array of
    /// items, e.g. `"3.10"` for version.
    pub fn field(&self, key: &str) -> Option<&Value> {
        self.sections[0]
            .value(key)
            .filter(|kv| !kv.is_array)
            .map(|kv| &kv.value)
    }

    pub fn field_text(&self, key: &str) -> Option<String> {
        self.field(key).map(value_text)
    }

    pub fn name(&self) -> &str {
        self.field("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn version(&self) -> String {
        self.field("version")
            .map(string_or_text)
            .unwrap_or_default()
    }

    /// Reports whether the package is built from a directory of the repo,
    /// e.g. a workspace member, whose entries come from its pyproject.toml
    /// rather than from an index.
    pub fn is_local(&self) -> bool {
        let Some(source) = self.field("source").and_then(Value::as_inline_table) else {
            return false;
        };
        ["directory", "editable", "virtual"]
            .iter()
            .any(|kind| source.contains_key(kind))
    }

    /// Returns the dependencies of the package on other packages of the
    /// lockfile: regular, optional and dev dependencies. The requirements in
    /// [package.metadata] are specifiers, not references.
    pub fn refs(&self) -> Vec<Ref> {
        let mut arrays: Vec<&KeyValue> =
            self.sections[0].value("dependencies").into_iter().collect();
        for section in &self.sections[1..] {
            if section.header == "[package.optional-dependencies]"
                || section.header == "[package.dev-dependencies]"
            {
                arrays.extend(&section.values);
            }
        }
        let mut refs = Vec::new();
        for kv in arrays {
            for item in &kv.items {
                let Some(fields) = item.value.as_inline_table() else {
                    continue;
                };
                refs.push(Ref {
                    name: fields
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    version: fields.get("version").map(value_text),
                    source: fields.get("source").map(value_text),
                    text: item.text.clone(),
                });
            }
        }
        refs
    }
}
