package main

import (
	"errors"
	"fmt"
	"maps"
	"regexp"
	"slices"
	"strconv"
	"strings"
)

// unionSections are merged as the union of onto and patch instead of applying
// the changes of patch, see mergeUnion.
var unionSections = map[string]bool{
	"packages":  true,
	"snapshots": true,
}

// entryDepths is the path length of an entry in each section, e.g. an
// importers entry is importers > importer > field > dependency. Deeper lines
// belong to the entry. A shallower line without children, e.g.
// `publishDirectory: dist`, is an entry on its own.
var entryDepths = map[string]int{
	"catalogs":  3,
	"importers": 4,
}

const defaultEntryDepth = 2

// entry is a leaf of the lockfile, kept as the exact lines pnpm wrote.
type entry struct {
	path  []string
	lines []string
}

func (e *entry) text() string {
	if e == nil {
		return ""
	}
	return strings.Join(e.lines, "\n")
}

// same reports whether e and other are both missing or have the same text.
// Like text, it may be called on a nil entry.
func (e *entry) same(other *entry) bool {
	return (e == nil) == (other == nil) && e.text() == other.text()
}

func (e *entry) String() string {
	if e == nil {
		return "(none)"
	}
	if len(e.lines) == 1 {
		return strings.TrimSpace(e.lines[0])
	}
	values := []string{}
	for _, line := range e.lines[1:] {
		values = append(values, strings.TrimSpace(line))
	}
	return strings.Join(values, ", ")
}

// document is one YAML document of the lockfile, reduced to its entries.
type document struct {
	// entries by pathKey of their path.
	entries map[string]*entry

	// headers is the line of each mapping above the entries, by pathKey of
	// its path.
	headers map[string]string

	// sections are the top-level keys in their original order, which is not
	// lexical.
	sections []string

	// spaced are the top-level sections whose children are separated by
	// blank lines.
	spaced map[string]bool
}

func newDocument() *document {
	return &document{
		entries: map[string]*entry{},
		headers: map[string]string{},
		spaced:  map[string]bool{},
	}
}

func pathKey(path []string) string {
	return strings.Join(path, "\x00")
}

func indentOf(line string) int {
	return len(line) - len(strings.TrimLeft(line, " "))
}

// parseKey returns the unquoted key of a `key: value` or `key:` line.
func parseKey(line string) string {
	text := strings.TrimLeft(line, " ")
	switch {
	case strings.HasPrefix(text, "'"):
		key := strings.Builder{}
		for i := 1; i < len(text); i++ {
			if text[i] == '\'' {
				if i+1 >= len(text) || text[i+1] != '\'' {
					break
				}
				i++
			}
			key.WriteByte(text[i])
		}
		return key.String()
	case strings.HasPrefix(text, `"`):
		for i := 1; i < len(text); i++ {
			if text[i] == '\\' {
				i++
				continue
			}
			if text[i] == '"' {
				if key, err := strconv.Unquote(text[:i+1]); err == nil {
					return key
				}
				break
			}
		}
	}
	for i := 0; i < len(text); i++ {
		if text[i] == ':' && (i+1 == len(text) || text[i+1] == ' ') {
			return text[:i]
		}
	}
	return text
}

// frame is a mapping parseDocument is inside of while reading the lines below
// its header: the indent of the header line and the path of the mapping.
type frame struct {
	indent int
	path   []string
}

