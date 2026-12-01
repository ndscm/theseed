// merge-go-mod is a merge driver for conflicted go.mod and go.sum files.
package main

import (
	"bytes"
	"fmt"
	"log"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
)

// ConflictRole names the role a commit plays for a conflicted file during a
// rebase, where a patch (THEIRS) is replayed onto a new base (OURS). One
// commit may fill several roles.
type ConflictRole string

const (
	// ConflictRoleMergeBase is the git merge-base of OURS (onto) and
	// THEIRS (patch). It is present only if OURS and THEIRS have a merge-base
	// commit and the file (possibly under its pre-rename path) already exists
	// in that commit.
	ConflictRoleMergeBase ConflictRole = "merge-base"

	// ConflictRoleOntoBase is the parent of OURS (onto). It is present
	// whenever onto modifies the file, and absent when onto creates the file.
	// If onto is the merge-base commit, onto-base is still present and holds
	// the same content as onto and merge-base. Otherwise it is presented
	// independently of merge-base, even if onto-base is the merge-base
	// commit.
	ConflictRoleOntoBase ConflictRole = "onto-base"

	// ConflictRoleOnto is the OURS side of git rebase: the commit the patch
	// is being replayed onto. It is absent when onto deletes the file.
	ConflictRoleOnto ConflictRole = "onto"

	// ConflictRolePatchBase is the BASE of git rebase, which is the parent
	// of THEIRS (patch). It is present whenever patch modifies the file, and
	// absent when patch creates the file.
	ConflictRolePatchBase ConflictRole = "patch-base"

	// ConflictRolePatch is the THEIRS side of git rebase: the commit being
	// replayed. It is absent when patch deletes the file.
	ConflictRolePatch ConflictRole = "patch"
)

// readConflicts returns the content of the file at target for each role
// available in the git index. A missing role means that side does not have
// the file. conflicted is false if target has no unmerged entries.
func readConflicts(target string) (contents map[ConflictRole][]byte, conflicted bool, err error) {
	dir, name := filepath.Split(target)
	out, err := git(dir, "ls-files", "--unmerged", "-z", "--", name)
	if err != nil {
		return nil, false, err
	}
	contents = map[ConflictRole][]byte{}
	for entry := range bytes.SplitSeq(out, []byte{0}) {
		if len(entry) == 0 {
			continue
		}
		// Each entry is "<mode> <object> <stage>\t<file>".
		info, _, _ := strings.Cut(string(entry), "\t")
		fields := strings.Fields(info)
		if len(fields) != 3 {
			return nil, false, fmt.Errorf("unexpected ls-files entry: %q", entry)
		}
		// The merge-base and onto-base roles need the commit history to
		// locate, so they are not available from the index alone.
		var role ConflictRole
		switch fields[2] {
		case "1":
			role = ConflictRolePatchBase
		case "2":
			role = ConflictRoleOnto
		case "3":
			role = ConflictRolePatch
		default:
			return nil, false, fmt.Errorf("unexpected ls-files entry: %q", entry)
		}
		blob, err := git(dir, "cat-file", "blob", fields[1])
		if err != nil {
			return nil, false, err
		}
		contents[role] = blob
	}
	return contents, len(contents) > 0, nil
}

func git(dir string, args ...string) ([]byte, error) {
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	cmd.Stderr = os.Stderr
	out, err := cmd.Output()
	if err != nil {
		return nil, fmt.Errorf("git %s: %w", strings.Join(args, " "), err)
	}
	return out, nil
}

func run(target string) error {
	target, err := filepath.Abs(target)
	if err != nil {
		return err
	}
	name := filepath.Base(target)
	ext := filepath.Ext(name)
	if ext != ".mod" && ext != ".sum" {
		return fmt.Errorf("unsupported file: %s", target)
	}

	contents, conflicted, err := readConflicts(target)
	if err != nil {
		return err
	}
	// Nothing to merge.
	if !conflicted {
		return nil
	}
	onto, ontoOk := contents[ConflictRoleOnto]
	patch, patchOk := contents[ConflictRolePatch]
	if !ontoOk || !patchOk {
		return fmt.Errorf("%s was deleted on one side, resolve it manually", target)
	}
	// patchBase is nil when both sides added the file.
	patchBase := contents[ConflictRolePatchBase]

	var merged []byte
	if ext == ".mod" {
		merged, err = mergeGoMod(onto, patchBase, patch)
	} else {
		merged, err = mergeGoSum(onto, patch)
	}
	if err != nil {
		return fmt.Errorf("cannot merge %s: %w", target, err)
	}

	if err := os.WriteFile(target, merged, 0o666); err != nil {
		return err
	}
	_, err = git(filepath.Dir(target), "add", "--", name)
	return err
}

func main() {
	log.SetFlags(0)
	if len(os.Args) != 2 {
		log.Fatalf("usage: %s <go.mod|go.sum>", os.Args[0])
	}
	if err := run(os.Args[1]); err != nil {
		log.Fatalf("error: %v", err)
	}
}
