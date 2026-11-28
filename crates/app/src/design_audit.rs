//! Design-system audit (mechanical proof for the token rules), run with `cargo test`.
//!
//! Scans every app source file (`src/**/*.rs`) and the hand-written stylesheets
//! (`assets/tokens.css`, `tailwind.input.css`). The compiled `assets/tailwind.css` is a generated
//! artifact: it is not audited, because every value it uses resolves through the variables that
//! `tokens.css` re-points.
//!
//! * hex colours only in `tokens.css`
//! * border radii only 3px / 5px / 50% (as tokens), Tailwind radius classes mapped to tokens
//! * padding / margin / gap only on the 4 px grid {0, 4, 8, 12, 16, 24}
//! * WCAG contrast of the token pairs
//! * role colours: green only through the 8 px LED class, red only in record UI, filled accent
//!   only on the Play button

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_sources() -> Vec<(PathBuf, String)> {
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") && p.file_name().is_some_and(|n| n != "design_audit.rs" && n != "site_audit.rs") {
                out.push((p.clone(), std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    let mut v = Vec::new();
    walk(&root().join("src"), &mut v);
    v
}

fn stylesheets() -> Vec<(PathBuf, String)> {
    ["assets/tokens.css", "tailwind.input.css"].iter().map(|f| (root().join(f), std::fs::read_to_string(root().join(f)).unwrap())).collect()
}

fn all_sources() -> Vec<(PathBuf, String)> {
    let mut v = rust_sources();
    v.extend(stylesheets());
    v
}

fn line_of(s: &str, at: usize) -> usize {
    s[..at].matches('\n').count() + 1
}

/// `#` followed by exactly 3, 4, 6 or 8 hex digits and then a non-alphanumeric character.
fn hex_colors(s: &str) -> Vec<(usize, String)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    for (i, _) in s.match_indices('#') {
        let n = b[i + 1..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        let next = b.get(i + 1 + n).copied().unwrap_or(b' ');
        if matches!(n, 3 | 4 | 6 | 8) && !next.is_ascii_alphanumeric() && next != b'_' {
            out.push((line_of(s, i), s[i..i + 1 + n].to_string()));
        }
    }
    out
}

#[test]
fn no_hex_colors_outside_the_token_file() {
    let mut bad = Vec::new();
    for (p, s) in all_sources() {
        if p.ends_with("assets/tokens.css") {
            continue;
        }
        for (line, hex) in hex_colors(&s) {
            bad.push(format!("{}:{line} {hex}", p.display()));
        }
    }
    assert!(bad.is_empty(), "hardcoded hex colours:\n{}", bad.join("\n"));
}

/// Values of every `prop…: value` declaration (CSS and inline `style:` strings) whose property
/// starts with `prop`.
fn declarations<'a>(s: &'a str, prop: &str) -> Vec<(usize, &'a str, &'a str)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(k) = s[from..].find(prop) {
        let i = from + k;
        from = i + prop.len();
        // Must start a property name: preceded by a separator, not part of a longer word / var name.
        let prev = s[..i].chars().last().unwrap_or(' ');
        if prev.is_alphanumeric() || prev == '-' || prev == '_' {
            continue;
        }
        let rest = &s[i..];
        let Some(colon) = rest.find(':') else { continue };
        let name = &rest[..colon];
        if name.contains(|c: char| !(c.is_ascii_lowercase() || c == '-')) {
            continue;
        }
        let end = rest[colon + 1..].find([';', '"', '}', '\n']).map_or(rest.len(), |e| colon + 1 + e);
        out.push((line_of(s, i), name, rest[colon + 1..end].trim()));
    }
    out
}

