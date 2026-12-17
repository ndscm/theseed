package git

import (
	"bytes"
	"errors"
	"maps"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strconv"
	"strings"

	"github.com/ndscm/theseed/seed/devprod/ndscm/scm"
	"github.com/ndscm/theseed/seed/infra/error/go/seederr"
	"github.com/ndscm/theseed/seed/infra/shell/go/seedshell"
)

type GitFileStatus struct {
	Status string
	To     string
	From   string
}

func (s GitFileStatus) String() string {
	if s.From != "" {
		return s.Status + " " + s.To + " <- " + s.From
	}
	return s.Status + " " + s.To
}

func GetStatus(worktreePath string) ([]GitFileStatus, error) {
	gitArgs := []string{}
	if worktreePath != "" {
		gitArgs = append(gitArgs, "-C", worktreePath)
	}
	statusOutput, err := seedshell.PureOutput("git", append(gitArgs, "status", "--porcelain", "-z", "--untracked-files=all")...)
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	lines := bytes.Split(statusOutput, []byte("\000"))
	renaming := false
	result := []GitFileStatus{}
	for _, line := range lines {
		if len(line) == 0 {
			continue
		}
		if renaming {
			result[len(result)-1].From = string(line)
			renaming = false
			continue
		}
		if len(line) < 4 {
			return nil, seederr.WrapErrorf("git status line is malformed: %v", string(line))
		}
		status := string(line[:2])
		to := string(line[3:])
		result = append(result, GitFileStatus{
			Status: status,
			To:     to,
			From:   "",
		})
		if strings.HasPrefix(status, "R") || strings.HasPrefix(status, "C") {
			renaming = true
		}
	}
	return result, nil
}

// gitConflictStage is one index stage of an unmerged path.
type gitConflictStage struct {
	Mode string

	BlobHash string
}

// gitConflictStages groups the index stages of one unmerged path. Stage 1 is
// the patch-base, stage 2 is onto (OURS) and stage 3 is patch (THEIRS).
type gitConflictStages struct {
	Path string

	Stages [4]*gitConflictStage
}

type gitConflictCommits struct {
	MergeBase string

	OntoBase string

	Onto string

	PatchBase string

	Patch string
}

// conflictResolver collects the conflict roles of every unmerged path in
// a worktree.
type conflictResolver struct {
	// worktreePath is the root of the worktree with the conflicts.
	worktreePath string

	// gitDir is the worktree's own git dir, which holds its HEAD and
	// in-progress operation refs.
	gitDir string

	// cachedTreeDiffs caches the renames between pairs of commits, keyed by
	// [from, to].
	cachedTreeDiffs map[[2]string]*gitTreeDiff
}

// gitTreeDiff is the file-level difference between two commits, with renames
// detected.
type gitTreeDiff struct {
	// renamedFrom maps the path in the new commit of a renamed file to its
	// path in the old commit.
	renamedFrom map[string]string

	// renamedTo maps the path in the old commit of a renamed file to its path
	// in the new commit.
	renamedTo map[string]string

	added map[string]bool

	deleted map[string]bool
}

func (r *conflictResolver) getTreeDiff(from string, to string) (*gitTreeDiff, error) {
	key := [2]string{from, to}
	if treeDiff, ok := r.cachedTreeDiffs[key]; ok {
		return treeDiff, nil
	}
	treeDiff := &gitTreeDiff{
		renamedFrom: map[string]string{},
		renamedTo:   map[string]string{},
		added:       map[string]bool{},
		deleted:     map[string]bool{},
	}
	if from != to {
		files, err := ListCommitDiffs(r.gitDir, from, to)
		if err != nil {
			return nil, seederr.Wrap(err)
		}
		for _, file := range files {
			switch {
			case strings.HasPrefix(file.Status, "R"):
				treeDiff.renamedFrom[file.To] = file.From
				treeDiff.renamedTo[file.From] = file.To
			case file.Status == "A":
				treeDiff.added[file.To] = true
			case file.Status == "D":
				treeDiff.deleted[file.To] = true
			}
		}
	}
	r.cachedTreeDiffs[key] = treeDiff
	return treeDiff, nil
}

