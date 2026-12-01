use ::std::cmp::Ordering;

use crate::lockfile::parse_key;
use crate::merge::compare_versions;
use crate::merge::is_tested_lockfile_version;
use crate::merge::merge_pnpm_lock;

const ENV_DOC: &str = r#"---
lockfileVersion: '9.0'

importers:

  .:
    configDependencies: {}
    packageManagerDependencies:
      pnpm:
        specifier: 12.20.0
        version: 12.20.0

packages:

  pnpm@12.20.0:
    resolution: {integrity: sha512-pnpm}
    hasBin: true

snapshots:

  pnpm@12.20.0: {}
"#;

const WORKSPACE_DOC: &str = r#"
---
lockfileVersion: '9.0'

settings:
  autoInstallPeers: true
  excludeLinksFromLockfile: false

importers:

  .:
    devDependencies:
      prettier:
        specifier: 3.8.0
        version: 3.8.0
      typescript:
        specifier: 7.0.0
        version: 7.0.0

  seed/app:
    dependencies:
      debug:
        specifier: ^4.4.0
        version: 4.4.0

packages:

  debug@4.4.0:
    resolution: {integrity: sha512-debug440}

  prettier@3.8.0:
    resolution: {integrity: sha512-prettier380}
    hasBin: true

  typescript@7.0.0:
    resolution: {integrity: sha512-typescript700}
    hasBin: true

snapshots:

  debug@4.4.0: {}

  prettier@3.8.0: {}

  typescript@7.0.0: {}
"#;

fn patch_base_lock() -> String {
    format!("{ENV_DOC}{WORKSPACE_DOC}")
}

/// Replaces the first occurrence of each pair, failing if one is missing.
#[track_caller]
fn replace(text: &str, pairs: &[(&str, &str)]) -> String {
    let mut text = text.to_string();
    for (from, to) in pairs {
        assert!(text.contains(from), "missing {from:?}");
        text = text.replacen(from, to, 1);
    }
    text
}

#[track_caller]
fn merge(onto: &str, patch_base: &str, patch: &str) -> (String, Vec<String>) {
    merge_pnpm_lock(onto, patch_base, patch).unwrap_or_else(|err| panic!("{err}"))
}

#[track_caller]
fn merge_error(onto: &str, patch_base: &str, patch: &str) -> String {
    match merge_pnpm_lock(onto, patch_base, patch) {
        Ok(_) => panic!("got no error"),
        Err(err) => err,
    }
}

#[track_caller]
fn assert_text(got: &str, want: &str) {
    assert!(got == want, "got:\n{got}\nwant:\n{want}");
}

#[track_caller]
fn assert_contains(got: &str, want: &str) {
    assert!(got.contains(want), "missing {want:?} in:\n{got}");
}

#[test]
fn round_trip_repo_lockfile() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../pnpm-lock.yaml");
    let lock = match std::fs::read_to_string(path) {
        Ok(lock) => lock,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipped: the repo lockfile is not available");
            return;
        }
        Err(err) => panic!("{err}"),
    };
    let (got, warnings) = merge(&lock, &lock, &lock);
    assert!(
        got == lock,
        "merging the repo lockfile with itself changed it"
    );
    assert!(warnings.is_empty(), "got warnings {warnings:?}");
}

