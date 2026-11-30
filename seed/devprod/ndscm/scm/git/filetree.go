package git

import (
	"bytes"
	"errors"
	"strings"

	"github.com/ndscm/theseed/seed/infra/error/go/seederr"
	"github.com/ndscm/theseed/seed/infra/shell/go/seedshell"
)

var PathIsTreeErr = errors.New("path is a tree")
var PathNotFoundErr = errors.New("path not found")

// TreeEntry is one entry of a git tree object, as git ls-tree prints it.
type TreeEntry struct {
	// Mode is the entry's file mode as git prints it in octal: "100644" for a
	// regular file, "100755" for an executable, "120000" for a symlink,
	// "040000" for a directory, or "160000" for a submodule.
	Mode string

	// ObjectType is the type of the object the entry points to: "blob" for a
	// file or symlink, "tree" for a directory, or "commit" for a submodule.
	ObjectType string

	// ObjectHash is the hash of the object the entry points to. For a
	// submodule it is the commit checked out in the submodule, which is not
	// stored in this repo.
	ObjectHash string

	// Path is the entry's full path relative to the repo root, not to the
	// directory being listed. It is never quoted or escaped.
	Path string
}

// ListTree returns the entries git ls-tree shows for path in commit: the
// entry of path itself, or the children of a directory when path ends with
// "/". An empty path lists the root. Paths are relative to the repo root.
func ListTree(gitDir string, commit string, path string) ([]TreeEntry, error) {
	gitArgs := []string{}
	if gitDir != "" {
		gitArgs = append(gitArgs, "--git-dir", gitDir)
	}
	gitArgs = append(gitArgs, "ls-tree", "-z", "--full-tree", commit)
	if path != "" {
		gitArgs = append(gitArgs, "--", path)
	}
	listOutput, err := seedshell.PureOutput("git", gitArgs...)
	if err != nil {
		return nil, seederr.WrapErrorf("failed to list %v in %v: %w", path, commit, err)
	}
	result := []TreeEntry{}
	for _, record := range bytes.Split(listOutput, []byte("\000")) {
		if len(record) == 0 {
			continue
		}
		meta, entryPath, ok := strings.Cut(string(record), "\t")
		if !ok {
			return nil, seederr.WrapErrorf("malformed ls-tree output for %v: %v", commit, string(record))
		}
		fields := strings.Fields(meta)
		if len(fields) != 3 {
			return nil, seederr.WrapErrorf("malformed ls-tree output for %v: %v", commit, string(record))
		}
		result = append(result, TreeEntry{
			Mode:       fields[0],
			ObjectType: fields[1],
			ObjectHash: fields[2],
			Path:       entryPath,
		})
	}
	return result, nil
}

// GetBlobHash returns the blob hash of the file at path in commit. It fails
// with PathNotFoundErr if commit has nothing at path, and with PathIsTreeErr
// if path is a directory. Any other entry, such as a submodule, is an error.
func GetBlobHash(gitDir string, commit string, path string) (string, error) {
	entries, err := ListTree(gitDir, commit, path)
	if err != nil {
		return "", seederr.Wrap(err)
	}
	for _, entry := range entries {
		if entry.Path != path {
			continue
		}
		switch entry.ObjectType {
		case "blob":
			return entry.ObjectHash, nil
		case "tree":
			return "", seederr.WrapErrorf("%w: %v in %v", PathIsTreeErr, path, commit)
		default:
			return "", seederr.WrapErrorf("path is a %v, not a blob: %v in %v", entry.ObjectType, path, commit)
		}
	}
	return "", seederr.WrapErrorf("%w: %v in %v", PathNotFoundErr, path, commit)
}

// GetBlobContent returns the stored content of a blob, without applying any
// checkout filters or line-ending conversion.
func GetBlobContent(gitDir string, blobHash string) ([]byte, error) {
	gitArgs := []string{}
	if gitDir != "" {
		gitArgs = append(gitArgs, "--git-dir", gitDir)
	}
	content, err := seedshell.PureOutput("git", append(gitArgs, "cat-file", "blob", blobHash)...)
	if err != nil {
		return nil, seederr.WrapErrorf("failed to read blob %v: %w", blobHash, err)
	}
	return content, nil
}

func ListCommitFiles(gitDir string, commit string) ([]GitFileStatus, error) {
	gitArgs := []string{}
	if gitDir != "" {
		gitArgs = append(gitArgs, "--git-dir", gitDir)
	}
	listOutput, err := seedshell.PureOutput("git", append(gitArgs, "diff-tree", "--no-commit-id", "-r", "-z", commit)...)
	if err != nil {
		return nil, seederr.WrapErrorf("failed to get commit files for %v: %w", commit, err)
	}
	fields := bytes.Split(listOutput, []byte("\000"))
	result := []GitFileStatus{}
	for len(fields) > 0 {
		if len(fields[0]) == 0 {
			fields = fields[1:]
			continue
		}
		status := string(fields[0])
		if len(fields) < 2 {
			return nil, seederr.WrapErrorf("malformed diff-tree output for %v", commit)
		}
		to := string(fields[1])
		fields = fields[2:]
		from := ""
		if strings.HasPrefix(status, "R") || strings.HasPrefix(status, "C") {
			from = to
			if len(fields) < 1 {
				return nil, seederr.WrapErrorf("malformed diff-tree rename output for %v", commit)
			}
			to = string(fields[0])
			fields = fields[1:]
		}
		result = append(result, GitFileStatus{
			Status: status,
			To:     to,
			From:   from,
		})
	}
	return result, nil
}

// ListCommitDiffs lists the files that differ between the trees of from and to,
// with renames detected. A renamed file has status "R<score>", From set to its
// path in from and To set to its path in to.
func ListCommitDiffs(gitDir string, from string, to string) ([]GitFileStatus, error) {
	gitArgs := []string{}
	if gitDir != "" {
		gitArgs = append(gitArgs, "--git-dir", gitDir)
	}
	diffOutput, err := seedshell.PureOutput("git", append(gitArgs,
		"diff-tree", "-r", "-z", "--name-status", "--find-renames", from, to)...)
	if err != nil {
		return nil, seederr.WrapErrorf("failed to diff %v and %v: %w", from, to, err)
	}
	fields := bytes.Split(diffOutput, []byte("\000"))
	result := []GitFileStatus{}
	for len(fields) > 0 {
		if len(fields[0]) == 0 {
			fields = fields[1:]
			continue
		}
		if len(fields) < 2 {
			return nil, seederr.WrapErrorf("malformed diff-tree output for %v and %v", from, to)
		}
		status := string(fields[0])
		filePath := string(fields[1])
		fields = fields[2:]
		fileFrom := ""
		if strings.HasPrefix(status, "R") || strings.HasPrefix(status, "C") {
			if len(fields) < 1 {
				return nil, seederr.WrapErrorf("malformed diff-tree rename output for %v and %v", from, to)
			}
			fileFrom = filePath
			filePath = string(fields[0])
			fields = fields[1:]
		}
		result = append(result, GitFileStatus{
			Status: status,
			To:     filePath,
			From:   fileFrom,
		})
	}
	return result, nil
}
