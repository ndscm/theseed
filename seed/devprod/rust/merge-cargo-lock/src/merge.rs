//! The merge of a conflicted Cargo.lock, see README.md.

use ::semver::Version;
use ::std::cmp::Ordering;
use ::std::collections::BTreeMap;
use ::std::collections::BTreeSet;
use ::std::collections::HashMap;
use ::std::fmt;

use crate::lockfile::Lockfile;
use crate::lockfile::Package;
use crate::lockfile::format_lockfile;
use crate::lockfile::parse_lockfile;
use crate::lockfile::parse_ref;
use crate::lockfile::strip_precise;

/// The lockfile formats this driver is tested with. Cargo writes no version
/// before format 3, whose layout differs.
const TESTED_LOCK_VERSIONS: [i64; 2] = [3, 4];

/// What to do instead when the driver cannot merge the lockfile at all.
const INSTEAD: &str = "take the Cargo.lock of onto and run `cargo update --workspace` to update \
                       it instead";

/// Identifies a package across the sides of a merge, the way the resolver of
/// cargo activates packages: by name, source and semver-compatible version.
/// The resolver never activates two packages with the same key, so a
/// dependency on a key names a single package, and a version bump keeps the
/// key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Key {
    name: String,

    /// The source without its precise part, e.g. without the commit of a git
    /// source. None for a path package, e.g. of the workspace.
    source: Option<String>,

    /// The semver-compatible part of the version: the major version, or
    /// `0.<minor>`, or `0.0.<patch>`.
    compat: String,
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.name)
    }
}

/// What a package locks, apart from its dependencies.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Head {
    version: String,
    source: Option<String>,
    checksum: Option<String>,
}

impl Head {
    /// Describes the head for messages: its version, followed by its source
    /// and checksum if full.
    fn describe(&self, full: bool) -> String {
        if !full {
            return self.version.clone();
        }
        let mut details = Vec::new();
        details.extend(self.source.as_deref().map(|s| format!("source {s}")));
        details.extend(self.checksum.as_deref().map(|c| format!("checksum {c}")));
        if details.is_empty() {
            return self.version.clone();
        }
        format!("{} ({})", self.version, details.join(", "))
    }
}

/// A package of the dependency graph.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Node {
    head: Head,
    deps: BTreeSet<Key>,
}

/// The dependency graph of a lockfile.
#[derive(Default)]
struct Graph {
    nodes: BTreeMap<Key, Node>,

    /// The keys in the order of the lockfile.
    order: Vec<Key>,
}

fn compat(version: &str) -> Result<String, String> {
    let v = Version::parse(version).map_err(|err| format!("invalid version {version}: {err}"))?;
    Ok(if v.major > 0 {
        v.major.to_string()
    } else if v.minor > 0 {
        format!("0.{}", v.minor)
    } else {
        format!("0.0.{}", v.patch)
    })
}

fn key_of(package: &Package) -> Result<Key, String> {
    Ok(Key {
        name: package.name.clone(),
        source: package
            .source
            .as_deref()
            .map(|s| strip_precise(s).to_owned()),
        compat: compat(&package.version)?,
    })
}

/// Builds the dependency graph of lock, resolving each dependency reference
/// to the package it names.
fn graph_of(lock: &Lockfile) -> Result<Graph, String> {
    let mut graph = Graph::default();
    let mut by_name: HashMap<&str, Vec<(&Package, Key)>> = HashMap::new();
    for package in &lock.packages {
        let key = key_of(package)?;
        if let Some(node) = graph.nodes.get(&key) {
            return Err(format!(
                "package {key} {} and {} are semver compatible",
                node.head.version, package.version
            ));
        }
        graph.nodes.insert(
            key.clone(),
            Node {
                head: Head {
                    version: package.version.clone(),
                    source: package.source.clone(),
                    checksum: package.checksum.clone(),
                },
                deps: BTreeSet::new(),
            },
        );
        graph.order.push(key.clone());
        by_name
            .entry(&package.name)
            .or_default()
            .push((package, key));
    }
    for (package, key) in lock.packages.iter().zip(graph.order.clone()) {
        let mut deps = BTreeSet::new();
        for text in &package.dependencies {
            let r = parse_ref(text)?;
            let matches: Vec<&Key> = by_name
                .get(r.name)
                .into_iter()
                .flatten()
                .filter(|(p, _)| r.version.is_none_or(|v| v == p.version))
                .filter(|(p, _)| {
                    r.source
                        .is_none_or(|s| p.source.as_deref().map(strip_precise) == Some(s))
                })
                .map(|(_, key)| key)
                .collect();
            let [dep] = matches[..] else {
                return Err(format!(
                    "package {} {} depends on {text}, which matches {} packages",
                    package.name,
                    package.version,
                    matches.len()
                ));
            };
            deps.insert(dep.clone());
        }
        graph.nodes.get_mut(&key).expect("inserted above").deps = deps;
    }
    Ok(graph)
}

