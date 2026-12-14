use crate::catalog;
use image::RgbaImage;
use std::{
    collections::HashSet,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use url::Url;

fn cover_agent() -> &'static ureq::Agent {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(6)))
            .timeout_global(Some(Duration::from_secs(15)))
            .max_redirects(5)
            .build()
            .into()
    });
    &AGENT
}

const MAX_DISK_COVERS: usize = 260;
const PRUNE_INTERVAL: usize = 32;
pub const MIN_COVER_CACHE_CEILING_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_COVER_CACHE_CEILING_BYTES: u64 = 256 * 1024 * 1024;
static DISK_WRITES: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StorageBreakdown {
    pub covers_bytes: u64,
    pub audio_cache_bytes: u64,
    pub downloads_bytes: u64,
    pub ceiling_bytes: u64,
}

fn dir_size_recursive(root: &Path) -> u64 {
    if !root.exists() {
        return 0;
    }
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}

fn dynamic_cover_ceiling(downloads_bytes: u64) -> u64 {
    MIN_COVER_CACHE_CEILING_BYTES
        .saturating_add(downloads_bytes / 4)
        .clamp(MIN_COVER_CACHE_CEILING_BYTES, MAX_COVER_CACHE_CEILING_BYTES)
}

pub fn storage_breakdown(data_dir: &Path) -> StorageBreakdown {
    let covers_bytes = dir_size_recursive(&data_dir.join("covers"));
    let audio_cache_bytes = dir_size_recursive(&data_dir.join("audio_cache"));
    let downloads_bytes = dir_size_recursive(&data_dir.join("downloads"));
    let ceiling_bytes = dynamic_cover_ceiling(downloads_bytes);
    StorageBreakdown {
        covers_bytes,
        audio_cache_bytes,
        downloads_bytes,
        ceiling_bytes,
    }
}

fn trim_dir_lru(covers_dir: &Path, limit_bytes: u64) -> u64 {
    let Ok(entries) = fs::read_dir(covers_dir) else {
        return 0;
    };
    let mut files = Vec::new();
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        total = total.saturating_add(len);
        files.push((mtime, len, path));
    }
    if total <= limit_bytes {
        return 0;
    }
    files.sort_by_key(|(mtime, _, _)| *mtime);
    let mut freed = 0u64;
    for (_, len, path) in files {
        if total <= limit_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
            freed = freed.saturating_add(len);
        }
    }
    freed
}

/// Trims `data_dir/covers` LRU-by-mtime to stay within `ceiling_bytes`,
/// safely bounded between 64 MB and 256 MB. Returns bytes freed.
pub fn trim_cover_cache_to_ceiling(data_dir: &Path, ceiling_bytes: u64) -> u64 {
    let bounded = ceiling_bytes.clamp(MIN_COVER_CACHE_CEILING_BYTES, MAX_COVER_CACHE_CEILING_BYTES);
    trim_dir_lru(&data_dir.join("covers"), bounded)
}

pub struct CoverResult {
    pub generation: u64,
    pub url: String,
    pub image: Option<RgbaImage>,
    pub backdrop: Option<RgbaImage>,
    pub ambient: Option<(u8, u8, u8)>,
    pub disk_path: Option<PathBuf>,
}

pub struct CoverPool {
    cache_dir: PathBuf,
    sender: mpsc::Sender<CoverRequest>,
    inflight: Arc<Mutex<HashSet<String>>>,
}

struct CoverRequest {
    generation: u64,
    url: String,
    events: mpsc::Sender<CoverResult>,
}

impl CoverPool {
    pub fn start(cache_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&cache_dir);
        let (tx, rx) = mpsc::channel::<CoverRequest>();
        let rx = Arc::new(Mutex::new(rx));
        let inflight = Arc::new(Mutex::new(HashSet::new()));

        for idx in 0..4 {
            let rx = rx.clone();
            let dir = cache_dir.clone();
            let inflight = inflight.clone();
            let _ = thread::Builder::new()
                .name(format!("sora-cover-{idx}"))
                .spawn(move || {
                    loop {
                        let req = {
                            let Ok(guard) = rx.lock() else { break };
                            guard.recv()
                        };
                        let Ok(req) = req else { break };
                        let loaded = load_or_fetch(&dir, &req.url);
                        if let Ok(mut set) = inflight.lock() {
                            set.remove(&req.url);
                        }
                        let (image, backdrop, ambient, disk_path) = match loaded {
                            Some((img, path)) => {
                                let rgb = extract_ambient_rgb(&img);
                                let bg = (img.width() > 0 && img.height() > 0)
                                    .then(|| make_blurred_backdrop(&img));
                                (Some(img), bg, Some(rgb), path)
                            }
                            None => (None, None, None, None),
                        };
                        let _ = req.events.send(CoverResult {
                            generation: req.generation,
                            url: req.url,
                            image,
                            backdrop,
                            ambient,
                            disk_path,
                        });
                    }
                });
        }