#[test]
fn apply_patch_onto_onto() {
    let base = patch_base_lock();
    // onto bumps typescript.
    let onto = replace(
        &base,
        &[
            (
                "specifier: 7.0.0\n        version: 7.0.0",
                "specifier: 7.0.2\n        version: 7.0.2",
            ),
            (
                "  typescript@7.0.0:\n    resolution: {integrity: sha512-typescript700}",
                "  typescript@7.0.2:\n    resolution: {integrity: sha512-typescript702}",
            ),
            ("  typescript@7.0.0: {}", "  typescript@7.0.2: {}"),
        ],
    );
    // patch bumps prettier and adds ms to seed/app.
    let patch = replace(
        &base,
        &[
            (
                "specifier: 3.8.0\n        version: 3.8.0",
                "specifier: 3.8.3\n        version: 3.8.3",
            ),
            (
                "        version: 4.4.0\n",
                "        version: 4.4.0\n      ms:\n        specifier: ^2.1.3\n        version: 2.1.3\n",
            ),
            (
                "  prettier@3.8.0:\n    resolution: {integrity: sha512-prettier380}",
                "  ms@2.1.3:\n    resolution: {integrity: sha512-ms213}\n\n  prettier@3.8.3:\n    resolution: {integrity: sha512-prettier383}",
            ),
            (
                "  prettier@3.8.0: {}",
                "  ms@2.1.3: {}\n\n  prettier@3.8.3: {}",
            ),
        ],
    );
    let (got, warnings) = merge(&onto, &base, &patch);
    assert!(warnings.is_empty(), "got warnings {warnings:?}");
    // Both bumps and the new dependency land in importers. packages and
    // snapshots are the union of onto and patch, so the replaced versions are
    // kept: onto still has prettier@3.8.0, and patch still has typescript@7.0.0.
    let want = format!(
        "{ENV_DOC}{}",
        r#"
---
lockfileVersion: '9.0'

settings:
  autoInstallPeers: true
  excludeLinksFromLockfile: false

importers:

  .:
    devDependencies:
      prettier:
        specifier: 3.8.3
        version: 3.8.3
      typescript:
        specifier: 7.0.2
        version: 7.0.2

  seed/app:
    dependencies:
      debug:
        specifier: ^4.4.0
        version: 4.4.0
      ms:
        specifier: ^2.1.3
        version: 2.1.3

packages:

  debug@4.4.0:
    resolution: {integrity: sha512-debug440}

  ms@2.1.3:
    resolution: {integrity: sha512-ms213}

  prettier@3.8.0:
    resolution: {integrity: sha512-prettier380}
    hasBin: true

  prettier@3.8.3:
    resolution: {integrity: sha512-prettier383}
    hasBin: true

  typescript@7.0.0:
    resolution: {integrity: sha512-typescript700}
    hasBin: true

  typescript@7.0.2:
    resolution: {integrity: sha512-typescript702}
    hasBin: true

snapshots:

  debug@4.4.0: {}

  ms@2.1.3: {}

  prettier@3.8.0: {}

  prettier@3.8.3: {}

  typescript@7.0.0: {}

  typescript@7.0.2: {}
"#
    );
    assert_text(&got, &want);
}

#[test]
fn patch_removal() {
    let base = patch_base_lock();
    let patch = replace(
        &base,
        &[(
            "      prettier:\n        specifier: 3.8.0\n        version: 3.8.0\n",
            "",
        )],
    );
    // onto has the same value as patch-base, so the removal applies.
    let (got, _) = merge(&base, &base, &patch);
    assert!(
        !got.contains("      prettier:"),
        "removed dependency kept in:\n{got}"
    );
    // onto changed the value, so it is kept.
    let onto = replace(
        &base,
        &[(
            "specifier: 3.8.0\n        version: 3.8.0",
            "specifier: 3.8.3\n        version: 3.8.3",
        )],
    );
    let (got, _) = merge(&onto, &base, &patch);
    assert_contains(
        &got,
        "      prettier:\n        specifier: 3.8.3\n        version: 3.8.3\n",
    );
}

#[test]
fn unclear_version() {
    let base = patch_base_lock();
    let bump = |version: &str| {
        replace(
            &base,
            &[(
                "specifier: ^4.4.0\n        version: 4.4.0",
                &format!("specifier: ^{version}\n        version: {version}"),
            )],
        )
    };
    // patch changed debug from 4.4.0 to 4.4.3, but onto has 4.4.2.
    let (got, warnings) = merge(&bump("4.4.2"), &base, &bump("4.4.3"));
    assert_contains(&got, "specifier: ^4.4.3\n        version: 4.4.3");
    assert_eq!(
        warnings,
        [
            "importers > seed/app > dependencies > debug: patch changed specifier: ^4.4.0, version: 4.4.0 to specifier: ^4.4.3, version: 4.4.3, but onto has specifier: ^4.4.2, version: 4.4.2; picked specifier: ^4.4.3, version: 4.4.3"
        ]
    );
}

#[test]
fn unclear_non_semver_version() {
    let base = patch_base_lock();
    let link = |target: &str| {
        replace(
            &base,
            &[(
                "specifier: ^4.4.0\n        version: 4.4.0",
                &format!("specifier: {target}\n        version: {target}"),
            )],
        )
    };
    let err = merge_error(&link("link:../a"), &base, &link("link:../b"));
    assert_contains(
        &err,
        "conflicting importers > seed/app > dependencies > debug",
    );
}