#[test]
fn border_radii_are_tokens_only() {
    let mut bad = Vec::new();
    for (p, s) in all_sources() {
        let tokens_file = p.ends_with("assets/tokens.css");
        for (line, _, v) in declarations(&s, "border-radius") {
            // Every radius declaration references a token (or is 0); the tokens are checked below.
            let ok = v.starts_with("var(--bl-radius-") || v == "0";
            if !ok {
                bad.push(format!("{}:{line} border-radius: {v}", p.display()));
            }
        }
        if tokens_file {
            for (line, _, v) in declarations(&s, "--bl-radius-") {
                if !matches!(v.split_whitespace().next(), Some("3px" | "5px" | "50%")) {
                    bad.push(format!("{}:{line} radius token {v}", p.display()));
                }
            }
        }
        // Tailwind arbitrary radii other than the 3px token.
        for (i, _) in s.match_indices("rounded-[") {
            let v = &s[i..s[i..].find(']').map_or(s.len(), |e| i + e + 1)];
            if v != "rounded-[3px]" {
                bad.push(format!("{}:{} {v}", p.display(), line_of(&s, i)));
            }
        }
    }
    assert!(bad.is_empty(), "radius values outside {{3px, 5px, 50%}}:\n{}", bad.join("\n"));
    // Every Tailwind radius utility in use is re-pointed at a token in tokens.css.
    let tokens = std::fs::read_to_string(root().join("assets/tokens.css")).unwrap();
    assert!(tokens.contains("--radius: var(--bl-radius-md)"), "rounded-lg / rounded-md derive from radius-md");
    for cls in [".rounded,", ".rounded-sm", ".rounded-t", ".rounded-full", ".rounded-\\[3px\\]"] {
        assert!(tokens.contains(cls), "{cls} is mapped to a token");
    }
}

const SPACING_PREFIXES: [&str; 19] = ["p", "px", "py", "pt", "pb", "pl", "pr", "m", "mx", "my", "mt", "mb", "ml", "mr", "gap", "gap-x", "gap-y", "space-x", "space-y"];

