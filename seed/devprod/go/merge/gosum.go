package main

import (
	"bytes"
	"errors"
	"fmt"
	"maps"
	"slices"
	"strings"

	"golang.org/x/mod/module"
)

func parseGoSum(data []byte) (map[module.Version]string, error) {
	hashes := map[module.Version]string{}
	for line := range strings.Lines(string(data)) {
		fields := strings.Fields(line)
		if len(fields) == 0 {
			continue
		}
		if len(fields) != 3 {
			return nil, fmt.Errorf("malformed go.sum line: %q", line)
		}
		mod := module.Version{Path: fields[0], Version: fields[1]}
		if prev, ok := hashes[mod]; ok && prev != fields[2] {
			return nil, fmt.Errorf("conflicting go.sum hashes for %s %s", mod.Path, mod.Version)
		}
		hashes[mod] = fields[2]
	}
	return hashes, nil
}

// mergeGoSum merges go.sum as the union of onto and patch, sorted the way
// `go mod tidy` writes it. Unlike go.mod, the changes from patch-base to patch
// are not applied, and patch-base is not read at all.
//
// Applying the changes of patch would risk missing checksums. A go.sum must
// hold the checksum of every module the build needs, but the diff of a patch
// only shows the lines it changed, not the lines it relies on that already
// existed in patch-base. If onto dropped such a line while patch starts to
// depend on it, the patch has nothing to add, and the merged go.sum misses the
// checksum. For example, patch-base requires x as an indirect dependency, onto
// stops using x and tidies its lines away, and patch turns x into a direct
// dependency: the merged go.mod requires x, but the go.sum of patch only
// changed its go.mod, so its checksums are lost. Applying the removals of patch
// is riskier still: patch dropping a checksum it no longer needs says nothing
// about whether onto needs it.
//
// The union keeps every checksum that either side needs. An extra checksum is
// harmless and gets pruned by the next `go mod tidy`, while a missing one
// breaks the build until `go mod tidy` fetches it again.
//
// The same module version left with different hashes is never merged: it
// indicates tampering or a corrupted go.sum, not a merge conflict.
func mergeGoSum(onto, patch []byte) ([]byte, error) {
	ontoHashes, err := parseGoSum(onto)
	if err != nil {
		return nil, err
	}
	patchHashes, err := parseGoSum(patch)
	if err != nil {
		return nil, err
	}

	// Without a patch-base, every line of patch is an addition, so rebase
	// returns the union.
	var errs []error
	hashes := rebase(&errs, "go.sum hashes for", ontoHashes, nil, patchHashes, nil)
	if err := errors.Join(errs...); err != nil {
		return nil, err
	}

	mods := slices.Collect(maps.Keys(hashes))
	module.Sort(mods)
	buf := bytes.Buffer{}
	for _, mod := range mods {
		buf.WriteString(mod.Path)
		buf.WriteByte(' ')
		buf.WriteString(mod.Version)
		buf.WriteByte(' ')
		buf.WriteString(hashes[mod])
		buf.WriteByte('\n')
	}
	return buf.Bytes(), nil
}
