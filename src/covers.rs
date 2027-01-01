//! Cover images: finding them on Steam, storing them and decoding them.
//!
//! Each game's images live in `<root>/<game id>/`. The search and asset
//! endpoints are public and need no key, but Steam does not document them for
//! third parties, so every failure here must leave the app usable.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::{Color32, ColorImage};
use image::{DynamicImage, ImageReader, Limits, imageops::FilterType};
use ureq::tls::{RootCerts, TlsConfig};

use crate::art::{Shape, shade};

const MAX_BYTES: u64 = 15 * 1024 * 1024;
const ASSETS: &str = "https://shared.akamai.steamstatic.com/store_item_assets/";

/// A Steam search result.
pub struct Match {
    pub app_id: u64,
    pub name: String,
    pub thumbnail: Option<ColorImage>,
}

/// Where a game's images came from, which decides how they are drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Steam posters already carry the game's logo.
    Steam,
    /// The user's own picture.
    Custom,
}

impl Source {
    fn file(self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Custom => "custom",
        }
    }
}

fn file_name(source: Source, shape: Shape) -> String {
    let kind = match shape {
        Shape::Card => "poster",
        Shape::Hero => "hero",
    };
    format!("{}-{kind}", source.file())
}

fn game_dir(root: &Path, id: u64) -> PathBuf {
    root.join(id.to_string())
}

/// The stored image for a game, the user's own picture first.
pub fn find(root: &Path, id: u64, shape: Shape) -> Option<(PathBuf, Source)> {
    let dir = game_dir(root, id);
    // A custom picture is one file, used for both shapes.
    let custom = dir.join(file_name(Source::Custom, Shape::Card));
    if custom.is_file() {
        return Some((custom, Source::Custom));
    }
    let steam = dir.join(file_name(Source::Steam, shape));
    steam.is_file().then_some((steam, Source::Steam))
}

pub fn remove(root: &Path, id: u64) -> std::io::Result<()> {
    match std::fs::remove_dir_all(game_dir(root, id)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn decode(bytes: &[u8]) -> Result<DynamicImage, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| format!("not a usable image: {e}"))
}

fn to_color_image(image: &DynamicImage) -> ColorImage {
    let rgb = image.to_rgb8();
    ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], rgb.as_raw())
}

/// Loads a stored image, cropped to `shape` and darkened where text goes.
pub fn load(path: &Path, source: Source, shape: Shape) -> Result<ColorImage, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let [width, height] = shape.size();
    let mut rgb = decode(&bytes)?
        .resize_to_fill(width as u32, height as u32, FilterType::Triangle)
        .to_rgb8();
    // Steam posters need no title, so they stay untouched.
    if !(source == Source::Steam && shape == Shape::Card) {
        for (x, y, pixel) in rgb.enumerate_pixels_mut() {
            let keep = 1.0 - shade(shape, x as f32 / width as f32, y as f32 / height as f32);
            pixel.0 = pixel.0.map(|c| (f32::from(c) * keep) as u8);
        }
    }
    let pixels = rgb
        .pixels()
        .map(|p| Color32::from_rgb(p[0], p[1], p[2]))
        .collect();
    Ok(ColorImage::new([width, height], pixels))
}

/// Copies the user's picture into the library, checking that it decodes.
pub fn set_custom(root: &Path, id: u64, picture: &Path) -> Result<(), String> {
    let size = std::fs::metadata(picture).map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES {
        return Err("that picture is larger than 15 MB".into());
    }
    let bytes = std::fs::read(picture).map_err(|e| e.to_string())?;
    decode(&bytes)?;
    write(root, id, &file_name(Source::Custom, Shape::Card), &bytes)
}

fn write(root: &Path, id: u64, name: &str, bytes: &[u8]) -> Result<(), String> {
    let dir = game_dir(root, id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(name), bytes).map_err(|e| e.to_string())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

fn fetch(request: ureq::RequestBuilder<ureq::typestate::WithoutBody>) -> Result<Vec<u8>, String> {
    request
        .call()
        .and_then(|mut response| {
            response
                .body_mut()
                .with_config()
                .limit(MAX_BYTES)
                .read_to_vec()
        })
        .map_err(|e| e.to_string())
}

fn json(bytes: &[u8]) -> Result<serde_json::Value, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("unexpected answer from Steam: {e}"))
}

