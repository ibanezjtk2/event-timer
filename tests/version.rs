// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Felix Spindler <f-spindler@pm.me>

//! Smoke test of the version: `--version` names the commit of this very clone
//! and, between releases and unless the clone is shallow, its number of
//! commits. A build that kept an old number or lost it is red.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

#[test]
fn version_belongs_to_this_clone() {
    let Some(commit) = git(&["rev-parse", "--short=7", "HEAD"]) else {
        eprintln!("skipped: no git clone");
        return;
    };
    let out = Command::new(env!("CARGO_BIN_EXE_event-timer"))
        .arg("--version")
        .output()
        .expect("run event-timer --version");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let (version, meta) = text.split_once('+').expect("version+commit");
    assert!(meta.starts_with(&commit), "{text} is not commit {commit}");
    if version.contains('-')
        && git(&["rev-parse", "--is-shallow-repository"]).as_deref() == Some("false")
    {
        let count = git(&["rev-list", "--count", "HEAD"]).expect("count");
        assert!(
            version.ends_with(&format!(".{count}")),
            "{text} lacks {count}"
        );
    }
}
