//! Sets `SPATIALCODING_COMMIT` to the commit this binary is built from, so the
//! log can say which code ran (TASK-137): the short hash, `-dirty` when tracked
//! files differ from it, `unknown` outside a Git checkout.

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).env("GIT_OPTIONAL_LOCKS", "0").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn main() {
    let commit = match git(&["rev-parse", "--short=12", "--verify", "-q", "HEAD"]) {
        Some(hash) => {
            // `git diff --quiet` exits 1 when a tracked file differs from HEAD.
            let clean = Command::new("git")
                .args(["diff", "--quiet", "HEAD", "--"])
                .env("GIT_OPTIONAL_LOCKS", "0")
                .status()
                .is_ok_and(|s| s.success());
            if clean { hash } else { format!("{hash}-dirty") }
        }
        None => "unknown".to_owned(),
    };
    println!("cargo:rustc-env=SPATIALCODING_COMMIT={commit}");

    // A commit or checkout moves HEAD, the branch ref or the index; an edit
    // touches src/. Only paths that exist are watched: a missing one would
    // rerun this script on every build.
    let mut watched = vec!["src".to_owned()];
    watched.extend(git(&["rev-parse", "--git-path", "HEAD"]));
    watched.extend(git(&["rev-parse", "--git-path", "index"]));
    watched.extend(git(&["rev-parse", "--git-path", "packed-refs"]));
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        watched.extend(git(&["rev-parse", "--git-path", &branch]));
    }
    for path in watched.iter().filter(|p| Path::new(p).exists()) {
        println!("cargo:rerun-if-changed={path}");
    }
}
