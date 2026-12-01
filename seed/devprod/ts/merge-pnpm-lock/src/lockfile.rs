//! The text layout of pnpm-lock.yaml: its YAML documents, reduced to entries
//! kept as the exact lines pnpm wrote, see README.md.

use ::std::cmp::Ordering;
use ::std::collections::BTreeMap;
use ::std::collections::HashMap;
use ::std::collections::HashSet;
use ::std::fmt;

/// The path length of an entry in each section, e.g. an importers entry is
/// importers > importer > field > dependency. Deeper lines belong to the
/// entry. A shallower line without children, e.g. `publishDirectory: dist`, is
/// an entry on its own.
fn entry_depth(section: &str) -> usize {
    match section {
        "catalogs" => 3,
        "importers" => 4,
        _ => 2,
    }
}

/// The top-level keys pnpm sorts the keys inside each importer by before the
/// others, see `ROOT_KEYS` in `pnpm/crates/lockfile/src/yaml_emit.rs`.
const ROOT_KEYS: [&str; 11] = [
    "lockfileVersion",
    "settings",
    "catalogs",
    "overrides",
    "packageExtensionsChecksum",
    "pnpmfileChecksum",
    "untrackedPnpmfileReadPackageHook",
    "patchedDependencies",
    "importers",
    "projects",
    "packages",
];

/// Sorts keys with the keys of ROOT_KEYS first.
fn compare_importer_keys(a: &str, b: &str) -> Ordering {
    let rank = |key: &str| ROOT_KEYS.iter().position(|k| *k == key);
    match (rank(a), rank(b)) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.cmp(b),
    }
}

/// How pnpm sorts the keys of the mapping at path, below the top level of a
/// section, see `sort_lockfile_keys` in
/// `pnpm/crates/lockfile/src/yaml_emit.rs`. None for a section pnpm keeps in
/// its original order, e.g. `overrides`, which pnpm writes in the order of its
/// settings.
fn key_order(path: &[String]) -> Option<fn(&str, &str) -> Ordering> {
    match path[0].as_str() {
        // pnpm sorts the importer IDs themselves with a plain sort, and the
        // keys inside each importer with ROOT_KEYS first, see
        // `sort_entries_by_priority`.
        "importers" if path.len() == 1 => Some(str::cmp),
        "importers" => Some(compare_importer_keys),
        "catalogs" | "packages" | "patchedDependencies" | "settings" | "snapshots" | "time" => {
            Some(str::cmp)
        }
        _ => None,
    }
}

/// A leaf of the lockfile, kept as the exact lines pnpm wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: Vec<String>,
    pub lines: Vec<String>,
}

impl Entry {
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.lines.len() == 1 {
            return f.write_str(self.lines[0].trim());
        }
        let values: Vec<&str> = self.lines[1..].iter().map(|line| line.trim()).collect();
        f.write_str(&values.join(", "))
    }
}

/// Reports whether a and b are both missing or have the same text.
pub fn same(a: Option<&Entry>, b: Option<&Entry>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.lines == b.lines,
        _ => false,
    }
}

/// Formats an entry that may be missing, for messages.
pub fn describe(e: Option<&Entry>) -> String {
    e.map_or_else(|| "(none)".to_string(), Entry::to_string)
}

/// One YAML document of the lockfile, reduced to its entries.
#[derive(Debug, Default)]
pub struct Document {
    /// Entries by path_key of their path.
    pub entries: HashMap<String, Entry>,

    /// The line of each mapping above the entries, by path_key of its path.
    pub headers: HashMap<String, String>,

    /// The keys of each mapping below the top level in their original order,
    /// by path_key of its path, for the mappings pnpm does not sort.
    pub orders: HashMap<String, Vec<String>>,

    /// The top-level keys in their original order, which is not lexical.
    pub sections: Vec<String>,

    /// The top-level sections whose children are separated by blank lines.
    pub spaced: HashSet<String>,
}

