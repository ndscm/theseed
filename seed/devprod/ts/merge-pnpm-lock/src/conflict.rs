//! The versions of a conflicted file in the git index.

use ::std::collections::BTreeMap;
use ::std::path::Path;
use ::std::process::Command;
use ::std::process::Stdio;

/// The role a commit plays for a conflicted file during a rebase, where a
/// patch (THEIRS) is replayed onto a new base (OURS). One commit may fill
/// several roles. The roles follow `ConflictRole` in `seed/devprod/ndscm/scm`.
///
/// The merge-base and onto-base roles need the commit history to locate, so
/// they are not available from the index alone, and not listed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConflictRole {
    /// The BASE of git rebase, which is the parent of THEIRS (patch), index
    /// stage 1. It is present whenever patch modifies the file, and absent
    /// when patch creates the file.
    PatchBase,

    /// The OURS side of git rebase: the commit the patch is being replayed
    /// onto, index stage 2. It is absent when onto deletes the file.
    Onto,

    /// The THEIRS side of git rebase: the commit being replayed, index stage
    /// 3. It is absent when patch deletes the file.
    Patch,
}

fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|err| format!("git {}: {err}", args.join(" ")))?;
    if !output.status.success() {
        return Err(format!("git {}: {}", args.join(" "), output.status));
    }
    Ok(output.stdout)
}

/// Returns the content of the file at target for each role available in the
/// git index. A missing role means that side does not have the file. The map
/// is empty if target has no unmerged entries.
pub fn read_conflicts(target: &Path) -> Result<BTreeMap<ConflictRole, String>, String> {
    let dir = target.parent().unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("unsupported path: {}", target.display()))?;
    let out = git(dir, &["ls-files", "--unmerged", "-z", "--", name])?;
    let mut contents = BTreeMap::new();
    for entry in out.split(|&b| b == 0).filter(|entry| !entry.is_empty()) {
        let entry = String::from_utf8_lossy(entry);
        // Each entry is "<mode> <object> <stage>\t<file>".
        let (info, _) = entry.split_once('\t').unwrap_or((&entry, ""));
        let unexpected = || format!("unexpected ls-files entry: {entry:?}");
        let [_, object, stage] = info.split(' ').collect::<Vec<_>>()[..] else {
            return Err(unexpected());
        };
        let role = match stage {
            "1" => ConflictRole::PatchBase,
            "2" => ConflictRole::Onto,
            "3" => ConflictRole::Patch,
            _ => return Err(unexpected()),
        };
        let blob = git(dir, &["cat-file", "blob", object])?;
        let text = String::from_utf8(blob)
            .map_err(|_| format!("{object} of {} is not UTF-8", target.display()))?;
        contents.insert(role, text);
    }
    Ok(contents)
}

/// Stages target, once its conflict is resolved.
pub fn stage(target: &Path) -> Result<(), String> {
    let dir = target.parent().unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("unsupported path: {}", target.display()))?;
    git(dir, &["add", "--", name]).map(|_| ())
}