// traceBack returns the path in from of the file at path in to, following a
// rename between them. It returns false if to added the file.
func (r *conflictResolver) traceBack(from string, to string, path string) (string, bool, error) {
	treeDiff, err := r.getTreeDiff(from, to)
	if err != nil {
		return "", false, seederr.Wrap(err)
	}
	if fromPath, ok := treeDiff.renamedFrom[path]; ok {
		return fromPath, true, nil
	}
	if treeDiff.added[path] {
		return "", false, nil
	}
	return path, true, nil
}

// traceForward returns the path in to of the file at path in from, following
// a rename between them. It returns false if to deleted the file.
func (r *conflictResolver) traceForward(from string, to string, path string) (string, bool, error) {
	treeDiff, err := r.getTreeDiff(from, to)
	if err != nil {
		return "", false, seederr.Wrap(err)
	}
	if toPath, ok := treeDiff.renamedTo[path]; ok {
		return toPath, true, nil
	}
	if treeDiff.deleted[path] {
		return "", false, nil
	}
	return path, true, nil
}

func (r *conflictResolver) git(arg ...string) ([]byte, error) {
	return seedshell.PureOutput("git", append([]string{"-C", r.worktreePath}, arg...)...)
}

// getParentHash returns the first parent of commit, or "" if commit is a
// root commit.
func (r *conflictResolver) getParentHash(commit string) (string, error) {
	metadata, err := GetCommitMetadata(r.gitDir, commit)
	if err != nil {
		return "", seederr.Wrap(err)
	}
	if len(metadata.Parents) == 0 {
		return "", nil
	}
	return metadata.Parents[0], nil
}

// getPatchCommitHash returns the commit being replayed onto HEAD.
func (r *conflictResolver) getPatchCommitHash() (string, error) {
	// CHERRY_PICK_HEAD goes first: a cherry-pick may run while a rebase is
	// stopped, and then it is the operation that produced the conflicts.
	for _, ref := range []string{"CHERRY_PICK_HEAD", "REBASE_HEAD"} {
		if _, err := os.Stat(filepath.Join(r.gitDir, ref)); err != nil {
			continue
		}
		commit, err := GetCommitHash(r.gitDir, ref)
		if err != nil {
			return "", seederr.Wrap(err)
		}
		return commit, nil
	}
	return "", seederr.WrapErrorf("conflicts are only supported during rebase or cherry-pick")
}

// listConflictStages returns the index stages of every unmerged path, keyed
// by path.
func (r *conflictResolver) listConflictStages() (map[string]*gitConflictStages, error) {
	output, err := r.git("ls-files", "--unmerged", "-z")
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	resultMap := map[string]*gitConflictStages{}
	for _, line := range bytes.Split(output, []byte("\000")) {
		if len(line) == 0 {
			continue
		}
		meta, path, ok := strings.Cut(string(line), "\t")
		if !ok {
			return nil, seederr.WrapErrorf("git ls-files line is malformed: %v", string(line))
		}
		fields := strings.Fields(meta)
		if len(fields) != 3 {
			return nil, seederr.WrapErrorf("git ls-files line is malformed: %v", string(line))
		}
		stage, err := strconv.Atoi(fields[2])
		if err != nil || stage < 1 || stage > 3 {
			return nil, seederr.WrapErrorf("git ls-files stage is malformed: %v", string(line))
		}
		entry, ok := resultMap[path]
		if !ok {
			entry = &gitConflictStages{Path: path}
			resultMap[path] = entry
		}
		entry.Stages[stage] = &gitConflictStage{Mode: fields[0], BlobHash: fields[1]}
	}
	return resultMap, nil
}

// locateStage returns the location of an index stage at path in commit. It
// fails if commit does not hold the stage's blob there.
func (r *conflictResolver) locateStage(
	stage *gitConflictStage, commit string, path string,
) (scm.ScmBlobLocation, error) {
	if stage.Mode == "160000" {
		return scm.ScmBlobLocation{}, seederr.WrapErrorf("submodule conflict is not supported: %v", path)
	}
	if commit == "" {
		return scm.ScmBlobLocation{}, seederr.WrapErrorf("conflict stage has no commit: %v", path)
	}
	blob, err := GetBlobHash(r.gitDir, commit, path)
	if err != nil {
		return scm.ScmBlobLocation{}, seederr.Wrap(err)
	}
	if blob != stage.BlobHash {
		return scm.ScmBlobLocation{}, seederr.WrapErrorf(
			"conflict stage does not match commit: commit=%v path=%v stage=%v blob=%v",
			commit, path, stage.BlobHash, blob,
		)
	}
	return scm.ScmBlobLocation{CommitId: commit, Path: path, BlobId: blob}, nil
}

