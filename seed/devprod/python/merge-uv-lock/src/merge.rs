//! The merge of a conflicted uv.lock, see README.md.

use ::std::cmp::Ordering;
use ::std::collections::BTreeMap;
use ::std::collections::BTreeSet;
use ::std::collections::HashMap;
use ::std::collections::HashSet;
use ::toml_edit::Value;

use crate::lockfile::ArrayItem;
use crate::lockfile::KeyValue;
use crate::lockfile::Lockfile;
use crate::lockfile::Pkg;
use crate::lockfile::Ref;
use crate::lockfile::SORTED_KEY_TABLES;
use crate::lockfile::Section;
use crate::lockfile::format_lockfile;
use crate::lockfile::is_compact_array;
use crate::lockfile::key_repr;
use crate::lockfile::parse_lockfile;
use crate::lockfile::string_or_text;
use crate::lockfile::value_text;
use crate::pep440::compare_numbers;
use crate::pep440::compare_versions;
use crate::pep440::is_numeric;

/// The newest lockfile format this driver is tested with.
const TESTED_LOCK_VERSION: &str = "1";
const TESTED_LOCK_REVISION: &str = "5";

/// A value that is rebased on its own: the presence of a table, a scalar
/// value, or an item of an array.
#[derive(Clone, Debug)]
enum EntryValue {
    Table,
    Scalar(String, Value),
    Item(Value),
}

#[derive(Clone, Debug)]
struct Entry {
    /// The text of the entry, to compare entries and name them in messages.
    text: String,
    value: EntryValue,
}

/// Collects the warnings and conflicts of a merge.
#[derive(Default)]
struct Merger {
    warnings: Vec<String>,
    conflicts: Vec<String>,
}

/// Keeps the order of a, inserting the keys only in b right after the key
/// they follow in b.
fn merge_order(a: &[String], b: &[String]) -> Vec<String> {
    let mut order = a.to_vec();
    for (i, key) in b.iter().enumerate() {
        if order.contains(key) {
            continue;
        }
        let at = b[..i]
            .iter()
            .rev()
            .find_map(|prev| order.iter().position(|k| k == prev))
            .map_or(0, |k| k + 1);
        order.insert(at, key.clone());
    }
    order
}

/// Applies the change of patch from patch_base onto onto, where a missing
/// value is None. A change is the removal of the patch-base value and the
/// addition of the patch value. The removal only drops the exact value, so a
/// value that onto changed is kept next to the patch value. The changes from
/// merge-base to patch-base belong to earlier commits, which onto already
/// carries, so they are never applied.
fn rebase(onto: Option<&Entry>, patch_base: Option<&Entry>, patch: Option<&Entry>) -> Vec<Entry> {
    let text = |e: Option<&Entry>| e.map(|e| e.text.clone());
    let mut values: Vec<Entry> = onto.into_iter().cloned().collect();
    if text(patch) == text(patch_base) {
        return values;
    }
    if let Some(base) = patch_base {
        values.retain(|v| v.text != base.text);
    }
    if let Some(patch) = patch
        && !values.iter().any(|v| v.text == patch.text)
    {
        values.push(patch.clone());
    }
    values
}

fn describe(entry: Option<&Entry>) -> &str {
    entry.map_or("(none)", |e| &e.text)
}

/// Returns the version of a requirement pinned to a single version, e.g.
/// `==3.10`.
fn exact_specifier(specifier: &Value) -> Option<String> {
    let version = specifier.as_str()?.strip_prefix("==")?;
    let pinned = !version.is_empty() && !version.contains([',', '*', '<', '>', '=', '!', '~', ' ']);
    pinned.then(|| version.to_owned())
}

/// Returns the version of an array item, e.g. `{ name = "idna", specifier =
/// "==3.10" }`, and the item without it, to check that two items only differ
/// by their version.
fn item_version(entry: &Entry) -> Option<(String, String)> {
    let EntryValue::Item(Value::InlineTable(table)) = &entry.value else {
        return None;
    };
    let mut fields: BTreeMap<&str, String> =
        table.iter().map(|(k, v)| (k, value_text(v))).collect();
    let version = if let Some(version) = table.get("version") {
        fields.remove("version");
        string_or_text(version)
    } else {
        let version = table.get("specifier").and_then(exact_specifier)?;
        fields.remove("specifier");
        version
    };
    let rest: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={v}")).collect();
    Some((version, rest.join(",")))
}

