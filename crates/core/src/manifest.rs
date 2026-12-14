//! Wallpaper packages: a folder with a `wallpaper.toml` manifest, or a
//! single media file whose manifest is inferred from its extension.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MANIFEST_FILE: &str = "wallpaper.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WallpaperKind {
    /// A still picture. Cheapest: drawn once.
    Image,
    /// GIF, APNG or animated WebP.
    AnimatedImage,
    Video,
    Shader,
    /// A web page in its own host process (v1.1).
    Web,
}

impl WallpaperKind {
    /// Infer the kind from a file extension.
    pub fn from_extension(ext: &str) -> Option<Self> {
        let ext = ext.to_ascii_lowercase();
        Some(match ext.as_str() {
            "png" | "jpg" | "jpeg" | "bmp" => WallpaperKind::Image,
            // WebP may be still or animated; the image player checks frames.
            "webp" => WallpaperKind::Image,
            "gif" | "apng" => WallpaperKind::AnimatedImage,
            "mp4" | "m4v" | "mov" | "webm" | "mkv" | "wmv" | "avi" => WallpaperKind::Video,
            "glsl" | "frag" | "wgsl" | "hlsl" => WallpaperKind::Shader,
            "html" | "htm" => WallpaperKind::Web,
            _ => return None,
        })
    }
}

/// Optional per-wallpaper overrides of the global playback settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct WallpaperDefaults {
    pub fps_cap: Option<u32>,
    pub render_scale: Option<f32>,
}

/// The `wallpaper.toml` manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub title: String,
    pub kind: WallpaperKind,
    /// Entry file, relative to the manifest's folder.
    pub entry: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// One line shown in settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Preview image, also used as the fallback if the player fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<PathBuf>,
    #[serde(default)]
    pub defaults: WallpaperDefaults,
}

/// A resolved wallpaper ready to play.
#[derive(Debug, Clone, PartialEq)]
pub struct Wallpaper {
    pub manifest: Manifest,
    /// Folder that relative paths resolve against.
    pub root: PathBuf,
}

#[derive(Debug)]
pub enum ManifestError {
    Io(PathBuf, std::io::Error),
    Parse(PathBuf, toml::de::Error),
    UnknownType(PathBuf),
    MissingEntry(PathBuf),
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManifestError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            ManifestError::Parse(p, e) => write!(f, "{}: {e}", p.display()),
            ManifestError::UnknownType(p) => write!(f, "{}: not a supported wallpaper type", p.display()),
            ManifestError::MissingEntry(p) => write!(f, "{}: entry file does not exist", p.display()),
        }
    }
}

impl std::error::Error for ManifestError {}

impl Wallpaper {
    /// Load a wallpaper from a package folder or a single media file.
    pub fn load(path: &Path) -> Result<Self, ManifestError> {
        let meta = std::fs::metadata(path).map_err(|e| ManifestError::Io(path.to_owned(), e))?;
        let wp = if meta.is_dir() {
            let file = path.join(MANIFEST_FILE);
            let text = std::fs::read_to_string(&file).map_err(|e| ManifestError::Io(file.clone(), e))?;
            let manifest: Manifest = toml::from_str(&text).map_err(|e| ManifestError::Parse(file, e))?;
            Wallpaper { manifest, root: path.to_owned() }
        } else {
            Self::from_file(path)?
        };
        if !wp.entry_path().is_file() {
            return Err(ManifestError::MissingEntry(wp.entry_path()));
        }
        Ok(wp)
    }

    /// Build a manifest for a single dropped file.
    pub fn from_file(path: &Path) -> Result<Self, ManifestError> {
        let kind = path
            .extension()
            .and_then(|e| e.to_str())
            .and_then(WallpaperKind::from_extension)
            .ok_or_else(|| ManifestError::UnknownType(path.to_owned()))?;
        let entry = PathBuf::from(path.file_name().ok_or_else(|| ManifestError::UnknownType(path.to_owned()))?);
        let title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let root = path.parent().map(Path::to_owned).unwrap_or_default();
        Ok(Wallpaper {
            manifest: Manifest {
                title,
                kind,
                entry,
                author: None,
                license: None,
                description: None,
                preview: None,
                defaults: WallpaperDefaults::default(),
            },
            root,
        })
    }

    pub fn kind(&self) -> WallpaperKind {
        self.manifest.kind
    }

    pub fn entry_path(&self) -> PathBuf {
        self.root.join(&self.manifest.entry)
    }

    pub fn preview_path(&self) -> Option<PathBuf> {
        self.manifest.preview.as_ref().map(|p| self.root.join(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("animashun-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn infers_kind_from_extension() {
        assert_eq!(WallpaperKind::from_extension("MP4"), Some(WallpaperKind::Video));
        assert_eq!(WallpaperKind::from_extension("gif"), Some(WallpaperKind::AnimatedImage));
        assert_eq!(WallpaperKind::from_extension("glsl"), Some(WallpaperKind::Shader));
        assert_eq!(WallpaperKind::from_extension("exe"), None);
    }

    #[test]
    fn loads_single_file() {
        let dir = temp_dir("single");
        let file = dir.join("sunset.png");
        std::fs::write(&file, b"not really a png").unwrap();
        let wp = Wallpaper::load(&file).unwrap();
        assert_eq!(wp.kind(), WallpaperKind::Image);
        assert_eq!(wp.manifest.title, "sunset");
        assert_eq!(wp.entry_path(), file);
    }

    #[test]
    fn loads_package_folder() {
        let dir = temp_dir("package");
        std::fs::write(dir.join("rain.mp4"), b"x").unwrap();
        std::fs::write(
            dir.join(MANIFEST_FILE),
            "title = \"Rain\"\nkind = \"video\"\nentry = \"rain.mp4\"\n[defaults]\nfps_cap = 24\n",
        )
        .unwrap();
        let wp = Wallpaper::load(&dir).unwrap();
        assert_eq!(wp.kind(), WallpaperKind::Video);
        assert_eq!(wp.manifest.defaults.fps_cap, Some(24));
    }

    #[test]
    fn missing_entry_is_an_error() {
        let dir = temp_dir("missing");
        std::fs::write(dir.join(MANIFEST_FILE), "title = \"X\"\nkind = \"video\"\nentry = \"gone.mp4\"\n").unwrap();
        assert!(matches!(Wallpaper::load(&dir), Err(ManifestError::MissingEntry(_))));
    }
}

#[cfg(test)]
mod sample_tests {
    use super::*;

    #[test]
    fn bundled_samples_load() {
        let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../wallpapers/samples");
        let mut n = 0;
        for entry in std::fs::read_dir(samples).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                Wallpaper::load(&path).unwrap_or_else(|e| panic!("{e}"));
                n += 1;
            }
        }
        assert!(n > 0);
    }
}
