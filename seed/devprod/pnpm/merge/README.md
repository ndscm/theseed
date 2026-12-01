# merge-pnpm-lock

Merge driver for a conflicted `pnpm-lock.yaml`. It reads the onto, patch-base
and patch versions of the file from the git index, writes the merged result to
the file and stages it.

## Usage

```
go run -modfile=seed/devprod/pnpm/merge/merge.mod ./seed/devprod/pnpm/merge <path/to/pnpm-lock.yaml>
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
it. An extra entry is harmless and gets pruned by the next `pnpm install`, while
a missing one breaks the install.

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
   so it can be double-checked. Anything else, e.g. a non-semver version such as
   `link:../lib`, is a conflict.

Before any of this, the `lockfileVersion` of onto, patch-base and patch must
match. Each lockfile version has its own layout, so their entries cannot be
compared, let alone merged, even when only one side upgraded pnpm. The driver
then fails right away and asks to run `pnpm install` to regenerate
`pnpm-lock.yaml` instead. The driver is tested with `lockfileVersion` 9.0, so it
prints a warning for a newer version, asking to double-check the result.

The driver fails with every conflict listed and leaves the file for manual
resolution. Otherwise, the final entries are written back the way pnpm writes
them: mappings sorted by key, the top-level sections in their original order,
and blank lines between the entries of `importers`, `packages` and `snapshots`.
Since every entry keeps pnpm's own lines, merging a lockfile with itself gives
it back byte for byte. The result is parsed again and checked against the final
entries before it is written.

## Why not a YAML library

Reading the lockfile with a YAML library is easy, but writing it back is not:
pnpm writes it with its own fork of `js-yaml`, with flow style for some values
(`resolution: {integrity: ...}`, `cpu: [arm64]`, `{}`), its own quoting
(`'9.0'`, `'@scope/pkg@1.0.0':`) and blank lines only between the entries of
`importers`, `packages` and `snapshots`. A Go YAML encoder would reformat every
entry in its own style, turning each merge into a diff of the whole file until
the next `pnpm install`. Keeping pnpm's own lines avoids that, and makes the
round trip byte for byte.

The text parser relies on the layout pnpm always writes: block style with
two-space indentation, one line per scalar (pnpm never wraps lines), no
comments, and keys that are plain or quoted. `-merge` in `.gitattributes`
guarantees there are no conflict markers either. If a future pnpm changes that
layout, the parser could misread the file, which is what the round trip test of
the repo's own lockfile is there to catch.

Two middle grounds were considered and left out to keep the driver free of
dependencies:

- validating the result with `go.yaml.in/yaml/v3`: decode the inputs and the
  output and check that the output is valid YAML holding exactly the merged
  entries, failing for manual resolution otherwise;
- parsing the structure with the yaml.v3 node tree, which records line numbers,
  and still copying each entry's original lines to the output.

Either would add a requirement to `merge.mod` and a `merge.sum`.

## Why Go, `go run` and `merge.mod`

The driver lives here because it is about the TypeScript toolchain, but it is
written in Go with only the standard library, so it needs neither `node_modules`
nor a working `pnpm-lock.yaml`. It is meant to run with `go run`, not with
bazel, which would have to re-resolve the npm packages from the conflicted
lockfile first. The bazel targets only exist because gazelle generates them,
e.g. to run the tests.

It is built with its own module file, `merge.mod`, instead of the root `go.mod`,
which may be mid-merge in the same rebase, e.g. left with conflict markers that
cannot be parsed. `merge.mod` has no requirements, so there is no `merge.sum`.

## Testing

```
go test -modfile=seed/devprod/pnpm/merge/merge.mod ./seed/devprod/pnpm/merge
```

The tests include a round trip of the repo's own `pnpm-lock.yaml`, which is
skipped under `bazel test` since the sandbox does not have it.