/// Returns the version of a `version = "..."` value.
fn scalar_version(entry: &Entry) -> Option<(String, String)> {
    match &entry.value {
        EntryValue::Scalar(key, value) if key == "version" => {
            Some((string_or_text(value), key.clone()))
        }
        _ => None,
    }
}

/// Picks the value with the highest version. Returns None unless every value
/// has a version and they only differ by it.
fn pick_highest_version(
    values: &[Entry],
    version_of: fn(&Entry) -> Option<(String, String)>,
) -> Option<Entry> {
    let mut picked = &values[0];
    let (mut picked_version, picked_rest) = version_of(picked)?;
    for value in &values[1..] {
        let (version, rest) = version_of(value)?;
        if rest != picked_rest {
            return None;
        }
        match compare_versions(&picked_version, &version)? {
            Ordering::Equal => return None,
            Ordering::Less => (picked, picked_version) = (value, version),
            Ordering::Greater => {}
        }
    }
    Some(picked.clone())
}

/// Identifies an item of an array across the sides of a merge, e.g. `idna`
/// for `{ name = "idna", specifier = "==3.10" }`, so that a changed
/// requirement replaces the old one. Returns None for an item without a name,
/// which is identified by its whole text.
fn item_identity(item: &Value) -> Option<String> {
    let fields = item.as_inline_table()?;
    let mut identity = fields.get("name")?.as_str()?.to_owned();
    if let Some(marker) = fields.get("marker") {
        identity += &format!(" ({})", string_or_text(marker));
    }
    Some(identity)
}

fn value_key(header: &str, key: &str) -> String {
    format!("{header}\0{key}")
}

fn table_entry_key(header: &str) -> String {
    format!("table\0{header}")
}

fn scalar_entry_key(header: &str, key: &str) -> String {
    format!("scalar\0{}", value_key(header, key))
}

fn item_entry_key(header: &str, key: &str, identity: &str) -> String {
    format!("item\0{}\0{identity}", value_key(header, key))
}

/// One side of merge_tables.
#[derive(Default)]
struct Side<'a> {
    headers: Vec<String>,
    keys: HashMap<String, Vec<String>>,
    values: HashMap<String, &'a KeyValue>,

    /// The item identities of each array in order.
    identities: HashMap<String, Vec<String>>,

    /// Each entry: the presence of a table, a scalar value, or an item of an
    /// array.
    entries: HashMap<String, Entry>,
}

impl<'a> Side<'a> {
    fn new(tables: &'a [Section], by_text: &HashSet<String>) -> Self {
        let mut side = Side::default();
        for t in tables {
            side.headers.push(t.header.clone());
            side.entries.insert(
                table_entry_key(&t.header),
                Entry {
                    text: t.header.clone(),
                    value: EntryValue::Table,
                },
            );
            for kv in &t.values {
                let vk = value_key(&t.header, &kv.key);
                side.keys
                    .entry(t.header.clone())
                    .or_default()
                    .push(kv.key.clone());
                side.values.insert(vk.clone(), kv);
                if !kv.is_array {
                    side.entries.insert(
                        scalar_entry_key(&t.header, &kv.key),
                        Entry {
                            text: kv.text.clone(),
                            value: EntryValue::Scalar(kv.key.clone(), kv.value.clone()),
                        },
                    );
                    continue;
                }
                for item in &kv.items {
                    let identity = match item_identity(&item.value) {
                        Some(identity) if !by_text.contains(&vk) => identity,
                        _ => item.text.clone(),
                    };
                    side.identities
                        .entry(vk.clone())
                        .or_default()
                        .push(identity.clone());
                    side.entries.insert(
                        item_entry_key(&t.header, &kv.key, &identity),
                        Entry {
                            text: item.text.clone(),
                            value: EntryValue::Item(item.value.clone()),
                        },
                    );
                }
            }
        }
        side
    }

    fn keys(&self, header: &str) -> &[String] {
        self.keys.get(header).map_or(&[], Vec::as_slice)
    }

    fn identities(&self, vk: &str) -> &[String] {
        self.identities.get(vk).map_or(&[], Vec::as_slice)
    }

    /// Reports whether the items of the array at vk are sorted, which they
    /// are if there is no such array.
    fn is_sorted(&self, vk: &str) -> bool {
        self.values
            .get(vk)
            .is_none_or(|kv| kv.items.is_sorted_by(|a, b| a.text <= b.text))
    }
}