fn parse_search(body: &serde_json::Value) -> Vec<(u64, String, Option<String>)> {
    body["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "app")
        .filter_map(|item| {
            Some((
                item["id"].as_u64()?,
                item["name"].as_str()?.to_owned(),
                item["tiny_image"].as_str().map(str::to_owned),
            ))
        })
        .take(6)
        .collect()
}

/// Games on Steam whose name resembles `term`. Blocks on the network.
pub fn search(term: &str) -> Result<Vec<Match>, String> {
    let agent = agent();
    let request = agent
        .get("https://store.steampowered.com/api/storesearch/")
        .query("term", term)
        .query("cc", "us")
        .query("l", "en");
    let found = parse_search(&json(&fetch(request)?)?);
    Ok(found
        .into_iter()
        .map(|(app_id, name, url)| {
            let thumbnail = url
                .and_then(|url| fetch(agent.get(url)).ok())
                .and_then(|bytes| decode(&bytes).ok())
                .map(|image| to_color_image(&image));
            Match {
                app_id,
                name,
                thumbnail,
            }
        })
        .collect())
}

/// The Steam game called exactly `name`, ignoring case and punctuation.
/// Blocks on the network.
pub fn find_app(name: &str) -> Result<Option<u64>, String> {
    let plain = |text: &str| -> String {
        let letters = text.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let request = agent()
        .get("https://store.steampowered.com/api/storesearch/")
        .query("term", name)
        .query("cc", "us")
        .query("l", "en");
    let found = parse_search(&json(&fetch(request)?)?);
    let wanted = plain(name);
    Ok(found
        .into_iter()
        .find(|(_, name, _)| !wanted.is_empty() && plain(name) == wanted)
        .map(|(app_id, ..)| app_id))
}

/// A picture from Steam's servers. Blocks on the network.
pub fn picture(url: &str) -> Result<ColorImage, String> {
    let bytes = fetch(agent().get(url))?;
    Ok(to_color_image(&decode(&bytes)?))
}

/// The poster and banner addresses in an asset lookup.
fn parse_assets(body: &serde_json::Value) -> (Option<String>, Option<String>) {
    let assets = &body["response"]["store_items"][0]["assets"];
    let url = |key: &str| {
        let format = assets["asset_url_format"].as_str()?;
        let file = assets[key].as_str()?;
        Some(format!("{ASSETS}{}", format.replace("${FILENAME}", file)))
    };
    (url("library_capsule"), url("library_hero"))
}

/// The store's raw description of a game. Blocks on the network.
pub fn store_details(app_id: u64) -> Result<Vec<u8>, String> {
    let request = agent()
        .get("https://store.steampowered.com/api/appdetails")
        .query("appids", app_id.to_string())
        .query("l", "english")
        .query("cc", "us");
    fetch(request)
}

/// The Steam game whose cover was chosen for this entry, if any.
pub fn app_id(root: &Path, id: u64) -> Option<u64> {
    std::fs::read_to_string(game_dir(root, id).join("steam-app"))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Downloads a Steam game's poster and banner. Blocks on the network.
pub fn download(root: &Path, id: u64, app_id: u64) -> Result<(), String> {
    let agent = agent();
    let input = serde_json::json!({
        "ids": [{ "appid": app_id }],
        "context": { "language": "english", "country_code": "US" },
        "data_request": { "include_assets": true },
    });
    let request = agent
        .get("https://api.steampowered.com/IStoreBrowseService/GetItems/v1")
        .query("input_json", input.to_string());
    let (poster, hero) = parse_assets(&json(&fetch(request)?)?);
    if poster.is_none() && hero.is_none() {
        return Err("Steam has no cover art for this game".into());
    }

    // Download both before touching what is already on disk.
    let mut images = Vec::new();
    for (url, shape) in [(poster, Shape::Card), (hero, Shape::Hero)] {
        if let Some(url) = url {
            let bytes = fetch(agent.get(url))?;
            decode(&bytes)?;
            images.push((shape, bytes));
        }
    }
    remove(root, id).map_err(|e| e.to_string())?;
    for (shape, bytes) in images {
        write(root, id, &file_name(Source::Steam, shape), &bytes)?;
    }
    write(root, id, "steam-app", app_id.to_string().as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_steam_answers() {
        let search = serde_json::json!({ "items": [
            { "type": "app", "id": 620, "name": "Portal 2", "tiny_image": "https://x/y.jpg" },
            { "type": "bundle", "id": 1, "name": "Bundle" },
        ]});
        let found = parse_search(&search);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 620);

        let assets = serde_json::json!({ "response": { "store_items": [{ "assets": {
            "asset_url_format": "steam/apps/620/${FILENAME}?t=1",
            "library_capsule": "abc/library_600x900.jpg",
        }}]}});
        let (poster, hero) = parse_assets(&assets);
        assert_eq!(
            poster.unwrap(),
            format!("{ASSETS}steam/apps/620/abc/library_600x900.jpg?t=1")
        );
        assert!(hero.is_none());
        assert_eq!(parse_assets(&serde_json::json!({})), (None, None));
    }

    #[test]
    fn custom_picture_wins_and_bad_files_are_refused() {
        let root = std::env::temp_dir().join(format!("agl-covers-{}", std::process::id()));
        let picture = root.join("in.png");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&picture, b"not an image").unwrap();
        assert!(set_custom(&root, 1, &picture).is_err());
        assert!(find(&root, 1, Shape::Card).is_none());

        image::RgbImage::new(10, 10).save(&picture).unwrap();
        write(&root, 1, "steam-poster", b"x").unwrap();
        assert!(find(&root, 1, Shape::Card).is_some_and(|f| f.1 == Source::Steam));
        set_custom(&root, 1, &picture).unwrap();
        let (path, source) = find(&root, 1, Shape::Hero).unwrap();
        assert!(source == Source::Custom);
        assert_eq!(
            load(&path, source, Shape::Hero).unwrap().resolution(),
            Shape::Hero.size()
        );

        remove(&root, 1).unwrap();
        remove(&root, 1).unwrap();
        assert!(find(&root, 1, Shape::Card).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}
