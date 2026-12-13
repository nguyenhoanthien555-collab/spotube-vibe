use crate::catalog;
use image::RgbaImage;
use std::{
    collections::HashSet,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, mpsc},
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

pub struct CoverResult {
    pub generation: u64,
    pub url: String,
    pub image: Option<RgbaImage>,
    pub ambient: Option<(u8, u8, u8)>,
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
                        let (image, ambient) = match loaded {
                            Some(img) => {
                                let rgb = extract_ambient_rgb(&img);
                                (Some(img), Some(rgb))
                            }
                            None => (None, None),
                        };
                        let _ = req.events.send(CoverResult {
                            generation: req.generation,
                            url: req.url,
                            image,
                            ambient,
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

    pub fn clear_disk(&self) {
        if let Ok(entries) = fs::read_dir(&self.cache_dir) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn cache_key_filename(url: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in url.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}.img")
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
    Some(image.thumbnail(max_dim, max_dim).into_rgba8())
}

fn load_or_fetch(cache_dir: &Path, address: &str) -> Option<RgbaImage> {
    let max_dim = if address.contains("sz=w1200") { 1280 } else { 512 };
    let file_path = cache_dir.join(cache_key_filename(address));
    if let Ok(bytes) = fs::read(&file_path)
        && let Some(img) = decode_bytes(&bytes, max_dim)
    {
        return Some(img);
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
    let _ = save_cached_file(cache_dir, &file_path, &bytes);
    Some(img)
}

fn save_cached_file(cache_dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let _ = fs::create_dir_all(cache_dir);
    if let Ok(entries) = fs::read_dir(cache_dir) {
        let mut files: Vec<_> = entries.flatten().collect();
        if files.len() >= MAX_DISK_COVERS {
            files.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
            for victim in files.into_iter().take(32) {
                let _ = fs::remove_file(victim.path());
            }
        }
    }
    fs::write(path, bytes)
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
}