/// Applies the changes of patch from patch_base to the dependencies of onto:
/// removes the ones patch removed, and adds the ones patch added. The changes
/// from merge-base to patch-base belong to earlier commits, which onto already
/// carries, so they are never applied.
fn rebase_deps(onto: &Node, patch_base: Option<&Node>, patch: &Node) -> BTreeSet<Key> {
    let empty = BTreeSet::new();
    let base = patch_base.map_or(&empty, |b| &b.deps);
    let removed: BTreeSet<&Key> = base.difference(&patch.deps).collect();
    onto.deps
        .iter()
        .filter(|dep| !removed.contains(dep))
        .chain(patch.deps.difference(base))
        .cloned()
        .collect()
}

/// Collects the warnings and conflicts of a merge.
#[derive(Default)]
struct Merger {
    warnings: Vec<String>,
    conflicts: Vec<String>,
}

impl Merger {
    /// Merges what a package locks. If both sides changed it, the highest
    /// version wins.
    fn merge_head(
        &mut self,
        key: &Key,
        onto: &Head,
        patch_base: Option<&Head>,
        patch: &Head,
    ) -> Head {
        if onto == patch || patch_base == Some(patch) {
            return onto.clone();
        }
        if patch_base == Some(onto) {
            return patch.clone();
        }
        // Name the source and checksum when the versions do not tell the
        // heads apart, e.g. for two commits of a git source.
        let full = onto.version == patch.version
            || patch_base.is_some_and(|b| b.version == onto.version || b.version == patch.version);
        let describe =
            |head: Option<&Head>| head.map_or_else(|| "(none)".to_owned(), |h| h.describe(full));
        let unclear = format!(
            "package {key}: patch changed {} to {}, but onto has {}",
            describe(patch_base),
            describe(Some(patch)),
            describe(Some(onto))
        );
        let order = match (
            Version::parse(&onto.version),
            Version::parse(&patch.version),
        ) {
            (Ok(o), Ok(p)) => o.cmp(&p),
            _ => Ordering::Equal,
        };
        if order.is_eq() {
            self.conflicts.push(format!("conflicting {unclear}"));
            return onto.clone();
        }
        let picked = if order.is_lt() { patch } else { onto };
        self.warnings
            .push(format!("{unclear}; picked {}", picked.describe(full)));
        picked.clone()
    }

    /// Merges a package of the workspace, or any other path package, whose
    /// dependencies come from its Cargo.toml. Applies the changes of patch,
    /// including its removal.
    fn merge_path_package(
        &mut self,
        key: &Key,
        onto: Option<&Node>,
        patch_base: Option<&Node>,
        patch: Option<&Node>,
    ) -> Option<Node> {
        match (onto, patch) {
            (None, None) => None,
            (None, Some(patch)) => match patch_base {
                None => Some(patch.clone()),
                Some(base) => {
                    if patch != base {
                        self.conflicts.push(format!(
                            "conflicting package {key}: onto removed it, but patch changed it"
                        ));
                    }
                    None
                }
            },
            (Some(onto), None) => match patch_base {
                None => Some(onto.clone()),
                Some(base) => {
                    if onto != base {
                        self.conflicts.push(format!(
                            "conflicting package {key}: patch removed it, but onto changed it"
                        ));
                    }
                    None
                }
            },
            (Some(onto), Some(patch)) => Some(self.merge_node(key, onto, patch_base, patch)),
        }
    }

    /// Merges a package from a registry or git as the union of onto and
    /// patch. The packages that nothing depends on anymore are pruned
    /// afterwards.
    fn merge_remote_package(
        &mut self,
        key: &Key,
        onto: Option<&Node>,
        patch_base: Option<&Node>,
        patch: Option<&Node>,
    ) -> Option<Node> {
        match (onto, patch) {
            (None, None) => None,
            (None, Some(node)) | (Some(node), None) => Some(node.clone()),
            (Some(onto), Some(patch)) => Some(self.merge_node(key, onto, patch_base, patch)),
        }
    }

