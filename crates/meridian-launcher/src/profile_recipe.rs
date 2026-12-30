//! Portable settings for a fresh Android profile. This is not a backup, installer or URL.
use crate::{ProfileKind, valid_profile_name};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

pub type CopyJob = Box<dyn FnOnce() -> Result<String, String> + Send>;

pub const LINK_PREFIX: &str = "https://playmeridian.dev/share/p/";
pub const MAX_LINK_LENGTH: usize = LINK_PREFIX.len() + (MAX_RECIPE_BYTES * 4).div_ceil(3);

// Keep launcher output and handling dormant pending the hosted route and Android association check.
pub const fn android_links_enabled() -> bool {
    cfg!(target_os = "android")
        && exact_one(option_env!("MERIDIAN_RELEASE"))
        && exact_one(option_env!("MERIDIAN_PROFILE_LINKS_VERIFIED"))
}

/// Windows only copies the stock canonical URL after the hosted route has been
/// verified. No cover upload or rich-link service is required.
pub const fn desktop_links_enabled() -> bool {
    cfg!(windows)
        && exact_one(option_env!("MERIDIAN_RELEASE"))
        && exact_one(option_env!("MERIDIAN_PROFILE_LINKS_VERIFIED"))
}

const fn exact_one(value: Option<&str>) -> bool {
    match value {
        Some(text) => matches!(text.as_bytes(), b"1"),
        None => false,
    }
}

/// Bound before parsing; the schema has only a name, game, kind and a fixed boolean.
pub const MAX_RECIPE_BYTES: usize = 512;
pub(crate) const ZOOM: &str = "logical_zoom";
pub(crate) const HUD: &str = "meridian_bedrock_hud";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    schema: u8,
    game: String,
    name: String,
    kind: ProfileKind,
    logical_zoom: bool,
}

/// Validated against the games this app has. The hidden HUD is never a switch.
/// No local ID, custom content, files, artwork, URLs, sessions or account data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRecipe(Wire);

impl ProfileRecipe {
    pub(crate) fn project(
        name: &str,
        kind: ProfileKind,
        logical_zoom: bool,
        game: &str,
    ) -> Result<Self, String> {
        let wire = Wire {
            schema: 1,
            game: game.into(),
            name: name.into(),
            kind,
            logical_zoom,
        };
        // Our own profile's game: what the receiving app has is checked when it opens the link.
        Self::checked(wire, &[game])
    }

