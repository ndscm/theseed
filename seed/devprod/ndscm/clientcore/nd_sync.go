package clientcore

import (
	"slices"

	"github.com/ndscm/theseed/seed/devprod/ndscm/scm"
	"github.com/ndscm/theseed/seed/infra/error/go/seederr"
	"github.com/ndscm/theseed/seed/infra/log/go/seedlog"
	"github.com/ndscm/theseed/seed/infra/shell/go/seedshell"
)

type NdSyncOptions struct {
	Fetch string

	Conflict string
}

func resolveSyncConflicts(scmProvider scm.Provider, rebaseErr error) error {
	for rebaseErr != nil {
		conflicts, err := scmProvider.ListConflicts("")
		if err != nil || len(conflicts) == 0 {
			return seederr.Wrap(rebaseErr)
		}

		err = NdMergetool(scmProvider, NdMergetoolOptions{
			Cont: "never",
		})
		if err != nil {
			return seederr.Wrap(err)
		}

		conflicts, err = scmProvider.ListConflicts("")
		if err != nil || len(conflicts) > 0 {
			return seederr.Wrap(rebaseErr)
		}

		// All conflicts have been resolved by configured merge drivers.
		rebaseErr = scmProvider.ContinueWorktreeOperation("")
	}
	return nil
}

func NdSync(scmProvider scm.Provider, options NdSyncOptions) error {
	if seedshell.ShellEval() {
		return seederr.WrapErrorf("nd-sync should not run with --shell-eval")
	}

	fetch := options.Fetch == "always"
	autoMerge := options.Conflict == "auto"

	monorepoHome, err := scm.MonorepoHome()
	if err != nil {
		return seederr.Wrap(err)
	}
	repo := &scm.WorkingRepo{MonorepoHome: monorepoHome}
	err = scmProvider.QuickVerifyMonorepo(repo)
	if err != nil {
		return seederr.Wrap(err)
	}
	dirtyFiles, err := scmProvider.ListDirtyFiles("")
	if err != nil {
		return seederr.Wrap(err)
	}
	if len(dirtyFiles) > 0 {
		return seederr.WrapErrorf("workspace is dirty:\n%v", dirtyFiles)
	}
	worktreeName, _, err := scmProvider.GetCurrentWorktree(repo)
	if err != nil {
		return seederr.Wrap(err)
	}
	if !scm.IsBranchType(worktreeName, "dev") &&
		!scm.IsBranchType(worktreeName, "melt") {
		return seederr.WrapErrorf("workspace is not a ndscm managed worktree: %v", worktreeName)
	}

	baseBranch, err := scm.GetBaseBranchName(worktreeName)
	if err != nil {
		return seederr.Wrap(err)
	}
	// # Iterate changes tree
	chain := []string{worktreeName}
	for iter := worktreeName; iter != baseBranch; {
		inspectBranch, err := scmProvider.GetBranchTracking(iter)
		if err != nil {
			return seederr.Wrap(err)
		}
		if inspectBranch == "" {
			return seederr.WrapErrorf("tracking upstream is missing for %v", iter)
		}
		if !scm.IsBranchType(inspectBranch, "change") && inspectBranch != baseBranch {
			return seederr.WrapErrorf("tracking chain is broken for %v (point to %v)", iter, inspectBranch)
		}
		chain = append([]string{inspectBranch}, chain...)
		iter = inspectBranch
	}
	activeBranch, err := scmProvider.GetWorktreeBranch("")
	if err != nil {
		return seederr.Wrap(err)
	}
	if !slices.Contains(chain, activeBranch) {
		return seederr.WrapErrorf("active branch %v is not in the changes chain: %v", activeBranch, chain)
	}
	if options.Fetch == "auto" && activeBranch == worktreeName {
		fetch = true
	}

	// # Fetch upstream changes
	if fetch {
		err = scmProvider.FetchAll()
		if err != nil {
			return seederr.Wrap(err)
		}
	}

	// # Rebase dev branch
	baseTracking, err := scmProvider.GetBranchTracking(baseBranch)
	if err != nil {
		return seederr.Wrap(err)
	}
	seedlog.Infof("\x1b[34mRebasing onto %v: %v\x1b[0m", baseTracking, chain)
	mergeBaseCommitId, err := scmProvider.GetMergeBaseCommitId(baseBranch, baseTracking)
	if err != nil {
		return seederr.Wrap(err)
	}
	if mergeBaseCommitId == "" {
		return seederr.WrapErrorf("distinct histories for %v and %v", baseBranch, baseTracking)
	}
	incomingCommits := []string{mergeBaseCommitId}
	trackingIncomingCommits, err := scmProvider.ListCommitIds(mergeBaseCommitId, baseTracking)
	if err != nil {
		return seederr.Wrap(err)
	}
	incomingCommits = append(incomingCommits, trackingIncomingCommits...)

	for _, incomingCommitId := range incomingCommits {
		seedlog.Infof("\x1b[34mRebasing to: %v\x1b[0m", incomingCommitId)

		err := scmProvider.Checkout("", baseBranch)
		if err != nil {
			return seederr.Wrap(err)
		}

		rebaseErr := scmProvider.Rebase("", incomingCommitId, "")
		if rebaseErr != nil {
			if !autoMerge {
				return seederr.Wrap(rebaseErr)
			}
			err := resolveSyncConflicts(scmProvider, rebaseErr)
			if err != nil {
				return seederr.Wrap(err)
			}
		}

		for _, chainBranch := range chain[1:] {
			err := scmProvider.Checkout("", chainBranch)
			if err != nil {
				return seederr.Wrap(err)
			}

			rebaseErr := scmProvider.PullRebase("")
			if rebaseErr != nil {
				if !autoMerge {
					return seederr.Wrap(rebaseErr)
				}
				err := resolveSyncConflicts(scmProvider, rebaseErr)
				if err != nil {
					return seederr.Wrap(err)
				}
			}
		}

		seedlog.Infof("\x1b[32mRebased to: %v\x1b[0m", incomingCommitId)
	}
	// # Cleanup local change branches
	for iter := worktreeName; iter != baseBranch; {
		inspectBranch, err := scmProvider.GetBranchTracking(iter)
		if err != nil {
			return seederr.Wrap(err)
		}
		if inspectBranch == "" {
			return seederr.WrapErrorf("tracking upstream is missing for %v", iter)
		}
		if !scm.IsBranchType(inspectBranch, "change") && inspectBranch != baseBranch {
			return seederr.WrapErrorf("tracking chain is broken for %v (point to %v)", iter, inspectBranch)
		}
		if inspectBranch == baseBranch {
			break
		}
		nextBranch, err := scmProvider.GetBranchTracking(inspectBranch)
		if err != nil {
			return seederr.Wrap(err)
		}
		inspectCommitId, err := scmProvider.GetCommitId(inspectBranch)
		if err != nil {
			return seederr.Wrap(err)
		}
		nextCommitId, err := scmProvider.GetCommitId(nextBranch)
		if err != nil {
			return seederr.Wrap(err)
		}
		if inspectCommitId == nextCommitId {
			if !scm.IsBranchType(inspectBranch, "change") {
				return seederr.WrapErrorf("unexpected empty branch %v", inspectBranch)
			}
			err := scmProvider.DeleteMergedBranch(inspectBranch)
			if err != nil {
				return seederr.Wrap(err)
			}
			err = scmProvider.SetBranchTracking(iter, nextBranch)
			if err != nil {
				return seederr.Wrap(err)
			}
		} else {
			iter = inspectBranch
		}
	}
	return nil
}
