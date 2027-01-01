//! Store information about a Steam game: description and system requirements.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::covers;

/// Cached answers older than this are fetched again.
const MAX_AGE: Duration = Duration::from_secs(7 * 86_400);

/// One requirement, e.g. `("Memory", "8 GB RAM")`. The label may be empty.
pub type Requirement = (String, String);

#[derive(Debug, Default)]
pub struct Details {
    pub summary: String,
    pub about: String,
    pub developers: String,
    pub publishers: String,
    pub release_date: String,
    pub genres: Vec<String>,
    pub metacritic: Option<u64>,
    pub minimum: Vec<Requirement>,
    pub recommended: Vec<Requirement>,
    pub screenshots: Vec<Screenshot>,
}

/// Addresses of one screenshot in two sizes.
#[derive(Clone, Debug, PartialEq)]
pub struct Screenshot {
    pub small: String,
    pub full: String,
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let entity = rest
            .find(';')
            .filter(|&end| end <= 9)
            .map(|end| &rest[1..end]);
        let decoded = entity.and_then(|name| match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "trade" => Some('™'),
            "reg" => Some('®'),
            "copy" => Some('©'),
            _ => {
                let number = name.strip_prefix('#')?;
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => number.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        match (decoded, entity) {
            (Some(c), Some(name)) => {
                out.push(c);
                rest = &rest[name.len() + 2..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Reduces Steam's HTML to plain lines; markup is never interpreted.
fn lines(html: &str) -> Vec<String> {
    let mut text = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[start + 1..start + end].trim_start_matches('/');
        let name: String = tag
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        if matches!(name.as_str(), "br" | "p" | "li" | "ul" | "h1" | "h2" | "h3") {
            text.push('\n');
        }
        rest = &rest[start + end + 1..];
    }
    text.push_str(rest);
    decode_entities(&text)
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect()
}

fn requirements(html: &str) -> Vec<Requirement> {
    lines(html)
        .into_iter()
        .filter(|line| line != "Minimum:" && line != "Recommended:")
        .map(|line| match line.split_once(':') {
            // Only short prefixes are labels; longer ones are sentences.
            Some((label, value)) if label.len() <= 30 && !value.trim().is_empty() => (
                label.trim_end_matches(['*', ' ']).to_owned(),
                value.trim().to_owned(),
            ),
            _ => (String::new(), line),
        })
        .collect()
}

/// Only pictures on Steam's own servers are fetched.
fn is_steam_picture(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split('/').next())
        .is_some_and(|host| host.ends_with(".steamstatic.com"))
}

/// `body` is the answer of the store's `appdetails` endpoint.
fn parse(body: &Value, app_id: u64) -> Option<Details> {
    let entry = &body[app_id.to_string()];
    if entry["success"] != true {
        return None;
    }
    let data = &entry["data"];
    let html = |value: &Value| value.as_str().map(lines).unwrap_or_default();
    let joined = |value: &Value| {
        let items = value.as_array().into_iter().flatten();
        items
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    };
    // Games without requirements have an empty array here, which yields nothing.
    let level = |name: &str| {
        data["pc_requirements"][name]
            .as_str()
            .map(requirements)
            .unwrap_or_default()
    };
    Some(Details {
        summary: html(&data["short_description"]).join(" "),
        about: html(&data["about_the_game"]).join("\n\n"),
        developers: joined(&data["developers"]),
        publishers: joined(&data["publishers"]),
        release_date: data["release_date"]["date"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        genres: data["genres"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| g["description"].as_str().map(str::to_owned))
            .collect(),
        metacritic: data["metacritic"]["score"].as_u64(),
        minimum: level("minimum"),
        recommended: level("recommended"),
        screenshots: data["screenshots"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|shot| {
                let url = |key: &str| {
                    let url = shot[key].as_str().filter(|url| is_steam_picture(url))?;
                    Some(url.to_owned())
                };
                Some(Screenshot {
                    small: url("path_thumbnail")?,
                    full: url("path_full")?,
                })
            })
            .take(8)
            .collect(),
    })
}

/// Reads the cache, asking Steam when it is missing or old. Blocks on I/O.
/// An old cached answer is still used when Steam cannot be reached.
pub fn load(cache: &Path, app_id: u64) -> Result<Details, String> {
    let file = cache.join(format!("{app_id}.json"));
    let read = || {
        let body = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
        parse(&body, app_id)
    };
    let fresh = file
        .metadata()
        .and_then(|m| m.modified())
        .is_ok_and(|time| time.elapsed().is_ok_and(|age| age < MAX_AGE));
    if fresh && let Some(details) = read() {
        return Ok(details);
    }

    let fetched = covers::store_details(app_id).and_then(|bytes| {
        let body = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let details = parse(&body, app_id).ok_or("Steam has no store page for this game")?;
        // Failing to cache only means fetching again next time.
        let _ = std::fs::create_dir_all(cache).and_then(|()| std::fs::write(&file, bytes));
        Ok(details)
    });
    fetched.or_else(|e| read().ok_or(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_store_html_into_text() {
        let body = serde_json::json!({ "620": { "success": true, "data": {
            "short_description": "The &quot;Initiative&quot; &amp; more &#8482; &bogus; &",
            "about_the_game": "One<br><br>\t\tTwo <img src=\"x.png\"> <b>bold</b>",
            "developers": ["Valve"],
            "genres": [{ "description": "Action" }],
            "screenshots": [
                { "path_thumbnail": "https://a.steamstatic.com/s.jpg", "path_full": "https://a.steamstatic.com/f.jpg" },
                { "path_thumbnail": "https://steamstatic.com.evil.com/s.jpg", "path_full": "https://a.steamstatic.com/f.jpg" },
            ],
            "pc_requirements": { "minimum":
                "<strong>Minimum:</strong><br><ul class=\"bb_ul\"><li><strong>OS *:</strong> Windows 7<br></li><li><strong>Memory:</strong> 2 GB RAM</li></ul>" },
        }}});
        let details = parse(&body, 620).unwrap();
        assert_eq!(details.summary, "The \"Initiative\" & more ™ &bogus; &");
        assert_eq!(details.about, "One\n\nTwo bold");
        assert_eq!(details.developers, "Valve");
        assert_eq!(
            details.minimum,
            [
                ("OS".into(), "Windows 7".into()),
                ("Memory".into(), "2 GB RAM".into())
            ]
        );
        assert!(details.recommended.is_empty());
        assert_eq!(details.screenshots.len(), 1);
    }

    #[test]
    fn handles_missing_data() {
        assert!(parse(&serde_json::json!({ "1": { "success": false } }), 1).is_none());
        let empty =
            serde_json::json!({ "1": { "success": true, "data": { "pc_requirements": [] } } });
        assert!(parse(&empty, 1).unwrap().minimum.is_empty());
        assert_eq!(lines("a < b"), ["a"]);
    }
}