fn group_by_name(packages: &[Pkg]) -> BTreeMap<String, Vec<&Pkg>> {
    let mut groups: BTreeMap<String, Vec<&Pkg>> = BTreeMap::new();
    for p in packages {
        groups.entry(p.name().to_owned()).or_default().push(p);
    }
    groups
}

fn group<'a>(groups: &BTreeMap<String, Vec<&'a Pkg>>, name: &str) -> Vec<&'a Pkg> {
    groups.get(name).cloned().unwrap_or_default()
}

/// The text of the packages of the same name, to compare them.
fn group_text(group: &[&Pkg]) -> Option<String> {
    (!group.is_empty()).then(|| {
        group
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn group_versions(group: &[&Pkg]) -> String {
    if group.is_empty() {
        return "(none)".to_owned();
    }
    group
        .iter()
        .map(|p| p.version())
        .collect::<Vec<_>>()
        .join(", ")
}

fn is_local_group(group: &[&Pkg]) -> bool {
    group.is_empty() || (group.len() == 1 && group[0].is_local())
}

/// Returns the indices of the packages that r refers to.
fn resolve(packages: &[Pkg], by_name: &HashMap<&str, Vec<usize>>, r: &Ref) -> Vec<usize> {
    let Some(candidates) = by_name.get(r.name.as_str()) else {
        return Vec::new();
    };
    candidates
        .iter()
        .copied()
        .filter(|&i| {
            let p = &packages[i];
            (r.version.is_none() || p.field_text("version") == r.version)
                && (r.source.is_none() || p.field_text("source") == r.source)
        })
        .collect()
}

fn index_by_name(packages: &[Pkg]) -> HashMap<&str, Vec<usize>> {
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, p) in packages.iter().enumerate() {
        by_name.entry(p.name()).or_default().push(i);
    }
    by_name
}

impl Merger {
    fn warn(&mut self, message: String) {
        self.warnings.push(message);
    }

    fn conflict(&mut self, message: String) {
        self.conflicts.push(message);
    }

    /// Merges the tables of the top level, or of a local package, at a fine
    /// grain: each scalar value, and each item of an array, is rebased on its
    /// own, so that both sides can add dependencies to the same package.
    /// scope names the package in messages.
    fn merge_tables(
        &mut self,
        scope: &str,
        onto: &[Section],
        patch_base: &[Section],
        patch: &[Section],
    ) -> Vec<Section> {
        let sides = [onto, patch_base, patch];

        // Items are identified by their name and marker, unless that is not
        // unique on one side, in which case they are identified by their
        // text.
        let mut by_text = HashSet::new();
        let mut paths: HashMap<&str, &[String]> = HashMap::new();
        for tables in sides {
            for t in tables {
                paths.entry(&t.header).or_insert(&t.path);
                for kv in &t.values {
                    let mut seen = HashSet::new();
                    for item in &kv.items {
                        if !item_identity(&item.value).is_some_and(|id| seen.insert(id)) {
                            by_text.insert(value_key(&t.header, &kv.key));
                        }
                    }
                }
            }
        }

        let [o, b, p] = sides.map(|tables| Side::new(tables, &by_text));

        let mut merged: HashMap<String, Entry> = HashMap::new();
        let all_keys: BTreeSet<&String> =
            [&o, &b, &p].iter().flat_map(|s| s.entries.keys()).collect();
        for key in all_keys {
            let (ov, bv, pv) = (o.entries.get(key), b.entries.get(key), p.entries.get(key));
            let mut values = rebase(ov, bv, pv);
            if values.len() <= 1 {
                if let Some(value) = values.pop() {
                    merged.insert(key.clone(), value);
                }
                continue;
            }
            // Several values are only left when patch cannot be applied
            // cleanly, e.g. patch changed v1 to v3 while onto has v2.
            let parts: Vec<&str> = key.split('\0').collect();
            let path: Vec<&str> = parts[1..]
                .iter()
                .copied()
                .filter(|s| !s.is_empty())
                .collect();
            let unclear = format!(
                "{scope}{}: patch changed {} to {}, but onto has {}",
                path.join(" > "),
                describe(bv),
                describe(pv),
                describe(ov)
            );
            let version_of = if parts[0] == "item" {
                item_version
            } else {
                scalar_version
            };
            match pick_highest_version(&values, version_of) {
                Some(picked) => {
                    self.warn(format!("{unclear}; picked {}", picked.text));
                    merged.insert(key.clone(), picked);
                }
                None => self.conflict(format!("conflicting {unclear}")),
            }
        }

        let mut tables = Vec::new();
        for header in merge_order(&o.headers, &p.headers) {
            let mut keys = merge_order(o.keys(&header), p.keys(&header));
            if SORTED_KEY_TABLES.contains(&header.as_str()) {
                keys.sort();
            }
            let mut values = Vec::new();
            for key in keys {
                let vk = value_key(&header, &key);
                let mut items: Vec<ArrayItem> = Vec::new();
                for identity in merge_order(o.identities(&vk), p.identities(&vk)) {
                    if let Some(Entry {
                        text,
                        value: EntryValue::Item(value),
                    }) = merged.get(&item_entry_key(&header, &key, &identity))
                    {
                        items.push(ArrayItem {
                            value: value.clone(),
                            text: text.clone(),
                        });
                    }
                }
                // uv sorts most arrays. Keep them sorted if both sides are.
                if o.is_sorted(&vk) && p.is_sorted(&vk) {
                    items.sort_by(|a, b| a.text.cmp(&b.text));
                }
                let scalar = merged.get(&scalar_entry_key(&header, &key));
                if !items.is_empty() {
                    // An empty array, e.g. `dev = []`, gives way to the items
                    // that one side added to it.
                    if let Some(scalar) = scalar
                        && scalar.text != format!("{} = []", key_repr(&key))
                    {
                        let texts: Vec<&str> = items.iter().map(|i| i.text.as_str()).collect();
                        self.conflict(format!(
                            "conflicting {scope}{header} > {key}: {} and items {}",
                            scalar.text,
                            texts.join(", ")
                        ));
                        continue;
                    }
                    // Other arrays keep the style of onto, or of patch if it
                    // added the array.
                    let mut inline = [o.values.get(&vk), p.values.get(&vk)]
                        .into_iter()
                        .flatten()
                        .find(|kv| kv.is_array)
                        .is_some_and(|kv| kv.inline);
                    if is_compact_array(&header, &key) {
                        inline = items.len() <= 1;
                    }
                    values.push(KeyValue::array(&key, items, inline));
                } else if let Some(Entry {
                    value: EntryValue::Scalar(_, value),
                    ..
                }) = scalar
                {
                    values.push(KeyValue::scalar(&key, value));
                }
            }
            if merged.contains_key(&table_entry_key(&header)) || !values.is_empty() {
                tables.push(Section {
                    path: paths[header.as_str()].to_vec(),
                    header,
                    values,
                });
            }
        }
        tables
    }

    /// Merges the packages of the same name from an index, git or url, as
    /// the union of onto and patch, see README.md. A package that both sides
    /// have with different values takes the side that changed it from
    /// patch-base. If both did, the highest version wins.
    fn merge_group(
        &mut self,
        name: &str,
        onto: &[&Pkg],
        patch_base: &[&Pkg],
        patch: &[&Pkg],
    ) -> Vec<Pkg> {
        let owned = |group: &[&Pkg]| group.iter().map(|&p| p.clone()).collect::<Vec<_>>();
        let (o, b, p) = (group_text(onto), group_text(patch_base), group_text(patch));
        if o.is_none() {
            return owned(patch);
        }
        if p.is_none() || o == p || b.is_some() && p == b {
            return owned(onto);
        }
        if b.is_some() && o == b {
            return owned(patch);
        }
        let unclear = format!(
            "package {name}: patch changed {} to {}, but onto has {}",
            group_versions(patch_base),
            group_versions(patch),
            group_versions(onto)
        );
        if let ([onto_pkg], [patch_pkg]) = (onto, patch)
            && onto_pkg.field_text("source") == patch_pkg.field_text("source")
            && let Some(order) = compare_versions(&onto_pkg.version(), &patch_pkg.version())
            && order.is_ne()
        {
            let picked = if order.is_lt() { patch_pkg } else { onto_pkg };
            self.warn(format!("{unclear}; picked {}", picked.version()));
            return vec![(*picked).clone()];
        }
        self.conflict(format!("conflicting {unclear}"));
        owned(onto)
    }

    /// Merges a local package, e.g. a workspace member, whose entries come
    /// from its pyproject.toml, at a fine grain like the top-level tables.
    fn merge_local(
        &mut self,
        name: &str,
        onto: Option<&Pkg>,
        patch_base: Option<&Pkg>,
        patch: Option<&Pkg>,
    ) -> Option<Pkg> {
        match (onto, patch) {
            (None, None) => None,
            (None, Some(patch)) => match patch_base {
                None => Some(patch.clone()),
                Some(base) => {
                    if patch.text != base.text {
                        self.conflict(format!(
                            "conflicting package {name}: onto removed it, but patch changed it"
                        ));
                    }
                    None
                }
            },
            (Some(onto), None) => match patch_base {
                None => Some(onto.clone()),
                Some(base) => {
                    if onto.text != base.text {
                        self.conflict(format!(
                            "conflicting package {name}: patch removed it, but onto changed it"
                        ));
                    }
                    None
                }
            },
            (Some(onto), Some(patch)) => {
                let base = patch_base.map_or(&[][..], |b| &b.sections);
                let scope = format!("package {name} > ");
                let tables = self.merge_tables(&scope, &onto.sections, base, &patch.sections);
                if tables.first().is_none_or(|t| t.header != "[[package]]") {
                    self.conflict(format!(
                        "conflicting package {name}: missing [[package]] table"
                    ));
                    return None;
                }
                Some(Pkg::new(tables))
            }
        }
    }

    fn merge_packages(
        &mut self,
        onto: &Lockfile,
        patch_base: &Lockfile,
        patch: &Lockfile,
    ) -> Vec<Pkg> {
        let (o, b, p) = (
            group_by_name(&onto.packages),
            group_by_name(&patch_base.packages),
            group_by_name(&patch.packages),
        );
        let names: BTreeSet<&String> = o.keys().chain(b.keys()).chain(p.keys()).collect();
        let mut packages = Vec::new();
        // uv sorts the packages by name, then by version.
        for name in names {
            let (og, bg, pg) = (group(&o, name), group(&b, name), group(&p, name));
            if is_local_group(&og) && is_local_group(&bg) && is_local_group(&pg) {
                if let Some(merged) = self.merge_local(
                    name,
                    og.first().copied(),
                    bg.first().copied(),
                    pg.first().copied(),
                ) {
                    packages.push(merged);
                }
                continue;
            }
            packages.extend(self.merge_group(name, &og, &bg, &pg));
        }
        packages
    }

    /// Checks that every dependency refers to exactly one package, which uv
    /// requires to read the lockfile.
    fn validate(&mut self, lock: &Lockfile) {
        let by_name = index_by_name(&lock.packages);
        for p in &lock.packages {
            for r in p.refs() {
                match resolve(&lock.packages, &by_name, &r).len() {
                    0 => self.conflict(format!(
                        "package {} depends on {}, which is missing",
                        p.name(),
                        r.text
                    )),
                    1 => {}
                    n => self.conflict(format!(
                        "package {} depends on {}, which matches {n} packages",
                        p.name(),
                        r.text
                    )),
                }
            }
        }
    }
}

/// Drops the packages that the union of onto and patch kept although nothing
/// depends on them anymore, e.g. the old dependencies of a package that patch
/// upgraded. A package that onto and patch both have is always kept.
fn prune(lock: &mut Lockfile, onto: &Lockfile, patch: &Lockfile) {
    let by_name = index_by_name(&lock.packages);

    // The roots are the local packages and the requirements of the manifest,
    // e.g. the dependency groups of a workspace without a root project.
    let mut queue: Vec<usize> = (0..lock.packages.len())
        .filter(|&i| lock.packages[i].is_local())
        .collect();
    for t in &lock.tables {
        if !t.header.starts_with("[manifest") {
            continue;
        }
        for kv in &t.values {
            for item in &kv.items {
                let name = match item.value.as_inline_table() {
                    Some(fields) => fields.get("name").and_then(Value::as_str),
                    None => item.value.as_str(),
                };
                if let Some(indices) = name.and_then(|name| by_name.get(name)) {
                    queue.extend(indices);
                }
            }
        }
    }
    let mut reachable = vec![false; lock.packages.len()];
    while let Some(i) = queue.pop() {
        if std::mem::replace(&mut reachable[i], true) {
            continue;
        }
        for r in lock.packages[i].refs() {
            queue.extend(resolve(&lock.packages, &by_name, &r));
        }
    }

    let onto_texts: HashSet<&str> = onto.packages.iter().map(|p| p.text.as_str()).collect();
    let in_both: HashSet<&str> = patch
        .packages
        .iter()
        .map(|p| p.text.as_str())
        .filter(|text| onto_texts.contains(text))
        .collect();
    let mut i = 0;
    lock.packages.retain(|p| {
        let keep = reachable[i] || in_both.contains(p.text.as_str());
        i += 1;
        keep
    });
}

/// Returns the version and revision of the lockfile format, e.g. "1,
/// revision 5", or None if lock has no version.
fn lock_version(lock: &Lockfile) -> Option<String> {
    let root = lock.tables.first().filter(|t| t.header.is_empty())?;
    let get = |key: &str| {
        root.value(key)
            .filter(|kv| !kv.is_array)
            .map(|kv| value_text(&kv.value))
    };
    let version = get("version")?;
    let revision = get("revision").unwrap_or_else(|| "(none)".to_owned());
    Some(format!("{version}, revision {revision}"))
}

fn is_tested_lock_version(version: &str) -> bool {
    version.split_once(", revision ").is_some_and(|(v, rev)| {
        // A lockfile without a revision is from before revisions, i.e. 0.
        let rev = if rev == "(none)" { "0" } else { rev };
        v == TESTED_LOCK_VERSION
            && is_numeric(rev)
            && compare_numbers(rev, TESTED_LOCK_REVISION).is_le()
    })
}

/// Fails if the lockfiles have different format versions or revisions. Each
/// has its own layout, so their entries cannot be compared, let alone merged.
/// It also fails if none of them has a version: every uv.lock has one, so the
/// file is not something this driver understands. patch_base is None if patch
/// added the file. Returns the version they agree on.
fn check_lock_versions(
    onto: &Lockfile,
    patch_base: Option<&Lockfile>,
    patch: &Lockfile,
) -> Result<String, String> {
    let (o, b, p) = (
        lock_version(onto),
        patch_base.and_then(lock_version),
        lock_version(patch),
    );
    if o == p && (patch_base.is_none() || b == o) {
        return o.ok_or_else(|| {
            "no lockfile version found, run `uv lock` to regenerate uv.lock instead".to_owned()
        });
    }
    let none = |v: Option<String>| v.unwrap_or_else(|| "(none)".to_owned());
    Err(format!(
        "lockfile version differs (onto: {}, patch-base: {}, patch: {}), \
         run `uv lock` to regenerate uv.lock instead",
        none(o),
        none(b),
        none(p)
    ))
}

/// Merges a conflicted uv.lock (see README.md). patch_base is empty if patch
/// added the file. Returns the merged lockfile and the warnings, or an error
/// that lists every conflict.
pub fn merge_uv_lock(
    onto: &str,
    patch_base: &str,
    patch: &str,
) -> Result<(String, Vec<String>), String> {
    let parse = |role: &str, text: &str| {
        parse_lockfile(text).map_err(|err| format!("cannot parse {role}: {err}"))
    };
    let has_patch_base = !patch_base.is_empty();
    let onto = parse("onto", onto)?;
    let patch_base = parse("patch-base", patch_base)?;
    let patch = parse("patch", patch)?;

    let version = check_lock_versions(&onto, has_patch_base.then_some(&patch_base), &patch)?;
    // A newer format may refer to packages in ways that prune and validate do
    // not know, so it is not merged at all.
    if !is_tested_lock_version(&version) {
        return Err(format!(
            "lockfile version {version} is not tested, this driver is tested with version \
             {TESTED_LOCK_VERSION}, revision {TESTED_LOCK_REVISION} and older, \
             run `uv lock` to regenerate uv.lock instead"
        ));
    }
    let mut m = Merger::default();

    let mut result = Lockfile {
        tables: m.merge_tables("", &onto.tables, &patch_base.tables, &patch.tables),
        packages: m.merge_packages(&onto, &patch_base, &patch),
    };
    if m.conflicts.is_empty() {
        prune(&mut result, &onto, &patch);
        m.validate(&result);
    }
    if !m.conflicts.is_empty() {
        return Err(m.conflicts.join("\n"));
    }

    // Make sure the formatted text reads back as exactly what was merged.
    let text = format_lockfile(&result)?;
    let reparsed =
        parse_lockfile(&text).map_err(|err| format!("cannot parse the merged lockfile: {err}"))?;
    if format_lockfile(&reparsed)? != text || reparsed.packages.len() != result.packages.len() {
        return Err("merged lockfile does not match the expected result".to_owned());
    }
    Ok((text, m.warnings))
}
