use crate::stream_resolver::ResolvedStream;
use sora_mobile_core::downloads::{AudioFormat, Downloads};
use sora_mobile_core::queue::Track;
use std::{
    collections::{BTreeMap, HashMap},
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

const CHUNK_SIZE: u64 = 512 * 1024;
const MAX_CACHED_CHUNKS_PER_STREAM: usize = 32;
const MAX_ACTIVE_STREAMS: usize = 3;

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

struct StreamEntry {
    video_id: String,
    stream: Mutex<ResolvedStream>,
    total_len: Mutex<Option<u64>>,
    chunks: Mutex<HashMap<u64, Arc<Vec<u8>>>>,
    fetch_guard: Mutex<()>,
    cancelled: AtomicBool,
    prefetching: AtomicBool,
}

struct ProxyServer {
    port: u16,
    streams: Mutex<BTreeMap<u64, Arc<StreamEntry>>>,
}

static PROXY: LazyLock<Result<Arc<ProxyServer>, String>> = LazyLock::new(start_server);

fn http_agent() -> &'static ureq::Agent {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_per_read(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(12)))
            .max_redirects(4)
            .build()
            .into()
    });
    &AGENT
}

fn start_server() -> Result<Arc<ProxyServer>, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|err| format!("Không mở được stream proxy cục bộ: {err}"))?;
    let port = listener
        .local_addr()
        .map_err(|err| format!("Không đọc được cổng proxy: {err}"))?
        .port();
    let server = Arc::new(ProxyServer {
        port,
        streams: Mutex::new(BTreeMap::new()),
    });
    let worker_server = server.clone();
    thread::Builder::new()
        .name("sora-stream-proxy".into())
        .spawn(move || {
            for incoming in listener.incoming() {
                let Ok(stream) = incoming else { continue };
                let srv = worker_server.clone();
                let _ = thread::Builder::new()
                    .name("sora-proxy-conn".into())
                    .spawn(move || handle_connection(&srv, stream));
            }
        })
        .map_err(|err| format!("Không khởi động được stream proxy: {err}"))?;
    Ok(server)
}

/// Registers a resolved upstream stream and returns a loopback URL that serves
/// fast bounded-Range chunks without YouTube un-ranged throttling.
pub fn register(video_id: &str, stream: ResolvedStream) -> Result<String, String> {
    let server = match &*PROXY {
        Ok(srv) => srv,
        Err(err) => return Err(err.clone()),
    };
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let ext = match stream.format {
        AudioFormat::Webm => "webm",
        AudioFormat::Ogg => "ogg",
        AudioFormat::Mp3 => "mp3",
        AudioFormat::Flac => "flac",
        AudioFormat::Wav => "wav",
        AudioFormat::Aac => "aac",
        AudioFormat::M4a => "m4a",
    };
    let total = stream.content_length;
    let entry = Arc::new(StreamEntry {
        video_id: video_id.to_owned(),
        stream: Mutex::new(stream),
        total_len: Mutex::new(total),
        chunks: Mutex::new(HashMap::new()),
        fetch_guard: Mutex::new(()),
        cancelled: AtomicBool::new(false),
        prefetching: AtomicBool::new(false),
    });
    if let Ok(mut map) = server.streams.lock() {
        map.insert(token, entry);
        while map.len() > MAX_ACTIVE_STREAMS {
            if let Some(oldest) = map.keys().next().copied() {
                if let Some(removed) = map.remove(&oldest) {
                    removed.cancelled.store(true, Ordering::Relaxed);
                    if let Ok(mut chunks) = removed.chunks.lock() {
                        chunks.clear();
                    }
                }
            } else {
                break;
            }
        }
    }
    Ok(format!("http://127.0.0.1:{}/stream/{token}.{ext}", server.port))
}

/// Cancels an active loopback stream proxy URL and drops its cached buffers immediately
/// so blocked upstream reads and TCP writers abort cleanly on track switch or stop.
pub fn cancel_url(url: &str) {
    let Ok(server) = &*PROXY else {
        return;
    };
    let path = url::Url::parse(url)
        .map(|parsed| parsed.path().to_owned())
        .unwrap_or_else(|_| url.to_owned());
    let Some(token) = parse_token_from_path(&path) else {
        return;
    };
    if let Ok(mut map) = server.streams.lock()
        && let Some(entry) = map.remove(&token)
    {
        entry.cancelled.store(true, Ordering::Relaxed);
        if let Ok(mut chunks) = entry.chunks.lock() {
            chunks.clear();
        }
    }
}

