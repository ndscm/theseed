use crate::merge::merge_uv_lock;

/// A workspace of the virtual root project app and the editable member lib,
/// with numpy forked by python version.
const PATCH_BASE_LOCK: &str = r##"version = 1
revision = 5
requires-python = ">=3.11"
resolution-markers = [
    "python_full_version >= '3.12'",
    "python_full_version < '3.12'",
]

[manifest]
members = [
    "app",
    "lib",
]

[[package]]
name = "app"
version = "0.1.0"
source = { virtual = "." }
dependencies = [
    { name = "idna" },
    { name = "lib" },
    { name = "numpy", version = "1.26.4", source = { registry = "https://pypi.org/simple" }, marker = "python_full_version < '3.12'" },
    { name = "numpy", version = "2.5.5", source = { registry = "https://pypi.org/simple" }, marker = "python_full_version >= '3.12'" },
]

[package.dev-dependencies]
dev = [
    { name = "six" },
]

[package.metadata]
requires-dist = [
    { name = "idna", specifier = "==3.9" },
    { name = "lib", editable = "packages/lib" },
    { name = "numpy", marker = "python_full_version < '3.12'", specifier = "<2" },
    { name = "numpy", marker = "python_full_version >= '3.12'", specifier = ">=2" },
]

[package.metadata.requires-dev]
dev = [{ name = "six", specifier = "==1.17.0" }]

[[package]]
name = "idna"
version = "3.9"
source = { registry = "https://pypi.org/simple" }
sdist = { url = "https://example.test/idna-3.9.tar.gz", hash = "sha256:idna39", size = 1 }
wheels = [
    { url = "https://example.test/idna-3.9-py3-none-any.whl", hash = "sha256:idna39w", size = 1 },
]

[[package]]
name = "lib"
version = "0.2.0"
source = { editable = "packages/lib" }
dependencies = [
    { name = "sniffio" },
]

[package.metadata]
requires-dist = [{ name = "sniffio", specifier = "==1.3.1" }]

[[package]]
name = "numpy"
version = "1.26.4"
source = { registry = "https://pypi.org/simple" }
resolution-markers = [
    "python_full_version < '3.12'",
]
wheels = [
    { url = "https://example.test/numpy-1.26.4.whl", hash = "sha256:numpy1264", size = 1 },
]

[[package]]
name = "numpy"
version = "2.5.5"
source = { registry = "https://pypi.org/simple" }
resolution-markers = [
    "python_full_version >= '3.12'",
]
wheels = [
    { url = "https://example.test/numpy-2.5.5.whl", hash = "sha256:numpy255", size = 1 },
]

[[package]]
name = "six"
version = "1.17.0"
source = { registry = "https://pypi.org/simple" }
wheels = [
    { url = "https://example.test/six-1.17.0.whl", hash = "sha256:six1170", size = 1 },
]

[[package]]
name = "sniffio"
version = "1.3.1"
source = { registry = "https://pypi.org/simple" }
wheels = [
    { url = "https://example.test/sniffio-1.3.1.whl", hash = "sha256:sniffio131", size = 1 },
]
"##;

const IDNA_310: &str = r##"[[package]]
name = "idna"
version = "3.10"
source = { registry = "https://pypi.org/simple" }
sdist = { url = "https://example.test/idna-3.10.tar.gz", hash = "sha256:idna310", size = 1 }
wheels = [
    { url = "https://example.test/idna-3.10-py3-none-any.whl", hash = "sha256:idna310w", size = 1 },
]"##;

const IDNA_311: &str = r##"[[package]]
name = "idna"
version = "3.11"
source = { registry = "https://pypi.org/simple" }
wheels = [
    { url = "https://example.test/idna-3.11-py3-none-any.whl", hash = "sha256:idna311w", size = 1 },
]"##;

const CERTIFI: &str = r##"[[package]]
name = "certifi"
version = "2025.1.31"
source = { registry = "https://pypi.org/simple" }
wheels = [
    { url = "https://example.test/certifi-2025.1.31.whl", hash = "sha256:certifi", size = 1 },
]"##;

