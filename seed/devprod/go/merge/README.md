# merge

Merge driver for conflicted `go.mod` and `go.sum` files. It reads the onto,
patch-base and patch versions of the file from the git index, writes the merged
result to the file and stages it.

## Usage

```
go run -modfile=seed/devprod/go/merge/merge.mod ./seed/devprod/go/merge <path/to/go.mod|path/to/go.sum>
```

Run it from the repo root. The root `DIR.ndscm.ts` registers it as the `go`
merge driver, so `nd mergetool` runs it on every conflicted `go.mod` and
`go.sum`; no manual step is needed. `.gitattributes` disables the builtin git
merge for both files (`go.mod -merge`, `go.sum -merge`), so git always leaves
them conflicted for this driver instead of auto-merging them textually.

The driver never runs `go mod tidy`, so the result depends only on the
conflicting versions of the file. Run `go mod tidy` afterwards if the merged
requirements need to be re-resolved.

## How it works

The roles follow `ConflictRole` in `seed/devprod/ndscm/scm`: the patch (git's
THEIRS) is replayed onto onto (git's OURS), and patch-base is the parent of the
patch (git's BASE, index stage 1).

Both files are merged as sets of entries: each `go.sum` line, and each `go.mod`
directive (`require`, `replace`, `exclude`, `retract`, `tool`, `ignore`,
`godebug`, `go`, `toolchain`, `module`) with its full value.

1. Parse the entries of onto, patch-base and patch.
2. Start the final entries from onto's.
3. Apply the changes from patch-base to patch: remove the entries patch removed,
   and add the entries patch added. A changed value is a removal of the old
   value plus an addition of the new one. A removal only drops the exact value,
   so an entry that onto changed is kept. The changes from merge-base to
   patch-base belong to earlier commits, which onto already carries, so they are
   never applied. This means merge-base is not needed, and it is not available
   from the git index anyway.
4. Deduplicate the entries left with several values for the same key, then
   format and write the final entries.

A key is only left with several values when the patch cannot be applied cleanly,
e.g. patch changed `v1` to `v3` while onto has `v2`. Deduplication keeps the
higher version for `require`, `replace` (when every value points to the same
module), `go` and `toolchain`, and a requirement is direct if any value is. The
driver prints a warning for each such key, naming what patch changed, what onto
has and which value it picked, so it can be double-checked. Anything else, e.g.
two different local `replace` targets or two hashes for the same `go.sum`
version, is a conflict. The driver fails with every conflict listed and leaves
the file for manual resolution. Two hashes for the same module version indicate
tampering or a corrupted `go.sum`, never a merge conflict.

For `go.mod`, the final directives are applied onto onto's file, so its layout
and comments are preserved, and `// indirect` markers are set the same way
`go mod tidy` sets them. The result is parsed again and checked against the
final directives before it is written.

`go.sum` is the exception to steps 2 and 3: it is simply the union of onto and
patch, sorted the way `go mod tidy` writes it. Applying the changes of patch
would risk missing checksums, since a patch's diff does not show the lines it
relies on that already existed in patch-base. If onto dropped such a line while
patch starts to depend on it (e.g. patch turns an indirect requirement that onto
tidied away into a direct one), the merged `go.sum` would miss its checksum. An
extra checksum is harmless and gets pruned by the next `go mod tidy`, while a
missing one breaks the build. See `mergeGoSum` for details.

## Why `go run` and `merge.mod`

The driver is meant to run with `go run`, not with bazel, which would have to
re-resolve its Go dependencies from the conflicted `go.mod` first. The bazel
targets only exist because gazelle generates them, e.g. to run the tests.

It is built with its own module file, `merge.mod` (and `merge.sum`), instead of
the root `go.mod` and `go.sum`, which may be mid-merge:

- once `go.mod` is merged, it may require a `golang.org/x/mod` version that the
  not yet merged `go.sum` has no checksum for;
- a root `go.mod` left with conflict markers cannot be parsed at all.

`merge.mod` only pins the dependencies of this tool. It cannot be maintained
with `go mod tidy`, which would scan the whole repo. Bump it with:

```
go get -modfile=seed/devprod/go/merge/merge.mod golang.org/x/mod@<version>
```

## Testing

```
go test ./seed/devprod/go/merge
```

## See also

- [golang/go#32485](https://github.com/golang/go/issues/32485): the upstream
  request for a go.mod merge tool in the go command.