pub fn path_key<S: AsRef<str>>(path: &[S]) -> String {
    path.iter()
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join("\0")
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// Unquotes a double-quoted YAML scalar, including its quotes. It returns
/// None for an escape it does not know.
fn unquote_double(quoted: &str) -> Option<String> {
    let inner = quoted.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '/' => out.push('/'),
            '0' => out.push('\0'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'u' => {
                let hex: String = chars.by_ref().take(4).collect();
                if hex.len() != 4 {
                    return None;
                }
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Returns the unquoted key of a `key: value` or `key:` line.
pub fn parse_key(line: &str) -> String {
    let text = line.trim_start_matches(' ');
    let bytes = text.as_bytes();
    if text.starts_with('\'') {
        let mut key = Vec::new();
        let mut i = 1;
        while i < bytes.len() {
            if bytes[i] == b'\'' {
                if i + 1 >= bytes.len() || bytes[i + 1] != b'\'' {
                    break;
                }
                i += 1;
            }
            key.push(bytes[i]);
            i += 1;
        }
        return String::from_utf8_lossy(&key).into_owned();
    }
    if text.starts_with('"') {
        let mut i = 1;
        while i < bytes.len() {
            if bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                if let Some(key) = unquote_double(&text[..=i]) {
                    return key;
                }
                break;
            }
            i += 1;
        }
    }
    for (i, &b) in bytes.iter().enumerate() {
        if b == b':' && (i + 1 == bytes.len() || bytes[i + 1] == b' ') {
            return text[..i].to_string();
        }
    }
    text.to_string()
}

pub fn parse_document<S: AsRef<str>>(lines: &[S]) -> Document {
    let lines: Vec<&str> = lines.iter().map(AsRef::as_ref).collect();
    let mut doc = Document::default();
    // The mappings parse_document is inside of while reading the lines below
    // their header: the indent of the header line and the path of the mapping.
    let mut stack: Vec<(usize, Vec<String>)> = Vec::new();
    // The entry being read, by path_key, and the indent of its first line.
    let mut current: Option<(String, usize)> = None;
    for (i, &line) in lines.iter().enumerate() {
        if is_blank(line) {
            continue;
        }
        let indent = indent_of(line);
        if let Some((key, current_indent)) = &current
            && indent > *current_indent
        {
            if let Some(e) = doc.entries.get_mut(key) {
                e.lines.push(line.to_string());
            }
            continue;
        }
        current = None;
        while stack.last().is_some_and(|(i, _)| *i >= indent) {
            stack.pop();
        }
        let mut path = stack
            .last()
            .map(|(_, path)| path.clone())
            .unwrap_or_default();
        path.push(parse_key(line));
        let section = path[0].clone();
        if path.len() == 1 {
            doc.sections.push(section.clone());
            if lines.get(i + 1) == Some(&"") {
                doc.spaced.insert(section.clone());
            }
        } else {
            let order = doc
                .orders
                .entry(path_key(&path[..path.len() - 1]))
                .or_default();
            if !order.contains(&path[path.len() - 1]) {
                order.push(path[path.len() - 1].clone());
            }
        }
        let next = lines[i + 1..].iter().find(|line| !is_blank(line));
        let has_children = next.is_some_and(|next| indent_of(next) > indent);
        let key = path_key(&path);
        if !has_children || path.len() >= entry_depth(&section) {
            current = Some((key.clone(), indent));
            doc.entries.insert(
                key,
                Entry {
                    path,
                    lines: vec![line.to_string()],
                },
            );
        } else {
            doc.headers.insert(key, line.to_string());
            stack.push((indent, path));
        }
    }
    doc
}

/// A point in the tree format_document builds from the entries of a document:
/// either an entry, or a mapping of the nodes below it.
#[derive(Default)]
struct Node<'a> {
    path: Vec<String>,
    entry: Option<&'a Entry>,
    children: BTreeMap<String, Node<'a>>,
}

/// The keys of the children of node, in the order pnpm writes them.
fn child_keys<'a>(doc: &Document, node: &'a Node) -> Vec<&'a String> {
    let mut keys: Vec<&String> = node.children.keys().collect();
    if let Some(compare) = key_order(&node.path) {
        keys.sort_by(|a, b| compare(a, b));
        return keys;
    }
    // Keep the original order, with any other key after it, in plain string
    // order.
    let order = doc.orders.get(&path_key(&node.path));
    let rank = |key: &str| order.and_then(|order| order.iter().position(|k| k == key));
    keys.sort_by_key(|key| (rank(key).unwrap_or(usize::MAX), *key));
    keys
}

/// Appends the lines of node to out: the lines of its entry, or the header of
/// its mapping followed by its children. spaced separates the children by
/// blank lines.
fn emit_node(
    out: &mut Vec<String>,
    doc: &Document,
    node: &Node,
    spaced: bool,
) -> Result<(), String> {
    if let Some(e) = node.entry {
        out.extend(e.lines.iter().cloned());
        return Ok(());
    }
    let header = doc
        .headers
        .get(&path_key(&node.path))
        .ok_or_else(|| format!("missing header for {}", node.path.join(" > ")))?;
    out.push(header.clone());
    for key in child_keys(doc, node) {
        if spaced {
            out.push(String::new());
        }
        emit_node(out, doc, &node.children[key], false)?;
    }
    Ok(())
}

pub fn format_document(doc: &Document) -> Result<String, String> {
    let mut root = Node::default();
    for e in doc.entries.values() {
        let mut node = &mut root;
        for key in &e.path {
            let path = node.path.iter().cloned().chain([key.clone()]).collect();
            node = node.children.entry(key.clone()).or_insert_with(|| Node {
                path,
                ..Node::default()
            });
        }
        node.entry = Some(e);
    }

    let mut out = Vec::new();
    for section in &doc.sections {
        let Some(node) = root.children.get(section) else {
            continue;
        };
        if !out.is_empty() {
            out.push(String::new());
        }
        emit_node(&mut out, doc, node, doc.spaced.contains(section))?;
    }
    Ok(out.join("\n") + "\n")
}

/// Splits a lockfile into its `---` separated YAML documents. marked reports
/// whether it has any `---` line.
pub fn split_documents(text: &str) -> (bool, Vec<Vec<&str>>) {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let mut marked = false;
    let mut docs: Vec<Vec<&str>> = Vec::new();
    for line in lines {
        if line == "---" {
            marked = true;
            docs.push(Vec::new());
            continue;
        }
        match docs.last_mut() {
            Some(doc) => doc.push(line),
            None => docs.push(vec![line]),
        }
    }
    (marked, docs)
}