func parseDocument(lines []string) *document {
	doc := newDocument()
	stack := []frame{}
	current := (*entry)(nil)
	currentIndent := 0
	for i, line := range lines {
		if strings.TrimSpace(line) == "" {
			continue
		}
		indent := indentOf(line)
		if current != nil && indent > currentIndent {
			current.lines = append(current.lines, line)
			continue
		}
		current = nil
		for len(stack) > 0 && stack[len(stack)-1].indent >= indent {
			stack = stack[:len(stack)-1]
		}
		path := []string{}
		if len(stack) > 0 {
			path = slices.Clone(stack[len(stack)-1].path)
		}
		path = append(path, parseKey(line))
		section := path[0]
		if len(path) == 1 {
			doc.sections = append(doc.sections, section)
			if i+1 < len(lines) && lines[i+1] == "" {
				doc.spaced[section] = true
			}
		}
		next := i + 1
		for next < len(lines) && strings.TrimSpace(lines[next]) == "" {
			next++
		}
		hasChildren := next < len(lines) && indentOf(lines[next]) > indent
		depth, ok := entryDepths[section]
		if !ok {
			depth = defaultEntryDepth
		}
		if !hasChildren || len(path) >= depth {
			current = &entry{path: path, lines: []string{line}}
			currentIndent = indent
			doc.entries[pathKey(path)] = current
		} else {
			doc.headers[pathKey(path)] = line
			stack = append(stack, frame{indent, path})
		}
	}
	return doc
}

// node is a point in the tree formatDocument builds from the entries of a
// document: either an entry, or a mapping of the nodes below it.
type node struct {
	path     []string
	entry    *entry
	children map[string]*node
}

// emitNode appends the lines of n to out: the lines of its entry, or the
// header of its mapping followed by its children. spaced separates the
// children by blank lines.
func emitNode(out []string, doc *document, n *node, spaced bool) ([]string, error) {
	if n.entry != nil {
		return append(out, n.entry.lines...), nil
	}
	header, ok := doc.headers[pathKey(n.path)]
	if !ok {
		return nil, fmt.Errorf("missing header for %s", strings.Join(n.path, " > "))
	}
	out = append(out, header)
	// pnpm sorts every mapping below the top level by plain string order.
	for _, key := range slices.Sorted(maps.Keys(n.children)) {
		if spaced {
			out = append(out, "")
		}
		var err error
		if out, err = emitNode(out, doc, n.children[key], false); err != nil {
			return nil, err
		}
	}
	return out, nil
}

func formatDocument(doc *document) (string, error) {
	root := &node{children: map[string]*node{}}
	for _, e := range doc.entries {
		n := root
		for _, key := range e.path {
			child, ok := n.children[key]
			if !ok {
				child = &node{path: append(slices.Clone(n.path), key), children: map[string]*node{}}
				n.children[key] = child
			}
			n = child
		}
		n.entry = e
	}

	out := []string{}
	first := true
	for _, section := range doc.sections {
		n, ok := root.children[section]
		if !ok {
			continue
		}
		if !first {
			out = append(out, "")
		}
		first = false
		var err error
		if out, err = emitNode(out, doc, n, doc.spaced[section]); err != nil {
			return "", err
		}
	}
	return strings.Join(out, "\n") + "\n", nil
}

// splitDocuments splits a lockfile into its `---` separated YAML documents.
func splitDocuments(text string) (marked bool, docs [][]string) {
	lines := strings.Split(text, "\n")
	if len(lines) > 0 && lines[len(lines)-1] == "" {
		lines = lines[:len(lines)-1]
	}
	for _, line := range lines {
		if line == "---" {
			marked = true
			docs = append(docs, []string{})
			continue
		}
		if len(docs) == 0 {
			docs = append(docs, []string{})
		}
		docs[len(docs)-1] = append(docs[len(docs)-1], line)
	}
	return marked, docs
}

// mergeOrder keeps the order of a, inserting the keys only in b right after
// the key they follow in b.
func mergeOrder(a, b []string) []string {
	order := slices.Clone(a)
	for i, key := range b {
		if slices.Contains(order, key) {
			continue
		}
		at := 0
		for j := i - 1; j >= 0; j-- {
			if k := slices.Index(order, b[j]); k >= 0 {
				at = k + 1
				break
			}
		}
		order = slices.Insert(order, at, key)
	}
	return order
}

