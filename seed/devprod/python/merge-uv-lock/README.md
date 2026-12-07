# merge-uv-lock

Merge driver for a conflicted `uv.lock`. It reads the onto, patch-base and patch
versions of the file from the git index, writes the merged result to the file
and stages it.

## Usage

```
cargo run --quiet --locked --manifest-path seed/devprod/python/merge-uv-lock/Cargo.toml -- <path/to/uv.lock>
```

The driver reads index stages 1, 2 and 3 (patch-base, onto and patch) with
`git ls-files --unmerged` and `git cat-file`, writes the merged result to the
file and stages it. It does nothing if the file has no conflict, and fails
without touching the file if one side deleted it or if the merge has conflicts.

Run it from the repo root. The root `DIR.ndscm.ts` registers it as the `uv`
merge driver, so `nd mergetool` runs it on a conflicted `uv.lock`; no manual
step is needed. `.gitattributes` disables the builtin git merge for the file
(`uv.lock -merge`), so git always leaves it conflicted for this driver instead
of auto-merging it textually.

The driver never runs `uv lock`, so the result depends only on the conflicting
versions of the file. Run `uv lock` afterwards if the merged dependencies need
to be re-resolved, e.g. once the conflicts of `pyproject.toml` are resolved.

## How it works

The roles follow `ConflictRole` in `seed/devprod/ndscm/scm`: the patch (git's
THEIRS) is replayed onto onto (git's OURS), and patch-base is the parent of the
patch (git's BASE, index stage 1).

The lockfile is made of the top-level tables (the root table, `[options]`,
`[manifest]`, ...) followed by one `[[package]]` block per resolved package.
Packages are merged in two ways, depending on where they come from.

### Local packages and top-level tables

A local package (`source = { virtual | editable | directory = ... }`, e.g. a
workspace member) mirrors a `pyproject.toml` of the repo, so it is merged at a
fine grain, like the top-level tables. Each of them is reduced to entries, kept
as the exact text uv wrote:

- an item of an array, e.g. `{ name = "idna", specifier = "==3.10" }` of
  `requires-dist`, identified by its name and marker (or by its whole text, e.g.
  for `members`, or when the name and marker are not unique);
- any other value, e.g. `requires-python` or `version`, as a whole. The fork
  markers (`resolution-markers`, `supported-markers`, `required-markers`,
  `conflicts`) only make sense as a whole, so they are kept as a whole too;
- the presence of a table, e.g. `[package.metadata]`, which uv may write with no
  values.

Entries are rebased:

1. Start the final entries from onto's.
2. Apply the changes from patch-base to patch: remove the entries patch removed,
   and add the entries patch added. A changed value is a removal of the old
   value plus an addition of the new one. A removal only drops the exact value,
   so an entry that onto changed is kept. The changes from merge-base to
   patch-base belong to earlier commits, which onto already carries, so they are
   never applied.
3. A key is only left with several values when the patch cannot be applied
   cleanly, e.g. patch changed `==3.8` to `==3.10` while onto has `==3.9`. If
   the values only differ by an exact version (`version = "..."` or
   `specifier = "==..."`), the highest one wins, and the driver prints a warning
   naming what patch changed, what onto has and which value it picked, so it can
   be double-checked. Anything else, e.g. `<2` against `<1.26`, is a conflict.

A local package that one side removed while the other changed it is a conflict.

### Packages from an index, git or url

Every other package is merged per name, as the union of onto and patch: a name
that only one side has is kept, and a name that both sides have with different
packages takes the side that changed it from patch-base. If both did, e.g. both
upgraded `idna` to different versions, the highest version wins with a warning,
as long as each side has a single package from the same source. Otherwise it is
a conflict.

Applying the changes of patch would risk missing packages, since a patch's diff
does not show the packages it relies on that already existed in patch-base. If
onto dropped such a package while patch starts to depend on it (e.g. patch adds
a direct dependency on a package that was only a transitive dependency), the
merged lockfile would miss it.

Packages are grouped by name, unlike `packages` in `pnpm-lock.yaml`, because uv
only writes the version and source of a dependency when its name is ambiguous.
Keeping two versions of a package that the other packages refer to by name alone
would make the lockfile unreadable.

The union keeps packages that nothing depends on anymore, e.g. the old
dependencies of a package that patch upgraded. They are pruned: a package is
dropped if it cannot be reached through the dependencies (regular, optional and
dev) from the local packages and the requirements of `[manifest]`, unless onto
and patch both have it as is.

### Checks

Before any of this, the `version` and `revision` of onto, patch-base and patch
must match. Each lockfile format has its own layout, so their entries cannot be
compared, let alone merged, even when only one side upgraded uv. The driver then
fails right away and asks to run `uv lock` to regenerate `uv.lock` instead. The
driver is tested with version 1, revision 5 and older (a lockfile without a
`revision` counts as revision 0), and fails the same way for any newer format: a
newer revision may refer to packages in a way that pruning and the checks below
do not know, e.g. a new kind of dependency, so a package reachable only through
it would be dropped. It also fails when no side has a `version`: every `uv.lock`
has one, so the file is not something the driver understands.

After the merge, every dependency must refer to exactly one package, which uv
requires to read the lockfile.

The driver fails with every conflict listed and leaves the file for manual
resolution. Otherwise, the final entries are written back the way uv writes
them: packages sorted by name, the keys of the tables of extras and dependency
groups sorted, arrays sorted when both sides have them sorted, everything else
in its original order, and a blank line between tables. Most arrays keep the
style they are written in, either inline or one item per line. The few that uv
writes inline only when they hold at most one item (`requires-dist`,
`requires-dev`, the dependency groups and requirements of `[manifest]`) switch
style with their number of items. Since every entry keeps uv's own text, merging
a lockfile with itself gives it back byte for byte. The result is parsed again
and checked to format the same before it is written.

## Why Rust and `toml_edit`

uv writes the lockfile with `toml_edit`. It builds the document node by node:
one array of tables for `[[package]]`, an inline table for every source,
artifact and dependency, arrays that are inline or one item per line depending
on the key and the number of items, and header-only tables such as
`[package.metadata]`. A generic TOML encoder writes its own style instead, e.g.
`[package.source]` subtables and sorted keys, which would turn each merge into a
diff of the whole file until the next `uv lock`.

The driver uses `toml_edit` the same way. It parses each side with it, which
accepts any valid TOML, e.g. comments or a different spacing. Each value is kept
as written, with only the whitespace and comments around it dropped. The merged
lockfile is then built from new tables and arrays in the order uv writes them,
so `toml_edit` gives them its default style, which is uv's: a blank line before
every table, `key = value`, inline arrays as `[a, b]`, and the multi-line arrays
laid out the way uv does it, with each item on its own line followed by a comma.
The only layout it does not support is an array of tables other than
`[[package]]`, e.g. `[[manifest.dependency-metadata]]`. If a future uv writes
something else, the round trip test of the repo's own lockfile will catch it.

## Why not `uv-lock`

uv publishes its lockfile code as the `uv-lock` crate. `uv_lock::Lock`
deserializes from TOML, running uv's own validation, and `Lock::to_toml` is the
function uv writes `uv.lock` with. It still cannot do the merge:

- A `Lock` cannot be assembled from merged packages. The constructor that takes
  a list of packages is private, and the only public one, `from_resolution`,
  takes the output of a resolver run, which is what `uv lock` does. `packages()`
  is read-only, so a parsed `Lock` cannot be edited either.
- It is an internal crate of uv, released as `0.0.x` with every uv release, with
  no stability promise for its API. It would have to be pinned to the repo's uv
  version and re-checked on every upgrade.
- It depends on about fifty other uv crates, including the HTTP client, git and
  workspace discovery. The first run of the driver would compile hundreds of
  crates in the middle of a rebase, where `toml_edit` takes a few seconds.

It could still check the merged result, i.e. that uv parses it and writes it
back unchanged, e.g. as a dev-dependency of the tests, which `cargo run` does
not build. That would only be worth its compile time if the round trip test of
the repo's own lockfile stops catching format changes.

## Why `cargo run` and its own `Cargo.lock`

The driver lives here because it is about the Python toolchain, but it needs
neither a Python environment nor a working `uv.lock`. It is meant to run with
`cargo run`, not with bazel, which would have to re-resolve the Python packages
from the conflicted lockfile first, so it has no bazel target.

It is its own cargo workspace, with its own `Cargo.lock`, instead of a member of
the root workspace, whose `Cargo.toml` or `Cargo.lock` may be mid-merge in the
same rebase, e.g. left with conflict markers that cannot be parsed. The merge
driver runs it with `--locked`. Cargo downloads `toml_edit` on the first run.
The build goes to the repo's `.target`, set in `.cargo/config.toml` (cargo reads
that config from the repo root, where the merge driver runs).

## Testing

```
cargo test --locked --manifest-path seed/devprod/python/merge-uv-lock/Cargo.toml
```

Run it from the repo root. The tests include a round trip of the repo's own
`uv.lock`, which is skipped when the file is not there.