/// Streams a resolved YouTube track to `Downloads` using fast bounded 512 KB
/// HTTP Range requests, falling back to single-request GET if `content_length` is unavailable.
pub fn download_resolved(
    resolved: &ResolvedStream,
    downloads: &Downloads,
    track: Track,
) -> Result<(), Box<dyn std::error::Error>> {
    let total = match resolved.content_length.filter(|&n| n > 0) {
        Some(n) => Some(n),
        None => probe_total_length(resolved).ok().flatten(),
    };

    if let Some(total_len) = total.filter(|&n| n > 0) {
        let reader = ChunkedRangeReader {
            stream: resolved.clone(),
            total_len,
            offset: 0,
            buf: Vec::new(),
            buf_pos: 0,
        };
        downloads.save(track, resolved.format, reader, Some(total_len))?;
        return Ok(());
    }

    let dl_agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_body(Some(Duration::from_secs(15 * 60)))
        .max_redirects(4)
        .build()
        .into();
    let mut req = dl_agent.get(resolved.url.as_str());
    if let Some(ua) = &resolved.user_agent {
        req = req.header("User-Agent", ua);
    }
    let mut response = req.call()?;
    if response.status() != 200 {
        return Err("Nguồn nhạc không trả về tệp đầy đủ".into());
    }
    let size = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    let reader = response.body_mut().as_reader().take(200 * 1024 * 1024);
    downloads.save(track, resolved.format, reader, size)?;
    Ok(())
}

struct ChunkedRangeReader {
    stream: ResolvedStream,
    total_len: u64,
    offset: u64,
    buf: Vec<u8>,
    buf_pos: usize,
}

impl Read for ChunkedRangeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.buf_pos >= self.buf.len() {
            if self.offset >= self.total_len {
                return Ok(0);
            }
            let end = (self.offset + CHUNK_SIZE - 1).min(self.total_len - 1);
            let never_cancelled = AtomicBool::new(false);
            let bytes = fetch_upstream_range(&self.stream, self.offset, end, &never_cancelled)
                .map_err(io::Error::other)?;
            if bytes.is_empty() {
                return Ok(0);
            }
            self.offset += bytes.len() as u64;
            self.buf = bytes;
            self.buf_pos = 0;
        }
        let avail = &self.buf[self.buf_pos..];
        let take = avail.len().min(out.len());
        out[..take].copy_from_slice(&avail[..take]);
        self.buf_pos += take;
        Ok(take)
    }
}

