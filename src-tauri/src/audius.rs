use serde_json::Value;
use std::{io::Write, path::{Path, PathBuf}, time::Duration};

const API: &str = "https://api.audius.co/v1";
const MAX_TRACK_BYTES: u64 = 100 * 1024 * 1024;

fn normalized(value: &str) -> String {
    value.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn token_overlap(left: &str, right: &str) -> f32 {
    let a: std::collections::HashSet<String> = left
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect();
    let b: std::collections::HashSet<String> = right
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect();
    if a.is_empty() || b.is_empty() { return 0.0; }
    let common = a.intersection(&b).count() as f32;
    common / a.len().min(b.len()) as f32
}

fn artist_from_detail(detail: &str) -> &str {
    detail.split(" • ")
        .next()
        .or_else(|| detail.split(" · ").next())
        .or_else(|| detail.split(" - ").next())
        .unwrap_or(detail)
        .trim()
}

fn reusable_license(track: &Value) -> bool {
    // Do not assume an absent/unknown licence grants permission.
    matches!(
        track["license"].as_str().unwrap_or_default().to_ascii_lowercase().as_str(),
        "cc0" | "cc-by" | "cc-by-sa"
    )
}

fn is_publicly_streamable(track: &Value) -> bool {
    track["is_streamable"].as_bool() == Some(true)
        && track["is_gated"].as_bool() != Some(true)
        && track["is_purchaseable"].as_bool() != Some(true)
}

fn matching_track<'a>(tracks: &'a [Value], song: &crate::catalog::Song) -> Option<&'a Value> {
    let wanted_title = normalized(&song.title);
    if wanted_title.is_empty() { return None; }
    let wanted_artist = artist_from_detail(&song.detail);
    let has_artist = !wanted_artist.is_empty()
        && normalized(wanted_artist).len() >= 2;

    tracks.iter()
        .filter(|track| reusable_license(track) && is_publicly_streamable(track))
        .filter_map(|track| {
            let title = track["title"].as_str()?;
            let candidate_title = normalized(title);
            let title_ok = candidate_title == wanted_title
                || (wanted_title.len() >= 5
                    && candidate_title.len() >= 5
                    && (candidate_title.contains(&wanted_title) || wanted_title.contains(&candidate_title)))
                || token_overlap(&song.title, title) >= 0.85;
            if !title_ok { return None; }

            let candidate_artist = track["user"]["name"].as_str()
                .or_else(|| track["artist_name"].as_str())
                .unwrap_or_default();
            if has_artist
                && (candidate_artist.is_empty()
                    || (normalized(wanted_artist) != normalized(candidate_artist)
                        && token_overlap(wanted_artist, candidate_artist) < 0.5))
            {
                return None;
            }
            let exact = candidate_title == wanted_title;
            Some((if exact { 2 } else { 1 }, track))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, track)| track)
}

fn api_agent() -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .max_redirects(5)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(120)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    builder.build().into()
}

fn search_track(agent: &ureq::Agent, song: &crate::catalog::Song) -> Option<String> {
    let query = if song.detail.trim().is_empty() {
        song.title.clone()
    } else {
        format!("{} {}", song.title, artist_from_detail(&song.detail))
    };
    let mut params = url::form_urlencoded::Serializer::new(String::new());
    params.append_pair("query", &query);
    params.append_pair("limit", "15");
    let encoded = params.finish();
    let response = agent.get(&format!("{API}/tracks/search?{encoded}")).call().ok()?;
    if response.status().as_u16() != 200 { return None; }
    let value = response.into_body().with_config().limit(2 * 1024 * 1024)
        .read_json::<Value>().ok()?;
    let tracks = value["data"].as_array()?;
    let track = matching_track(tracks, song)?;
    track["id"].as_str().map(str::to_owned)
}

pub(crate) fn download_fallback(
    song: &crate::catalog::Song,
    original_cache_path: &Path,
) -> Option<PathBuf> {
    let agent = api_agent();
    let track_id = search_track(&agent, song)?;
    if track_id.is_empty()
        || track_id.len() > 128
        || !track_id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return None;
    }
    let url = format!("{API}/tracks/{track_id}/stream?skip_play_count=true");
    let mut response = agent.get(&url).call().ok()?;
    if response.status().as_u16() != 200 { return None; }
    let mime = response.headers().get("content-type")?.to_str().ok()?
        .split(';').next()?.trim().to_ascii_lowercase();
    if mime != "audio/mpeg" && mime != "audio/mp3" {
        return None;
    }
    let bytes = response.body_mut().with_config()
        .limit(MAX_TRACK_BYTES as usize)
        .read_to_vec().ok()?;
    if bytes.len() < 1024 || bytes.len() as u64 > MAX_TRACK_BYTES
        || !bytes.starts_with(b"ID3") && !bytes.starts_with(&[0xff, 0xfb])
            && !bytes.starts_with(&[0xff, 0xf3]) && !bytes.starts_with(&[0xff, 0xf2])
    {
        return None;
    }

    let target = original_cache_path.with_extension("mp3");
    let parent = target.parent()?;
    std::fs::create_dir_all(parent).ok()?;
    let mut staging = tempfile::NamedTempFile::new_in(parent).ok()?;
    staging.write_all(&bytes).ok()?;
    staging.as_file().sync_all().ok()?;
    if target.exists() { std::fs::remove_file(&target).ok()?; }
    staging.persist(&target).ok()?;
    crate::catalog::prune_audio_cache(parent);
    Some(target)
}
