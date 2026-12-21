use std::{
    fs::File,
    io::{self, Read, Write},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tiny_http::{Header, Method, Request, Response, Server};

const FIRST_CHUNK: u64 = 256 * 1024;
const NEXT_CHUNK: u64 = 4 * 1024 * 1024;

static RELAY_AGENT: OnceLock<RwLock<ureq::Agent>> = OnceLock::new();

fn build_relay_agent() -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(6)))
        .timeout_recv_response(Some(Duration::from_secs(10)))
        .timeout_recv_body(Some(Duration::from_secs(25)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    builder.build().into()
}

fn shared_agent() -> ureq::Agent {
    let lock = RELAY_AGENT.get_or_init(|| RwLock::new(build_relay_agent()));
    lock.read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| build_relay_agent())
}

pub(crate) fn refresh_agent() {
    if let Some(lock) = RELAY_AGENT.get() {
        if let Ok(mut guard) = lock.write() {
            *guard = build_relay_agent();
        }
    }
}

pub(crate) struct AudioRelay {
    endpoint: String,
    stopped: Arc<AtomicBool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Media {
    mime: String,
    length: u64,
}

#[derive(Clone)]
enum PrefetchState {
    Pending,
    Ready {
        media: Media,
        end: u64,
        data: Arc<Vec<u8>>,
    },
    Failed,
}

struct PersistState {
    staging: PathBuf,
    target: PathBuf,
    file: Option<File>,
    written: u64,
    completed: bool,
}

impl Drop for PersistState {
    fn drop(&mut self) {
        self.file = None;
        if !self.completed {
            let _ = std::fs::remove_file(&self.staging);
        }
    }
}

struct Origin {
    original_url: String,
    effective_url: RwLock<String>,
    agent: ureq::Agent,
    metadata: Mutex<Option<Media>>,
    persist: Mutex<Option<PersistState>>,
    prefetch: (Mutex<PrefetchState>, Condvar),
}

struct SliceReader {
    data: Arc<Vec<u8>>,
    pos: usize,
    limit: usize,
}

impl Read for SliceReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.limit || buf.is_empty() {
            return Ok(0);
        }
        let n = (self.limit - self.pos).min(buf.len());
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

struct Chunk {
    media: Media,
    end: u64,
    body: Box<dyn Read + Send>,
}

pub(crate) fn strip_range_param(url: &str) -> String {
    let Some((base, query)) = url.split_once('?') else {
        return url.to_owned();
    };
    let filtered: Vec<&str> = query
        .split('&')
        .filter(|part| !part.starts_with("range="))
        .collect();
    if filtered.is_empty() {
        base.to_owned()
    } else {
        format!("{base}?{}", filtered.join("&"))
    }
}

impl AudioRelay {
    pub(crate) fn open(upstream: &str) -> Result<Self, String> {
        Self::open_internal(upstream, None)
    }

    pub(crate) fn open_with_cache(
        upstream: &str,
        staging: PathBuf,
        target: PathBuf,
    ) -> Result<Self, String> {
        Self::open_internal(upstream, Some((staging, target)))
    }

