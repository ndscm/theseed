package main

import (
	"bytes"
	"log"
	"os"
	"strings"
	"testing"
)

const patchBaseGoMod = `module example.com/x

go 1.25.0

tool example.com/t

// local override
replace example.com/r => ./r

require (
	example.com/a v1.0.0
	example.com/c v1.0.0
)

require example.com/b v1.0.0 // indirect
`

func TestMergeGoMod(t *testing.T) {
	onto := `module example.com/x

go 1.26.0

tool example.com/t

// local override
replace example.com/r => ./r

require example.com/a v1.2.0 // keep me

require (
	example.com/b v1.0.0 // indirect
	example.com/d v1.0.0 // indirect
)
`
	patch := `module example.com/x

go 1.27.0

toolchain go1.27.1

tool example.com/t

// local override
replace example.com/r => ./r

require (
	example.com/a v1.1.0
	example.com/c v1.0.0
	example.com/d v1.1.0
	example.com/f v1.0.0-rc.1
	example.com/g v2.0.0+incompatible
)

require (
	example.com/b v1.3.0 // indirect
	example.com/e v0.0.0-20240101000000-abcdefabcdef // indirect
)

// broken release
retract v0.9.0
`
	// a: both bumped, the higher version wins and onto's comment is kept.
	// b: only patch bumped it.
	// c: onto dropped it and patch left it unchanged.
	// d: both added it, the higher version wins and direct wins over indirect.
	// e, f, g, toolchain, retract: only patch added them.
	// go: both bumped it, the higher version wins.
	want := `module example.com/x

go 1.27.0

toolchain go1.27.1

tool example.com/t

// local override
replace example.com/r => ./r

require example.com/a v1.2.0 // keep me

require (
	example.com/d v1.1.0
	example.com/f v1.0.0-rc.1
	example.com/g v2.0.0+incompatible
)

require (
	example.com/b v1.3.0 // indirect
	example.com/e v0.0.0-20240101000000-abcdefabcdef // indirect
)

// broken release
retract v0.9.0
`
	got, err := mergeGoMod([]byte(onto), []byte(patchBaseGoMod), []byte(patch))
	if err != nil {
		t.Fatal(err)
	}
	if string(got) != want {
		t.Errorf("got:\n%s\nwant:\n%s", got, want)
	}
}

func TestMergeGoModReplace(t *testing.T) {
	onto := strings.Replace(patchBaseGoMod, "replace example.com/r => ./r", "replace example.com/r v1.0.0 => example.com/r2 v1.1.0", 1)
	patch := strings.Replace(patchBaseGoMod, "replace example.com/r => ./r", "replace example.com/r => ./r\n\nreplace example.com/s => example.com/s2 v1.0.0", 1)
	got, err := mergeGoMod([]byte(onto), []byte(patchBaseGoMod), []byte(patch))
	if err != nil {
		t.Fatal(err)
	}
	for _, line := range []string{
		"replace example.com/r v1.0.0 => example.com/r2 v1.1.0",
		"replace example.com/s => example.com/s2 v1.0.0",
	} {
		if !strings.Contains(string(got), line) {
			t.Errorf("missing %q in:\n%s", line, got)
		}
	}
	if strings.Contains(string(got), "=> ./r") {
		t.Errorf("dropped replacement kept in:\n%s", got)
	}
}

func TestMergeGoModPatchRemoval(t *testing.T) {
	patch := strings.Replace(patchBaseGoMod, "\texample.com/c v1.0.0\n", "", 1)
	// onto has the same value as patch-base, so the removal applies.
	got, err := mergeGoMod([]byte(patchBaseGoMod), []byte(patchBaseGoMod), []byte(patch))
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(got), "example.com/c") {
		t.Errorf("removed requirement kept in:\n%s", got)
	}
	// onto changed the value, so it is kept.
	onto := strings.Replace(patchBaseGoMod, "example.com/c v1.0.0", "example.com/c v1.1.0", 1)
	got, err = mergeGoMod([]byte(onto), []byte(patchBaseGoMod), []byte(patch))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(got), "example.com/c v1.1.0") {
		t.Errorf("onto's requirement dropped in:\n%s", got)
	}
}