        Self {
            cache_dir,
            sender: tx,
            inflight,
        }
    }

    pub fn enqueue(
        &self,
        generation: u64,
        url: String,
        events: mpsc::Sender<CoverResult>,
    ) {
        if url.is_empty() {
            return;
        }
        if let Ok(mut set) = self.inflight.lock()
            && !set.insert(url.clone())
        {
            return;
        }
        if self
            .sender
            .send(CoverRequest {
                generation,
                url: url.clone(),
                events,
            })
            .is_err()
            && let Ok(mut set) = self.inflight.lock()
        {
            set.remove(&url);
        }
    }

    pub fn disk_path(&self, url: &str) -> Option<PathBuf> {
        if url.is_empty() {
            return None;
        }
        let max_dim = target_dim_for_url(url);
        let resized = self.cache_dir.join(resized_cache_key_filename(url, max_dim));
        if resized.is_file() {
            return Some(resized);
        }
        let legacy = self.cache_dir.join(cache_key_filename(url));
        if legacy.is_file() {
            return Some(legacy);
        }
        None
    }

    pub fn clear_disk(&self) {
        if let Ok(entries) = fs::read_dir(&self.cache_dir) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn target_dim_for_url(address: &str) -> u32 {
    if address.contains("sz=w1200") || address.contains("w1200-h") {
        720
    } else {
        256
    }
}

fn url_hash(url: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in url.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn cache_key_filename(url: &str) -> String {
    format!("{:016x}.img", url_hash(url))
}

fn resized_cache_key_filename(url: &str, max_dim: u32) -> String {
    format!("{:016x}_{max_dim}.jpg", url_hash(url))
}

fn encode_thumbnail(img: &RgbaImage) -> Option<Vec<u8>> {
    // Save compact pre-resized JPEG for fast cold-start decoding (opaque album art)
    let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut buf = Cursor::new(Vec::with_capacity(24 * 1024));
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 86);
    encoder.encode_image(&rgb).ok()?;
    Some(buf.into_inner())
}

fn decode_bytes(bytes: &[u8], max_dim: u32) -> Option<RgbaImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(24 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    if image.width() <= max_dim && image.height() <= max_dim {
        Some(image.into_rgba8())
    } else {
        Some(image.thumbnail(max_dim, max_dim).into_rgba8())
    }
}

fn load_or_fetch(cache_dir: &Path, address: &str) -> Option<(RgbaImage, Option<PathBuf>)> {
    let max_dim = target_dim_for_url(address);
    let thumb_path = cache_dir.join(resized_cache_key_filename(address, max_dim));
    if let Ok(bytes) = fs::read(&thumb_path)
        && let Some(img) = decode_bytes(&bytes, max_dim)
    {
        return Some((img, Some(thumb_path)));
    }
    let legacy_path = cache_dir.join(cache_key_filename(address));
    if let Ok(bytes) = fs::read(&legacy_path)
        && let Some(img) = decode_bytes(&bytes, max_dim)
    {
        if let Some(encoded) = encode_thumbnail(&img)
            && save_cached_file(cache_dir, &thumb_path, &encoded).is_ok()
        {
            let _ = fs::remove_file(&legacy_path);
            return Some((img, Some(thumb_path)));
        }
        return Some((img, Some(legacy_path)));
    }
    let url = Url::parse(address).ok()?;
    if !catalog::allowed_url(&url) {
        return None;
    }
    let mut response = cover_agent()
        .get(url.as_str())
        .header("User-Agent", "Mozilla/5.0")
        .call()
        .ok()?;
    if response.status() != 200 {
        return None;
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()
        .ok()?;
    let img = decode_bytes(&bytes, max_dim)?;
    let saved_path = if let Some(encoded) = encode_thumbnail(&img) {
        if save_cached_file(cache_dir, &thumb_path, &encoded).is_ok() {
            Some(thumb_path)
        } else {
            None
        }
    } else if save_cached_file(cache_dir, &legacy_path, &bytes).is_ok() {
        Some(legacy_path)
    } else {
        None
    };
    Some((img, saved_path))
}

fn save_cached_file(cache_dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let _ = fs::create_dir_all(cache_dir);
    let write_count = DISK_WRITES.fetch_add(1, Ordering::Relaxed);
    if write_count % PRUNE_INTERVAL == 0
        && let Ok(entries) = fs::read_dir(cache_dir)
    {
        let mut files: Vec<_> = entries.flatten().collect();
        if files.len() >= MAX_DISK_COVERS {
            let excess = files.len().saturating_sub(MAX_DISK_COVERS - 32);
            files.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
            for victim in files.into_iter().take(excess) {
                let _ = fs::remove_file(victim.path());
            }
        }
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

pub fn extract_ambient_rgb(img: &RgbaImage) -> (u8, u8, u8) {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return (38, 56, 72);
    }
    let step_x = (w / 16).max(1);
    let step_y = (h / 16).max(1);
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut sum_w = 0u64;

    for y in (0..h).step_by(step_y as usize) {
        for x in (0..w).step_by(step_x as usize) {
            let p = img.get_pixel(x, y).0;
            if p[3] < 128 {
                continue;
            }
            let r = u32::from(p[0]);
            let g = u32::from(p[1]);
            let b = u32::from(p[2]);
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let sat = max_c - min_c;
            // Weight vivid mid-tones higher than black/white edges
            let weight = if max_c < 22 || min_c > 235 {
                1u64
            } else {
                u64::from(10 + sat * 2)
            };
            sum_r += u64::from(r) * weight;
            sum_g += u64::from(g) * weight;
            sum_b += u64::from(b) * weight;
            sum_w += weight;
        }
    }
    if sum_w == 0 {
        return (38, 56, 72);
    }
    let r = (sum_r / sum_w) as f32;
    let g = (sum_g / sum_w) as f32;
    let b = (sum_b / sum_w) as f32;
    // Clamp luminance into tasteful ambient glow range
    let max_c = r.max(g).max(b).max(1.0);
    let scale = if max_c < 90.0 {
        110.0 / max_c
    } else if max_c > 215.0 {
        215.0 / max_c
    } else {
        1.0
    };
    (
        (r * scale).clamp(24.0, 225.0) as u8,
        (g * scale).clamp(24.0, 225.0) as u8,
        (b * scale).clamp(24.0, 225.0) as u8,
    )
}

pub fn make_blurred_backdrop(img: &RgbaImage) -> RgbaImage {
    let small = image::imageops::resize(img, 48, 48, image::imageops::FilterType::Triangle);
    let mut blurred = image::imageops::blur(&small, 5.5);
    for p in blurred.pixels_mut() {
        let r = f32::from(p[0]);
        let g = f32::from(p[1]);
        let b = f32::from(p[2]);
        let luma = 0.299 * r + 0.587 * g + 0.114 * b;
        // Gentle saturation lift + velvet darkening for crisp Apple Music-style readability
        let sat = 1.28;
        let dim = 0.78;
        p[0] = ((luma + (r - luma) * sat) * dim).clamp(0.0, 255.0) as u8;
        p[1] = ((luma + (g - luma) * sat) * dim).clamp(0.0, 255.0) as u8;
        p[2] = ((luma + (b - luma) * sat) * dim).clamp(0.0, 255.0) as u8;
        p[3] = 255;
    }
    blurred
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_dominant_color_for_ambient_glow() {
        let mut img = RgbaImage::new(16, 16);
        for pixel in img.pixels_mut() {
            *pixel = image::Rgba([210, 48, 120, 255]);
        }
        let (r, g, b) = extract_ambient_rgb(&img);
        assert!(r > 180 && b > g);
    }

    #[test]
    fn creates_48x48_opaque_blurred_backdrop() {
        let mut img = RgbaImage::new(128, 128);
        for (x, y, pixel) in img.enumerate_pixels_mut() {
            *pixel = image::Rgba([(x * 2) as u8, (y * 2) as u8, 160, 200]);
        }
        let bg = make_blurred_backdrop(&img);
        assert_eq!(bg.dimensions(), (48, 48));
        assert!(bg.pixels().all(|p| p[3] == 255));
    }

    #[test]
    fn computes_storage_breakdown_and_trims_covers_lru() {
        let dir = tempfile::tempdir().unwrap();
        let covers = dir.path().join("covers");
        let audio = dir.path().join("audio_cache");
        let downloads = dir.path().join("downloads").join("track1.download");
        fs::create_dir_all(&covers).unwrap();
        fs::create_dir_all(&audio).unwrap();
        fs::create_dir_all(&downloads).unwrap();

        let old_file = covers.join("old.jpg");
        fs::write(&old_file, vec![1u8; 60]).unwrap();
        std::thread::sleep(Duration::from_millis(25));
        let new_file = covers.join("new.jpg");
        fs::write(&new_file, vec![2u8; 60]).unwrap();
        fs::write(audio.join("abc.full"), vec![3u8; 80]).unwrap();
        fs::write(downloads.join("audio.m4a"), vec![4u8; 100]).unwrap();

        let stats = storage_breakdown(dir.path());
        assert_eq!(stats.covers_bytes, 120);
        assert_eq!(stats.audio_cache_bytes, 80);
        assert_eq!(stats.downloads_bytes, 100);
        assert!(stats.ceiling_bytes >= MIN_COVER_CACHE_CEILING_BYTES);
        assert!(stats.ceiling_bytes <= MAX_COVER_CACHE_CEILING_BYTES);

        // Passing 0 still respects the 64 MB lower bound so small caches are untouched.
        assert_eq!(trim_cover_cache_to_ceiling(dir.path(), 0), 0);

        // Direct LRU eviction drops oldest file first.
        let freed = trim_dir_lru(&covers, 70);
        assert_eq!(freed, 60);
        assert!(!old_file.exists());
        assert!(new_file.exists());
    }
}
