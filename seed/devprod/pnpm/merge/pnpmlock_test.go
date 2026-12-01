package main

import (
	"errors"
	"io/fs"
	"os"
	"slices"
	"strings"
	"testing"
)

const envDoc = `---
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
`

const patchBaseLock = envDoc + `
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
`

// replace replaces the first occurrence of each pair, failing if one is
// missing.
func replace(t *testing.T, text string, pairs ...string) string {
	t.Helper()
	for i := 0; i < len(pairs); i += 2 {
		if !strings.Contains(text, pairs[i]) {
			t.Fatalf("missing %q", pairs[i])
		}
		text = strings.Replace(text, pairs[i], pairs[i+1], 1)
	}
	return text
}

func merge(t *testing.T, onto, patchBase, patch string) (string, []string) {
	t.Helper()
	var base []byte
	if patchBase != "" {
		base = []byte(patchBase)
	}
	merged, warnings, err := mergePnpmLock([]byte(onto), base, []byte(patch))
	if err != nil {
		t.Fatal(err)
	}
	return string(merged), warnings
}

func TestRoundTripRepoLockfile(t *testing.T) {
	lock, err := os.ReadFile("../../../../pnpm-lock.yaml")
	if errors.Is(err, fs.ErrNotExist) {
		t.Skip("the repo lockfile is not available, e.g. in the bazel sandbox")
	}
	if err != nil {
		t.Fatal(err)
	}
	got, warnings := merge(t, string(lock), string(lock), string(lock))
	if got != string(lock) {
		t.Error("merging the repo lockfile with itself changed it")
	}
	if len(warnings) > 0 {
		t.Errorf("got warnings %q", warnings)
	}
}

func TestApplyPatchOntoOnto(t *testing.T) {
	// onto bumps typescript.
	onto := replace(t, patchBaseLock,
		"specifier: 7.0.0\n        version: 7.0.0", "specifier: 7.0.2\n        version: 7.0.2",
		"  typescript@7.0.0:\n    resolution: {integrity: sha512-typescript700}", "  typescript@7.0.2:\n    resolution: {integrity: sha512-typescript702}",
		"  typescript@7.0.0: {}", "  typescript@7.0.2: {}",
	)
	// patch bumps prettier and adds ms to seed/app.
	patch := replace(t, patchBaseLock,
		"specifier: 3.8.0\n        version: 3.8.0", "specifier: 3.8.3\n        version: 3.8.3",
		"        version: 4.4.0\n", "        version: 4.4.0\n      ms:\n        specifier: ^2.1.3\n        version: 2.1.3\n",
		"  prettier@3.8.0:\n    resolution: {integrity: sha512-prettier380}", "  ms@2.1.3:\n    resolution: {integrity: sha512-ms213}\n\n  prettier@3.8.3:\n    resolution: {integrity: sha512-prettier383}",
		"  prettier@3.8.0: {}", "  ms@2.1.3: {}\n\n  prettier@3.8.3: {}",
	)
	got, warnings := merge(t, onto, patchBaseLock, patch)
	if len(warnings) > 0 {
		t.Errorf("got warnings %q", warnings)
	}
	// Both bumps and the new dependency land in importers. packages and
	// snapshots are the union of onto and patch, so the replaced versions are
	// kept: onto still has prettier@3.8.0, and patch still has typescript@7.0.0.
	want := envDoc + `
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
`
	if got != want {
		t.Errorf("got:\n%s\nwant:\n%s", got, want)
	}
}

func TestPatchRemoval(t *testing.T) {
	patch := replace(t, patchBaseLock, "      prettier:\n        specifier: 3.8.0\n        version: 3.8.0\n", "")
	// onto has the same value as patch-base, so the removal applies.
	if got, _ := merge(t, patchBaseLock, patchBaseLock, patch); strings.Contains(got, "      prettier:") {
		t.Errorf("removed dependency kept in:\n%s", got)
	}
	// onto changed the value, so it is kept.
	onto := replace(t, patchBaseLock, "specifier: 3.8.0\n        version: 3.8.0", "specifier: 3.8.3\n        version: 3.8.3")
	if got, _ := merge(t, onto, patchBaseLock, patch); !strings.Contains(got, "      prettier:\n        specifier: 3.8.3\n        version: 3.8.3\n") {
		t.Errorf("onto's dependency dropped in:\n%s", got)
	}
}

