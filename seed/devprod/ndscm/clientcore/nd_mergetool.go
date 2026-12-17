package clientcore

import (
	"github.com/ndscm/theseed/seed/devprod/ndscm/runner"
	"github.com/ndscm/theseed/seed/devprod/ndscm/scm"
	"github.com/ndscm/theseed/seed/infra/error/go/seederr"
	"github.com/ndscm/theseed/seed/infra/log/go/seedlog"
)

type NdMergetoolOptions struct {
	Cont string
}

// getConflictRepoPath returns the conflicted path of conflict in the worktree.
// git keeps a rename made by either side, so it is the patch path when patch
// renamed the file from patch-base, and otherwise the onto path, or the patch
// path when onto deletes the file.
func getConflictRepoPath(conflict scm.ConflictStatus) (string, error) {
	onto, ontoOk := conflict.Blobs[scm.ConflictRoleOnto]
	patch, patchOk := conflict.Blobs[scm.ConflictRolePatch]
	patchBase, patchBaseOk := conflict.Blobs[scm.ConflictRolePatchBase]
	if patchOk && patchBaseOk && patch.Path != patchBase.Path {
		return patch.Path, nil
	}
	if ontoOk {
		return onto.Path, nil
	}
	if patchOk {
		return patch.Path, nil
	}
	return "", seederr.WrapErrorf("conflict has neither onto nor patch: %v", conflict.Blobs)
}

// NdMergetool resolves every conflicted file in the current worktree with the
// merge driver configured for it in DIR.ndscm.ts. Conflicted files without a
// merge driver are left for the user to resolve. It fails if a file matches
// more than one merge driver, or if a merge driver fails or leaves its file
// conflicted.
func NdMergetool(scmProvider scm.Provider, options NdMergetoolOptions) error {
	autoContinue := options.Cont == "auto"

	monorepoHome, err := scm.MonorepoHome()
	if err != nil {
		seedlog.Warnf("Current worktree is not connected by ndscm")
	}
	repo := &scm.WorkingRepo{MonorepoHome: monorepoHome}
	_, worktreePath, err := scmProvider.GetCurrentWorktree(repo)
	if err != nil {
		return seederr.Wrap(err)
	}

	conflicts, err := scmProvider.ListConflicts(worktreePath)
	if err != nil {
		return seederr.Wrap(err)
	}
	if len(conflicts) == 0 {
		seedlog.Infof("No conflicts to resolve")
		return nil
	}
	conflictRepoPaths := []string{}
	for _, conflict := range conflicts {
		conflictRepoPath, err := getConflictRepoPath(conflict)
		if err != nil {
			return seederr.Wrap(err)
		}
		conflictRepoPaths = append(conflictRepoPaths, conflictRepoPath)
	}

	repoAnalysis, err := runner.AnalyseRepo(worktreePath, &runner.AnalyseRepoOptions{
		DirConfigPaths: scanDirConfigs(worktreePath, conflictRepoPaths),

		SourcePaths: conflictRepoPaths,
	})
	if err != nil {
		return seederr.Wrap(err)
	}
	mergeDrivers := map[string]*runner.Watcher{}
	for i := range repoAnalysis.MergeDrivers {
		watcher := &repoAnalysis.MergeDrivers[i]
		if len(watcher.Targets) != 1 {
			return seederr.WrapErrorf("merge driver should contain exactly one target: %v", watcher.Targets)
		}
		target := watcher.Targets[0]
		if _, ok := mergeDrivers[target]; ok {
			return seederr.WrapErrorf("multiple merge drivers match conflicted file: %v", target)
		}
		mergeDrivers[target] = watcher
	}

	resolvedRepoPaths := []string{}
	unresolvedRepoPaths := []string{}
	for _, conflictRepoPath := range conflictRepoPaths {
		watcher, ok := mergeDrivers[conflictRepoPath]
		if !ok {
			unresolvedRepoPaths = append(unresolvedRepoPaths, conflictRepoPath)
			continue
		}
		seedlog.Infof("Resolving %v with merge driver", conflictRepoPath)
		err := runner.RunMergeDriver(worktreePath, watcher)
		if err != nil {
			return seederr.Wrap(err)
		}
		resolvedRepoPaths = append(resolvedRepoPaths, conflictRepoPath)
	}

	if len(resolvedRepoPaths) > 0 {
		remainingConflicts, err := scmProvider.ListConflicts(worktreePath)
		if err != nil {
			return seederr.Wrap(err)
		}
		remainingSet := map[string]bool{}
		for _, conflict := range remainingConflicts {
			conflictRepoPath, err := getConflictRepoPath(conflict)
			if err != nil {
				return seederr.Wrap(err)
			}
			remainingSet[conflictRepoPath] = true
		}
		for _, resolvedRepoPath := range resolvedRepoPaths {
			if remainingSet[resolvedRepoPath] {
				return seederr.WrapErrorf("merge driver left file conflicted: %v", resolvedRepoPath)
			}
		}
		seedlog.Infof("Resolved %v conflicted file(s) with merge drivers", len(resolvedRepoPaths))
	}

	if len(unresolvedRepoPaths) > 0 {
		seedlog.Warnf("No merge driver for %v conflicted file(s):", len(unresolvedRepoPaths))
		for _, unresolvedRepoPath := range unresolvedRepoPaths {
			seedlog.Warnf("  %v", unresolvedRepoPath)
		}
		return nil
	}

	// All conflicts have been resolved by configured merge drivers
	if !autoContinue {
		return nil
	}

	operation, err := scmProvider.GetWorktreeOperation(worktreePath)
	if err != nil {
		return seederr.Wrap(err)
	}
	if operation == "" {
		return nil
	}

	err = scmProvider.ContinueWorktreeOperation(worktreePath)
	if err != nil {
		// Raise continue error so that pipeline can handle it appropriately
		return seederr.Wrap(err)
	}
	return nil
}
