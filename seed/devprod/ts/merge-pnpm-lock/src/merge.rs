//! The merge of a conflicted pnpm-lock.yaml, see README.md.

use ::node_semver::Version;
use ::std::cmp::Ordering;
use ::std::collections::BTreeSet;
use ::std::collections::HashSet;

use crate::lockfile::Document;
use crate::lockfile::Entry;
use crate::lockfile::describe;
use crate::lockfile::format_document;
use crate::lockfile::parse_document;
use crate::lockfile::path_key;
use crate::lockfile::same;
use crate::lockfile::split_documents;

/// The newest lockfile version this driver is tested with.
const TESTED_LOCKFILE_VERSION: &str = "9.0";

/// Sections merged as the union of onto and patch instead of applying the
/// changes of patch, see merge_union.
fn is_union_section(section: &str) -> bool {
    matches!(section, "packages" | "snapshots")
}

/// Keeps the order of a, inserting the keys only in b right after the key they
/// follow in b.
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

/// Applies the change of patch from patch_base onto onto. A change is the
/// removal of the patch-base value and the addition of the patch value. The
/// removal only drops the exact value, so a value that onto changed is kept
/// next to the patch value. The changes from merge-base to patch-base belong
/// to earlier commits, which onto already carries, so they are never applied.
fn merge_rebase<'a>(
    onto: Option<&'a Entry>,
    patch_base: Option<&'a Entry>,
    patch: Option<&'a Entry>,
) -> Vec<&'a Entry> {
    let mut values: Vec<&Entry> = onto.into_iter().collect();
    if same(patch, patch_base) {
        return values;
    }
    if patch_base.is_some() {
        values.retain(|v| !same(Some(v), patch_base));
    }
    if let Some(patch) = patch
        && !values.iter().any(|v| same(Some(v), Some(patch)))
    {
        values.push(patch);
    }
    values
}

/// Merges packages and snapshots as the union of onto and patch.
///
/// Applying the changes of patch would risk missing entries. The lockfile must
/// hold the package and snapshot of everything the importers resolve to, but
/// the diff of a patch only shows the entries it changed, not the ones it
/// relies on that already existed in patch-base. If onto dropped such an entry
/// while patch starts to depend on it, e.g. by adding a direct dependency on a
/// package that was only a transitive dependency, the patch has nothing to add
/// and the merged lockfile misses it. An extra entry is harmless and gets
/// pruned by the next `pnpm install`, while a missing one breaks the install.
///
/// An entry that both sides have with different values takes the side that
/// changed it from patch-base. If both did, it is a conflict.
fn merge_union<'a>(
    onto: Option<&'a Entry>,
    patch_base: Option<&'a Entry>,
    patch: Option<&'a Entry>,
) -> Vec<&'a Entry> {
    match (onto, patch) {
        (None, None) => vec![],
        (None, Some(patch)) => vec![patch],
        (Some(onto), None) => vec![onto],
        (Some(o), Some(p)) if same(Some(o), Some(p)) || same(Some(p), patch_base) => vec![o],
        (Some(o), Some(p)) if same(Some(o), patch_base) => vec![p],
        (Some(o), Some(p)) => vec![o, p],
    }
}

/// Compares the versions of resolved dependencies the way pnpm's
/// `mergeVersions` does: with node-semver, without the peer suffix pnpm
/// appends, e.g. `17.0.2(react@17.0.2)`. It returns None if either is not a
/// semver version, e.g. `link:../lib`.
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let parse = |version: &str| {
        let version = version.split('(').next().unwrap_or(version);
        version.parse::<Version>().ok()
    };
    Some(parse(a)?.cmp(&parse(b)?))
}

/// Returns the version of a dependency entry, unquoted.
fn version_of(e: &Entry) -> Option<&str> {
    e.lines[1..].iter().find_map(|line| {
        let value = line.trim_start().strip_prefix("version: ")?;
        let value = value.strip_prefix('\'').unwrap_or(value);
        Some(value.strip_suffix('\'').unwrap_or(value))
    })
}