// locatePath returns the location of the file at path in commit, or nil if
// commit has no file there.
func (r *conflictResolver) locatePath(commit string, path string) (*scm.ScmBlobLocation, error) {
	blob, err := GetBlobHash(r.gitDir, commit, path)
	if errors.Is(err, PathNotFoundErr) || errors.Is(err, PathIsTreeErr) {
		return nil, nil
	}
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	return &scm.ScmBlobLocation{CommitId: commit, Path: path, BlobId: blob}, nil
}

// getPatchBasePath returns the path in patch-base of the file that git merged
// into conflictPath. git keeps a rename made by either side, so it is the
// path that patch or onto renamed to conflictPath, or conflictPath itself
// when neither side renamed the file.
func (r *conflictResolver) getPatchBasePath(commits *gitConflictCommits, conflictPath string) (string, error) {
	patchDiff, err := r.getTreeDiff(commits.PatchBase, commits.Patch)
	if err != nil {
		return "", seederr.Wrap(err)
	}
	ontoDiff, err := r.getTreeDiff(commits.PatchBase, commits.Onto)
	if err != nil {
		return "", seederr.Wrap(err)
	}
	patchFrom, patchRenamed := patchDiff.renamedFrom[conflictPath]
	ontoFrom, ontoRenamed := ontoDiff.renamedFrom[conflictPath]
	if patchRenamed && ontoRenamed && patchFrom != ontoFrom {
		return "", seederr.WrapErrorf(
			"both sides renamed different files to %v: patch=%v onto=%v", conflictPath, patchFrom, ontoFrom,
		)
	}
	if patchRenamed {
		return patchFrom, nil
	}
	if ontoRenamed {
		return ontoFrom, nil
	}
	return conflictPath, nil
}

// resolve locates every role of one conflicted path. git merges patch onto
// onto with patch-base as the base, detecting renames from patch-base to each
// side, so onto and patch are the patch-base file traced forward through
// those renames. Without a patch-base stage, both sides added the file at the
// conflicted path. onto-base and merge-base are then traced back from onto,
// or from patch-base or patch when onto deletes the file.
func (r *conflictResolver) resolve(entry *gitConflictStages, commits *gitConflictCommits) (*scm.ConflictStatus, error) {
	blobs := map[scm.ConflictRole]scm.ScmBlobLocation{}

	patchBasePath := ""
	if stage := entry.Stages[1]; stage != nil {
		if commits.PatchBase == "" {
			return nil, seederr.WrapErrorf("conflict stage has no commit: %v", entry.Path)
		}
		path, err := r.getPatchBasePath(commits, entry.Path)
		if err != nil {
			return nil, seederr.Wrap(err)
		}
		location, err := r.locateStage(stage, commits.PatchBase, path)
		if err != nil {
			return nil, seederr.Wrap(err)
		}
		blobs[scm.ConflictRolePatchBase] = location
		patchBasePath = path
	}

	if stage := entry.Stages[2]; stage != nil {
		path := entry.Path
		if patchBasePath != "" {
			ontoPath, ok, err := r.traceForward(commits.PatchBase, commits.Onto, patchBasePath)
			if err != nil {
				return nil, seederr.Wrap(err)
			}
			if !ok {
				return nil, seederr.WrapErrorf("onto deleted conflicted file but left its stage: %v", entry.Path)
			}
			path = ontoPath
		}
		location, err := r.locateStage(stage, commits.Onto, path)
		if err != nil {
			return nil, seederr.Wrap(err)
		}
		blobs[scm.ConflictRoleOnto] = location
	}

	if stage := entry.Stages[3]; stage != nil {
		path := entry.Path
		if patchBasePath != "" {
			patchPath, ok, err := r.traceForward(commits.PatchBase, commits.Patch, patchBasePath)
			if err != nil {
				return nil, seederr.Wrap(err)
			}
			if !ok {
				return nil, seederr.WrapErrorf("patch deleted conflicted file but left its stage: %v", entry.Path)
			}
			path = patchPath
		}
		location, err := r.locateStage(stage, commits.Patch, path)
		if err != nil {
			return nil, seederr.Wrap(err)
		}
		blobs[scm.ConflictRolePatch] = location
	}

	onto, ontoOk := blobs[scm.ConflictRoleOnto]
	patch, patchOk := blobs[scm.ConflictRolePatch]

	if commits.Onto == commits.MergeBase {
		if ontoOk {
			blobs[scm.ConflictRoleMergeBase] = onto
			blobs[scm.ConflictRoleOntoBase] = onto
		}
	} else {
		if commits.MergeBase != "" {
			path, ok := entry.Path, true
			if ontoOk {
				tracedPath, tracedOk, err := r.traceBack(commits.MergeBase, commits.Onto, onto.Path)
				if err != nil {
					return nil, seederr.Wrap(err)
				}
				path, ok = tracedPath, tracedOk
			} else if patchBasePath != "" {
				tracedPath, tracedOk, err := r.traceBack(commits.MergeBase, commits.PatchBase, patchBasePath)
				if err != nil {
					return nil, seederr.Wrap(err)
				}
				path, ok = tracedPath, tracedOk
			} else if patchOk {
				tracedPath, tracedOk, err := r.traceBack(commits.MergeBase, commits.Patch, patch.Path)
				if err != nil {
					return nil, seederr.Wrap(err)
				}
				path, ok = tracedPath, tracedOk
			}
			if ok {
				location, err := r.locatePath(commits.MergeBase, path)
				if err != nil {
					return nil, seederr.Wrap(err)
				}
				if location != nil {
					blobs[scm.ConflictRoleMergeBase] = *location
				}
			}
		}

		if commits.OntoBase != "" {
			path, ok := entry.Path, true
			if ontoOk {
				tracedPath, tracedOk, err := r.traceBack(commits.OntoBase, commits.Onto, onto.Path)
				if err != nil {
					return nil, seederr.Wrap(err)
				}
				path, ok = tracedPath, tracedOk
			} else if patchBasePath != "" {
				tracedPath, tracedOk, err := r.traceForward(commits.PatchBase, commits.OntoBase, patchBasePath)
				if err != nil {
					return nil, seederr.Wrap(err)
				}
				path, ok = tracedPath, tracedOk
			}
			if ok {
				location, err := r.locatePath(commits.OntoBase, path)
				if err != nil {
					return nil, seederr.Wrap(err)
				}
				if location != nil {
					blobs[scm.ConflictRoleOntoBase] = *location
				}
			}
		}
	}

	return &scm.ConflictStatus{
		Blobs: blobs,
	}, nil
}