fn handle_connection(server: &ProxyServer, mut tcp: TcpStream) {
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
    // MediaPlayer (NuCachedSource2) pauses socket reads for 60-120s while playing from its
    // internal buffer; never drop the socket due to a short write timeout.
    let _ = tcp.set_write_timeout(None);

    let Ok(reader_stream) = tcp.try_clone() else { return };
    let mut reader = BufReader::new(reader_stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() || request_line.is_empty() {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    if !matches!(method, "GET" | "HEAD") {
        let _ = write_http_error(&mut tcp, "405 Method Not Allowed");
        return;
    }

    let mut range_header: Option<String> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':')
            && k.trim().eq_ignore_ascii_case("range")
        {
            range_header = Some(v.trim().to_owned());
        }
    }

    let Some(token) = parse_token_from_path(path) else {
        let _ = write_http_error(&mut tcp, "404 Not Found");
        return;
    };
    let entry = server
        .streams
        .lock()
        .ok()
        .and_then(|map| map.get(&token).cloned());
    let Some(entry) = entry else {
        let _ = write_http_error(&mut tcp, "404 Not Found");
        return;
    };
    if entry.cancelled.load(Ordering::Relaxed) {
        let _ = write_http_error(&mut tcp, "410 Gone");
        return;
    }

    let Ok(total_len) = ensure_total_length(&entry) else {
        let _ = write_http_error(&mut tcp, "502 Bad Gateway");
        return;
    };
    if total_len == 0 {
        let _ = write_http_error(&mut tcp, "502 Bad Gateway");
        return;
    }

    let (start, end, is_partial) = match range_header.as_deref() {
        Some(hdr) => match parse_range_header(hdr, total_len) {
            Some((s, e)) => (s, e, true),
            None => {
                let _ = write_http_error(&mut tcp, "416 Range Not Satisfiable");
                return;
            }
        },
        None => (0, total_len - 1, false),
    };
    let len = end - start + 1;
    let mime = entry
        .stream
        .lock()
        .ok()
        .map(|s| s.mime.clone())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "audio/mp4".to_owned());

    let header = if is_partial {
        format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nContent-Range: bytes {start}-{end}/{total_len}\r\nConnection: close\r\n\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
        )
    };
    if write_all_retry(&mut tcp, header.as_bytes()).is_err() {
        return;
    }
    if method == "HEAD" {
        let _ = tcp.flush();
        return;
    }

    let mut pos = start;
    while pos <= end {
        if entry.cancelled.load(Ordering::Relaxed) {
            break;
        }
        let chunk_idx = pos / CHUNK_SIZE;
        let Ok(chunk) = get_or_fetch_chunk(&entry, chunk_idx, total_len) else {
            break;
        };
        maybe_prefetch_next(&entry, chunk_idx + 1, total_len);
        let chunk_base = chunk_idx * CHUNK_SIZE;
        let offset_in_chunk = (pos - chunk_base) as usize;
        if offset_in_chunk >= chunk.len() {
            break;
        }
        let wanted = ((end - pos) + 1) as usize;
        let avail = chunk.len() - offset_in_chunk;
        let slice = &chunk[offset_in_chunk..offset_in_chunk + wanted.min(avail)];
        if write_slice_chunked(&mut tcp, slice, &entry.cancelled).is_err() {
            break;
        }
        pos += slice.len() as u64;
    }
    let _ = tcp.flush();
}

fn write_all_retry(tcp: &mut TcpStream, mut buf: &[u8]) -> io::Result<()> {
    while !buf.is_empty() {
        match tcp.write(buf) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero)),
            Ok(n) => buf = &buf[n..],
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn write_slice_chunked(tcp: &mut TcpStream, data: &[u8], cancelled: &AtomicBool) -> io::Result<()> {
    for sub in data.chunks(16 * 1024) {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::from(io::ErrorKind::ConnectionAborted));
        }
        write_all_retry(tcp, sub)?;
    }
    Ok(())
}

fn write_http_error(tcp: &mut TcpStream, status: &str) -> io::Result<()> {
    let msg = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    tcp.write_all(msg.as_bytes())
}

fn parse_token_from_path(path: &str) -> Option<u64> {
    let rest = path.strip_prefix("/stream/")?;
    let num = rest.split('.').next()?;
    num.parse::<u64>().ok()
}

fn ensure_total_length(entry: &StreamEntry) -> Result<u64, String> {
    if let Ok(guard) = entry.total_len.lock()
        && let Some(len) = *guard
        && len > 0
    {
        return Ok(len);
    }
    let stream = entry
        .stream
        .lock()
        .map_err(|_| "Lỗi khóa luồng".to_owned())?
        .clone();
    let probed = match probe_total_length(&stream)? {
        Some(n) if n > 0 => Some(n),
        _ if crate::stream_resolver::valid_video_id(&entry.video_id) => {
            let fresh = crate::stream_resolver::resolve(&entry.video_id, true)?;
            let fresh_len = fresh.content_length.or_else(|| probe_total_length(&fresh).ok().flatten());
            if let Ok(mut guard) = entry.stream.lock() {
                *guard = fresh;
            }
            fresh_len
        }
        _ => None,
    }
    .ok_or_else(|| "Không xác định được kích thước tệp phát".to_owned())?;
    if let Ok(mut guard) = entry.total_len.lock() {
        *guard = Some(probed);
    }
    Ok(probed)
}