/// Picks the value with the highest version. It returns None unless every
/// value has a semver version.
fn pick_highest_version<'a>(values: &[&'a Entry]) -> Option<&'a Entry> {
    let mut picked = values[0];
    for &value in &values[1..] {
        let order = compare_versions(version_of(picked)?, version_of(value)?)?;
        if order.is_lt() {
            picked = value;
        }
    }
    Some(picked)
}

/// Strips the ` {}` or ` []` of an empty mapping written in flow style, e.g.
/// `seed/app: {}`.
fn strip_empty_mapping(line: &str) -> Option<&str> {
    line.strip_suffix(" {}")
        .or_else(|| line.strip_suffix(" []"))
}

fn merge_document(
    onto: &Document,
    patch_base: &Document,
    patch: &Document,
    warnings: &mut Vec<String>,
    conflicts: &mut Vec<String>,
) -> Document {
    let mut merged = Document::default();
    for doc in [patch_base, patch, onto] {
        for (key, header) in &doc.headers {
            merged.headers.insert(key.clone(), header.clone());
        }
        merged.spaced.extend(doc.spaced.iter().cloned());
    }
    merged.sections = merge_order(&onto.sections, &patch.sections);
    for key in onto.orders.keys().chain(patch.orders.keys()) {
        let order_of = |doc: &Document| doc.orders.get(key).cloned().unwrap_or_default();
        merged
            .orders
            .insert(key.clone(), merge_order(&order_of(onto), &order_of(patch)));
    }

    let keys: BTreeSet<&String> = [onto, patch_base, patch]
        .iter()
        .flat_map(|doc| doc.entries.keys())
        .collect();
    for key in keys {
        let (o, b, p) = (
            onto.entries.get(key),
            patch_base.entries.get(key),
            patch.entries.get(key),
        );
        let path = &o.or(b).or(p).expect("a key of one of the documents").path;
        let union = is_union_section(&path[0]);
        let values = if union {
            merge_union(o, b, p)
        } else {
            merge_rebase(o, b, p)
        };
        match values[..] {
            [] => continue,
            [value] => {
                merged.entries.insert(key.clone(), value.clone());
                continue;
            }
            _ => {}
        }
        // Several values are only left when patch cannot be applied cleanly,
        // e.g. patch changed v1 to v3 while onto has v2.
        let unclear = format!(
            "{}: patch changed {} to {}, but onto has {}",
            path.join(" > "),
            describe(b),
            describe(p),
            describe(o),
        );
        if !union && let Some(picked) = pick_highest_version(&values) {
            warnings.push(format!("{unclear}; picked {picked}"));
            merged.entries.insert(key.clone(), picked.clone());
            continue;
        }
        conflicts.push(format!("conflicting {unclear}"));
    }

    // An empty mapping written as `{}`, e.g. an importer without
    // dependencies, gives way to the entries that one side added below it.
    let parents: HashSet<String> = merged
        .entries
        .values()
        .flat_map(|e| (1..e.path.len()).map(|i| path_key(&e.path[..i])))
        .collect();
    let mut covered: Vec<String> = merged
        .entries
        .keys()
        .filter(|key| parents.contains(*key))
        .cloned()
        .collect();
    covered.sort();
    for key in covered {
        let e = &merged.entries[&key];
        match &e.lines[..] {
            [line] if strip_empty_mapping(line).is_some() => {
                let header = strip_empty_mapping(line).unwrap_or(line).to_string();
                merged.headers.insert(key.clone(), header);
                merged.entries.remove(&key);
            }
            _ => conflicts.push(format!(
                "conflicting {}: {e} and entries below it",
                e.path.join(" > ")
            )),
        }
    }
    merged
}