func TestUnclearVersion(t *testing.T) {
	bump := func(version string) string {
		return replace(t, patchBaseLock, "specifier: ^4.4.0\n        version: 4.4.0", "specifier: ^"+version+"\n        version: "+version)
	}
	// patch changed debug from 4.4.0 to 4.4.3, but onto has 4.4.2.
	got, warnings := merge(t, bump("4.4.2"), patchBaseLock, bump("4.4.3"))
	if !strings.Contains(got, "specifier: ^4.4.3\n        version: 4.4.3") {
		t.Errorf("highest version not picked in:\n%s", got)
	}
	want := []string{
		"importers > seed/app > dependencies > debug: patch changed specifier: ^4.4.0, version: 4.4.0 to specifier: ^4.4.3, version: 4.4.3, but onto has specifier: ^4.4.2, version: 4.4.2; picked specifier: ^4.4.3, version: 4.4.3",
	}
	if !slices.Equal(warnings, want) {
		t.Errorf("got warnings %q, want %q", warnings, want)
	}
}

func TestNewImporter(t *testing.T) {
	patch := replace(t, patchBaseLock, "\n\npackages:\n\n  debug", "\n\n  seed/lib: {}\n\npackages:\n\n  debug")
	onto := replace(t, patchBaseLock, "\n  seed/app:", "\n  seed/aaa: {}\n\n  seed/app:")
	got, _ := merge(t, onto, patchBaseLock, patch)
	for _, want := range []string{
		"\n  seed/aaa: {}\n\n  seed/app:\n",
		"        version: 4.4.0\n\n  seed/lib: {}\n\npackages:\n\n  debug",
	} {
		if !strings.Contains(got, want) {
			t.Errorf("missing %q in:\n%s", want, got)
		}
	}
}

func TestFillEmptyImporter(t *testing.T) {
	empty := replace(t, patchBaseLock, "  seed/app:\n    dependencies:\n      debug:\n        specifier: ^4.4.0\n        version: 4.4.0\n", "  seed/app: {}\n")
	if got, _ := merge(t, empty, empty, patchBaseLock); got != patchBaseLock {
		t.Errorf("got:\n%s\nwant:\n%s", got, patchBaseLock)
	}
}

func TestPackageConflict(t *testing.T) {
	change := func(integrity string) string {
		return replace(t, patchBaseLock, "sha512-debug440", integrity)
	}
	_, _, err := mergePnpmLock([]byte(change("sha512-onto")), []byte(patchBaseLock), []byte(change("sha512-patch")))
	if err == nil || !strings.Contains(err.Error(), "conflicting packages > debug@4.4.0") {
		t.Errorf("got error %v, want a package conflict", err)
	}
	// Only one side changed it from patch-base, so that side wins.
	if got, _ := merge(t, patchBaseLock, patchBaseLock, change("sha512-patch")); !strings.Contains(got, "sha512-patch") {
		t.Errorf("patch's change dropped in:\n%s", got)
	}
}

func TestLockfileVersionDiffers(t *testing.T) {
	version := func(v string) string {
		return replace(t, patchBaseLock, "---\nlockfileVersion: '9.0'\n\nsettings", "---\nlockfileVersion: '"+v+"'\n\nsettings")
	}
	for _, tt := range []struct {
		name, onto, patch, want string
	}{
		{"both changed", version("9.1"), version("10.0"), "(onto: '9.1', patch-base: '9.0', patch: '10.0')"},
		// A clean change of patch is not applied either, since the entries
		// of different lockfile versions cannot be merged.
		{"only patch changed", patchBaseLock, version("10.0"), "(onto: '9.0', patch-base: '9.0', patch: '10.0')"},
	} {
		t.Run(tt.name, func(t *testing.T) {
			_, _, err := mergePnpmLock([]byte(tt.onto), []byte(patchBaseLock), []byte(tt.patch))
			want := "lockfileVersion differs " + tt.want + ", run `pnpm install` to regenerate pnpm-lock.yaml instead"
			if err == nil || err.Error() != want {
				t.Errorf("got error %v, want %q", err, want)
			}
		})
	}
}

