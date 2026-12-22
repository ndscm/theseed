package clientcore

import (
	"github.com/ndscm/theseed/seed/devprod/ndscm/scm"
	"github.com/ndscm/theseed/seed/infra/error/go/seederr"
	"github.com/ndscm/theseed/seed/infra/log/go/seedlog"
	"github.com/ndscm/theseed/seed/infra/shell/go/seedshell"
)

type NdBaseOptions struct{}

func NdBase(scmProvider scm.Provider, options NdBaseOptions) error {
	if seedshell.ShellEval() {
		return seederr.WrapErrorf("nd-base should not run with --shell-eval")
	}

	monorepoHome, err := scm.MonorepoHome()
	if err != nil {
		return seederr.Wrap(err)
	}
	repo := &scm.WorkingRepo{MonorepoHome: monorepoHome}
	worktreeName, _, err := scmProvider.GetCurrentWorktree(repo)
	if err != nil {
		return seederr.Wrap(err)
	}
	if !scm.IsBranchType(worktreeName, "dev") && !scm.IsBranchType(worktreeName, "melt") {
		return seederr.WrapErrorf("current worktree doesn't have a base branch: %v", worktreeName)
	}

	baseBranch, err := scm.GetBaseBranchName(worktreeName)
	if err != nil {
		return seederr.Wrap(err)
	}
	// Walk the tracking chain to make sure the base branch actually exists.
	for currentBranch := worktreeName; currentBranch != baseBranch; {
		trackingBranch, err := scmProvider.GetBranchTracking(currentBranch)
		if err != nil {
			return seederr.Wrap(err)
		}
		if trackingBranch == "" {
			return seederr.WrapErrorf("tracking upstream is missing for %v", currentBranch)
		}
		if !scm.IsBranchType(trackingBranch, "change") && trackingBranch != baseBranch {
			return seederr.WrapErrorf("tracking chain is broken for %v (points to %v)", currentBranch, trackingBranch)
		}
		currentBranch = trackingBranch
	}

	// git checkout does not refuse while a rebase is stopped.
	operation, err := scmProvider.GetWorktreeOperation("")
	if err != nil {
		return seederr.Wrap(err)
	}
	if operation != "" {
		return seederr.WrapErrorf("an ongoing %v operation is in progress", operation)
	}

	// Navigation-only: dirty files intentionally carry over to the target branch.
	dirtyFiles, err := scmProvider.ListDirtyFiles("")
	if err != nil {
		return seederr.Wrap(err)
	}
	if len(dirtyFiles) > 0 {
		seedlog.Warnf("Carrying %v modification(s) to %v", len(dirtyFiles), baseBranch)
	}
	err = scmProvider.Checkout("", baseBranch)
	if err != nil {
		return seederr.Wrap(err)
	}
	return nil
}