#[test]
fn new_importer() {
    let base = patch_base_lock();
    let patch = replace(
        &base,
        &[(
            "\n\npackages:\n\n  debug",
            "\n\n  seed/lib: {}\n\npackages:\n\n  debug",
        )],
    );
    let onto = replace(
        &base,
        &[("\n  seed/app:", "\n  seed/aaa: {}\n\n  seed/app:")],
    );
    let (got, _) = merge(&onto, &base, &patch);
    assert_contains(&got, "\n  seed/aaa: {}\n\n  seed/app:\n");
    assert_contains(
        &got,
        "        version: 4.4.0\n\n  seed/lib: {}\n\npackages:\n\n  debug",
    );
}

#[test]
fn importer_named_like_root_key() {
    // pnpm sorts the importer IDs with a plain sort, so a project at
    // ./packages is not moved first like the packages key inside an importer.
    let base = patch_base_lock();
    let patch = replace(
        &base,
        &[("\n  seed/app:", "\n  packages: {}\n\n  seed/app:")],
    );
    let (got, _) = merge(&base, &base, &patch);
    assert_text(&got, &patch);
}

#[test]
fn fill_empty_importer() {
    let base = patch_base_lock();
    let empty = replace(
        &base,
        &[(
            "  seed/app:\n    dependencies:\n      debug:\n        specifier: ^4.4.0\n        version: 4.4.0\n",
            "  seed/app: {}\n",
        )],
    );
    let (got, _) = merge(&empty, &empty, &base);
    assert_text(&got, &base);
}

#[test]
fn package_conflict() {
    let base = patch_base_lock();
    let change = |integrity: &str| replace(&base, &[("sha512-debug440", integrity)]);
    let err = merge_error(&change("sha512-onto"), &base, &change("sha512-patch"));
    assert_contains(&err, "conflicting packages > debug@4.4.0");
    // Only one side changed it from patch-base, so that side wins.
    let (got, _) = merge(&base, &base, &change("sha512-patch"));
    assert_contains(&got, "sha512-patch");
}

#[test]
fn lockfile_version_differs() {
    let base = patch_base_lock();
    let version = |v: &str| {
        replace(
            &base,
            &[(
                "---\nlockfileVersion: '9.0'\n\nsettings",
                &format!("---\nlockfileVersion: '{v}'\n\nsettings"),
            )],
        )
    };
    for (onto, patch, want) in [
        // Both changed.
        (
            version("6.0"),
            version("5.4"),
            "(onto: '6.0', patch-base: '9.0', patch: '5.4')",
        ),
        // Only patch changed. A clean change of patch is not applied either,
        // since the entries of different lockfile versions cannot be merged.
        (
            base.clone(),
            version("6.0"),
            "(onto: '9.0', patch-base: '9.0', patch: '6.0')",
        ),
    ] {
        assert_eq!(
            merge_error(&onto, &base, &patch),
            format!(
                "lockfileVersion differs {want}, run `pnpm install` to regenerate pnpm-lock.yaml instead"
            )
        );
    }
}

#[test]
fn untested_lockfile_version() {
    let base = patch_base_lock();
    let lock = base.replace("lockfileVersion: '9.0'", "lockfileVersion: 'next'");
    assert_eq!(
        merge_error(&lock, &lock, &lock),
        "lockfileVersion next is not tested, this driver is tested with lockfileVersion 9.0 and older, run `pnpm install` to regenerate pnpm-lock.yaml instead"
    );
    let (_, warnings) = merge(&base, &base, &base);
    assert!(
        warnings.is_empty(),
        "got warnings {warnings:?} for a tested version"
    );
}

#[test]
fn json_lockfile() {
    // pnpm can write the lockfile as tab-indented JSON, which has no top-level
    // lockfileVersion line. Merging it as text would mix up the dependencies
    // of different importers, so the driver must fail instead.
    let lock = |app: &str, root: &str| {
        format!(
            "{{\n\t\"lockfileVersion\": \"9.0\",\n\t\"importers\": {{\n\t\t\".\": {{\n\t\t\t\"dependencies\": {{\n\t\t\t\t\"a\": {{\n\t\t\t\t\t\"specifier\": \"{root}\",\n\t\t\t\t\t\"version\": \"{root}\"\n\t\t\t\t}}\n\t\t\t}}\n\t\t}},\n\t\t\"app\": {{\n\t\t\t\"dependencies\": {{\n\t\t\t\t\"a\": {{\n\t\t\t\t\t\"specifier\": \"{app}\",\n\t\t\t\t\t\"version\": \"{app}\"\n\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n"
        )
    };
    assert_eq!(
        merge_error(
            &lock("1.0.0", "1.2.0"),
            &lock("1.0.0", "1.0.0"),
            &lock("1.5.0", "1.0.0"),
        ),
        "no lockfileVersion found, this driver only reads the block-style YAML lockfile of pnpm, run `pnpm install` to regenerate pnpm-lock.yaml instead"
    );
}