fn probe_total_length(stream: &ResolvedStream) -> Result<Option<u64>, String> {
    let mut req = http_agent()
        .get(stream.url.as_str())
        .header("Range", "bytes=0-0");
    if let Some(ua) = &stream.user_agent {
        req = req.header("User-Agent", ua);
    }
    let resp = req.call().map_err(|err| format!("Lỗi kiểm tra luồng: {err}"))?;
    if let Some(cr) = resp.headers().get("content-range").and_then(|v| v.to_str().ok())
        && let Some(total) = parse_content_range_total(cr)
    {
        return Ok(Some(total));
    }
    if resp.status() == 200
        && let Some(cl) = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
    {
        return Ok(Some(cl));
    }
    Ok(None)
}

fn maybe_prefetch_next(entry: &Arc<StreamEntry>, next_idx: u64, total_len: u64) {
    if entry.cancelled.load(Ordering::Relaxed) || next_idx * CHUNK_SIZE >= total_len {
        return;
    }
    if let Ok(guard) = entry.chunks.lock()
        && guard.contains_key(&next_idx)
    {
        return;
    }
    if entry
        .prefetching
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let entry_bg = Arc::clone(entry);
    let _ = thread::Builder::new()
        .name("sora-proxy-prefetch".into())
        .spawn(move || {
            let _ = get_or_fetch_chunk(&entry_bg, next_idx, total_len);
            entry_bg.prefetching.store(false, Ordering::Release);
        });
}

fn get_or_fetch_chunk(
    entry: &StreamEntry,
    chunk_idx: u64,
    total_len: u64,
) -> Result<Arc<Vec<u8>>, String> {
    if entry.cancelled.load(Ordering::Relaxed) {
        return Err("Đã hủy luồng phát".into());
    }
    if let Ok(guard) = entry.chunks.lock()
        && let Some(cached) = guard.get(&chunk_idx)
    {
        return Ok(cached.clone());
    }
    let _fetch_lock = entry.fetch_guard.lock();
    if entry.cancelled.load(Ordering::Relaxed) {
        return Err("Đã hủy luồng phát".into());
    }
    if let Ok(guard) = entry.chunks.lock()
        && let Some(cached) = guard.get(&chunk_idx)
    {
        return Ok(cached.clone());
    }
    let start = chunk_idx * CHUNK_SIZE;
    let end = (start + CHUNK_SIZE - 1).min(total_len.saturating_sub(1));
    if start > end {
        return Err("Đoạn dữ liệu vượt kích thước tệp".into());
    }
    let current_stream = entry
        .stream
        .lock()
        .map_err(|_| "Lỗi khóa luồng".to_owned())?
        .clone();
    let fetched = match fetch_upstream_range(&current_stream, start, end, &entry.cancelled) {
        Ok(bytes) => bytes,
        Err(first_err) => {
            if entry.cancelled.load(Ordering::Relaxed) {
                return Err(first_err);
            }
            if crate::stream_resolver::valid_video_id(&entry.video_id) {
                let fresh = crate::stream_resolver::resolve(&entry.video_id, true)
                    .map_err(|resolve_err| format!("{first_err}; {resolve_err}"))?;
                if entry.cancelled.load(Ordering::Relaxed) {
                    return Err("Đã hủy luồng phát".into());
                }
                let fresh_len = fresh.content_length;
                if let Some(new_total) = fresh_len
                    && new_total != total_len
                {
                    // Stream codec/size changed mid-track; abort this HTTP response cleanly so the player
                    // triggers seamless reopen at current position with matching stream headers.
                    return Err("Luồng phát đã đổi định dạng".into());
                }
                if let Ok(mut s) = entry.stream.lock() {
                    *s = fresh.clone();
                }
                let retry_end = (start + CHUNK_SIZE - 1).min(
                    fresh_len.unwrap_or(total_len).saturating_sub(1),
                );
                if start > retry_end {
                    return Err("Đoạn dữ liệu vượt kích thước tệp".into());
                }
                fetch_upstream_range(&fresh, start, retry_end, &entry.cancelled)?
            } else {
                return Err(first_err);
            }
        }
    };
    let data = Arc::new(fetched);
    if !entry.cancelled.load(Ordering::Relaxed)
        && let Ok(mut guard) = entry.chunks.lock()
    {
        if guard.len() >= MAX_CACHED_CHUNKS_PER_STREAM {
            let evict_key = guard
                .keys()
                .filter(|&&k| k != chunk_idx)
                .max_by_key(|&&k| k.abs_diff(chunk_idx))
                .copied();
            if let Some(k) = evict_key {
                guard.remove(&k);
            }
        }
        guard.insert(chunk_idx, data.clone());
    }
    Ok(data)
}

