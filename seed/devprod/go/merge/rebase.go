package main

import (
	"errors"
	"fmt"
	"log"
	"slices"
)

// rebase applies the changes from patchBase to patch onto onto, one map of
// entries at a time.
//
// Every value is an entry on its own: patch changing the value of a key is
// the removal of its patch-base value and the addition of its patch value.
// The final entries start as onto's. An entry removed by patch is dropped
// from them only if onto has the same value, and an entry added by patch is
// added next to whatever onto has. The changes from merge-base to patch-base
// are never applied, since onto already carries them.
//
// A key is only left with several values when patch cannot be applied
// cleanly, e.g. patch changed v1 to v3 while onto has v2. Such a key is
// deduplicated with dedup, which returns false if the values cannot be
// reconciled, and a warning names the value it picked. A nil dedup treats
// every such key as a conflict. Conflicts are appended to errs.
func rebase[K comparable, V comparable](
	errs *[]error,
	kind string,
	onto, patchBase, patch map[K]V,
	dedup func(key K, values []V) (V, bool),
) map[K]V {
	describe := func(m map[K]V, key K) string {
		if value, ok := m[key]; ok {
			return fmt.Sprint(value)
		}
		return "(none)"
	}

	final := map[K][]V{}
	for key, value := range onto {
		final[key] = []V{value}
	}
	for key, value := range patchBase {
		if patched, ok := patch[key]; ok && patched == value {
			continue
		}
		final[key] = slices.DeleteFunc(final[key], func(v V) bool { return v == value })
	}
	for key, value := range patch {
		if base, ok := patchBase[key]; ok && base == value {
			continue
		}
		if !slices.Contains(final[key], value) {
			final[key] = append(final[key], value)
		}
	}

	result := map[K]V{}
	conflicts := []string{}
	warnings := []string{}
	for key, values := range final {
		switch len(values) {
		case 0:
		case 1:
			result[key] = values[0]
		default:
			unclear := fmt.Sprintf("%s %v: patch changed %s to %s, but onto has %s",
				kind, key, describe(patchBase, key), describe(patch, key), describe(onto, key))
			if dedup != nil {
				if value, ok := dedup(key, values); ok {
					result[key] = value
					warnings = append(warnings, fmt.Sprintf("%s; picked %v", unclear, value))
					continue
				}
			}
			conflicts = append(conflicts, "conflicting "+unclear)
		}
	}
	slices.Sort(warnings)
	for _, warning := range warnings {
		log.Printf("warning: %s", warning)
	}
	slices.Sort(conflicts)
	for _, conflict := range conflicts {
		*errs = append(*errs, errors.New(conflict))
	}
	return result
}

// maxBy returns the greatest of values, keeping the original string unlike
// [semver.Max], which would drop +incompatible.
func maxBy(values []string, compare func(a, b string) int) string {
	return slices.MaxFunc(values, compare)
}