    fn merge_node(
        &mut self,
        key: &Key,
        onto: &Node,
        patch_base: Option<&Node>,
        patch: &Node,
    ) -> Node {
        if onto == patch || patch_base == Some(patch) {
            return onto.clone();
        }
        if patch_base == Some(onto) {
            return patch.clone();
        }
        Node {
            head: self.merge_head(key, &onto.head, patch_base.map(|b| &b.head), &patch.head),
            deps: rebase_deps(onto, patch_base, patch),
        }
    }

    fn merge_graphs(&mut self, onto: &Graph, patch_base: &Graph, patch: &Graph) -> Graph {
        let mut merged = Graph::default();
        // Keep the order of onto, then the packages that only patch has.
        let mut keys = onto.order.clone();
        keys.extend(
            patch
                .order
                .iter()
                .chain(&patch_base.order)
                .filter(|key| !onto.nodes.contains_key(*key))
                .cloned(),
        );
        let mut seen = BTreeSet::new();
        for key in keys {
            if !seen.insert(key.clone()) {
                continue;
            }
            let (o, b, p) = (
                onto.nodes.get(&key),
                patch_base.nodes.get(&key),
                patch.nodes.get(&key),
            );
            let node = if key.source.is_none() {
                self.merge_path_package(&key, o, b, p)
            } else {
                self.merge_remote_package(&key, o, b, p)
            };
            if let Some(node) = node {
                merged.nodes.insert(key.clone(), node);
                merged.order.push(key);
            }
        }
        merged
    }

    /// Checks that every dependency names a package of the lockfile.
    fn validate(&mut self, graph: &Graph) {
        for key in &graph.order {
            let node = &graph.nodes[key];
            for dep in &node.deps {
                if !graph.nodes.contains_key(dep) {
                    self.conflicts.push(format!(
                        "package {key} {} depends on {dep} ({}), which is missing",
                        node.head.version, dep.compat
                    ));
                }
            }
        }
    }
}

/// Drops the packages that the union of onto and patch kept although nothing
/// depends on them anymore, e.g. the old dependencies of a package that patch
/// upgraded. The path packages, e.g. of the workspace, are the roots.
fn prune(graph: &mut Graph) {
    let mut reachable = BTreeSet::new();
    let mut queue: Vec<&Key> = graph.order.iter().filter(|k| k.source.is_none()).collect();
    while let Some(key) = queue.pop() {
        if !reachable.insert(key.clone()) {
            continue;
        }
        if let Some(node) = graph.nodes.get(key) {
            queue.extend(&node.deps);
        }
    }
    graph.nodes.retain(|key, _| reachable.contains(key));
    graph.order.retain(|key| reachable.contains(key));
}

/// Writes the graph back as [[package]] blocks the way cargo does: sorted by
/// name, then version, each dependency named as briefly as possible.
fn encode(graph: &Graph) -> Vec<Package> {
    // The number of packages of each name and version.
    let mut counts: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
    for (key, node) in &graph.nodes {
        *counts
            .entry(&key.name)
            .or_default()
            .entry(&node.head.version)
            .or_default() += 1;
    }
    // See `encodable_package_id` in `cargo/src/cargo/core/resolver/encode.rs`.
    let reference = |key: &Key| {
        let version = &graph.nodes[key].head.version;
        let versions = &counts[key.name.as_str()];
        if versions[version.as_str()] > 1 {
            let source = key.source.as_deref().map(|s| format!(" ({s})"));
            (
                key.name.clone(),
                Some(version.clone()),
                source.unwrap_or_default(),
            )
        } else if versions.len() > 1 {
            (key.name.clone(), Some(version.clone()), String::new())
        } else {
            (key.name.clone(), None, String::new())
        }
    };
    let mut packages: Vec<Package> = graph
        .order
        .iter()
        .map(|key| {
            let node = &graph.nodes[key];
            let mut deps: Vec<_> = node.deps.iter().map(reference).collect();
            deps.sort();
            Package {
                name: key.name.clone(),
                version: node.head.version.clone(),
                source: node.head.source.clone(),
                checksum: node.head.checksum.clone(),
                dependencies: deps
                    .into_iter()
                    .map(|(name, version, source)| match version {
                        None => name,
                        Some(version) => format!("{name} {version}{source}"),
                    })
                    .collect(),
            }
        })
        .collect();
    // Stable, so packages of the same name and version keep their order.
    packages.sort_by(|a, b| {
        a.name.cmp(&b.name).then_with(|| {
            match (Version::parse(&a.version), Version::parse(&b.version)) {
                (Ok(a), Ok(b)) => a.cmp(&b),
                _ => Ordering::Equal,
            }
        })
    });
    packages
}