fn fetch_upstream_range(
    stream: &ResolvedStream,
    start: u64,
    end: u64,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let range_val = format!("bytes={start}-{end}");
    let mut last_err = String::new();
    const BACKOFF_MS: [u64; 1] = [250];
    for attempt in 0..2 {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Đã hủy luồng phát".into());
        }
        let mut req = http_agent()
            .get(stream.url.as_str())
            .header("Range", &range_val);
        if let Some(ua) = &stream.user_agent {
            req = req.header("User-Agent", ua);
        }
        match req.call() {
            Ok(mut resp) if matches!(resp.status().as_u16(), 200 | 206) => {
                let bytes = resp
                    .body_mut()
                    .with_config()
                    .limit(CHUNK_SIZE + 65536)
                    .read_to_vec()
                    .map_err(|err| format!("Lỗi đọc đoạn âm thanh: {err}"))?;
                return Ok(bytes);
            }
            Ok(resp) => {
                let code = resp.status().as_u16();
                last_err = format!("HTTP {code}");
                if matches!(code, 403 | 404 | 410) {
                    break;
                }
            }
            Err(err) => {
                last_err = err.to_string();
            }
        }
        if cancelled.load(Ordering::Relaxed) {
            return Err("Đã hủy luồng phát".into());
        }
        if let Some(&delay) = BACKOFF_MS.get(attempt) {
            thread::sleep(Duration::from_millis(delay));
        }
    }
    Err(last_err)
}

pub fn parse_range_header(header: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?.trim();
    let first = spec.split(',').next()?.trim();
    let (start_str, end_str) = first.split_once('-')?;
    if start_str.is_empty() {
        let suffix = end_str.trim().parse::<u64>().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }
    let start = start_str.trim().parse::<u64>().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_str.trim().is_empty() {
        total_len - 1
    } else {
        end_str.trim().parse::<u64>().ok()?.min(total_len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

pub fn parse_content_range_total(header: &str) -> Option<u64> {
    let (_, total_part) = header.trim().rsplit_once('/')?;
    let total_part = total_part.trim();
    if total_part == "*" {
        return None;
    }
    total_part.parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_range_headers_cleanly() {
        assert_eq!(parse_range_header("bytes=0-", 1000), Some((0, 999)));
        assert_eq!(parse_range_header("bytes=100-199", 1000), Some((100, 199)));
        assert_eq!(parse_range_header("bytes=900-5000", 1000), Some((900, 999)));
        assert_eq!(parse_range_header("bytes=-250", 1000), Some((750, 999)));
        assert_eq!(parse_range_header("bytes=1000-", 1000), None);
        assert_eq!(parse_range_header("bytes=500-200", 1000), None);
        assert_eq!(parse_range_header("items=0-1", 1000), None);
    }

    #[test]
    fn parses_content_range_total_cleanly() {
        assert_eq!(parse_content_range_total("bytes 0-0/3464738"), Some(3464738));
        assert_eq!(parse_content_range_total("bytes 0-511/1024"), Some(1024));
        assert_eq!(parse_content_range_total("bytes 0-511/*"), None);
    }

    #[test]
    fn cancel_url_marks_entry_cancelled_and_removes_token() {
        let resolved = ResolvedStream {
            url: url::Url::parse("https://example.com/audio.m4a").unwrap(),
            mime: "audio/mp4".into(),
            format: AudioFormat::M4a,
            user_agent: None,
            duration_ms: 180_000,
            content_length: Some(1024),
        };
        let proxy_url = register("dQw4w9WgXcQ", resolved).expect("register stream");
        let parsed = url::Url::parse(&proxy_url).unwrap();
        let token = parse_token_from_path(parsed.path()).expect("token");
        let server = PROXY.as_ref().expect("proxy started");
        let entry = server.streams.lock().unwrap().get(&token).cloned().expect("entry present");
        assert!(!entry.cancelled.load(Ordering::Relaxed));

        cancel_url(&proxy_url);
        assert!(entry.cancelled.load(Ordering::Relaxed));
        assert!(server.streams.lock().unwrap().get(&token).is_none());
    }
}
