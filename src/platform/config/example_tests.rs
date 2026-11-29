//! `neser.conf.example` documents every key the config file accepts.
//!
//! The keys are read from the source of each `apply_config_value`, so a key
//! added to a parser without a line in the example turns this test red; a
//! hand-kept key list would drift the same way the example did.

const EXAMPLE: &str = include_str!("../../../neser.conf.example");

/// The source of every `apply_config_value` a config-file key is offered to.
const PARSERS: &[(&str, &str)] = &[
    ("platform/config/parse.rs", include_str!("parse.rs")),
    ("platform/config/mod.rs", include_str!("mod.rs")),
    ("platform/config/audio.rs", include_str!("audio.rs")),
    ("platform/config/video.rs", include_str!("video.rs")),
    ("platform/config/debugger.rs", include_str!("debugger.rs")),
    ("platform/config/cartridge.rs", include_str!("cartridge.rs")),
    (
        "nes/console/config/defaults.rs",
        include_str!("../../nes/console/config/defaults.rs"),
    ),
    (
        "gb/console/config.rs",
        include_str!("../../gb/console/config.rs"),
    ),
    (
        "gba/console/config.rs",
        include_str!("../../gba/console/config.rs"),
    ),
    (
        "snes/console/config.rs",
        include_str!("../../snes/console/config.rs"),
    ),
];

fn indentation(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn string_literals(line: &str) -> impl Iterator<Item = &str> {
    line.split('"').skip(1).step_by(2)
}

/// The keys matched by the outer `match key` of `apply_config_value` in
/// `source`. Arms of a nested match on the value sit deeper and are skipped;
/// this relies on rustfmt's layout, which the gate enforces.
fn config_keys(source: &str) -> Vec<String> {
    let mut lines = source
        .lines()
        .skip_while(|line| !line.contains("fn apply_config_value"))
        .skip_while(|line| !line.contains("match key"));
    let Some(match_line) = lines.next() else {
        return Vec::new();
    };
    let match_indent = indentation(match_line);
    let mut lines = lines.filter(|line| !line.trim().is_empty()).peekable();
    let Some(arm_indent) = lines.peek().map(|line| indentation(line)) else {
        return Vec::new();
    };
    let mut keys = Vec::new();
    for line in lines {
        let trimmed = line.trim_start();
        if indentation(line) == match_indent && trimmed.starts_with('}') {
            break;
        }
        if indentation(line) == arm_indent
            && (trimmed.starts_with('"') || trimmed.starts_with("| \""))
        {
            let pattern = trimmed.split("=>").next().unwrap_or(trimmed);
            keys.extend(string_literals(pattern).map(str::to_string));
        }
    }
    keys
}

/// Whether `example` has a `key=` line for `key`, with dashes read as
/// underscores as the parser reads them, and not as the tail of a longer key.
fn documents(example: &str, key: &str) -> bool {
    let example = example.replace('-', "_");
    let needle = format!("{key}=");
    example.match_indices(&needle).any(|(at, _)| {
        !example[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

#[test]
fn config_keys_takes_the_outer_match_arms_only() {
    let source = r#"
    pub(crate) fn apply_config_value(&mut self, key: &str, value: &str) -> Result<(), String> {
        match key.as_str() {
            "plain" => {}
            "mode" => match value {
                "zero" | "0" => {}
                _ => {}
            },
            "first" | "second"
            | "third" => {}
            _ => {}
        }
        let after = match key.as_str() {
            "not_this_match" => 1,
        };
    }
"#;
    assert_eq!(
        config_keys(source),
        ["plain", "mode", "first", "second", "third"]
    );
}

#[test]
fn config_keys_finds_keys_in_every_parser() {
    for (path, source) in PARSERS {
        assert!(
            !config_keys(source).is_empty(),
            "no config-file keys found in apply_config_value of src/{path}"
        );
    }
}

#[test]
fn documents_requires_the_whole_key() {
    assert!(!documents(
        "#nes-controller_port1=joypad",
        "controller_port1"
    ));
    assert!(documents("#controller-port1=standard", "controller_port1"));
    assert!(documents("#skip-bios-intro=false", "skip_bios_intro"));
    assert!(!documents("# skip-bios-intro is a key", "skip_bios_intro"));
}

#[test]
fn every_config_key_is_documented_in_the_example() {
    let missing: Vec<String> = PARSERS
        .iter()
        .flat_map(|(path, source)| {
            config_keys(source)
                .into_iter()
                .filter(|key| !documents(EXAMPLE, key))
                .map(move |key| format!("{key} (src/{path})"))
        })
        .collect();
    assert!(
        missing.is_empty(),
        "neser.conf.example has no `key=` line for: {}",
        missing.join(", ")
    );
}