// mergeRebase applies the change of patch from patchBase onto onto. A change
// is the removal of the patch-base value and the addition of the patch value.
// The removal only drops the exact value, so a value that onto changed is kept
// next to the patch value. The changes from merge-base to patch-base belong to
// earlier commits, which onto already carries, so they are never applied.
func mergeRebase(onto, patchBase, patch *entry) []*entry {
	values := []*entry{}
	if onto != nil {
		values = append(values, onto)
	}
	if patch.same(patchBase) {
		return values
	}
	if patchBase != nil {
		values = slices.DeleteFunc(values, func(v *entry) bool { return v.same(patchBase) })
	}
	if patch != nil && !slices.ContainsFunc(values, func(v *entry) bool { return v.same(patch) }) {
		values = append(values, patch)
	}
	return values
}

// mergeUnion merges packages and snapshots as the union of onto and patch.
//
// Applying the changes of patch would risk missing entries. The lockfile must
// hold the package and snapshot of everything the importers resolve to, but
// the diff of a patch only shows the entries it changed, not the ones it
// relies on that already existed in patch-base. If onto dropped such an entry
// while patch starts to depend on it, e.g. by adding a direct dependency on a
// package that was only a transitive dependency, the patch has nothing to add
// and the merged lockfile misses it. An extra entry is harmless and gets
// pruned by the next `pnpm install`, while a missing one breaks the install.
//
// An entry that both sides have with different values takes the side that
// changed it from patch-base. If both did, it is a conflict.
func mergeUnion(onto, patchBase, patch *entry) []*entry {
	switch {
	case onto == nil && patch == nil:
		return nil
	case onto == nil:
		return []*entry{patch}
	case patch == nil, onto.same(patch), patch.same(patchBase):
		return []*entry{onto}
	case onto.same(patchBase):
		return []*entry{patch}
	}
	return []*entry{onto, patch}
}

var semverPattern = regexp.MustCompile(`^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?(?:\(.*)?$`)

// compareVersions compares semver versions, ignoring the peer suffix pnpm
// appends. ok is false if either is not a semver version, e.g. link:../lib.
func compareVersions(a, b string) (result int, ok bool) {
	ma := semverPattern.FindStringSubmatch(a)
	mb := semverPattern.FindStringSubmatch(b)
	if ma == nil || mb == nil {
		return 0, false
	}
	compareNumbers := func(x, y string) int {
		// Numeric identifiers have no leading zeros, so a longer one is
		// larger.
		if len(x) != len(y) {
			return cmpInt(len(x), len(y))
		}
		return strings.Compare(x, y)
	}
	for i := 1; i <= 3; i++ {
		if c := compareNumbers(ma[i], mb[i]); c != 0 {
			return c, true
		}
	}
	// A release sorts after all of its prereleases.
	switch {
	case ma[4] == "" && mb[4] == "":
		return 0, true
	case ma[4] == "":
		return 1, true
	case mb[4] == "":
		return -1, true
	}
	pa := strings.Split(ma[4], ".")
	pb := strings.Split(mb[4], ".")
	for i := 0; i < len(pa) && i < len(pb); i++ {
		x, y := pa[i], pb[i]
		if x == y {
			continue
		}
		nx, ny := isNumeric(x), isNumeric(y)
		switch {
		case nx && ny:
			return compareNumbers(x, y), true
		case nx:
			return -1, true
		case ny:
			return 1, true
		}
		return strings.Compare(x, y), true
	}
	return cmpInt(len(pa), len(pb)), true
}

func cmpInt(a, b int) int {
	switch {
	case a < b:
		return -1
	case a > b:
		return 1
	}
	return 0
}

func isNumeric(s string) bool {
	for _, c := range s {
		if c < '0' || c > '9' {
			return false
		}
	}
	return s != ""
}

var versionPattern = regexp.MustCompile(`^\s*version: '?(.*?)'?$`)

func versionOf(e *entry) (string, bool) {
	for _, line := range e.lines[1:] {
		if m := versionPattern.FindStringSubmatch(line); m != nil {
			return m[1], true
		}
	}
	return "", false
}

