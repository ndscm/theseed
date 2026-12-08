# merge-cargo-lock

Merge driver for a conflicted `Cargo.lock`. It reads the onto, patch-base and
patch versions of the file from the git index, writes the merged result to the
file and stages it.

## Usage

```
cargo run --quiet --locked --manifest-path seed/devprod/rust/merge-cargo-lock/Cargo.toml -- <path/to/Cargo.lock>
```

The driver reads index stages 1, 2 and 3 (patch-base, onto and patch) with
`git ls-files --unmerged` and `git cat-file`, writes the merged result to the
file and stages it. It does nothing if the file has no conflict, and fails
without touching the file if one side deleted it or if the merge has conflicts.

Run it from the repo root. The root `DIR.ndscm.ts` registers it as the `cargo`
merge driver, so `nd mergetool` runs it on a conflicted `Cargo.lock`; no manual
step is needed. `.gitattributes` disables the builtin git merge for the file
(`Cargo.lock -merge`), so git always leaves it conflicted for this driver
instead of auto-merging it textually.

The driver never runs cargo, so the result depends only on the conflicting
versions of the file. Any cargo command, e.g. `cargo metadata`, updates the
merged lockfile afterwards if the merged `Cargo.toml` files need more than it
locks.

## How it works

The roles follow `ConflictRole` in `seed/devprod/ndscm/scm`: the patch (git's
THEIRS) is replayed onto onto (git's OURS), and patch-base is the parent of the
patch (git's BASE, index stage 1).

### Packages and their dependencies

The lockfile is a list of `[[package]]` blocks, each with the packages it
depends on. A dependency names a package as briefly as the whole lockfile
allows: `syn` if there is a single `syn`, `syn 2.0.1` if there are several
versions of it, and `syn 2.0.1 (registry+...)` if the same version comes from
several sources. These names cannot be merged as text: a package that one side
adds can make the names of the other side ambiguous, e.g. onto adds `syn 1` for
a new dependency, so every `syn` of patch must become `syn 2.0.1`.

So each side is read as a dependency graph instead. A package is identified the
way the resolver of cargo activates it: by its name, its source without the
precise part (e.g. without the commit of a git source), and the
semver-compatible part of its version (`1` for `1.2.3`, `0.4` for `0.4.5`,
`0.0.3` for `0.0.3`). The resolver never activates two packages with the same
identity, so a dependency names a single identity, and a version bump keeps it:
when onto bumps `serde` 1.0.190 to 1.0.200, the packages that depend on `serde`
do not change.

Packages are merged in two ways, depending on where they come from.

### Path packages

A package without a source, i.e. a member of the workspace or any other path
dependency, mirrors a `Cargo.toml` of the repo, so the changes of patch are
applied to it, including its removal:

1. Start the final dependencies from onto's.
2. Apply the changes from patch-base to patch: remove the dependencies patch
   removed, and add the dependencies patch added. The changes from merge-base to
   patch-base belong to earlier commits, which onto already carries, so they are
   never applied.
3. A path package that one side removed while the other changed it is a
   conflict.

### Packages from a registry or git

Every other package is merged as the union of onto and patch: a package that
only one side has is kept, and a package that both sides have takes the side
that changed it from patch-base. If both did, its dependencies are merged like
those of a path package, and the highest version wins with a warning naming what
patch changed, what onto has and which version it picked, so it can be
double-checked. Two different packages of the same version, e.g. two commits of
a git source, are a conflict.

Applying the removals of patch would risk missing packages, since a patch's diff
does not show the packages it relies on that already existed in patch-base. If
onto dropped such a package while patch starts to depend on it, the merged
lockfile would miss it.

The union keeps packages that nothing depends on anymore, e.g. the old
dependencies of a package that patch upgraded. They are pruned: a package is
dropped if it cannot be reached through the dependencies from the path packages.
Cargo locks every package of the graph, whatever its kind of dependency or
platform, so this is exact.

After the merge, every dependency must name a package of the lockfile.

### Checks

Before any of this, the `version` of onto, patch-base and patch must match. Each
lockfile format has its own layout, so their entries cannot be compared, let
alone merged, even when only one side upgraded cargo. The driver is tested with
versions 3 and 4, and fails the same way for any other version, or for a
lockfile without one, which is what cargo writes before version 3. It also fails
for anything cargo does not write in these versions, e.g. `[metadata]`, or the
`replace` of the deprecated `[replace]` section. When it fails this way, take
the `Cargo.lock` of onto and run `cargo update --workspace` to update it for the
merged `Cargo.toml` files instead.

The driver fails with every conflict listed and leaves the file for manual
resolution. Otherwise, the final packages are written back the way cargo writes
them (see `serialize_resolve` in `cargo/src/cargo/ops/lockfile.rs` and
`encodable_package_id` in `cargo/src/cargo/core/resolver/encode.rs`): the
comments of onto at the top, packages sorted by name then semver version, the
dependencies named as briefly as the merged lockfile allows and sorted as text
(so `rand 0.10.0` comes before `rand 0.8.5`, like cargo does), and the
`[[patch.unused]]` blocks last. Since cargo's layout is fixed, merging a
lockfile with itself gives it back byte for byte. The result is parsed again and
checked to give the same lockfile before it is written.

## Why not the `cargo` crate

Cargo publishes the code it reads and writes `Cargo.lock` with as part of the
`cargo` crate. It still cannot do the merge:

- It only reads and writes a lockfile through a workspace:
  `ops::load_pkg_lockfile(ws: &Workspace)` and
  `ops::resolve_to_string(ws: &Workspace, resolve: &Resolve)`. A `Workspace`
  loads the `Cargo.toml` files of the repo, which may be mid-merge in the same
  rebase.
- It writes a `Resolve`, which cargo builds from a resolver run, not from a list
  of merged packages. Even with a `Resolve`, it would only take over how the
  dependencies are named, sorted and written; identifying the packages, applying
  the changes of patch and pruning stay with the driver.
- It is cargo's internal crate, released as `0.x` with every cargo release, and
  its docs warn that its API may change a lot. It would have to be pinned to the
  repo's toolchain and re-checked on every upgrade.
- It has about ninety direct dependencies, including git2, gix, curl and
  openssl. The first run of the driver would compile them all in the middle of a
  rebase, where `toml_edit` and `semver` take a few seconds.

## Why not `cargo-util-schemas`

Cargo moved its schema of `Cargo.lock` to the lighter `cargo-util-schemas`
crate: `lockfile::TomlLockfile` and the types of its packages and dependency
names, which deserialize with serde. It could replace the parser of
`lockfile.rs`, but not much else:

- It has no writer. Serializing `TomlLockfile` with the `toml` crate gives a
  generic TOML layout, not cargo's: cargo writes `[[package]]` and the one
  dependency per line arrays with its own code in `cargo::ops`. The driver would
  still write the file itself.
- serde skips the keys it does not know unless a type denies them, so a field of
  a future cargo could be dropped silently. The parser of the driver fails on
  anything cargo does not write in versions 3 and 4 instead.

The layout of `Cargo.lock` is simple and fixed by its version, so the driver
reads and writes it itself, with `toml_edit` to parse it, and the tests check it
against real lockfiles instead: the repo's own and those the crates in the cargo
registry ship with.

## Why `cargo run` and its own `Cargo.lock`

The driver is meant to run with `cargo run`, not with bazel, which would have to
re-resolve the Rust packages from the conflicted lockfile first, so it has no
bazel target.

It is its own cargo workspace, with its own `Cargo.lock`, instead of a member of
the root workspace, whose `Cargo.toml` or `Cargo.lock` may be mid-merge in the
same rebase, e.g. left with conflict markers that cannot be parsed. The merge
driver runs it with `--locked`. Cargo downloads `toml_edit` and `semver` on the
first run. The build goes to the repo's `.target`, set in `.cargo/config.toml`
(cargo reads that config from the repo root, where the merge driver runs).

The driver cannot merge its own `Cargo.lock`: `cargo run --locked` cannot build
it while that file is conflicted. Resolve that one by hand.

## Testing

```
cargo test --locked --manifest-path seed/devprod/rust/merge-cargo-lock/Cargo.toml
```

Run it from the repo root. The tests include a round trip of the repo's own
`Cargo.lock`, which is skipped when the file is not there. An ignored test also
round-trips every lockfile of version 3 or 4 that the crates in
`~/.cargo/registry/src` ship with, which were written by many versions of cargo:

```
cargo test --locked --manifest-path seed/devprod/rust/merge-cargo-lock/Cargo.toml -- --ignored
```
