//! Known-project icon lookup for installed rows. Never query using archive names
//! or fingerprints: manually imported files stay local.
use super::{AGENT, API, MAX_ICON_BYTES, MERIDIAN_ID_PREFIX, ProjectType};
use std::{io::Read, time::Duration};

fn cdn_path(url: &str, prefix: &str) -> bool {
    url.strip_prefix(prefix).is_some_and(|path| {
        !path.is_empty()
            && path.len() <= 512
            && path.split('/').all(|part| {
                !part.is_empty()
                    && !part.starts_with('.')
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
    })
}

/// First-party registry icons may carry their publisher's cache version.
#[cfg(any(target_os = "android", test))]
fn meridian_pages_icon(url: &str) -> bool {
    const PAGES: &str = "https://10yukine.github.io/meridian-mods/";
    match url.split_once('?') {
        None => cdn_path(url, PAGES),
        Some((path, query)) => cdn_path(path, PAGES)
            && query.strip_prefix("v=").is_some_and(|v| {
                v.len() == 12 && v.bytes().all(|b| b.is_ascii_hexdigit())
            }),
    }
}

#[derive(serde::Deserialize)]
struct ModrinthProject {
    id: String,
    project_type: String,
    icon_url: Option<String>,
}

fn modrinth_icon(body: &[u8], id: &str, kind: ProjectType) -> Option<String> {
    let row: ModrinthProject = serde_json::from_slice(body).ok()?;
    let expected = match kind {
        ProjectType::ResourcePack => "resourcepack",
        ProjectType::Shader => "shader",
    };
    let icon = row.icon_url?;
    (row.id == id
        && row.project_type == expected
        && cdn_path(&icon, &format!("https://cdn.modrinth.com/data/{id}/")))
    .then_some(icon)
}

fn read(agent: &ureq::Agent, url: &str, limit: usize) -> Option<Vec<u8>> {
    let reply = agent.get(url).set("User-Agent", AGENT).call().ok()?;
    if reply.status() != 200 {
        return None;
    }
    let mut bytes = Vec::new();
    reply
        .into_reader()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (!bytes.is_empty() && bytes.len() <= limit).then_some(bytes)
}

fn meridian_icon(id: &str, kind: ProjectType) -> Option<String> {
    #[cfg(target_os = "android")]
    {
        let index = super::meridian_catalogue(false).ok()?;
        let project = index
            .project(id)
            .filter(|p| super::meridian_kind_matches(kind, &p.kind))?;
        let icon = project.icon.as_ref()?;
        const PROVIDERS: [&str; 2] = [
            "https://raw.githubusercontent.com/10yukine/meridian-mods/",
            "https://cdn.modrinth.com/data/",
        ];
        (meridian_pages_icon(icon) || PROVIDERS.iter().any(|prefix| cdn_path(icon, prefix)))
            .then(|| icon.clone())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (id, kind);
        None
    }
}

pub fn installed_catalogue_icon(kind: ProjectType, project: &str) -> Option<Vec<u8>> {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(2))
        .timeout(Duration::from_secs(4))
        .build();
    let url = if let Some(id) = project.strip_prefix(MERIDIAN_ID_PREFIX) {
        meridian_icon(id, kind)?
    } else {
        // Modrinth stable project IDs, not slugs or user-supplied URLs.
        if project.len() != 8 || !project.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let body = read(&agent, &format!("{API}/project/{project}"), 512 * 1024)?;
        modrinth_icon(&body, project, kind)?
    };
    read(&agent, &url, MAX_ICON_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permits_only_a_cache_version_on_meridian_pages_icons() {
        assert!(meridian_pages_icon("https://10yukine.github.io/meridian-mods/icons/montarc.png?v=e5589d5c703f"));
        assert!(meridian_pages_icon("https://10yukine.github.io/meridian-mods/icons/montarc.png"));
        for url in [
            "https://10yukine.github.io/meridian-mods/icons/montarc.png?v=e5589d5c703f&other=1",
            "https://10yukine.github.io/meridian-mods/icons/../montarc.png?v=e5589d5c703f",
            "https://cdn.modrinth.com/data/HVnmMxH1/photo.webp?v=e5589d5c703f",
            "https://10yukine.github.io/meridian-mods/icons/montarc.png?v=123",
        ] {
            assert!(!meridian_pages_icon(url));
        }
    }

    #[test]
    fn requires_exact_catalogue_id_kind_and_first_party_path() {
        let id = "50dA9Sha";
        let body = |id, kind, url| {
            serde_json::to_vec(&serde_json::json!({"id":id, "project_type":kind, "icon_url":url}))
                .unwrap()
        };
        let art = "https://cdn.modrinth.com/data/50dA9Sha/image_96.webp";
        assert_eq!(
            modrinth_icon(
                &body(id, "resourcepack", art),
                id,
                ProjectType::ResourcePack
            )
            .as_deref(),
            Some(art)
        );
        for (actual, kind, url) in [
            ("OtherID0", "resourcepack", art),
            (id, "shader", art),
            (
                id,
                "resourcepack",
                "https://cdn.modrinth.com/data/OtherID0/a.png",
            ),
            (
                id,
                "resourcepack",
                "https://cdn.modrinth.com/data/50dA9Sha/../a.png",
            ),
            (
                id,
                "resourcepack",
                "https://cdn.modrinth.com.evil.invalid/data/50dA9Sha/a.png",
            ),
            (
                id,
                "resourcepack",
                "https://cdn.modrinth.com/data/50dA9Sha/%2fsecret.png",
            ),
            (
                id,
                "resourcepack",
                "https://cdn.modrinth.com/data/50dA9Sha/a.png?path=private",
            ),
        ] {
            assert!(
                modrinth_icon(&body(actual, kind, url), id, ProjectType::ResourcePack).is_none()
            );
        }
    }
}