// ListConflicts lists every unresolved conflicted path in worktreePath, sorted
// by path, along with the location of the file at every available
// scm.ConflictRole. worktreePath must be the worktree root; if it is empty,
// the root of the worktree containing the current directory is used. It
// returns an empty list when there are no conflicts.
//
// onto is HEAD, patch is CHERRY_PICK_HEAD or else REBASE_HEAD, patch-base is
// the first parent of patch, onto-base is the first parent of onto, and
// merge-base is the git merge-base of onto and patch. onto, patch and
// patch-base are present exactly when git left index stage 2, 3 and 1, and
// each is located where its commit holds that stage's blob. Conflicts
// outside a rebase or cherry-pick, and submodule conflicts, are reported as
// errors.
//
// Renames are followed: each role is located at the file's path in its own
// commit, traced through the renames git detects between the commits.
// onto-base and merge-base are traced back from onto, or from patch-base or
// patch when onto deletes the file. Renames across many commits are only
// detected as one diff between the two commits, so a file renamed and then
// heavily rewritten may be missing from onto-base or merge-base.
func ListConflicts(worktreePath string) ([]scm.ConflictStatus, error) {
	if worktreePath == "" {
		worktreeOutput, err := seedshell.PureOutput("git", "rev-parse", "--show-toplevel")
		if err != nil {
			return nil, seederr.Wrap(err)
		}
		worktreePath = strings.TrimSpace(string(worktreeOutput))
	}
	gitDirOutput, err := seedshell.PureOutput("git", "-C", worktreePath, "rev-parse", "--absolute-git-dir")
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	r := &conflictResolver{
		worktreePath: worktreePath,

		gitDir: strings.TrimSpace(string(gitDirOutput)),

		cachedTreeDiffs: map[[2]string]*gitTreeDiff{},
	}

	entries, err := r.listConflictStages()
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	if len(entries) == 0 {
		return []scm.ConflictStatus{}, nil
	}

	onto, err := GetCommitHash(r.gitDir, "HEAD")
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	patch, err := r.getPatchCommitHash()
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	ontoBase, err := r.getParentHash(onto)
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	patchBase, err := r.getParentHash(patch)
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	mergeBase, err := GetMergeBaseHash(r.gitDir, onto, patch)
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	commits := &gitConflictCommits{
		MergeBase: mergeBase,
		OntoBase:  ontoBase,
		Onto:      onto,
		PatchBase: patchBase,
		Patch:     patch,
	}

	results := []scm.ConflictStatus{}
	for _, path := range slices.Sorted(maps.Keys(entries)) {
		status, err := r.resolve(entries[path], commits)
		if err != nil {
			return nil, seederr.Wrap(err)
		}
		results = append(results, *status)
	}
	return results, nil
}

