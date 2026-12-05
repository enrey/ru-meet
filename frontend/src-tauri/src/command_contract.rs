//! The frontend calls commands by string name, so neither compiler sees a
//! typo or a removed command. This test reads both sides: every
//! `invoke('name')` in `frontend/src` must be registered in `lib.rs`, and
//! every registered command must be named somewhere in the frontend.

use regex::Regex;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Registered commands that the frontend does not name on purpose.
const NOT_CALLED_BY_THE_FRONTEND: &[&str] = &[
    // Stress marks for TTS text, kept for the speech settings work.
    "tts_stress_texts",
];

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn registered_commands() -> BTreeSet<String> {
    let source = std::fs::read_to_string(manifest_dir().join("src/lib.rs")).unwrap();
    let start = source
        .find("generate_handler![")
        .expect("lib.rs registers commands");
    let list = &source[start + "generate_handler![".len()..];
    let attributes = Regex::new(r"#\[[^\]]*\]").unwrap();
    let comments = Regex::new(r"//[^\n]*").unwrap();
    let list = attributes.replace_all(list, "");
    let list = comments.replace_all(&list, "");
    let list = &list[..list.find(']').expect("the command list is closed")];
    list.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(|item| item.rsplit("::").next().unwrap().to_string())
        .collect()
}

fn frontend_sources(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            frontend_sources(&path, files);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "ts" || extension == "tsx")
        {
            files.push(path);
        }
    }
}

#[test]
fn frontend_commands_match_the_registered_handlers() {
    let registered = registered_commands();
    assert!(registered.len() > 100, "parsed only {} commands", registered.len());

    let invoke = Regex::new(r#"invoke(?:<[^>]*>)?\(\s*['"`](\w+)['"`]"#).unwrap();
    let literal = Regex::new(r#"['"`](\w+)['"`]"#).unwrap();
    let mut files = Vec::new();
    frontend_sources(&manifest_dir().join("../src"), &mut files);
    let mut invoked = BTreeSet::new();
    let mut named = BTreeSet::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        for capture in invoke.captures_iter(&text) {
            invoked.insert(capture[1].to_string());
        }
        // Commands chosen at run time (`invoke(command)`) are still named
        // somewhere as a string.
        for capture in literal.captures_iter(&text) {
            named.insert(capture[1].to_string());
        }
    }

    let missing: Vec<_> = invoked.difference(&registered).collect();
    assert!(
        missing.is_empty(),
        "the frontend invokes commands that lib.rs does not register: {missing:?}"
    );
    let unused: Vec<_> = registered
        .iter()
        .filter(|name| !named.contains(*name))
        .filter(|name| !NOT_CALLED_BY_THE_FRONTEND.contains(&name.as_str()))
        .collect();
    assert!(
        unused.is_empty(),
        "registered commands the frontend never names; remove them or list them in \
         NOT_CALLED_BY_THE_FRONTEND: {unused:?}"
    );
}