func TestMergeGoModConflict(t *testing.T) {
	onto := strings.Replace(patchBaseGoMod, "=> ./r", "=> ./r1", 1)
	patch := strings.Replace(patchBaseGoMod, "=> ./r", "=> ./r2", 1)
	_, err := mergeGoMod([]byte(onto), []byte(patchBaseGoMod), []byte(patch))
	if err == nil || !strings.Contains(err.Error(), "conflicting replace example.com/r") {
		t.Errorf("got error %v, want a replace conflict", err)
	}
}

func TestMergeGoModNoPatchBase(t *testing.T) {
	onto := strings.Replace(patchBaseGoMod, "example.com/a v1.0.0", "example.com/a v1.1.0", 1)
	got, err := mergeGoMod([]byte(onto), nil, []byte(patchBaseGoMod))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(got), "example.com/a v1.1.0") {
		t.Errorf("higher version not kept in:\n%s", got)
	}
}

func TestMergeGoSum(t *testing.T) {
	onto := "example.com/a v1.2.0 h1:A2\nexample.com/a v1.0.0 h1:A\nexample.com/a v1.0.0/go.mod h1:AM\nexample.com/c v1.0.0 h1:C\nexample.com/d v1.0.0 h1:D\n"
	// patch has e v1.0.0, which onto dropped. patch may have relied on it
	// since patch-base, so it is kept even though patch never added it.
	patch := "example.com/a v1.1.0 h1:A1\nexample.com/a v1.0.0 h1:A\nexample.com/a v1.0.0/go.mod h1:AM\nexample.com/a v1.0.0-rc.1 h1:Arc\nexample.com/e v1.0.0 h1:E\n"
	want := `example.com/a v1.0.0-rc.1 h1:Arc
example.com/a v1.0.0 h1:A
example.com/a v1.0.0/go.mod h1:AM
example.com/a v1.1.0 h1:A1
example.com/a v1.2.0 h1:A2
example.com/c v1.0.0 h1:C
example.com/d v1.0.0 h1:D
example.com/e v1.0.0 h1:E
`
	got, err := mergeGoSum([]byte(onto), []byte(patch))
	if err != nil {
		t.Fatal(err)
	}
	if string(got) != want {
		t.Errorf("got:\n%s\nwant:\n%s", got, want)
	}
}

func TestMergeGoSumConflict(t *testing.T) {
	_, err := mergeGoSum([]byte("example.com/a v1.0.0 h1:A\n"), []byte("example.com/a v1.0.0 h1:B\n"))
	if err == nil || !strings.Contains(err.Error(), "conflicting go.sum hashes") {
		t.Errorf("got error %v, want a hash conflict", err)
	}
}

func TestMergeGoModUnclearVersion(t *testing.T) {
	var logs bytes.Buffer
	flags := log.Flags()
	log.SetOutput(&logs)
	log.SetFlags(0)
	t.Cleanup(func() {
		log.SetOutput(os.Stderr)
		log.SetFlags(flags)
	})

	// patch changed a from v1.0.0 to v1.3.0, but onto has v1.2.0.
	onto := strings.Replace(patchBaseGoMod, "example.com/a v1.0.0", "example.com/a v1.2.0", 1)
	patch := strings.Replace(patchBaseGoMod, "example.com/a v1.0.0", "example.com/a v1.3.0", 1)
	got, err := mergeGoMod([]byte(onto), []byte(patchBaseGoMod), []byte(patch))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(got), "example.com/a v1.3.0") {
		t.Errorf("highest version not picked in:\n%s", got)
	}
	want := "warning: require example.com/a: patch changed v1.0.0 to v1.3.0, but onto has v1.2.0; picked v1.3.0\n"
	if logs.String() != want {
		t.Errorf("got log %q, want %q", logs.String(), want)
	}
}