    fn open_internal(upstream: &str, persist: Option<(PathBuf, PathBuf)>) -> Result<Self, String> {
        let server = Arc::new(Server::http("127.0.0.1:0").map_err(|e| e.to_string())?);
        let ext = persist
            .as_ref()
            .and_then(|(_, t)| t.extension().and_then(|e| e.to_str()))
            .unwrap_or("m4a");
        let path = format!("/{}/audio.{ext}", uuid::Uuid::new_v4().simple());
        let endpoint = format!("http://{}{path}", server.server_addr());
        let stopped = Arc::new(AtomicBool::default());
        let persist_state = persist.map(|(staging, target)| PersistState {
            staging,
            target,
            file: None,
            written: 0,
            completed: false,
        });
        let clean_url = strip_range_param(upstream);
        let origin = Arc::new(Origin {
            original_url: clean_url.clone(),
            effective_url: RwLock::new(clean_url),
            agent: shared_agent(),
            metadata: Mutex::default(),
            persist: Mutex::new(persist_state),
            prefetch: (Mutex::new(PrefetchState::Pending), Condvar::new()),
        });
        // Eagerly prefetch chunk 0 (256 KiB) in parallel with libmpv process startup.
        {
            let prefetch_origin = origin.clone();
            let prefetch_stopped = stopped.clone();
            std::thread::spawn(move || {
                if prefetch_stopped.load(Ordering::Relaxed) {
                    prefetch_origin.finish_prefetch(PrefetchState::Failed);
                    return;
                }
                let state = match prefetch_origin.fetch_chunk_network(0, FIRST_CHUNK - 1) {
                    Some(mut chunk) => {
                        let expected = (chunk.end + 1) as usize;
                        let mut buf = Vec::with_capacity(expected);
                        if chunk.body.read_to_end(&mut buf).is_ok() && buf.len() == expected {
                            PrefetchState::Ready {
                                media: chunk.media,
                                end: chunk.end,
                                data: Arc::new(buf),
                            }
                        } else {
                            PrefetchState::Failed
                        }
                    }
                    None => PrefetchState::Failed,
                };
                prefetch_origin.finish_prefetch(state);
            });
        }
        for _ in 0..2 {
            let (server, stopped, path, origin) = (
                server.clone(),
                stopped.clone(),
                path.clone(),
                origin.clone(),
            );
            std::thread::spawn(move || {
                while !stopped.load(Ordering::Relaxed) {
                    match server.recv_timeout(Duration::from_millis(250)) {
                        Ok(Some(request)) if request.url() == path => serve_track(request, &origin),
                        Ok(Some(request)) => {
                            let _ = request.respond(Response::empty(404));
                        }
                        Ok(None) => {}
                        Err(_) => break,
                    }
                }
            });
        }
        Ok(Self { endpoint, stopped })
    }

    pub(crate) fn endpoint(&self) -> &str {
        &self.endpoint
    }
}

impl Drop for AudioRelay {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

impl Origin {
    fn finish_prefetch(&self, state: PrefetchState) {
        if let Ok(mut guard) = self.prefetch.0.lock() {
            *guard = state;
            self.prefetch.1.notify_all();
        }
    }

    fn wait_prefetch(&self) -> PrefetchState {
        let Ok(mut guard) = self.prefetch.0.lock() else {
            return PrefetchState::Failed;
        };
        while matches!(*guard, PrefetchState::Pending) {
            let Ok((next, timeout)) = self
                .prefetch
                .1
                .wait_timeout(guard, Duration::from_secs(5))
            else {
                return PrefetchState::Failed;
            };
            guard = next;
            if timeout.timed_out() {
                return PrefetchState::Failed;
            }
        }
        guard.clone()
    }

    fn chunk(&self, first: u64, last: u64) -> Option<Chunk> {
        if first < FIRST_CHUNK {
            if let PrefetchState::Ready { media, end, data } = self.wait_prefetch() {
                if first <= end {
                    let serve_end = last.min(end);
                    let pos = first as usize;
                    let limit = (serve_end + 1) as usize;
                    if limit <= data.len() {
                        return Some(Chunk {
                            media,
                            end: serve_end,
                            body: Box::new(SliceReader { data, pos, limit }),
                        });
                    }
                }
            }
        }
        self.fetch_chunk_network(first, last)
    }

    fn fetch_chunk_network(&self, first: u64, last: u64) -> Option<Chunk> {
        let delays_ms = [0u64, 150, 400, 900];
        let started = std::time::Instant::now();
        for (attempt, delay) in delays_ms.into_iter().enumerate() {
            if delay > 0 {
                std::thread::sleep(Duration::from_millis(delay));
            }
            if let Some(chunk) = self.fetch_chunk_once(first, last, attempt >= 2) {
                crate::stream_mode::record_sample(started.elapsed(), true);
                return Some(chunk);
            }
        }
        crate::stream_mode::record_failure();
        None
    }

