//! Immich's own web page inside our window: which links stay inside, and how it is adjusted.
//!
//! The page gets **no** rights in the app (there is no capability for the `gallery` webview). We talk to
//! it in one direction only: run a script, read the result.

use crate::i18n;
use crate::theme::Theme;
use std::collections::HashMap;
use tauri::Url;

const SCRIPT: &str = include_str!("gallery.js");
const CSS: &str = include_str!("gallery.css");
const TOKENS: &str = include_str!("../design-system/tokens.json");

/// Places in the library. Our navigation can only go to these.
pub const PLACES: [&str; 10] = [
    "/photos",
    "/explore",
    "/map",
    "/people",
    "/favorites",
    "/albums",
    "/sharing",
    "/archive",
    "/trash",
    "/user-settings",
];

/// What to do with a page that wants to open.
#[derive(Debug, PartialEq, Eq)]
pub enum Link {
    Stay,
    Browser,
    Block,
}

/// Only the user's server runs inside the window. The exception is signing in: Immich can hand that
/// over to another site (OAuth), which then leads back to the server.
pub fn decide(server: &Url, from: Option<&Url>, to: &Url) -> Link {
    if to.as_str() == "about:blank" || to.origin() == server.origin() {
        return Link::Stay;
    }
    match to.scheme() {
        "https" | "http" => {
            let signing_in = from.is_some_and(|f| {
                let starts_here = f.origin() == server.origin()
                    && (f.path().starts_with("/auth/") || f.path() == "/user-settings");
                // Already there: the sign-in site may go on to its own pages.
                let under_way = f.origin() != server.origin() && f.scheme().starts_with("http");
                starts_here || under_way
            });
            // Never continue a sign-in unencrypted, unless the server itself is.
            if signing_in && (to.scheme() == "https" || server.scheme() == "http") {
                Link::Stay
            } else {
                Link::Browser
            }
        }
        "mailto" => Link::Browser,
        _ => Link::Block,
    }
}

/// The address of a place in the library, if it is one.
pub fn place(server: &Url, path: &str) -> Option<Url> {
    PLACES.contains(&path).then(|| server.join(path).ok())?
}

/// Immich understands a JSON filter in the address.
pub fn search(server: &Url, text: &str, smart: bool) -> Option<Url> {
    let field = if smart { "query" } else { "originalFileName" };
    let mut url = server.join("/search").ok()?;
    url.query_pairs_mut()
        .append_pair("query", &serde_json::json!({ field: text }).to_string());
    Some(url)
}

/// Goes to a page without loading everything again, if Immich's router is there.
pub fn open_script(url: &Url) -> String {
    let url = serde_json::to_string(url.as_str()).expect("string");
    format!(
        "(() => {{ const a = document.createElement('a'); a.href = {url}; \
         if (window.__pictray) {{ document.body.append(a); a.click(); a.remove(); }} \
         else location.href = a.href; }})()"
    )
}

// ---------------------------------------------------------------- styles

/// All tokens for one system and mode.
fn tokens(theme: &Theme) -> HashMap<String, String> {
    let all: serde_json::Value = serde_json::from_str(TOKENS).expect("tokens.json");
    let mut out = HashMap::new();
    for part in [
        &all["base"],
        &all["os"][theme.os],
        &all["theme"][format!("{}-{}", theme.os, theme.theme)],
    ] {
        for (k, v) in part.as_object().expect("tokens") {
            out.insert(k.clone(), v.as_str().unwrap_or_default().to_string());
        }
    }
    out.insert("accent".into(), theme.accent.clone());
    out
}

fn css(theme: &Theme) -> String {
    let mut css = CSS.to_string();
    let mut tokens = tokens(theme);
    let round = &tokens["radius-layer"];
    // Immich's page has a language of its own. What counts here is where our navigation is.
    let corners = if i18n::current().is_right_to_left() {
        format!("0 {round} {round} 0")
    } else {
        format!("{round} 0 0 {round}")
    };
    tokens.insert("page-corners".into(), corners);
    for (name, value) in tokens {
        css = css.replace(&format!("@{name}@"), &value);
    }
    css
}

pub fn script(server: &Url, theme: &Theme) -> String {
    let text = |s: &str| serde_json::to_string(s).expect("string");
    SCRIPT
        .replace("__ORIGIN__", &text(&server.origin().ascii_serialization()))
        .replace("__CSS__", &text(&css(theme)))
}

/// Windows has changed its colors while the page is open.
pub fn restyle_script(theme: &Theme) -> String {
    let css = serde_json::to_string(&css(theme)).expect("string");
    format!("window.__pictray?.restyle({css})")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        s.parse().unwrap()
    }

    fn theme(os: &'static str, theme: &'static str) -> Theme {
        Theme {
            os,
            theme,
            accent: "#123456".into(),
            on_accent: "#ffffff",
            material: true,
            text_scale: 1.0,
            dark_taskbar: true,
        }
    }

    #[test]
    fn only_the_own_server_stays_inside() {
        let s = u("https://photos.example:8443");
        let here = u("https://photos.example:8443/photos");
        assert_eq!(
            decide(&s, Some(&here), &u("https://photos.example:8443/albums")),
            Link::Stay
        );
        for other in [
            "https://photos.example/",
            "http://photos.example:8443/",
            "https://photos.example.evil.net:8443/",
            "https://immich.app/docs",
        ] {
            assert_eq!(decide(&s, Some(&here), &u(other)), Link::Browser, "{other}");
        }
        assert_eq!(
            decide(&s, Some(&here), &u("file:///C:/Windows/win.ini")),
            Link::Block
        );
        assert_eq!(
            decide(&s, Some(&here), &u("ms-settings:display")),
            Link::Block
        );
        assert_eq!(decide(&s, None, &u("https://immich.app/")), Link::Browser);
    }

    #[test]
    fn signing_in_elsewhere_works() {
        let s = u("https://photos.example");
        let login = u("https://photos.example/auth/login");
        let sso = u("https://sso.example/authorize?x=1");
        assert_eq!(decide(&s, Some(&login), &sso), Link::Stay);
        assert_eq!(
            decide(&s, Some(&sso), &u("https://sso.example/consent")),
            Link::Stay
        );
        assert_eq!(
            decide(&s, Some(&login), &u("http://sso.example/")),
            Link::Browser
        );
    }

    #[test]
    fn navigation_is_limited_to_known_places() {
        let s = u("http://localhost:2283");
        assert_eq!(
            place(&s, "/albums").unwrap().as_str(),
            "http://localhost:2283/albums"
        );
        assert!(place(&s, "/admin/users").is_none());
        assert!(place(&s, "//evil.example").is_none());
        let q = search(&s, "Öl & \"Wasser\"", false).unwrap();
        assert_eq!(
            q.query_pairs().next().unwrap().1,
            r#"{"originalFileName":"Öl & \"Wasser\""}"#
        );
    }

    #[test]
    fn every_placeholder_is_filled() {
        for os in ["10", "11"] {
            for t in ["light", "dark"] {
                let css = css(&theme(os, t));
                assert!(!css.lines().skip(2).any(|l| l.contains('@')), "{css}");
                assert!(css.contains("#123456"));
            }
        }
        let script = script(&u("http://localhost:2283/"), &theme("11", "dark"));
        assert!(script.contains("\"http://localhost:2283\""));
        assert!(!script.contains("!== __ORIGIN__"));
    }
}
