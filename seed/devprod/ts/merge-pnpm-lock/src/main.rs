//! merge-pnpm-lock is a merge driver for a conflicted pnpm-lock.yaml. It reads
//! the onto, patch-base and patch versions of the file from the git index,
//! writes the merged result to the file and stages it.

mod conflict;
mod lockfile;
mod merge;
#[cfg(test)]
mod tests;

use ::std::path::Path;
use ::std::process::ExitCode;

use conflict::ConflictRole;

fn run(args: &[String]) -> Result<(), String> {
    let [_, target] = args else {
        return Err(format!(
            "usage: {} <pnpm-lock.yaml>",
            args.first().map_or("merge-pnpm-lock", String::as_str)
        ));
    };
    let target = std::path::absolute(target).map_err(|err| format!("{target}: {err}"))?;
    if target.file_name() != Some("pnpm-lock.yaml".as_ref()) {
        return Err(format!("unsupported file: {}", target.display()));
    }

    let contents = conflict::read_conflicts(&target)?;
    // Nothing to merge.
    if contents.is_empty() {
        return Ok(());
    }
    let (Some(onto), Some(patch)) = (
        contents.get(&ConflictRole::Onto),
        contents.get(&ConflictRole::Patch),
    ) else {
        return Err(format!(
            "{} was deleted on one side, resolve it manually",
            target.display()
        ));
    };
    // patch-base is missing when both sides added the file.
    let patch_base = contents
        .get(&ConflictRole::PatchBase)
        .map_or("", String::as_str);

    let (merged, warnings) = merge::merge_pnpm_lock(onto, patch_base, patch)
        .map_err(|err| format!("cannot merge {}:\n{err}", target.display()))?;
    for warning in warnings {
        eprintln!("warning: {warning}");
    }
    write(&target, &merged)?;
    conflict::stage(&target)
}

fn write(target: &Path, text: &str) -> Result<(), String> {
    std::fs::write(target, text).map_err(|err| format!("cannot write {}: {err}", target.display()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