    fn fetch_chunk_once(&self, first: u64, last: u64, reset_edge: bool) -> Option<Chunk> {
        let mut current = if reset_edge {
            if let Ok(mut guard) = self.effective_url.write() {
                *guard = self.original_url.clone();
            }
            self.original_url.clone()
        } else {
            self.effective_url.read().ok()?.clone()
        };
        let mut response = None;
        for _ in 0..4 {
            let resp = self
                .agent
                .get(&current)
                .header("Range", &format!("bytes={first}-{last}"))
                .header("Accept-Encoding", "identity")
                .call()
                .ok()?;
            let status = resp.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let loc = resp.headers().get("location")?.to_str().ok()?.trim();
                let next = strip_range_param(loc);
                crate::audio_source::validated_url(&next)?;
                if let Ok(mut guard) = self.effective_url.write() {
                    *guard = next.clone();
                }
                current = next;
                continue;
            }
            response = Some(resp);
            break;
        }
        let response = response?;
        if response.status() != 206 {
            return None;
        }
        let range = response
            .headers()
            .get("content-range")?
            .to_str()
            .ok()?
            .strip_prefix("bytes ")?;
        let (span, total) = range.split_once('/')?;
        let (received_start, received_end) = span.split_once('-')?;
        let length = total.parse::<u64>().ok()?;
        let end = received_end.parse::<u64>().ok()?;
        let content_length: u64 = response
            .headers()
            .get("content-length")?
            .to_str()
            .ok()?
            .parse()
            .ok()?;
        if received_start.parse::<u64>().ok()? != first
            || first >= length
            || end != last.min(length - 1)
            || content_length != end.checked_sub(first)? + 1
        {
            return None;
        }
        let mime = response
            .headers()
            .get("content-type")?
            .to_str()
            .ok()?
            .split(';')
            .next()?;
        if !matches!(mime, "audio/mp4" | "audio/webm" | "audio/mpeg") {
            return None;
        }
        let media = Media {
            mime: mime.to_owned(),
            length,
        };
        let mut known = self.metadata.lock().ok()?;
        if known.as_ref().is_some_and(|old| old != &media) {
            return None;
        }
        *known = Some(media.clone());
        Some(Chunk {
            media,
            end,
            body: Box::new(response.into_body().into_reader().take(content_length)),
        })
    }

    fn record_bytes(&self, offset: u64, slice: &[u8], total_length: u64) {
        if slice.is_empty() || total_length == 0 || total_length > 128 * 1024 * 1024 {
            return;
        }
        let Ok(mut guard) = self.persist.lock() else {
            return;
        };
        let Some(state) = guard.as_mut() else {
            return;
        };
        if state.completed || offset != state.written {
            return;
        }
        if state.file.is_none() {
            if let Some(parent) = state.staging.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            state.file = File::create(&state.staging).ok();
        }
        let Some(file) = state.file.as_mut() else {
            return;
        };
        if file.write_all(slice).is_err() {
            state.file = None;
            let _ = std::fs::remove_file(&state.staging);
            return;
        }
        state.written += slice.len() as u64;
        if state.written >= total_length {
            let _ = file.flush();
            state.file = None;
            state.completed = true;
            if !state.target.is_file() {
                if std::fs::rename(&state.staging, &state.target).is_ok() {
                    if let Some(dir) = state.target.parent().map(PathBuf::from) {
                        std::thread::spawn(move || crate::catalog::prune_audio_cache(&dir));
                    }
                }
            } else {
                let _ = std::fs::remove_file(&state.staging);
            }
        }
    }

    fn metadata(&self) -> Option<Media> {
        if let Some(media) = self.metadata.lock().ok()?.clone() {
            return Some(media);
        }
        if let PrefetchState::Ready { media, .. } = self.wait_prefetch() {
            return Some(media);
        }
        Some(self.fetch_chunk_network(0, 0)?.media)
    }
}

struct RangedAudio {
    origin: Arc<Origin>,
    chunk: Chunk,
    position: u64,
    last: u64,
}

impl Read for RangedAudio {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() || self.position > self.last {
            return Ok(0);
        }
        for attempt in 0..3 {
            if self.position > self.chunk.end {
                let end = self.position.saturating_add(NEXT_CHUNK - 1).min(self.last);
                self.chunk = self
                    .origin
                    .chunk(self.position, end)
                    .ok_or_else(|| io::Error::other("Audio range unavailable"))?;
            }
            match self.chunk.body.read(bytes) {
                Ok(count) if count > 0 => {
                    self.origin
                        .record_bytes(self.position, &bytes[..count], self.chunk.media.length);
                    self.position += count as u64;
                    return Ok(count);
                }
                _ if attempt < 2 => {
                    // Recover transparently from mid-chunk CDN drop by reopening at current byte offset.
                    let end = self.position.saturating_add(NEXT_CHUNK - 1).min(self.last);
                    let Some(fresh) = self.origin.fetch_chunk_network(self.position, end) else {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "Audio range recovery failed",
                        ));
                    };
                    self.chunk = fresh;
                }
                Err(err) => return Err(err),
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "Audio range ended early",
                    ));
                }
            }
        }
        Err(io::Error::other("Audio range read exhausted"))
    }
}

