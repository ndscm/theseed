package main

import (
	"cmp"
	"errors"
	"fmt"
	"go/version"
	"maps"
	"reflect"
	"slices"

	"golang.org/x/mod/modfile"
	"golang.org/x/mod/module"
	"golang.org/x/mod/semver"
)

type requirement struct {
	version  string
	indirect bool
}

func (r requirement) String() string {
	if r.indirect {
		return r.version + " // indirect"
	}
	return r.version
}

type replacement struct {
	old module.Version
	new module.Version
}

func (r replacement) String() string {
	return r.new.String()
}

type retraction struct {
	interval  modfile.VersionInterval
	rationale string
}

// directives is a go.mod reduced to maps keyed by the identity of each
// directive, so that the three versions can be compared key by key.
type directives struct {
	// scalar holds the module, deprecated, go and toolchain directives.
	scalar  map[string]string
	godebug map[string]string
	require map[string]requirement
	exclude map[string]module.Version
	replace map[string]replacement
	retract map[string]retraction
	tool    map[string]struct{}
	ignore  map[string]struct{}
}

func collect(f *modfile.File) directives {
	d := directives{
		scalar:  map[string]string{},
		godebug: map[string]string{},
		require: map[string]requirement{},
		exclude: map[string]module.Version{},
		replace: map[string]replacement{},
		retract: map[string]retraction{},
		tool:    map[string]struct{}{},
		ignore:  map[string]struct{}{},
	}
	if f == nil {
		return d
	}
	if f.Module != nil {
		if f.Module.Mod.Path != "" {
			d.scalar["module"] = f.Module.Mod.Path
		}
		if f.Module.Deprecated != "" {
			d.scalar["deprecated"] = f.Module.Deprecated
		}
	}
	if f.Go != nil && f.Go.Version != "" {
		d.scalar["go"] = f.Go.Version
	}
	if f.Toolchain != nil && f.Toolchain.Name != "" {
		d.scalar["toolchain"] = f.Toolchain.Name
	}
	for _, g := range f.Godebug {
		d.godebug[g.Key] = g.Value
	}
	for _, r := range f.Require {
		d.require[r.Mod.Path] = requirement{r.Mod.Version, r.Indirect}
	}
	for _, e := range f.Exclude {
		d.exclude[e.Mod.String()] = e.Mod
	}
	for _, r := range f.Replace {
		d.replace[r.Old.String()] = replacement{r.Old, r.New}
	}
	for _, r := range f.Retract {
		key := r.Low
		if r.Low != r.High {
			key = fmt.Sprintf("[%s, %s]", r.Low, r.High)
		}
		d.retract[key] = retraction{r.VersionInterval, r.Rationale}
	}
	for _, t := range f.Tool {
		d.tool[t.Path] = struct{}{}
	}
	for _, i := range f.Ignore {
		d.ignore[i.Path] = struct{}{}
	}
	return d
}

// rebaseDirectives applies the changes from patchBase to patch onto onto (see
// rebase), then deduplicates directives left with several values: the higher
// version wins for requirements, replacements of the same module and the go
// and toolchain lines, and a requirement is direct if any value is. Anything
// else is reported as a conflict.
func rebaseDirectives(onto, patchBase, patch directives) (directives, error) {
	var errs []error
	final := directives{
		scalar:  rebase(&errs, "directive", onto.scalar, patchBase.scalar, patch.scalar, dedupScalar),
		godebug: rebase(&errs, "godebug", onto.godebug, patchBase.godebug, patch.godebug, nil),
		require: rebase(&errs, "require", onto.require, patchBase.require, patch.require, dedupRequire),
		exclude: rebase(&errs, "exclude", onto.exclude, patchBase.exclude, patch.exclude, nil),
		replace: rebase(&errs, "replace", onto.replace, patchBase.replace, patch.replace, dedupReplace),
		retract: rebase(&errs, "retract", onto.retract, patchBase.retract, patch.retract, nil),
		tool:    rebase(&errs, "tool", onto.tool, patchBase.tool, patch.tool, nil),
		ignore:  rebase(&errs, "ignore", onto.ignore, patchBase.ignore, patch.ignore, nil),
	}
	return final, errors.Join(errs...)
}

func dedupScalar(key string, values []string) (string, bool) {
	switch key {
	case "go":
		return maxBy(values, func(a, b string) int { return version.Compare("go"+a, "go"+b) }), true
	case "toolchain":
		return maxBy(values, version.Compare), true
	}
	return "", false
}

func dedupRequire(key string, values []requirement) (requirement, bool) {
	final := requirement{indirect: true}
	versions := []string{}
	for _, r := range values {
		versions = append(versions, r.version)
		final.indirect = final.indirect && r.indirect
	}
	final.version = maxBy(versions, semver.Compare)
	return final, true
}

func dedupReplace(key string, values []replacement) (replacement, bool) {
	versions := []string{}
	for _, r := range values {
		if r.new.Path != values[0].new.Path || r.new.Version == "" {
			return replacement{}, false
		}
		versions = append(versions, r.new.Version)
	}
	final := values[0]
	final.new.Version = maxBy(versions, semver.Compare)
	return final, true
}

// diff calls set for each key added or changed from onto to final, and drop
// for each key removed, in sorted key order.
func diff[V comparable](errs *[]error, onto, final map[string]V, set, drop func(key string, value V) error) {
	keys := slices.Sorted(maps.Keys(onto))
	keys = append(keys, slices.Sorted(maps.Keys(final))...)
	slices.Sort(keys)
	for _, key := range slices.Compact(keys) {
		o, inOnto := onto[key]
		m, inFinal := final[key]
		switch {
		case inOnto == inFinal && o == m:
		case !inFinal:
			*errs = append(*errs, drop(key, o))
		default:
			*errs = append(*errs, set(key, m))
		}
	}
}