/// Merges the unused patches as a list: removes the ones patch removed, and
/// adds the ones patch added.
fn merge_unused_patches(
    onto: &[Package],
    patch_base: &[Package],
    patch: &[Package],
) -> Vec<Package> {
    let mut merged: Vec<Package> = onto
        .iter()
        .filter(|p| !patch_base.contains(p) || patch.contains(p))
        .cloned()
        .collect();
    for p in patch {
        if !patch_base.contains(p) && !merged.contains(p) {
            merged.push(p.clone());
        }
    }
    merged
}

/// Fails unless onto, patch-base and patch have the same lockfile format,
/// and that format is tested. Each format has its own layout, so their
/// entries cannot be compared, let alone merged. patch-base is None if patch
/// added the file.
fn check_lock_versions(
    onto: &Lockfile,
    patch_base: Option<&Lockfile>,
    patch: &Lockfile,
) -> Result<i64, String> {
    let show = |lock: Option<&Lockfile>| match lock {
        None => "(none)".to_owned(),
        Some(lock) => lock
            .version
            .map_or_else(|| "(none)".to_owned(), |v| v.to_string()),
    };
    if onto.version != patch.version || patch_base.is_some_and(|b| b.version != onto.version) {
        return Err(format!(
            "Cargo.lock version differs (onto: {}, patch-base: {}, patch: {}), {INSTEAD}",
            show(Some(onto)),
            show(patch_base),
            show(Some(patch))
        ));
    }
    let tested = TESTED_LOCK_VERSIONS.map(|v| v.to_string()).join(" and ");
    match onto.version {
        Some(version) if TESTED_LOCK_VERSIONS.contains(&version) => Ok(version),
        Some(version) => Err(format!(
            "Cargo.lock version {version} is not tested, this driver is tested with versions \
             {tested}, {INSTEAD}"
        )),
        None => Err(format!(
            "no Cargo.lock version found, this driver is tested with versions {tested}, \
             {INSTEAD}"
        )),
    }
}

/// Merges a conflicted Cargo.lock (see README.md). patch_base is empty if
/// patch added the file. Returns the merged lockfile and the warnings, or an
/// error that lists every conflict.
pub fn merge_cargo_lock(
    onto: &str,
    patch_base: &str,
    patch: &str,
) -> Result<(String, Vec<String>), String> {
    let parse = |role: &str, text: &str| {
        let lock = parse_lockfile(text).map_err(|err| format!("cannot parse {role}: {err}"))?;
        let graph = graph_of(&lock).map_err(|err| format!("cannot parse {role}: {err}"))?;
        Ok::<_, String>((lock, graph))
    };
    let (onto_lock, onto) = parse("onto", onto)?;
    let (patch_base_lock, patch_base_graph) = parse("patch-base", patch_base)?;
    let (patch_lock, patch) = parse("patch", patch)?;
    let version = check_lock_versions(
        &onto_lock,
        (!patch_base.is_empty()).then_some(&patch_base_lock),
        &patch_lock,
    )?;

    let mut m = Merger::default();
    let mut graph = m.merge_graphs(&onto, &patch_base_graph, &patch);
    if m.conflicts.is_empty() {
        prune(&mut graph);
        m.validate(&graph);
    }
    if !m.conflicts.is_empty() {
        return Err(m.conflicts.join("\n"));
    }

    let result = Lockfile {
        comments: onto_lock.comments.clone(),
        version: Some(version),
        packages: encode(&graph),
        unused_patches: merge_unused_patches(
            &onto_lock.unused_patches,
            &patch_base_lock.unused_patches,
            &patch_lock.unused_patches,
        ),
    };

    // Make sure the formatted text reads back as exactly what was merged.
    let text = format_lockfile(&result);
    let (reparsed, _) =
        parse("the merged lockfile", &text).map_err(|err| format!("cannot reparse: {err}"))?;
    if reparsed != result {
        return Err("merged lockfile does not match the expected result".to_owned());
    }
    Ok((text, m.warnings))
}