/// Fails if the documents have different lockfile versions. Each lockfile
/// version has its own layout, so their entries cannot be compared, let alone
/// merged.
///
/// It returns the lockfile version they agree on, unquoted. It also fails if
/// none of them has one: every document pnpm writes in block-style YAML
/// carries lockfileVersion, so the text is in a layout this driver cannot read,
/// e.g. JSON.
fn check_lockfile_versions(
    onto: &Document,
    patch_base: &Document,
    patch: &Document,
) -> Result<String, String> {
    let key = path_key(&["lockfileVersion"]);
    let versions = [onto, patch_base, patch].map(|doc| doc.entries.get(&key));
    let value_of = |e: Option<&Entry>| match e {
        None => "(none)".to_string(),
        Some(e) => e.lines[0]
            .split_once(": ")
            .map_or("", |(_, value)| value)
            .to_string(),
    };
    let distinct: BTreeSet<String> = versions.iter().flatten().map(|e| e.text()).collect();
    match distinct.len() {
        0 => Err(
            "no lockfileVersion found, this driver only reads the block-style YAML \
             lockfile of pnpm, run `pnpm install` to regenerate pnpm-lock.yaml instead"
                .to_string(),
        ),
        1 => {
            let value = value_of(versions.into_iter().flatten().next());
            Ok(value.trim_matches(['\'', '"']).to_string())
        }
        _ => {
            let [o, b, p] = versions.map(value_of);
            Err(format!(
                "lockfileVersion differs (onto: {o}, patch-base: {b}, patch: {p}), \
                 run `pnpm install` to regenerate pnpm-lock.yaml instead"
            ))
        }
    }
}

fn parse_lockfile_version(version: &str) -> Option<(u64, u64)> {
    let (major, minor) = version.split_once('.').unwrap_or((version, "0"));
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Reports whether version, e.g. "9.0", is not newer than
/// TESTED_LOCKFILE_VERSION. A version it cannot parse counts as untested.
pub fn is_tested_lockfile_version(version: &str) -> bool {
    let tested = parse_lockfile_version(TESTED_LOCKFILE_VERSION);
    parse_lockfile_version(version).is_some_and(|version| Some(version) <= tested)
}

/// Fails for any lockfile version newer than the tested one.
fn check_tested_lockfile_version(version: &str) -> Result<(), String> {
    if !is_tested_lockfile_version(version) {
        return Err(format!(
            "lockfileVersion {version} is not tested, this driver is tested with lockfileVersion \
             {TESTED_LOCKFILE_VERSION} and older, run `pnpm install` to regenerate \
             pnpm-lock.yaml instead"
        ));
    }
    Ok(())
}

/// Merges a conflicted pnpm-lock.yaml (see README.md). patch_base is empty if
/// patch added the file. The error lists every conflict.
pub fn merge_pnpm_lock(
    onto: &str,
    patch_base: &str,
    patch: &str,
) -> Result<(String, Vec<String>), String> {
    let (onto_marked, onto_docs) = split_documents(onto);
    let (_, patch_base_docs) = split_documents(patch_base);
    let (patch_marked, patch_docs) = split_documents(patch);

    // The workspace document always comes last, so align the documents from
    // the end, e.g. when only one side has the env document of pnpm itself.
    let count = onto_docs
        .len()
        .max(patch_base_docs.len())
        .max(patch_docs.len());
    let doc_at = |docs: &[Vec<&str>], i: usize| match (i + docs.len()).checked_sub(count) {
        Some(j) => parse_document(&docs[j]),
        None => Document::default(),
    };

    let mut warnings = Vec::new();
    let mut conflicts = Vec::new();
    let mut texts = Vec::new();
    for i in 0..count {
        let onto_doc = doc_at(&onto_docs, i);
        let patch_base_doc = doc_at(&patch_base_docs, i);
        let patch_doc = doc_at(&patch_docs, i);
        let version = check_lockfile_versions(&onto_doc, &patch_base_doc, &patch_doc)?;
        check_tested_lockfile_version(&version)?;
        let doc = merge_document(
            &onto_doc,
            &patch_base_doc,
            &patch_doc,
            &mut warnings,
            &mut conflicts,
        );
        if doc.entries.is_empty() {
            continue;
        }
        let text = format_document(&doc)?;
        // Make sure the formatted text says exactly what was merged.
        let reparsed = parse_document(&text.split('\n').collect::<Vec<_>>());
        if reparsed.entries != doc.entries {
            return Err("merged lockfile does not match the expected result".to_string());
        }
        texts.push(text);
    }
    if !conflicts.is_empty() {
        return Err(conflicts.join("\n"));
    }
    let merged = if onto_marked || patch_marked {
        texts
            .iter()
            .map(|text| format!("---\n{text}"))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        texts.join("\n---\n")
    };
    Ok((merged, warnings))
}
