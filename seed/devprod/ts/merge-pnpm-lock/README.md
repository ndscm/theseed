# merge-pnpm-lock

Merge driver for a conflicted `pnpm-lock.yaml`. It reads the onto, patch-base
and patch versions of the file from the git index, writes the merged result to
the file and stages it.

## Usage

```
cargo run --locked --manifest-path seed/devprod/ts/merge-pnpm-lock/Cargo.toml -- <path/to/pnpm-lock.yaml>
```

Run it from the repo root. The root `DIR.ndscm.ts` registers it as the `pnpm`
merge driver, so `nd mergetool` runs it on a conflicted `pnpm-lock.yaml`; no
manual step is needed. `.gitattributes` disables the builtin git merge for the
file (`pnpm-lock.yaml -merge`), so git always leaves it conflicted for this
driver instead of auto-merging it textually.

The driver never runs `pnpm install`, so the result depends only on the
conflicting versions of the file. Run `pnpm install` afterwards if the merged
dependencies need to be re-resolved.

## How it works

The roles follow `ConflictRole` in `seed/devprod/ndscm/scm`: the patch (git's
THEIRS) is replayed onto onto (git's OURS), and patch-base is the parent of the
patch (git's BASE, index stage 1).

The lockfile is merged as text, one YAML document at a time (the env document of
pnpm itself, then the workspace document; they are aligned from the end, so a
side without the env document still lines up). Each document is reduced to
entries, kept as the exact lines pnpm wrote:

- an importer dependency, e.g. `importers > seed/app > dependencies > debug`;
- a catalog dependency, e.g. `catalogs > default > debug`;
- a package or snapshot, e.g. `packages > debug@4.4.0`;
- a child of any other top-level section, e.g. `settings > autoInstallPeers`;
- a top-level scalar, e.g. `lockfileVersion`.

For `packages` and `snapshots`, the result is the union of onto and patch. An
entry that both sides have with different values takes the side that changed it
from patch-base; if both did, it is a conflict. Applying the changes of patch
would risk missing entries, since a patch's diff does not show the entries it
relies on that already existed in patch-base. If onto dropped such an entry
while patch starts to depend on it (e.g. patch adds a direct dependency on a
package that was only a transitive dependency), the merged lockfile would miss
it. Likewise, a package that patch stopped using stays as long as onto has it.
An extra entry is harmless and gets pruned by the next `pnpm install`, while a
missing one breaks the install. Since every entry comes whole from one side, and
nothing either side has is dropped, whatever an entry depends on is there too.

Every other entry is rebased:

1. Start the final entries from onto's.
2. Apply the changes from patch-base to patch: remove the entries patch removed,
   and add the entries patch added. A changed value is a removal of the old
   value plus an addition of the new one. A removal only drops the exact value,
   so an entry that onto changed is kept. The changes from merge-base to
   patch-base belong to earlier commits, which onto already carries, so they are
   never applied.
3. A key is only left with several values when the patch cannot be applied
   cleanly, e.g. patch changed `1.0.0` to `3.0.0` while onto has `2.0.0`. For a
   dependency, the value with the highest version wins, and the driver prints a
   warning naming what patch changed, what onto has and which value it picked,
   so it can be double-checked. Versions are compared the way pnpm's own
   `mergeVersions` does, with `node-semver` and without the peer suffix, e.g.
   `(react@17.0.2)`. Anything else, e.g. a non-semver version such as
   `link:../lib`, is a conflict.

These sections mirror `package.json` and `pnpm-workspace.yaml`, which git merges
three-way too, so a rebase keeps them in line with the merged manifests. A union
would keep a dependency that patch removed from `package.json`, and
`pnpm install --frozen-lockfile` would reject the lockfile as outdated.

Before any of this, the `lockfileVersion` of onto, patch-base and patch must
match. Each lockfile version has its own layout, so their entries cannot be
compared, let alone merged, even when only one side upgraded pnpm. The driver
then fails right away and asks to run `pnpm install` to regenerate
`pnpm-lock.yaml` instead. The driver is tested with `lockfileVersion` 9.0 and
older, and fails the same way for any newer version. It also fails when no side
has a top-level `lockfileVersion`, as every document pnpm writes in block-style
YAML has one: the file is then in a layout the driver cannot read, e.g. the
tab-indented JSON pnpm can write instead.

The driver fails with every conflict listed and leaves the file for manual
resolution. Otherwise, the final entries are written back the way pnpm writes
them (see `sort_lockfile_keys` in `pnpm/crates/lockfile/src/yaml_emit.rs` of the
pnpm repository): the top-level sections in their original order, the mappings
pnpm sorts (`importers`, `packages`, `snapshots`, `catalogs`, `settings`, `time`
and `patchedDependencies`) sorted the way it sorts them, the others, e.g.
`overrides`, which pnpm writes in the order of its settings, in the order of
onto with the keys only patch has inserted after the key they follow in patch,
and blank lines between the entries of `importers`, `packages` and `snapshots`.
Since every entry keeps pnpm's own lines, merging a lockfile with itself gives
it back byte for byte. The result is parsed again and checked against the final
entries before it is written.

## Why not a YAML library

Reading the lockfile with a YAML library is easy, but writing it back is not.
pnpm writes it with its own port of the dumper of `@zkochan/js-yaml`, with flow
style for some values (`resolution: {integrity: ...}`, `cpu: [arm64]`, `{}`),
its own quoting (`'9.0'`, `'@scope/pkg@1.0.0':`) and blank lines only between
the entries of `importers`, `packages` and `snapshots`. A generic YAML encoder
would reformat every entry in its own style, turning each merge into a diff of
the whole file until the next `pnpm install`. pnpm's writer is not published to
crates.io; vendoring it would mean keeping about a thousand lines in sync with
every pnpm release. Keeping pnpm's own lines avoids all of that, and makes the
round trip byte for byte.

The text parser relies on the layout pnpm always writes: block style with
two-space indentation, one line per scalar (pnpm never wraps lines), no
comments, and keys that are plain or quoted. `-merge` in `.gitattributes`
guarantees there are no conflict markers either. If a future pnpm changes that
layout, the parser could misread the file, which is what the round trip test of
the repo's own lockfile is there to catch.

## Why Rust, `cargo run` and its own `Cargo.lock`

The driver lives here because it is about the TypeScript toolchain, but it is
written in Rust, so it needs neither `node_modules` nor a working
`pnpm-lock.yaml`. It is meant to run with `cargo run`, not with bazel, which
would have to re-resolve the npm packages from the conflicted lockfile first, so
it has no bazel target.

It is its own cargo workspace, with its own `Cargo.lock`, instead of a member of
the root workspace, whose `Cargo.toml` or `Cargo.lock` may be mid-merge in the
same rebase, e.g. left with conflict markers that cannot be parsed. The merge
driver runs it with `--locked`. Cargo downloads `node-semver` on the first run.
The build goes to the repo's `.target`, set in `.cargo/config.toml` (cargo reads
that config from the repo root, where the merge driver runs).

## Bumping dependencies

The driver is not a member of the root workspace, so bumping the root
`Cargo.toml` and `Cargo.lock` does not cover it. Bump its own `Cargo.toml` and
`Cargo.lock` separately, from the repo root, and commit both together:

```
# Raise a requirement in Cargo.toml to the latest release, e.g. node-semver,
# which also updates Cargo.lock.
cargo add --manifest-path seed/devprod/ts/merge-pnpm-lock/Cargo.toml node-semver@<version>

# Update every locked dependency in Cargo.lock within the requirements.
cargo update --manifest-path seed/devprod/ts/merge-pnpm-lock/Cargo.toml
```

Then run the tests below. They run with `--locked` like the merge driver, which
fails in the middle of a rebase if `Cargo.lock` does not match `Cargo.toml`.

## Testing

```
cargo test --locked --manifest-path seed/devprod/ts/merge-pnpm-lock/Cargo.toml
```

Run it from the repo root. The tests include a round trip of the repo's own
`pnpm-lock.yaml`, which is skipped when the file is not there.
