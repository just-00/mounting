use crate::config::media_root;
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub fn save_media_from_path(
    storage_root: &Path,
    entity_type: &str,
    entity_id: &str,
    source_path: &Path,
) -> Result<(String, String)> {
    let ext = source_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    let media_type = if is_video_ext(&ext) {
        "video"
    } else {
        "image"
    };

    let sub = if entity_type == "spot" { "spots" } else { "routes" };
    let dir = media_root(storage_root).join(sub).join(entity_id);
    fs::create_dir_all(&dir)?;

    let filename = if media_type == "image" {
        let id = Uuid::new_v4().to_string();
        let dest = dir.join(format!("{id}.jpg"));
        compress_image(source_path, &dest)?;
        format!("{sub}/{entity_id}/{id}.jpg")
    } else {
        let id = Uuid::new_v4().to_string();
        let dest = dir.join(format!("{id}.{ext}"));
        fs::copy(source_path, &dest).context("copy video")?;
        format!("{sub}/{entity_id}/{id}.{ext}")
    };

    Ok((filename, media_type.into()))
}

fn is_video_ext(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "m4v" | "wmv"
    )
}

fn compress_image(source: &Path, dest: &Path) -> Result<()> {
    let img = image::open(source).context("open image")?;
    let resized = if img.width().max(img.height()) > 1920 {
        img.thumbnail(1920, 1920)
    } else {
        img
    };
    resized.save_with_format(dest, image::ImageFormat::Jpeg)?;
    Ok(())
}

pub fn absolute_media_path(storage_root: &Path, relative: &str) -> PathBuf {
    media_root(storage_root).join(relative)
}
