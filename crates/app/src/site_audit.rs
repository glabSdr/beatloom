//! Website audit (`site/`), run with `cargo test`: the site must stay the app's sibling —
//! same tokens, readable contrast, no external code, small, and with working in-page links.

use std::path::PathBuf;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(repo().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn rgb(name: &str) -> (f64, f64, f64) {
    let css = read("crates/app/assets/tokens.css");
    let key = format!("--bl-{name}:");
    let i = css.find(&key).unwrap_or_else(|| panic!("token {name}"));
    let hex = &css[i + key.len()..].trim_start()[1..7];
    let c = |k: usize| u8::from_str_radix(&hex[k..k + 2], 16).unwrap() as f64 / 255.0;
    (c(0), c(2), c(4))
}

fn contrast(fg: &str, bg: &str) -> f64 {
    let lum = |(r, g, b): (f64, f64, f64)| {
        let l = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * l(r) + 0.7152 * l(g) + 0.0722 * l(b)
    };
    let (a, b) = (lum(rgb(fg)), lum(rgb(bg)));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn site_text_meets_the_app_contrast_rules() {
    // Every text colour the site uses, on every background it sits on: body text ≥ 4.5:1.
    let css = read("site/assets/site.css");
    let mut text_tokens: Vec<&str> = css.match_indices("color: var(--bl-").filter_map(|(i, _)| {
        let prev = &css[..i];
        if prev.ends_with("background-") || prev.ends_with("border-") { return None; }
        let rest = &css[i + "color: var(--bl-".len()..];
        Some(&rest[..rest.find(')').unwrap()])
    }).collect();
    text_tokens.sort();
    text_tokens.dedup();
    assert!(!text_tokens.contains(&"text-muted"), "muted text fails 4.5:1 on bg-base; the site uses text-secondary instead");
    for fg in text_tokens.iter().filter(|t| **t != "bg-base") {
        for bg in ["bg-base", "bg-panel", "bg-raised"] {
            let c = contrast(fg, bg);
            assert!(c >= 4.5, "{fg} on {bg}: {c:.2}:1");
        }
    }
    // Dark text on the filled accent button.
    assert!(contrast("bg-base", "accent") >= 4.5);
    assert!(contrast("bg-base", "accent-hover") >= 4.5);
}

#[test]
fn site_uses_only_the_app_tokens_and_no_external_code() {
    let css = read("site/assets/site.css");
    let html = read("site/index.html");
    for (name, src) in [("site.css", &css), ("index.html", &html)] {
        let hex = src.match_indices('#').filter(|(i, _)| {
            let t: String = src[i + 1..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            matches!(t.len(), 3 | 6 | 8) && !src[i + 1 + t.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_')
        }).count();
        assert_eq!(hex, 0, "{name}: hex colours (use the tokens)");
    }
    for radius in css.match_indices("border-radius:").map(|(i, _)| css[i + 14..].split([';', '}']).next().unwrap().trim()) {
        assert!(radius.starts_with("var(--bl-radius-"), "site radius {radius}");
    }
    // One inline script, no external scripts, no web fonts, no trackers.
    assert_eq!(html.matches("<script").count(), 1);
    assert!(!html.contains("<script src"), "no external scripts");
    assert!(!css.contains("@font-face") && !css.contains("@import") && !html.contains("fonts.googleapis"), "no web fonts");
    assert!(!html.contains("gtag") && !html.contains("analytics"), "no analytics");
}

#[test]
fn site_is_small_accessible_and_its_anchors_resolve() {
    let html = read("site/index.html");
    let weight = html.len() + read("site/assets/site.css").len() + read("crates/app/assets/tokens.css").len();
    assert!(weight < 300 * 1024, "page weight {weight} B (excluding screenshots) must stay under 300 KB");
    // In-page links resolve to ids.
    for (i, _) in html.match_indices("href=\"#") {
        let id = &html[i + 7..i + 7 + html[i + 7..].find('"').unwrap()];
        assert!(html.contains(&format!("id=\"{id}\"")), "dangling anchor #{id}");
    }
    // Images carry alt text; sections are labelled; the page declares English.
    for (i, _) in html.match_indices("<img") {
        let tag = &html[i..i + html[i..].find('>').unwrap()];
        assert!(tag.contains("alt="), "image without alt: {tag}");
    }
    assert!(html.contains("<html lang=\"en\">"));
    for id in ["features", "open", "downloads", "screenshots", "source"] {
        assert!(html.contains(&format!("id=\"{id}\"")), "section #{id}");
    }
    // Focus is visible for keyboard users.
    assert!(read("site/assets/site.css").contains(":focus-visible"));
}

#[test]
fn site_claims_match_the_code() {
    let html = read("site/index.html");
    // License.
    assert!(read("Cargo.toml").contains("license = \"GPL-3.0-only\"") && html.contains("GPL-3.0"));
    // "No telemetry": only the optional AI crate opens network connections.
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() { walk(&p, out) } else if p.extension().is_some_and(|x| x == "rs") {
                out.push((p.display().to_string(), std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    let mut files = Vec::new();
    walk(&repo().join("crates/core/src"), &mut files);
    walk(&repo().join("crates/app/src"), &mut files);
    for (p, s) in &files {
        if p.ends_with("site_audit.rs") { continue; }
        for net in ["ureq::", "TcpStream", "UdpSocket", "reqwest"] {
            assert!(!s.contains(net), "{p} uses {net}: the site's no-telemetry claim needs revisiting");
        }
    }
    assert!(html.contains("only network traffic is the optional AI arrangement feature"));
}