// pickHighestVersion picks the value with the highest version. ok is false
// unless every value has a semver version.
func pickHighestVersion(values []*entry) (picked *entry, ok bool) {
	picked = values[0]
	for _, value := range values[1:] {
		a, okA := versionOf(picked)
		b, okB := versionOf(value)
		if !okA || !okB {
			return nil, false
		}
		order, ok := compareVersions(a, b)
		if !ok {
			return nil, false
		}
		if order < 0 {
			picked = value
		}
	}
	return picked, true
}

func mergeDocument(onto, patchBase, patch *document, warnings, conflicts *[]string) *document {
	merged := newDocument()
	for _, doc := range []*document{patchBase, patch, onto} {
		for key, header := range doc.headers {
			merged.headers[key] = header
		}
		for section := range doc.spaced {
			merged.spaced[section] = true
		}
	}
	merged.sections = mergeOrder(onto.sections, patch.sections)

	keys := map[string]bool{}
	for _, doc := range []*document{onto, patchBase, patch} {
		for key := range doc.entries {
			keys[key] = true
		}
	}
	for _, key := range slices.Sorted(func(yield func(string) bool) {
		for key := range keys {
			if !yield(key) {
				return
			}
		}
	}) {
		o, b, p := onto.entries[key], patchBase.entries[key], patch.entries[key]
		path := slices.DeleteFunc([]*entry{o, b, p}, func(e *entry) bool { return e == nil })[0].path
		union := unionSections[path[0]]
		values := []*entry{}
		if union {
			values = mergeUnion(o, b, p)
		} else {
			values = mergeRebase(o, b, p)
		}
		switch len(values) {
		case 0:
			continue
		case 1:
			merged.entries[key] = values[0]
			continue
		}
		// Several values are only left when patch cannot be applied
		// cleanly, e.g. patch changed v1 to v3 while onto has v2.
		unclear := fmt.Sprintf("%s: patch changed %v to %v, but onto has %v", strings.Join(path, " > "), b, p, o)
		if !union {
			if picked, ok := pickHighestVersion(values); ok {
				*warnings = append(*warnings, fmt.Sprintf("%s; picked %v", unclear, picked))
				merged.entries[key] = picked
				continue
			}
		}
		*conflicts = append(*conflicts, "conflicting "+unclear)
	}

	// An empty mapping written as `{}`, e.g. an importer without
	// dependencies, gives way to the entries that one side added below it.
	parents := map[string]bool{}
	for _, e := range merged.entries {
		for i := 1; i < len(e.path); i++ {
			parents[pathKey(e.path[:i])] = true
		}
	}
	emptyMapping := regexp.MustCompile(` (\{\}|\[\])$`)
	for key, e := range merged.entries {
		if !parents[key] {
			continue
		}
		if len(e.lines) == 1 && emptyMapping.MatchString(e.lines[0]) {
			merged.headers[key] = emptyMapping.ReplaceAllString(e.lines[0], "")
			delete(merged.entries, key)
		} else {
			*conflicts = append(*conflicts, fmt.Sprintf("conflicting %s: %v and entries below it", strings.Join(e.path, " > "), e))
		}
	}
	return merged
}

// checkLockfileVersions fails if the documents have different lockfile
// versions. Each lockfile version has its own layout, so their entries cannot
// be compared, let alone merged.
//
// It returns the lockfile version they agree on, unquoted, or "" if none of
// them has one.
func checkLockfileVersions(onto, patchBase, patch *document) (string, error) {
	key := pathKey([]string{"lockfileVersion"})
	versions := map[ConflictRole]*entry{
		ConflictRoleOnto:      onto.entries[key],
		ConflictRolePatchBase: patchBase.entries[key],
		ConflictRolePatch:     patch.entries[key],
	}
	valueOf := func(role ConflictRole) string {
		e := versions[role]
		if e == nil {
			return "(none)"
		}
		_, value, _ := strings.Cut(e.lines[0], ": ")
		return value
	}
	distinct := []string{}
	for _, e := range versions {
		if e != nil && !slices.Contains(distinct, e.text()) {
			distinct = append(distinct, e.text())
		}
	}
	switch len(distinct) {
	case 0:
		return "", nil
	case 1:
		for role, e := range versions {
			if e != nil {
				return strings.Trim(valueOf(role), `'"`), nil
			}
		}
	}
	return "", fmt.Errorf("lockfileVersion differs (onto: %s, patch-base: %s, patch: %s), "+
		"run `pnpm install` to regenerate pnpm-lock.yaml instead",
		valueOf(ConflictRoleOnto), valueOf(ConflictRolePatchBase), valueOf(ConflictRolePatch))
}