func TestUntestedLockfileVersion(t *testing.T) {
	// Both documents move to 10.0, but the warning is only printed once.
	lock := strings.ReplaceAll(patchBaseLock, "lockfileVersion: '9.0'", "lockfileVersion: '10.0'")
	got, warnings := merge(t, lock, lock, lock)
	if got != lock {
		t.Errorf("got:\n%s\nwant:\n%s", got, lock)
	}
	want := []string{
		"lockfileVersion 10.0 is not tested, this driver is tested with lockfileVersion 9.0 and older; double-check the merged pnpm-lock.yaml",
	}
	if !slices.Equal(warnings, want) {
		t.Errorf("got warnings %q, want %q", warnings, want)
	}
	if _, warnings := merge(t, patchBaseLock, patchBaseLock, patchBaseLock); len(warnings) > 0 {
		t.Errorf("got warnings %q for a tested version", warnings)
	}
}

func TestIsTestedLockfileVersion(t *testing.T) {
	for version, want := range map[string]bool{
		"6.0":  true,
		"9":    true,
		"9.0":  true,
		"9.1":  false,
		"10.0": false,
		"next": false,
	} {
		if got := isTestedLockfileVersion(version); got != want {
			t.Errorf("isTestedLockfileVersion(%q) = %v, want %v", version, got, want)
		}
	}
}

func TestAlignDocumentsFromEnd(t *testing.T) {
	// Only patch has the env document of pnpm itself.
	workspace := patchBaseLock[len(envDoc)+1:]
	if got, _ := merge(t, workspace, workspace, patchBaseLock); got != patchBaseLock {
		t.Errorf("got:\n%s\nwant:\n%s", got, patchBaseLock)
	}
}

func TestNoPatchBase(t *testing.T) {
	if got, _ := merge(t, patchBaseLock, "", patchBaseLock); got != patchBaseLock {
		t.Errorf("got:\n%s\nwant:\n%s", got, patchBaseLock)
	}
}

func TestParseKey(t *testing.T) {
	for line, want := range map[string]string{
		"  '@scope/pkg@1.0.0':":          "@scope/pkg@1.0.0",
		"  'it''s': 1":                   "it's",
		`  "a\"b": 1`:                    `a"b`,
		"  debug@4.4.0: {}":              "debug@4.4.0",
		"  foo@https://x.test/a.tgz:":    "foo@https://x.test/a.tgz",
		"lockfileVersion: '9.0'":         "lockfileVersion",
		"    resolution: {integrity: x}": "resolution",
	} {
		if got := parseKey(line); got != want {
			t.Errorf("parseKey(%q) = %q, want %q", line, got, want)
		}
	}
}

func TestCompareVersions(t *testing.T) {
	for _, tt := range []struct {
		a, b string
		want int
		ok   bool
	}{
		{"1.2.3", "1.10.0", -1, true},
		{"1.0.0-rc.1", "1.0.0", -1, true},
		{"1.0.0-rc.2", "1.0.0-rc.10", -1, true},
		{"1.0.0-alpha", "1.0.0-1", 1, true},
		{"2.3.0(@bufbuild/protobuf@2.17.0)", "2.3.0", 0, true},
		{"link:../a", "1.0.0", 0, false},
	} {
		if got, ok := compareVersions(tt.a, tt.b); got != tt.want || ok != tt.ok {
			t.Errorf("compareVersions(%q, %q) = %d, %v, want %d, %v", tt.a, tt.b, got, ok, tt.want, tt.ok)
		}
	}
}
