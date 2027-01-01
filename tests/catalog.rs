//! Verifies catalog integrity across all shipped Fluent files, source `tr!`
//! call parity, and live plural resolution via `meridian-i18n`.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};
use meridian_i18n::{Catalog, tr};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const ENGLISH_FTL: &str = include_str!("../locale/en-US/pulse.ftl");
const PLURAL_LOCALE_ENV: &str = "PULSE_PLURAL_LOCALE";

struct Asked {
    at: String,
    id: String,
    given: BTreeSet<String>,
}

#[test]
fn catalog_matches_all_source_tr_calls_with_no_orphans() {
    let english = parse_messages(&Path::new(ROOT).join("locale/en-US/pulse.ftl"));
    let mut problems = Vec::new();
    let mut used = BTreeSet::new();

    for path in rust_files(&Path::new(ROOT).join("src")) {
        let text = fs::read_to_string(&path).expect("readable Rust source");
        for asked in asked_in(&path, &text) {
            used.insert(asked.id.clone());
            match english.get(&asked.id) {
                None => problems.push(format!("{}: missing message {}", asked.at, asked.id)),
                Some(vars) if *vars != asked.given => problems.push(format!(
                    "{}: {} expects {vars:?}, given {:?}",
                    asked.at, asked.id, asked.given
                )),
                Some(_) => {}
            }
        }
    }

    for id in english.keys() {
        if !used.contains(id) {
            problems.push(format!("{id} is unused in src/"));
        }
    }

    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn translations_have_exact_key_and_variable_parity() {
    let english = parse_messages(&Path::new(ROOT).join("locale/en-US/pulse.ftl"));
    let mut problems = Vec::new();
    let mut checked = BTreeSet::new();

    for entry in fs::read_dir(Path::new(ROOT).join("locale"))
        .expect("readable locale directory")
        .flatten()
    {
        let lang = entry.file_name();
        if !entry.path().is_dir() || lang == "en-US" {
            continue;
        }
        let path = entry.path().join("pulse.ftl");
        let translated = parse_messages(&path);
        check_parity(&path, &english, &translated, &mut problems);
        checked.insert(lang.to_string_lossy().into_owned());
    }

    for expected in [
        "de", "es", "fr", "it", "ja", "ko", "pl", "pt-BR", "ru", "uk", "zh-CN",
    ] {
        assert!(
            checked.contains(expected),
            "expected {expected} catalog in locale/{expected}/"
        );
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn plural_resolution_via_meridian_i18n() {
    if let Ok(lang) = env::var(PLURAL_LOCALE_ENV) {
        assert_plurals_for(&lang);
        return;
    }

    let exe = env::current_exe().expect("test executable path");
    for (lang, posix) in [
        ("en-US", "C"),
        ("de", "de_DE.UTF-8"),
        ("es", "es_ES.UTF-8"),
        ("fr", "fr_FR.UTF-8"),
        ("it", "it_IT.UTF-8"),
        ("ja", "ja_JP.UTF-8"),
        ("ko", "ko_KR.UTF-8"),
        ("pl", "pl_PL.UTF-8"),
        ("pt-BR", "pt_BR.UTF-8"),
        ("ru", "ru_RU.UTF-8"),
        ("uk", "uk_UA.UTF-8"),
        ("zh-CN", "zh_CN.UTF-8"),
    ] {
        let output = Command::new(&exe)
            .args([
                "--exact",
                "plural_resolution_via_meridian_i18n",
                "--nocapture",
            ])
            .env(PLURAL_LOCALE_ENV, lang)
            .env("LC_ALL", posix)
            .env("LC_MESSAGES", posix)
            .env("LANG", posix)
            .env_remove("LANGUAGE")
            .env("XDG_DATA_HOME", ROOT)
            .env("XDG_DATA_DIRS", ROOT)
            .output()
            .expect("spawn plural check subprocess");

        assert!(
            output.status.success(),
            "plural check failed for {lang}:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn check_parity(
    path: &Path,
    english: &BTreeMap<String, BTreeSet<String>>,
    translated: &BTreeMap<String, BTreeSet<String>>,
    problems: &mut Vec<String>,
) {
    for (id, expected_vars) in english {
        match translated.get(id) {
            None => problems.push(format!("{}: missing key {id}", path.display())),
            Some(actual_vars) if actual_vars != expected_vars => problems.push(format!(
                "{}: {id} uses {actual_vars:?}, expected {expected_vars:?}",
                path.display()
            )),
            Some(_) => {}
        }
    }
    for id in translated.keys() {
        if !english.contains_key(id) {
            problems.push(format!("{}: extra key {id}", path.display()));
        }
    }
}

type PluralCase = (&'static str, usize, &'static str);

const PLURAL_CASES: &[(&str, &[PluralCase])] = &[
    (
        "en-US",
        &[
            ("queue-track-count", 0, "0 tracks"),
            ("queue-track-count", 1, "1 track"),
            ("queue-track-count", 2, "2 tracks"),
        ],
    ),
    (
        "de",
        &[
            ("queue-track-count", 1, "1 Titel"),
            ("queue-track-count", 2, "2 Titel"),
        ],
    ),
    (
        "es",
        &[
            ("queue-track-count", 1, "1 pista"),
            ("queue-track-count", 2, "2 pistas"),
        ],
    ),
    (
        "fr",
        &[
            ("queue-track-count", 0, "0 piste"),
            ("queue-track-count", 1, "1 piste"),
            ("queue-track-count", 2, "2 pistes"),
        ],
    ),
    (
        "it",
        &[
            ("queue-track-count", 1, "1 traccia"),
            ("queue-track-count", 2, "2 tracce"),
        ],
    ),
    ("ja", &[("queue-track-count", 3, "3曲")]),
    ("ko", &[("queue-track-count", 3, "트랙 3곡")]),
    (
        "pl",
        &[
            ("queue-track-count", 1, "1 utwór"),
            ("queue-track-count", 2, "2 utwory"),
            ("queue-track-count", 5, "5 utworów"),
            ("queue-track-count", 22, "22 utwory"),
            ("confirm-remove-tracks-title", 2, "Usunąć 2 utwory?"),
            ("confirm-remove-tracks-title", 5, "Usunąć 5 utworów?"),
        ],
    ),
    (
        "pt-BR",
        &[
            ("queue-track-count", 0, "0 faixa"),
            ("queue-track-count", 1, "1 faixa"),
            ("queue-track-count", 2, "2 faixas"),
        ],
    ),
    (
        "ru",
        &[
            ("queue-track-count", 1, "1 трек"),
            ("queue-track-count", 2, "2 трека"),
            ("queue-track-count", 5, "5 треков"),
            ("queue-track-count", 22, "22 трека"),
            ("confirm-remove-tracks-title", 2, "Убрать 2 трека?"),
            ("confirm-remove-tracks-title", 5, "Убрать 5 треков?"),
        ],
    ),
    (
        "uk",
        &[
            ("queue-track-count", 1, "1 трек"),
            ("queue-track-count", 2, "2 треки"),
            ("queue-track-count", 5, "5 треків"),
            ("queue-track-count", 22, "22 треки"),
            ("confirm-remove-tracks-title", 2, "Прибрати 2 треки?"),
            ("confirm-remove-tracks-title", 5, "Прибрати 5 треків?"),
        ],
    ),
    ("zh-CN", &[("queue-track-count", 3, "3 首曲目")]),
];

fn assert_plurals_for(lang: &str) {
    let catalog = Catalog::new("pulse", ENGLISH_FTL);
    let (_, cases) = PLURAL_CASES
        .iter()
        .find(|(code, _)| *code == lang)
        .unwrap_or_else(|| panic!("unexpected locale {lang}"));
    for &(id, count, expected) in *cases {
        assert_eq!(tr!(@ catalog, id, count = count), expected);
    }
    if lang == "en-US" {
        assert!(tr!(@ catalog, "confirm-clear-playlist-body", count = 1_usize).contains("1 track"));
        assert!(
            tr!(@ catalog, "confirm-clear-playlist-body", count = 3_usize).contains("3 tracks")
        );
    }
}

fn rust_files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(dir) = folders.pop() {
        for entry in fs::read_dir(&dir).expect("readable directory").flatten() {
            let path = entry.path();
            if path.is_dir() && entry.file_name() != "target" {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                found.push(path);
            }
        }
    }
    found
}

fn parse_messages(path: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let text = fs::read_to_string(path).expect("readable catalog");
    let resource = fluent_syntax::parser::parse(text.as_str())
        .unwrap_or_else(|(_, errors)| panic!("{} does not parse: {errors:?}", path.display()));
    let mut catalog = BTreeMap::new();
    for entry in resource.body {
        if let Entry::Message(message) = entry {
            let mut variables = BTreeSet::new();
            if let Some(pattern) = &message.value {
                variables_in(pattern, &mut variables);
            }
            let id = message.id.name.to_owned();
            assert!(
                catalog.insert(id.clone(), variables).is_none(),
                "{id} appears twice in {}",
                path.display()
            );
        }
    }
    catalog
}

fn variables_in(pattern: &Pattern<&str>, variables: &mut BTreeSet<String>) {
    for element in &pattern.elements {
        if let PatternElement::Placeable { expression } = element {
            expression_variables(expression, variables);
        }
    }
}

fn expression_variables(expression: &Expression<&str>, variables: &mut BTreeSet<String>) {
    match expression {
        Expression::Inline(inline) => inline_variables(inline, variables),
        Expression::Select { selector, variants } => {
            inline_variables(selector, variables);
            for variant in variants {
                variables_in(&variant.value, variables);
            }
        }
    }
}

fn inline_variables(inline: &InlineExpression<&str>, variables: &mut BTreeSet<String>) {
    match inline {
        InlineExpression::VariableReference { id } => {
            variables.insert(id.name.to_owned());
        }
        InlineExpression::Placeable { expression } => expression_variables(expression, variables),
        _ => {}
    }
}

fn asked_in(path: &Path, text: &str) -> Vec<Asked> {
    let mut asked = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find("tr!(") {
        let start = from + found;
        from = start + "tr!(".len();
        let before = text[..start].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ':') {
            continue;
        }
        let Some(rest) = text[from..].trim_start().strip_prefix('"') else {
            continue;
        };
        let Some((id, after)) = rest.split_once('"') else {
            continue;
        };
        let line = text[..start].matches('\n').count() + 1;
        asked.push(Asked {
            at: format!("{}:{line}", path.display()),
            id: id.to_owned(),
            given: variables_given(after),
        });
    }
    asked
}

fn variables_given(after: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut depth = 0_usize;
    let mut segment = String::new();
    let mut in_string = false;
    let mut escaped = false;
    for ch in after.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => {
                names.extend(binding_name(&segment));
                return names;
            }
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                names.extend(binding_name(&segment));
                segment.clear();
                continue;
            }
            _ => {}
        }
        if depth == 0 {
            segment.push(ch);
        }
    }
    names
}

fn binding_name(segment: &str) -> Option<String> {
    let (name, _) = segment.split_once('=')?;
    let name = name.trim();
    (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .then(|| name.to_owned())
}