// testedLockfileVersion is the newest lockfile version this driver is tested
// with.
const testedLockfileVersion = "9.0"

func parseLockfileVersion(version string) (major int, minor int, ok bool) {
	a, b, found := strings.Cut(version, ".")
	if !found {
		b = "0"
	}
	major, errA := strconv.Atoi(a)
	minor, errB := strconv.Atoi(b)
	return major, minor, errA == nil && errB == nil
}

// isTestedLockfileVersion reports whether version, e.g. "9.0", is not newer
// than testedLockfileVersion. A version it cannot parse counts as untested.
func isTestedLockfileVersion(version string) bool {
	major, minor, ok := parseLockfileVersion(version)
	testedMajor, testedMinor, _ := parseLockfileVersion(testedLockfileVersion)
	return ok && (major < testedMajor || major == testedMajor && minor <= testedMinor)
}

// mergePnpmLock merges a conflicted pnpm-lock.yaml (see README.md). patchBase
// is nil if patch added the file. The error lists every conflict.
func mergePnpmLock(onto, patchBase, patch []byte) (merged []byte, warnings []string, err error) {
	ontoMarked, ontoDocs := splitDocuments(string(onto))
	_, patchBaseDocs := splitDocuments(string(patchBase))
	patchMarked, patchDocs := splitDocuments(string(patch))

	// The workspace document always comes last, so align the documents from
	// the end, e.g. when only one side has the env document of pnpm itself.
	count := max(len(ontoDocs), len(patchBaseDocs), len(patchDocs))
	docAt := func(docs [][]string, i int) *document {
		if j := i - (count - len(docs)); j >= 0 {
			return parseDocument(docs[j])
		}
		return newDocument()
	}

	conflicts := []string{}
	texts := []string{}
	for i := range count {
		ontoDoc, patchBaseDoc, patchDoc := docAt(ontoDocs, i), docAt(patchBaseDocs, i), docAt(patchDocs, i)
		version, err := checkLockfileVersions(ontoDoc, patchBaseDoc, patchDoc)
		if err != nil {
			return nil, nil, err
		}
		if version != "" && !isTestedLockfileVersion(version) {
			warning := fmt.Sprintf("lockfileVersion %s is not tested, this driver is tested with lockfileVersion %s and older; double-check the merged pnpm-lock.yaml",
				version, testedLockfileVersion)
			if !slices.Contains(warnings, warning) {
				warnings = append(warnings, warning)
			}
		}
		doc := mergeDocument(ontoDoc, patchBaseDoc, patchDoc, &warnings, &conflicts)
		if len(doc.entries) == 0 {
			continue
		}
		text, err := formatDocument(doc)
		if err != nil {
			return nil, nil, err
		}
		// Make sure the formatted text says exactly what was merged.
		reparsed := parseDocument(strings.Split(text, "\n"))
		if len(reparsed.entries) != len(doc.entries) {
			return nil, nil, errors.New("merged lockfile does not match the expected result")
		}
		for key, e := range doc.entries {
			if !reparsed.entries[key].same(e) {
				return nil, nil, errors.New("merged lockfile does not match the expected result")
			}
		}
		texts = append(texts, text)
	}
	if len(conflicts) > 0 {
		return nil, nil, errors.New(strings.Join(conflicts, "\n"))
	}
	if ontoMarked || patchMarked {
		for i, text := range texts {
			texts[i] = "---\n" + text
		}
		return []byte(strings.Join(texts, "\n")), warnings, nil
	}
	return []byte(strings.Join(texts, "\n---\n")), warnings, nil
}