    fn checked(w: Wire, games: &[&str]) -> Result<Self, String> {
        if w.schema != 1 {
            return Err("This profile recipe version isn't supported.".into());
        }
        if !games.contains(&w.game.as_str()) {
            // Name the version only when it reads as one: the text is a stranger's.
            let version = w.game.len() <= 16
                && w.game.starts_with(|c: char| c.is_ascii_digit())
                && w.game.chars().all(|c| c.is_ascii_digit() || c == '.');
            return Err(if version {
                crate::engines::unavailable(&w.game)
            } else {
                "This profile requires a different Minecraft version.".into()
            });
        }
        if w.name.trim_matches(|c| char::is_whitespace(c) || c == '\u{feff}') != w.name || !valid_profile_name(&w.name)
            || w.name.contains(['/', '\\']) || w.name.chars().any(|c| matches!(c,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        { return Err("Use a profile name of 1 to 32 visible characters.".into()); }
        Ok(Self(w))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        Self::decode_for(bytes, &crate::engines::offered())
    }

    fn decode_for(bytes: &[u8], games: &[&str]) -> Result<Self, String> {
        if bytes.len() > MAX_RECIPE_BYTES {
            return Err("The profile recipe is too large.".into());
        }
        Self::checked(
            serde_json::from_slice(bytes).map_err(|_| "Invalid profile recipe.".to_owned())?,
            games,
        )
    }
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(&self.0).map_err(|e| e.to_string())
    }
    pub fn share_url(&self) -> Result<String, String> {
        Ok(format!("{LINK_PREFIX}{}", URL_SAFE_NO_PAD.encode(self.encode()?)))
    }

    pub fn from_share_url(url: &str) -> Result<Self, String> {
        fn invalid() -> String { "This Meridian profile link is invalid.".into() }
        if url.len() > MAX_LINK_LENGTH { return Err(invalid()); }
        let token = url.strip_prefix(LINK_PREFIX).ok_or_else(invalid)?;
        let bytes = URL_SAFE_NO_PAD.decode(token).map_err(|_| invalid())?;
        let recipe = Self::decode(&bytes)?;
        if recipe.encode()? != bytes { return Err(invalid()); }
        Ok(recipe)
    }

    pub fn caption(&self) -> String {
        format!("Check out {} on Meridian · Minecraft {}", self.name(), self.game())
    }

    pub fn name(&self) -> &str {
        &self.0.name
    }
    pub fn kind(&self) -> ProfileKind {
        self.0.kind
    }
    pub fn game(&self) -> &str {
        &self.0.game
    }
    pub fn logical_zoom(&self) -> bool {
        self.0.logical_zoom
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn good() -> ProfileRecipe {
        ProfileRecipe::project("Cherry 林", ProfileKind::Modded, false, crate::engines::BUILT).unwrap()
    }

    #[test]
    fn portable_data_round_trips_all_cases() {
        for kind in [ProfileKind::Vanilla, ProfileKind::Modded] {
            for zoom in [true, false] {
                let r = ProfileRecipe::project(&"🌳".repeat(32), kind, zoom, crate::engines::BUILT).unwrap();
                let bytes = r.encode().unwrap();
                assert!(bytes.len() <= MAX_RECIPE_BYTES);
                assert_eq!(r, ProfileRecipe::decode(&bytes).unwrap());
            }
        }
        let v: serde_json::Value = serde_json::from_slice(&good().encode().unwrap()).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 5);
    }

    #[test]
    fn a_recipe_carries_its_game_and_names_one_this_app_lacks() {
        let both = ["26.4.1", "26.3"];
        for game in both {
            let sent = format!(
                r#"{{"schema":1,"game":"{game}","name":"Grove","kind":"modded","logical_zoom":true}}"#
            );
            let recipe = ProfileRecipe::decode_for(sent.as_bytes(), &both).unwrap();
            assert_eq!(recipe.game(), game);
            assert_eq!(recipe.encode().unwrap(), sent.as_bytes());
            assert_eq!(
                ProfileRecipe::decode_for(sent.as_bytes(), &["1.0"]).unwrap_err(),
                crate::engines::unavailable(game)
            );
        }
    }

    #[test]
    fn canonical_link_round_trip_rejects_alternate_routing_and_payloads() {
        let recipe = good();
        let url = recipe.share_url().unwrap();
        assert_eq!(ProfileRecipe::from_share_url(&url), Ok(recipe.clone()));
        if recipe.game() == "26.3" {
            assert_eq!(url, concat!("https://playmeridian.dev/share/p/",
                "eyJzY2hlbWEiOjEsImdhbWUiOiIyNi4zIiwibmFtZSI6IkNoZXJyeSDmnpciLCJraW5kIjoibW9kZGVkIiwibG9naWNhbF96b29tIjpmYWxzZX0"));
        }
        let json = recipe.encode().unwrap();
        let spaced = format!("{LINK_PREFIX}{}", URL_SAFE_NO_PAD.encode([&b" "[..], &json].concat()));
        for invalid in [
            url.replace("https:", "http:"), url.replace(".dev", ".dev.test"),
            url.replace(".dev/", ".dev:443/"), format!("{url}="), format!("{url}?q=1"),
            format!("{url}#fragment"), format!("{url}/file"), spaced,
            format!("{LINK_PREFIX}{}", "a".repeat(MAX_LINK_LENGTH)),
        ] {
            assert!(ProfileRecipe::from_share_url(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn rejects_unbounded_or_noncanonical_input() {
        assert!(ProfileRecipe::decode(&[b' '; MAX_RECIPE_BYTES + 1]).is_err());
        for name in [
            "",
            " ",
            "untrimmed ",
            "../saves",
            "a\\b",
            "a\nb",
            "a\u{202e}b",
            &"x".repeat(33),
        ] {
            assert!(
                ProfileRecipe::project(name, ProfileKind::Vanilla, true, crate::engines::BUILT).is_err(),
                "{name:?}"
            );
        }
        let original = String::from_utf8(good().encode().unwrap()).unwrap();
        for bad in [
            original.replace("\"schema\":1", "\"schema\":2"),
            original.replace(good().game(), "different-version"),
            original.replace("\"modded\"", "\"custom\""),
            original.replace("false", "\"false\""),
            original.replace("false", "false,\"logical_zoom\":true"),
            original.replace("false", "false,\"meridian_bedrock_hud\":false"),
            original.replace("false", "false,\"mods\":[\"custom\"]"),
            original.replace("false", "false,\"url\":\"https://example.invalid/mod\""),
            original.replace(",\"logical_zoom\":false", ""),
        ] {
            assert!(ProfileRecipe::decode(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