fn requested_range(text: &str) -> Option<(u64, u64)> {
    let (first, end) = text.strip_prefix("bytes=")?.split_once('-')?;
    let first: u64 = first.parse().ok()?;
    let end = if end.is_empty() {
        u64::MAX
    } else {
        end.parse().ok()?
    };
    (first <= end).then_some((first, end))
}

fn serve_track(request: Request, origin: &Arc<Origin>) {
    let head = match request.method() {
        Method::Head => true,
        Method::Get => false,
        _ => {
            let _ = request.respond(Response::empty(405));
            return;
        }
    };
    let range = request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Range"));
    let partial = range.is_some();
    let (first, wanted_end) = match range.map(|header| requested_range(header.value.as_str())) {
        Some(Some(range)) => range,
        None => (0, u64::MAX),
        Some(None) => {
            let _ = request.respond(Response::empty(416));
            return;
        }
    };
    let known = origin.metadata.lock().ok().and_then(|value| value.clone());
    if let Some(media) = &known {
        if first >= media.length {
            let mut response = Response::empty(416);
            if let Ok(header) =
                Header::from_bytes("Content-Range", format!("bytes */{}", media.length))
            {
                response.add_header(header);
            }
            let _ = request.respond(response);
            return;
        }
    }
    let chunk = (!head)
        .then(|| origin.chunk(first, first.saturating_add(FIRST_CHUNK - 1).min(wanted_end)))
        .flatten();
    let media = if head {
        origin.metadata()
    } else {
        chunk.as_ref().map(|chunk| chunk.media.clone())
    };
    let Some(media) = media else {
        let _ = request.respond(Response::empty(502));
        return;
    };
    if first >= media.length {
        let _ = request.respond(Response::empty(416));
        return;
    }
    let last = wanted_end.min(media.length - 1);
    let Ok(length) = usize::try_from(last - first + 1) else {
        let _ = request.respond(Response::empty(502));
        return;
    };
    let mut headers = Vec::new();
    if let Ok(header) = Header::from_bytes("Content-Type", media.mime.as_str()) {
        headers.push(header);
    }
    if let Ok(header) = Header::from_bytes("Accept-Ranges", "bytes") {
        headers.push(header);
    }
    if partial {
        if let Ok(header) = Header::from_bytes(
            "Content-Range",
            format!("bytes {first}-{last}/{}", media.length),
        ) {
            headers.push(header);
        }
    }
    let body: Box<dyn Read + Send> = match chunk {
        Some(chunk) => Box::new(RangedAudio {
            origin: origin.clone(),
            chunk,
            position: first,
            last,
        }),
        None => Box::new(io::empty()),
    };
    let status = if partial { 206 } else { 200 };
    let _ = request.respond(
        Response::new(status.into(), headers, body, Some(length), None)
            .with_chunked_threshold(usize::MAX),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_a_single_forward_byte_range() {
        assert_eq!(requested_range("bytes=1-9"), Some((1, 9)));
        assert_eq!(requested_range("bytes=0-"), Some((0, u64::MAX)));
        for invalid in ["bytes=9-1", "bytes=-5", "bytes=0-4,7-9", "items=0-1"] {
            assert_eq!(requested_range(invalid), None);
        }
        assert_eq!(
            strip_range_param("https://r1.googlevideo.com/videoplayback?itag=140&range=0-999&cpn=abc"),
            "https://r1.googlevideo.com/videoplayback?itag=140&cpn=abc"
        );
    }
}