func ListFiles(worktreePath string, untracked bool) ([]string, error) {
	gitArgs := []string{}
	if worktreePath != "" {
		gitArgs = append(gitArgs, "-C", worktreePath)
	}
	gitArgs = append(gitArgs, "ls-files", "--cached", "--exclude-standard")
	if untracked {
		gitArgs = append(gitArgs, "--others")
	}
	lsOutput, err := seedshell.PureOutput("git", append(gitArgs, "-z")...)
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	lines := bytes.Split(lsOutput, []byte("\000"))
	result := []string{}
	for _, line := range lines {
		if len(line) == 0 {
			continue
		}
		result = append(result, string(line))
	}
	return result, nil
}

func GetCurrentBranch(worktreePath string) (string, error) {
	gitArgs := []string{}
	if worktreePath != "" {
		gitArgs = append(gitArgs, "-C", worktreePath)
	}
	currentBranchOutput, err := seedshell.PureOutput("git", append(gitArgs, "branch", "--show-current")...)
	if err != nil {
		return "", seederr.Wrap(err)
	}
	currentBranch := strings.TrimSpace(string(currentBranchOutput))
	return currentBranch, nil
}

func GetCurrentOperation(worktreePath string) (string, error) {
	gitArgs := []string{}
	if worktreePath != "" {
		gitArgs = append(gitArgs, "-C", worktreePath)
	}
	gitDirOutput, err := seedshell.PureOutput("git", append(gitArgs, "rev-parse", "--git-dir")...)
	if err != nil {
		return "", seederr.Wrap(err)
	}
	gitDir := strings.TrimSpace(string(gitDirOutput))
	// CHERRY_PICK_HEAD goes first: a cherry-pick may run while a rebase is
	// stopped, and then it is the operation to continue.
	if _, err := os.Stat(filepath.Join(gitDir, "CHERRY_PICK_HEAD")); err == nil {
		return "cherry-pick", nil
	}
	if _, err := os.Stat(filepath.Join(gitDir, "rebase-merge")); err == nil {
		return "rebase", nil
	}
	// git am also keeps its state in rebase-apply, and marks it with an
	// applying file.
	if _, err := os.Stat(filepath.Join(gitDir, "rebase-apply", "applying")); err == nil {
		return "am", nil
	}
	if _, err := os.Stat(filepath.Join(gitDir, "rebase-apply")); err == nil {
		return "rebase", nil
	}
	if _, err := os.Stat(filepath.Join(gitDir, "MERGE_HEAD")); err == nil {
		return "merge", nil
	}
	return "", nil
}

// ContinueCurrentOperation runs `git <operation> --continue` for the
// in-progress rebase, am, cherry-pick or merge without opening an editor for
// the commit message. git rebase does not accept --no-edit, so GIT_EDITOR is
// set to true to keep the original message instead.
func ContinueCurrentOperation(worktreePath string) error {
	operation, err := GetCurrentOperation(worktreePath)
	if err != nil {
		return seederr.Wrap(err)
	}
	switch operation {
	case "rebase", "am", "cherry-pick", "merge":
	case "":
		return seederr.WrapErrorf("no operation in progress to continue")
	default:
		return seederr.WrapErrorf("unsupported operation to continue: %v", operation)
	}
	gitArgs := []string{}
	if worktreePath != "" {
		gitArgs = append(gitArgs, "-C", worktreePath)
	}
	err = seedshell.ImpureOptionsRun(
		[]seedshell.RunOption{func(cmd *exec.Cmd) {
			cmd.Env = append(os.Environ(), "GIT_EDITOR=true")
		}},
		"git", append(gitArgs, operation, "--continue")...)
	if err != nil {
		return seederr.WrapErrorf("failed to continue %v: %w", operation, err)
	}
	return nil
}