/// Off-grid Tailwind spacing utilities in a source (allowed steps: 0 1 2 3 4 6 = 0…24 px).
fn off_grid_classes(s: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let is_tok = |c: char| c.is_ascii_alphanumeric() || "-.[]:/%_".contains(c);
    let mut i = 0;
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    while i < chars.len() {
        if !is_tok(chars[i].1) {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && is_tok(chars[i].1) {
            i += 1;
        }
        let (a, b) = (chars[start].0, if i < chars.len() { chars[i].0 } else { s.len() });
        let word = &s[a..b];
        let core = word.rsplit(':').next().unwrap_or(word).trim_start_matches('-');
        for pre in SPACING_PREFIXES {
            if let Some(v) = core.strip_prefix(pre).and_then(|r| r.strip_prefix('-')) {
                // Longer prefixes (gap-x) are checked separately; skip "gap-x-…" when testing "gap".
                if pre == "gap" && (v.starts_with("x-") || v.starts_with("y-")) {
                    continue;
                }
                if !matches!(v, "0" | "1" | "2" | "3" | "4" | "6" | "auto") && (v.starts_with(|c: char| c.is_ascii_digit()) || v.starts_with('[') || v == "px") {
                    out.push((line_of(s, a), word.to_string()));
                }
            }
        }
    }
    out
}

#[test]
fn spacing_is_on_the_4px_grid() {
    let mut bad = Vec::new();
    for (p, s) in all_sources() {
        for (line, w) in off_grid_classes(&s) {
            bad.push(format!("{}:{line} class {w}", p.display()));
        }
        for prop in ["padding", "margin", "gap"] {
            for (line, name, v) in declarations(&s, prop) {
                if name.starts_with("--") {
                    continue;
                }
                for part in v.split_whitespace() {
                    let ok = matches!(part, "0" | "0px" | "4px" | "8px" | "12px" | "16px" | "24px" | "auto" | "!important") || part.starts_with("var(--bl-space-");
                    if !ok {
                        bad.push(format!("{}:{line} {name}: {v}", p.display()));
                    }
                }
            }
        }
    }
    // The spacing tokens themselves are the scale.
    let tokens = std::fs::read_to_string(root().join("assets/tokens.css")).unwrap();
    for (line, _, v) in declarations(&tokens, "--bl-space-") {
        if !matches!(v, "4px" | "8px" | "12px" | "16px" | "24px") {
            bad.push(format!("tokens.css:{line} spacing token {v}"));
        }
    }
    assert!(bad.is_empty(), "spacing off the 4px grid:\n{}", bad.join("\n"));
}

// ---------------------------------------------------------------------------------------------
// WCAG contrast of the token pairs.

fn token(name: &str) -> (f64, f64, f64) {
    let css = std::fs::read_to_string(root().join("assets/tokens.css")).unwrap();
    let key = format!("--bl-{name}:");
    let i = css.find(&key).unwrap_or_else(|| panic!("token {name} missing"));
    let v = css[i + key.len()..].trim_start();
    let hex = &v[1..7];
    let c = |k: usize| u8::from_str_radix(&hex[k..k + 2], 16).unwrap() as f64 / 255.0;
    (c(0), c(2), c(4))
}

fn luminance((r, g, b): (f64, f64, f64)) -> f64 {
    let lin = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast(a: &str, b: &str) -> f64 {
    let (la, lb) = (luminance(token(a)), luminance(token(b)));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[test]
fn token_contrast_meets_wcag() {
    for (fg, bg, min) in [("text-primary", "bg-panel", 4.5), ("text-secondary", "bg-panel", 4.5), ("accent", "bg-base", 3.0), ("text-muted", "bg-panel", 3.0)] {
        let c = contrast(fg, bg);
        assert!(c >= min, "{fg} on {bg}: {c:.2}:1 < {min}:1");
    }
}

#[test]
fn the_token_set_is_exactly_the_specified_one() {
    let css = std::fs::read_to_string(root().join("assets/tokens.css")).unwrap();
    let colors = ["bg-base", "bg-panel", "bg-raised", "bg-hover", "border-subtle", "border", "text-primary", "text-secondary", "text-muted", "accent", "accent-hover", "accent-dim", "record", "signal"];
    let defined: Vec<&str> = css.match_indices("--bl-").filter_map(|(i, _)| {
        let rest = &css[i + 5..];
        let end = rest.find(':')?;
        let name = &rest[..end];
        (rest[end + 1..].trim_start().starts_with('#')).then_some(name)
    }).collect();
    assert_eq!(defined, colors, "colour tokens, in order");
}

// ---------------------------------------------------------------------------------------------
// Role colours and the single filled accent.

#[test]
fn green_only_as_led_dots_and_red_only_in_record_ui() {
    let mut bad = Vec::new();
    for (p, s) in rust_sources() {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        for pat in ["bg-success", "text-success", "border-success", "--bl-signal"] {
            for (i, _) in s.match_indices(pat) {
                bad.push(format!("{name}:{} green outside an LED: {pat}", line_of(&s, i)));
            }
        }
        let record_ui = matches!(name.as_str(), "recording.rs" | "topbar.rs");
        for pat in ["bg-destructive", "text-destructive", "border-destructive", "--bl-record", "bl-btn-record", "bl-led-record"] {
            if !record_ui {
                for (i, _) in s.match_indices(pat) {
                    bad.push(format!("{name}:{} red outside record UI: {pat}", line_of(&s, i)));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // The signal colour is only reachable through the 8 px LED class.
    let css = std::fs::read_to_string(root().join("assets/tokens.css")).unwrap();
    let uses: Vec<usize> = css.match_indices("var(--bl-signal)").map(|(i, _)| line_of(&css, i)).collect();
    let led_line = css.lines().position(|l| l.starts_with(".bl-led-signal")).unwrap() + 1;
    let success_line = css.lines().position(|l| l.trim_start().starts_with("--success:")).unwrap() + 1;
    // The mixer meter is the one sanctioned place where green, amber and red meet.
    let meter_line = css.lines().position(|l| l.starts_with(".bl-meter-signal")).unwrap() + 1;
    assert!(uses.iter().all(|&l| l == led_line || l == success_line || l == meter_line), "--bl-signal used outside .bl-led-signal / .bl-meter-signal: lines {uses:?}");
    assert!(css.contains(".bl-led { width: 8px; height: 8px;"), "LED dots are 8 px");
}

/// The meter colours and the filled Mute/Solo state are mixer-only exceptions: their classes
/// exist in tokens.css and are used by views/mixer.rs and nowhere else.
#[test]
fn meter_colours_and_filled_mute_solo_stay_in_the_mixer() {
    let css = std::fs::read_to_string(root().join("assets/tokens.css")).unwrap();
    let classes = ["bl-meter-signal", "bl-meter-accent", "bl-meter-record", "bl-meter-clip", "bl-btn-ms-on"];
    for cls in classes {
        assert!(css.contains(&format!(".{cls}")), "{cls} defined in tokens.css");
    }
    for (p, s) in rust_sources() {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name == "mixer.rs" && p.parent().is_some_and(|d| d.ends_with("views")) || name == "design_audit.rs" {
            continue;
        }
        for cls in classes {
            assert!(!s.contains(cls), "{name}: {cls} is reserved for the mixer panel");
        }
    }
    // Meter bands use exactly the three role tokens.
    assert!(css.contains(".bl-meter-signal { background: var(--bl-signal); }"));
    assert!(css.contains(".bl-meter-accent { background: var(--bl-accent); }"));
    assert!(css.contains(".bl-meter-record { background: var(--bl-record); }"));
}

#[test]
fn play_is_the_only_filled_accent_control_and_buttons_share_one_height() {
    let sources = rust_sources();
    // The filled style exists once (the Play variant) and is used once (the transport button).
    let play_uses: Vec<String> = sources.iter().filter(|(_, s)| s.contains("ButtonVariant::Play")).map(|(p, _)| p.file_name().unwrap().to_string_lossy().to_string()).collect();
    assert_eq!(play_uses, vec!["topbar.rs".to_string()]);
    for (p, s) in &sources {
        let name = p.file_name().unwrap().to_string_lossy();
        // A filled accent block carrying text = a filled-accent control.
        assert!(!s.contains("bg-primary text-primary-foreground"), "{name}: filled accent control");
        assert!(!s.contains("bg-accent text-accent-foreground"), "{name}: filled accent control");
        if name != "button.rs" {
            assert!(!s.contains("bl-btn-play"), "{name}: bl-btn-play used outside the Button component");
        }
    }
    let button = std::fs::read_to_string(root().join("src/ui/button.rs")).unwrap();
    let sizes = &button[button.find("fn class(self) -> &'static str {\n        match self {\n            // One control height").expect("size table")..];
    let sizes = &sizes[..sizes.find("}\n    }").unwrap()];
    for line in sizes.lines().filter(|l| l.contains("=>")) {
        assert!(line.contains("\"h-6 ") || line.contains("\"size-6\""), "button size not 24 px: {line}");
    }
}

#[test]
fn the_audit_helpers_catch_violations() {
    // Mutation check of the checkers themselves: a clean source passes, each violation is found.
    assert_eq!(hex_colors("style: \"color: #D4A24E;\" #[derive(Debug)] \"#{t}\" #abc").len(), 2);
    assert!(off_grid_classes("class: \"px-2 gap-1 py-1 p-3 m-0 gap-x-2\"").is_empty());
    let bad = off_grid_classes("class: \"px-1.5 hover:py-0.5 gap-[3px] p-5 -mt-px\"");
    assert_eq!(bad.iter().map(|b| b.1.as_str()).collect::<Vec<_>>(), vec!["px-1.5", "hover:py-0.5", "gap-[3px]", "p-5", "-mt-px"]);
    let d = declarations("style: \"padding-top: 3px; margin-left: 8px;\"", "padding");
    assert_eq!(d, vec![(1, "padding-top", "3px")]);
    assert_eq!(declarations("a { border-radius: 6px }", "border-radius")[0].2, "6px");
}