/// The dev group of app, and six which only it depends on.
const DEV_DEPENDENCIES: &str =
    "[package.dev-dependencies]\ndev = [\n    { name = \"six\" },\n]\n\n";
const REQUIRES_DEV: &str =
    "\n\n[package.metadata.requires-dev]\ndev = [{ name = \"six\", specifier = \"==1.17.0\" }]";

/// Replaces the first occurrence of each pair, failing if one is missing.
fn replace(text: &str, pairs: &[(&str, &str)]) -> String {
    let mut text = text.to_owned();
    for (from, to) in pairs {
        assert!(text.contains(from), "missing {from:?}");
        text = text.replacen(from, to, 1);
    }
    text
}

/// Returns the [[package]] block of name and version in lock.
fn package_block(lock: &str, name: &str, version: &str) -> String {
    let prefix = format!("[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n");
    lock.split("\n\n")
        .find(|block| block.starts_with(&prefix))
        .unwrap_or_else(|| panic!("missing package {name} {version}"))
        .trim_end_matches('\n')
        .to_owned()
}

/// Moves app from idna 3.9 to version, given as its package block.
fn bump_idna(lock: &str, version: &str, block: &str) -> String {
    replace(
        lock,
        &[
            (
                r#"{ name = "idna", specifier = "==3.9" }"#,
                &format!(r#"{{ name = "idna", specifier = "=={version}" }}"#),
            ),
            (&package_block(lock, "idna", "3.9"), block),
        ],
    )
}

/// Drops the dev group of app, and with it six.
fn drop_dev_group(lock: &str) -> String {
    replace(
        lock,
        &[
            (DEV_DEPENDENCIES, ""),
            (REQUIRES_DEV, ""),
            (&format!("\n\n{}", package_block(lock, "six", "1.17.0")), ""),
        ],
    )
}

fn merge(onto: &str, patch_base: &str, patch: &str) -> (String, Vec<String>) {
    merge_uv_lock(onto, patch_base, patch).unwrap_or_else(|err| panic!("{err}"))
}

fn merge_error(onto: &str, patch_base: &str, patch: &str) -> String {
    match merge_uv_lock(onto, patch_base, patch) {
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
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../uv.lock");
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
fn round_trip() {
    let options_and_conflicts = format!(
        r##"version = 1
revision = 5
requires-python = ">=3.11"
conflicts = [[
    {{ package = "solo", extra = "a" }},
    {{ package = "solo", extra = "b" }},
]]

[options]
resolution-mode = "lowest-direct"
prerelease-mode = "allow"

[manifest]
overrides = [{{ name = "six", specifier = "==1.17.0" }}]

[manifest.dependency-groups]
dev = [
    {{ name = "certifi", specifier = "==2025.1.31" }},
    {{ name = "six", specifier = "==1.17.0" }},
]
lint = [{{ name = "six", specifier = "==1.17.0" }}]

{CERTIFI}

[[package]]
name = "six"
version = "1.17.0"
source = {{ registry = "https://pypi.org/simple" }}
wheels = [
    {{ url = "https://example.test/six-1.17.0.whl", hash = "sha256:six1170", size = 1 }},
]

[[package]]
name = "solo"
version = "0.1.0"
source = {{ virtual = "." }}

[package.optional-dependencies]
a = [
    {{ name = "six" }},
]

[package.metadata]
requires-dist = [{{ name = "six", marker = "extra == 'a'", specifier = "==1.17.0" }}]
provides-extras = ["a", "b"]

[package.metadata.requires-dev]
empty = []
"##
    );
    let multi_line_string = "version = 1\nrevision = 5\nx = \"\"\"\na\n\"\"\"\n".to_owned();
    for lock in [
        PATCH_BASE_LOCK.to_owned(),
        options_and_conflicts,
        multi_line_string,
    ] {
        let (got, warnings) = merge(&lock, &lock, &lock);
        assert_text(&got, &lock);
        assert!(warnings.is_empty(), "got warnings {warnings:?}");
    }
}

#[test]
fn normalize_layout() {
    // Comments and spacing that uv does not write are dropped.
    let lock = "# comment\nversion   = 1 # comment\nrevision = 5\n\n\n[[package]]\nname = \"six\"\nversion = \"1.17.0\"\nsource = { registry = \"https://pypi.org/simple\" }\ndependencies = [ { name = \"a\" },\n  { name = \"b\" } ]\n";
    let want = "version = 1\nrevision = 5\n\n[[package]]\nname = \"six\"\nversion = \"1.17.0\"\nsource = { registry = \"https://pypi.org/simple\" }\ndependencies = [\n    { name = \"a\" },\n    { name = \"b\" },\n]\n";
    let parsed = crate::lockfile::parse_lockfile(lock).unwrap();
    assert_text(&crate::lockfile::format_lockfile(&parsed).unwrap(), want);
}

#[test]
fn apply_patch_onto_onto() {
    // onto bumps idna.
    let onto = bump_idna(PATCH_BASE_LOCK, "3.10", IDNA_310);
    // patch adds certifi to app and a second requirement to its dev group.
    let patch = replace(
        PATCH_BASE_LOCK,
        &[
            (
                "dependencies = [\n    { name = \"idna\" },",
                "dependencies = [\n    { name = \"certifi\" },\n    { name = \"idna\" },",
            ),
            (
                "requires-dist = [\n    { name = \"idna\"",
                "requires-dist = [\n    { name = \"certifi\", specifier = \"==2025.1.31\" },\n    { name = \"idna\"",
            ),
            (
                "dev = [\n    { name = \"six\" },",
                "dev = [\n    { name = \"certifi\" },\n    { name = \"six\" },",
            ),
            (
                r#"dev = [{ name = "six", specifier = "==1.17.0" }]"#,
                "dev = [\n    { name = \"certifi\", specifier = \"==2025.1.31\" },\n    { name = \"six\", specifier = \"==1.17.0\" },\n]",
            ),
            (
                "[[package]]\nname = \"idna\"",
                &format!("{CERTIFI}\n\n[[package]]\nname = \"idna\""),
            ),
        ],
    );
    let (got, warnings) = merge(&onto, PATCH_BASE_LOCK, &patch);
    assert!(warnings.is_empty(), "got warnings {warnings:?}");
    // Both changes land, and idna 3.9 is pruned since nothing depends on it
    // anymore.
    assert_text(&got, &bump_idna(&patch, "3.10", IDNA_310));
}

#[test]
fn patch_removal() {
    // patch drops the dev group of app, so six is no longer needed.
    let patch = drop_dev_group(PATCH_BASE_LOCK);
    let onto = bump_idna(PATCH_BASE_LOCK, "3.10", IDNA_310);
    let (got, _) = merge(&onto, PATCH_BASE_LOCK, &patch);
    assert_text(&got, &bump_idna(&patch, "3.10", IDNA_310));
}

#[test]
fn patch_removal_kept_by_onto() {
    // patch drops six from app, but onto makes lib depend on it.
    let patch = drop_dev_group(PATCH_BASE_LOCK);
    let onto = replace(
        PATCH_BASE_LOCK,
        &[
            (
                "dependencies = [\n    { name = \"sniffio\" },",
                "dependencies = [\n    { name = \"six\" },\n    { name = \"sniffio\" },",
            ),
            (
                r#"requires-dist = [{ name = "sniffio", specifier = "==1.3.1" }]"#,
                "requires-dist = [\n    { name = \"six\" },\n    { name = \"sniffio\", specifier = \"==1.3.1\" },\n]",
            ),
        ],
    );
    let (got, _) = merge(&onto, PATCH_BASE_LOCK, &patch);
    assert_contains(&got, "[[package]]\nname = \"six\"");
    assert!(
        !got.contains("[package.dev-dependencies]"),
        "removed dev group kept in:\n{got}"
    );
}

#[test]
fn patch_depends_on_package_onto_dropped() {
    // onto drops the dev group, and with it six, while patch makes lib depend
    // on six, which it already had in patch-base.
    let onto = drop_dev_group(PATCH_BASE_LOCK);
    let patch = replace(
        PATCH_BASE_LOCK,
        &[(
            "dependencies = [\n    { name = \"sniffio\" },",
            "dependencies = [\n    { name = \"six\" },\n    { name = \"sniffio\" },",
        )],
    );
    let (got, _) = merge(&onto, PATCH_BASE_LOCK, &patch);
    assert_contains(&got, "[[package]]\nname = \"six\"");
}

#[test]
fn unclear_version() {
    // patch changed idna from 3.9 to 3.11, but onto has 3.10.
    let (got, warnings) = merge(
        &bump_idna(PATCH_BASE_LOCK, "3.10", IDNA_310),
        PATCH_BASE_LOCK,
        &bump_idna(PATCH_BASE_LOCK, "3.11", IDNA_311),
    );
    assert_text(&got, &bump_idna(PATCH_BASE_LOCK, "3.11", IDNA_311));
    assert_eq!(
        warnings,
        [
            r#"package app > [package.metadata] > requires-dist > idna: patch changed { name = "idna", specifier = "==3.9" } to { name = "idna", specifier = "==3.11" }, but onto has { name = "idna", specifier = "==3.10" }; picked { name = "idna", specifier = "==3.11" }"#,
            "package idna: patch changed 3.9 to 3.11, but onto has 3.10; picked 3.11",
        ]
    );
}

#[test]
fn package_conflict() {
    let change = |hash: &str| replace(PATCH_BASE_LOCK, &[("sha256:six1170", hash)]);
    assert_eq!(
        merge_error(
            &change("sha256:onto"),
            PATCH_BASE_LOCK,
            &change("sha256:patch")
        ),
        "conflicting package six: patch changed 1.17.0 to 1.17.0, but onto has 1.17.0"
    );
    // Only one side changed it from patch-base, so that side wins.
    let (got, _) = merge(PATCH_BASE_LOCK, PATCH_BASE_LOCK, &change("sha256:patch"));
    assert_contains(&got, "sha256:patch");
}

#[test]
fn requirement_conflict() {
    let change = |specifier: &str| {
        replace(
            PATCH_BASE_LOCK,
            &[(
                r#"specifier = "<2""#,
                &format!(r#"specifier = "{specifier}""#),
            )],
        )
    };
    assert_eq!(
        merge_error(&change("<1.27"), PATCH_BASE_LOCK, &change("<1.26")),
        concat!(
            r#"conflicting package app > [package.metadata] > requires-dist > numpy (python_full_version < '3.12'): "#,
            r#"patch changed { name = "numpy", marker = "python_full_version < '3.12'", specifier = "<2" } "#,
            r#"to { name = "numpy", marker = "python_full_version < '3.12'", specifier = "<1.26" }, "#,
            r#"but onto has { name = "numpy", marker = "python_full_version < '3.12'", specifier = "<1.27" }"#,
        )
    );
}

#[test]
fn both_add_package() {
    // Both sides add certifi to app, at different versions. Keeping both
    // would make the versionless dependency of app ambiguous, so the highest
    // version wins.
    let add = |version: &str| {
        let block = CERTIFI.replace("2025.1.31", version);
        replace(
            PATCH_BASE_LOCK,
            &[
                (
                    "dependencies = [\n    { name = \"idna\" },",
                    "dependencies = [\n    { name = \"certifi\" },\n    { name = \"idna\" },",
                ),
                (
                    "[[package]]\nname = \"idna\"",
                    &format!("{block}\n\n[[package]]\nname = \"idna\""),
                ),
            ],
        )
    };
    let patch = add("2025.4.26");
    let (got, warnings) = merge(&add("2025.1.31"), PATCH_BASE_LOCK, &patch);
    assert_text(&got, &patch);
    assert_eq!(
        warnings,
        [
            "package certifi: patch changed (none) to 2025.4.26, but onto has 2025.1.31; picked 2025.4.26"
        ]
    );
}

#[test]
fn compact_array() {
    // patch adds a second requirement to lib, which uv writes one per line,
    // while onto bumps the existing one.
    let patch = replace(
        PATCH_BASE_LOCK,
        &[
            (
                "dependencies = [\n    { name = \"sniffio\" },",
                "dependencies = [\n    { name = \"idna\" },\n    { name = \"sniffio\" },",
            ),
            (
                r#"requires-dist = [{ name = "sniffio", specifier = "==1.3.1" }]"#,
                "requires-dist = [\n    { name = \"idna\", specifier = \"==3.9\" },\n    { name = \"sniffio\", specifier = \"==1.3.1\" },\n]",
            ),
        ],
    );
    let onto = replace(
        PATCH_BASE_LOCK,
        &[
            (r#""==1.3.1""#, r#""==1.3.2""#),
            (r#"version = "1.3.1""#, r#"version = "1.3.2""#),
            ("sniffio-1.3.1", "sniffio-1.3.2"),
        ],
    );
    let (got, _) = merge(&onto, PATCH_BASE_LOCK, &patch);
    assert_contains(
        &got,
        "requires-dist = [\n    { name = \"idna\", specifier = \"==3.9\" },\n    { name = \"sniffio\", specifier = \"==1.3.2\" },\n]",
    );

    // patch empties the dev group, which uv writes as [], while onto adds a
    // requirement to it.
    let patch = replace(
        PATCH_BASE_LOCK,
        &[
            (DEV_DEPENDENCIES, ""),
            (
                r#"dev = [{ name = "six", specifier = "==1.17.0" }]"#,
                "dev = []",
            ),
        ],
    );
    let (got, _) = merge(PATCH_BASE_LOCK, PATCH_BASE_LOCK, &patch);
    assert_contains(&got, "\ndev = []\n");
    let onto = replace(
        PATCH_BASE_LOCK,
        &[
            (
                "dev = [\n    { name = \"six\" },",
                "dev = [\n    { name = \"idna\" },\n    { name = \"six\" },",
            ),
            (
                r#"dev = [{ name = "six", specifier = "==1.17.0" }]"#,
                "dev = [\n    { name = \"idna\" },\n    { name = \"six\", specifier = \"==1.17.0\" },\n]",
            ),
        ],
    );
    let (got, _) = merge(&onto, PATCH_BASE_LOCK, &patch);
    assert_contains(
        &got,
        "[package.dev-dependencies]\ndev = [\n    { name = \"idna\" },\n]",
    );
    assert_contains(
        &got,
        "[package.metadata.requires-dev]\ndev = [{ name = \"idna\" }]\n",
    );
}

#[test]
fn new_member() {
    let member = |name: &str| {
        format!(
            "[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\nsource = {{ editable = \"packages/{name}\" }}"
        )
    };
    let add = |name: &str| {
        replace(
            PATCH_BASE_LOCK,
            &[
                (
                    "    \"lib\",\n]",
                    &format!("    \"lib\",\n    \"{name}\",\n]"),
                ),
                (
                    "[[package]]\nname = \"numpy\"",
                    &format!("{}\n\n[[package]]\nname = \"numpy\"", member(name)),
                ),
            ],
        )
    };
    let (got, _) = merge(&add("mid"), PATCH_BASE_LOCK, &add("lime"));
    let want = replace(
        PATCH_BASE_LOCK,
        &[
            (
                "    \"lib\",\n]",
                "    \"lib\",\n    \"lime\",\n    \"mid\",\n]",
            ),
            (
                "[[package]]\nname = \"numpy\"",
                &format!(
                    "{}\n\n{}\n\n[[package]]\nname = \"numpy\"",
                    member("lime"),
                    member("mid")
                ),
            ),
        ],
    );
    assert_text(&got, &want);
}

#[test]
fn local_package_removed_and_changed() {
    let removed = replace(
        PATCH_BASE_LOCK,
        &[(
            &format!("\n\n{}", package_block(PATCH_BASE_LOCK, "lib", "0.2.0")),
            "",
        )],
    );
    let changed = replace(
        PATCH_BASE_LOCK,
        &[(r#"version = "0.2.0""#, r#"version = "0.3.0""#)],
    );
    assert_eq!(
        merge_error(&changed, PATCH_BASE_LOCK, &removed),
        "conflicting package lib: patch removed it, but onto changed it"
    );
}

#[test]
fn missing_dependency() {
    let patch = replace(
        PATCH_BASE_LOCK,
        &[(
            "dependencies = [\n    { name = \"sniffio\" },",
            "dependencies = [\n    { name = \"missing\" },\n    { name = \"sniffio\" },",
        )],
    );
    assert_eq!(
        merge_error(PATCH_BASE_LOCK, PATCH_BASE_LOCK, &patch),
        r#"package lib depends on { name = "missing" }, which is missing"#
    );
}

#[test]
fn lock_version_differs() {
    let patch = replace(PATCH_BASE_LOCK, &[("revision = 5", "revision = 4")]);
    assert_eq!(
        merge_error(PATCH_BASE_LOCK, PATCH_BASE_LOCK, &patch),
        "lockfile version differs (onto: 1, revision 5, patch-base: 1, revision 5, patch: 1, revision 4), \
         run `uv lock` to regenerate uv.lock instead"
    );
}

#[test]
fn untested_lock_version() {
    let lock = replace(PATCH_BASE_LOCK, &[("revision = 5", "revision = \"next\"")]);
    assert_eq!(
        merge_error(&lock, &lock, &lock),
        "lockfile version 1, revision \"next\" is not tested, this driver is tested with version 1, revision 5 and older, run `uv lock` to regenerate uv.lock instead"
    );
    for older in [
        replace(PATCH_BASE_LOCK, &[("revision = 5", "revision = 4")]),
        replace(PATCH_BASE_LOCK, &[("revision = 5\n", "")]),
    ] {
        let (got, warnings) = merge(&older, &older, &older);
        assert_text(&got, &older);
        assert!(warnings.is_empty(), "got warnings {warnings:?}");
    }
}

#[test]
fn no_lock_version() {
    // A TOML file without a version is not a uv.lock, even if it merges.
    let lock = |key: &str| format!("[x]\na = 1\n{key} = 2\n");
    assert_eq!(
        merge_error(&lock("onto"), &lock("base"), &lock("patch")),
        "no lockfile version found, run `uv lock` to regenerate uv.lock instead"
    );
    let no_version = PATCH_BASE_LOCK.replacen("version = 1\n", "", 1);
    assert_eq!(
        merge_error(&no_version, &no_version, &no_version),
        "no lockfile version found, run `uv lock` to regenerate uv.lock instead"
    );
    // A patch-base without a version is not the same as no patch-base.
    assert_eq!(
        merge_error(PATCH_BASE_LOCK, &no_version, PATCH_BASE_LOCK),
        "lockfile version differs (onto: 1, revision 5, patch-base: (none), patch: 1, revision 5), \
         run `uv lock` to regenerate uv.lock instead"
    );
}

#[test]
fn no_patch_base() {
    let (got, _) = merge(PATCH_BASE_LOCK, "", PATCH_BASE_LOCK);
    assert_text(&got, PATCH_BASE_LOCK);
}

#[test]
fn unsupported_layout() {
    for lock in [
        "version = 1\n\n[[manifest.dependency-metadata]]\nname = \"a\"\n",
        "version = 1\n\n[manifest]\na.b = 1\n",
        "version = 1\nx = [\n",
    ] {
        assert!(
            merge_uv_lock(lock, lock, lock).is_err(),
            "got no error for:\n{lock}"
        );
    }
}