// applyDirectives edits f, whose directives are onto, to have the final
// directives instead.
func applyDirectives(f *modfile.File, onto, final directives) error {
	if final.scalar["deprecated"] != onto.scalar["deprecated"] {
		return errors.New("cannot change the module deprecation")
	}
	if v, ok := final.scalar["module"]; v != onto.scalar["module"] {
		if !ok {
			return errors.New("cannot drop the module directive")
		}
		if err := f.AddModuleStmt(v); err != nil {
			return err
		}
	}
	if v, ok := final.scalar["go"]; v != onto.scalar["go"] {
		if !ok {
			f.DropGoStmt()
		} else if err := f.AddGoStmt(v); err != nil {
			return err
		}
	}
	if v, ok := final.scalar["toolchain"]; v != onto.scalar["toolchain"] {
		if !ok {
			f.DropToolchainStmt()
		} else if err := f.AddToolchainStmt(v); err != nil {
			return err
		}
	}

	var errs []error
	diff(&errs, onto.godebug, final.godebug,
		func(key, value string) error { return f.AddGodebug(key, value) },
		func(key, _ string) error { return f.DropGodebug(key) })

	// SetRequireSeparateIndirect updates versions and indirect markers the
	// same way `go mod tidy` does, keeping the other comments.
	var reqs []*modfile.Require
	for _, path := range slices.Sorted(maps.Keys(final.require)) {
		r := final.require[path]
		reqs = append(reqs, &modfile.Require{
			Mod:      module.Version{Path: path, Version: r.version},
			Indirect: r.indirect,
		})
	}
	f.SetRequireSeparateIndirect(reqs)

	diff(&errs, onto.exclude, final.exclude,
		func(_ string, mod module.Version) error { return f.AddExclude(mod.Path, mod.Version) },
		func(_ string, mod module.Version) error { return f.DropExclude(mod.Path, mod.Version) })

	// Adding an unversioned replacement overwrites the versioned ones of the
	// same path, so rewrite every replacement of a changed path, unversioned
	// first.
	changed := map[string]bool{}
	diff(&errs, onto.replace, final.replace,
		func(_ string, r replacement) error { changed[r.old.Path] = true; return nil },
		func(_ string, r replacement) error { changed[r.old.Path] = true; return nil })
	var replaces []replacement
	for _, r := range final.replace {
		if changed[r.old.Path] {
			replaces = append(replaces, r)
		}
	}
	slices.SortFunc(replaces, func(a, b replacement) int {
		return cmp.Or(cmp.Compare(a.old.Path, b.old.Path), cmp.Compare(a.old.Version, b.old.Version))
	})
	for _, r := range onto.replace {
		if _, ok := final.replace[r.old.String()]; !ok {
			errs = append(errs, f.DropReplace(r.old.Path, r.old.Version))
		}
	}
	for _, r := range replaces {
		errs = append(errs, f.AddReplace(r.old.Path, r.old.Version, r.new.Path, r.new.Version))
	}

	diff(&errs, onto.retract, final.retract,
		func(_ string, r retraction) error {
			// Drop first, so that a changed rationale replaces the old one.
			if err := f.DropRetract(r.interval); err != nil {
				return err
			}
			return f.AddRetract(r.interval, r.rationale)
		},
		func(_ string, r retraction) error { return f.DropRetract(r.interval) })
	diff(&errs, onto.tool, final.tool,
		func(path string, _ struct{}) error { return f.AddTool(path) },
		func(path string, _ struct{}) error { return f.DropTool(path) })
	diff(&errs, onto.ignore, final.ignore,
		func(path string, _ struct{}) error { return f.AddIgnore(path) },
		func(path string, _ struct{}) error { return f.DropIgnore(path) })

	f.Cleanup()
	return errors.Join(errs...)
}

// mergeGoMod applies the changes from patchBase to patch onto onto directive
// by directive (see rebaseDirectives), then applies the result onto onto's
// file, so that the layout and comments of onto are preserved. patchBase is
// nil if patch added the file.
func mergeGoMod(onto, patchBase, patch []byte) ([]byte, error) {
	ontoFile, err := modfile.Parse("onto/go.mod", onto, nil)
	if err != nil {
		return nil, err
	}
	var patchBaseFile *modfile.File
	if patchBase != nil {
		if patchBaseFile, err = modfile.Parse("patch-base/go.mod", patchBase, nil); err != nil {
			return nil, err
		}
	}
	patchFile, err := modfile.Parse("patch/go.mod", patch, nil)
	if err != nil {
		return nil, err
	}

	ontoDirectives := collect(ontoFile)
	final, err := rebaseDirectives(ontoDirectives, collect(patchBaseFile), collect(patchFile))
	if err != nil {
		return nil, err
	}
	if err := applyDirectives(ontoFile, ontoDirectives, final); err != nil {
		return nil, err
	}
	out, err := ontoFile.Format()
	if err != nil {
		return nil, err
	}

	// Make sure the edited file says exactly what was merged.
	result, err := modfile.Parse("final/go.mod", out, nil)
	if err != nil {
		return nil, err
	}
	if !reflect.DeepEqual(collect(result), final) {
		return nil, errors.New("merged go.mod does not match the expected result")
	}
	return out, nil
}
