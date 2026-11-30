package runner

import (
	"os/exec"
	"path/filepath"
	"strings"

	"github.com/ndscm/theseed/seed/infra/error/go/seederr"
	"github.com/ndscm/theseed/seed/infra/shell/go/seedshell"
)

// RunMergeDriver runs a merge driver watcher from RepoAnalysis.MergeDrivers
// on its single conflicted target. `{{TARGET}}` in each command is replaced
// with the path of the target relative to the task directory, which is the
// directory of the DIR.ndscm.ts. Merge drivers are not stamped, and bazel
// template variables are not supported.
func RunMergeDriver(worktreePath string, watcher *Watcher) error {
	if len(watcher.Targets) != 1 {
		return seederr.WrapErrorf("merge driver should contain exactly one target: %v", watcher.Targets)
	}
	for _, runTask := range watcher.Run {
		dirAbsPath := filepath.Join(worktreePath, runTask.DirPath)
		targetRelPath, err := filepath.Rel(runTask.DirPath, watcher.Targets[0])
		if err != nil {
			return seederr.Wrap(err)
		}
		escapedTarget := escapeFilePathForBash(targetRelPath)
		bashCmd := strings.ReplaceAll(runTask.Cmd, "{{TARGET}}", escapedTarget)
		err = seedshell.ImpureOptionsRun(
			[]seedshell.RunOption{func(cmd *exec.Cmd) {
				cmd.Dir = dirAbsPath
			}},
			"bash", "-c", bashCmd)
		if err != nil {
			return seederr.WrapErrorf("merge driver failed on %v: %v: %w", watcher.Targets[0], bashCmd, err)
		}
	}
	return nil
}