#[test]
fn tested_lockfile_version() {
    for (version, want) in [("6.0", true), ("9", true), ("9.0", true), ("next", false)] {
        assert_eq!(is_tested_lockfile_version(version), want, "{version}");
    }
}

#[test]
fn env_document_on_one_side() {
    // Only patch has the env document of pnpm itself.
    let base = patch_base_lock();
    let workspace = &WORKSPACE_DOC[1..];
    let (got, _) = merge(workspace, workspace, &base);
    assert_text(&got, &base);
}

#[test]
fn no_patch_base() {
    let base = patch_base_lock();
    let (got, _) = merge(&base, "", &base);
    assert_text(&got, &base);
}

#[test]
fn quoted_keys() {
    // pnpm quotes the keys that start with @, which the writer of pnpm
    // gets right for the entries that only patch has.
    let base = patch_base_lock();
    let patch = replace(
        &base,
        &[
            (
                "    dependencies:\n      debug:",
                "    dependencies:\n      '@scope/pkg':\n        specifier: 1.0.0\n        version: 1.0.0\n      debug:",
            ),
            (
                "packages:\n\n  debug@4.4.0:",
                "packages:\n\n  '@scope/pkg@1.0.0':\n    resolution: {integrity: sha512-scope}\n\n  debug@4.4.0:",
            ),
            (
                "snapshots:\n\n  debug@4.4.0: {}",
                "snapshots:\n\n  '@scope/pkg@1.0.0': {}\n\n  debug@4.4.0: {}",
            ),
        ],
    );
    let (got, _) = merge(&base, &base, &patch);
    assert_text(&got, &patch);
}

#[test]
fn unsorted_section_keeps_order() {
    // pnpm does not sort overrides, so the merge keeps the order of onto
    // and inserts the override of patch after the one it follows.
    let with_overrides = |overrides: &str| {
        replace(
            &patch_base_lock(),
            &[(
                "\nimporters:\n\n  .:\n    devDependencies:",
                &format!("\noverrides:\n{overrides}\nimporters:\n\n  .:\n    devDependencies:"),
            )],
        )
    };
    let base = with_overrides("  zlib: 1.0.0\n  acorn: 8.0.0\n");
    let onto = with_overrides("  zlib: 1.0.0\n  acorn: 8.0.0\n  bcrypt: 5.0.0\n");
    let patch = with_overrides("  zlib: 1.0.0\n  minimist: 1.2.8\n  acorn: 8.0.0\n");
    let (got, _) = merge(&onto, &base, &patch);
    assert_contains(
        &got,
        "overrides:\n  zlib: 1.0.0\n  minimist: 1.2.8\n  acorn: 8.0.0\n  bcrypt: 5.0.0\n",
    );
}

#[test]
fn keys() {
    for (line, want) in [
        ("  '@scope/pkg@1.0.0':", "@scope/pkg@1.0.0"),
        ("  'it''s': 1", "it's"),
        (r#"  "a\"b": 1"#, r#"a"b"#),
        ("  debug@4.4.0: {}", "debug@4.4.0"),
        ("  foo@https://x.test/a.tgz:", "foo@https://x.test/a.tgz"),
        ("lockfileVersion: '9.0'", "lockfileVersion"),
        ("    resolution: {integrity: x}", "resolution"),
    ] {
        assert_eq!(parse_key(line), want, "{line}");
    }
}

#[test]
fn versions() {
    for (a, b, want) in [
        ("1.2.3", "1.10.0", Some(Ordering::Less)),
        ("1.0.0-rc.1", "1.0.0", Some(Ordering::Less)),
        ("1.0.0-rc.2", "1.0.0-rc.10", Some(Ordering::Less)),
        ("1.0.0-alpha", "1.0.0-1", Some(Ordering::Greater)),
        (
            "2.3.0(@bufbuild/protobuf@2.17.0)",
            "2.3.0",
            Some(Ordering::Equal),
        ),
        ("1.0.0+build.1", "1.0.0", Some(Ordering::Equal)),
        ("link:../a", "1.0.0", None),
        ("1.0", "1.0.0", None),
    ] {
        assert_eq!(compare_versions(a, b), want, "{a} vs {b}");
    }
}
