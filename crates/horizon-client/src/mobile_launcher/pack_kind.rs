//! Identity shared by installed pack rows, catalog search, and download destinations.
//! File acceptance, ownership, and provider behavior remain with their callers.

use super::ProfileContent;
use horizon_client_render::pack_browser::ProjectType;

#[derive(Clone, Copy)]
pub(super) enum PackKind {
    Resource,
    Shader,
}

impl PackKind {
    pub(super) fn from_content(content: ProfileContent) -> Option<Self> {
        match content {
            ProfileContent::Packs => Some(Self::Resource),
            ProfileContent::Shaders => Some(Self::Shader),
            ProfileContent::Mods | ProfileContent::Imported => None,
        }
    }

    pub(super) fn folder(self) -> &'static str {
        match self {
            Self::Resource => "resourcepacks",
            Self::Shader => "shaderpacks",
        }
    }

    pub(super) fn project(self) -> ProjectType {
        match self {
            Self::Resource => ProjectType::ResourcePack,
            Self::Shader => ProjectType::Shader,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_pack_folders_and_provider_types() {
        for (content, folder, project) in [
            (
                ProfileContent::Packs,
                "resourcepacks",
                ProjectType::ResourcePack,
            ),
            (ProfileContent::Shaders, "shaderpacks", ProjectType::Shader),
        ] {
            let pack = PackKind::from_content(content).unwrap();
            assert_eq!(pack.folder(), folder);
            assert_eq!(pack.project(), project);
        }
    }

    #[test]
    fn mods_and_imports_do_not_use_pack_destinations() {
        assert!(PackKind::from_content(ProfileContent::Mods).is_none());
        assert!(PackKind::from_content(ProfileContent::Imported).is_none());
    }
}
