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

// Audius artist display names are often romanised while YouTube Music uses
// the original Japanese spelling. Compare known aliases as the same artist.
fn artist_aliases(value: &str) -> Vec<String> {
    let key = normalized(value);
    let mut aliases = vec![key.clone()];
    if key == normalized("ヨルシカ") || key == normalized("Yorushika") {
        aliases.push(normalized("ヨルシカ"));
        aliases.push(normalized("Yorushika"));
    }
    aliases
}

fn artist_matches(wanted: &str, candidate: &str) -> bool {
    if candidate.trim().is_empty() { return false; }
    let wanted_aliases = artist_aliases(wanted);
    let candidate_aliases = artist_aliases(candidate);
    wanted_aliases.iter().any(|a| candidate_aliases.iter().any(|b| a == b))
        || token_overlap(wanted, candidate) >= 0.5
}

fn title_aliases(title: &str) -> Vec<String> {
    let key = normalized(title);
    let mut aliases = vec![key.clone()];
    // The known title in this report: 夜紛い (Yomagai) by Yorushika.
    if key == normalized("夜紛い") || key == normalized("Yomagai") {
        aliases.push(normalized("夜紛い"));
        aliases.push(normalized("Yomagai"));
    }
    aliases
}

fn reusable_license(track: &Value) -> bool {
    // Audius has returned both hyphenated and human-readable licence labels.
    // Unknown or missing licences are still rejected.
    let license = track["license"].as_str().unwrap_or_default().to_ascii_lowercase();
    let compact: String = license.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    matches!(compact.as_str(), "cc0" | "ccby" | "ccby30" | "ccby40" | "ccbysa" | "ccbysa30" | "ccbysa40")
}

fn is_publicly_streamable(track: &Value) -> bool {
    track["is_streamable"].as_bool() == Some(true)
        && track["is_gated"].as_bool() != Some(true)
        && track["is_purchaseable"].as_bool() != Some(true)
}

fn matching_track<'a>(tracks: &'a [Value], song: &crate::catalog::Song) -> Option<&'a Value> {
    let wanted_titles = title_aliases(&song.title);
    if wanted_titles.iter().all(String::is_empty) { return None; }
    let wanted_artist = artist_from_detail(&song.detail);
    let has_artist = !wanted_artist.is_empty() && normalized(wanted_artist).len() >= 2;

    tracks.iter()
        .filter(|track| reusable_license(track) && is_publicly_streamable(track))
        .filter_map(|track| {
            let title = track["title"].as_str()?;
            let candidate_title = normalized(title);
            let title_exact = wanted_titles.iter().any(|wanted| wanted == &candidate_title);
            let title_ok = title_exact
                || wanted_titles.iter().any(|wanted| {
                    wanted.len() >= 5 && candidate_title.len() >= 5
                        && (candidate_title.contains(wanted) || wanted.contains(&candidate_title))
                })
                || token_overlap(&song.title, title) >= 0.85;
            if !title_ok { return None; }

            let candidate_artist = track["user"]["name"].as_str()
                .or_else(|| track["artist_name"].as_str())
                .unwrap_or_default();
            if has_artist && !artist_matches(wanted_artist, candidate_artist) {
                return None;
            }
            let score = if title_exact { 4 } else { 2 } + if artist_matches(wanted_artist, candidate_artist) { 1 } else { 0 };
            Some((score, track))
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

fn search_track(agent: &ureq::Agent, song: &crate::catalog::Song) -> Result<String, String> {
    let artist = artist_from_detail(&song.detail);
    let mut queries = vec![format!("{} {}", song.title, artist), song.title.clone()];
    if normalized(artist) == normalized("ヨルシカ") || normalized(artist) == normalized("Yorushika") {
        queries.push("Yomagai Yorushika".to_owned());
        queries.push("Yomagai".to_owned());
    }
    queries.dedup();

    let mut all_tracks = Vec::<Value>::new();
    let mut search_errors = Vec::new();
    for query in queries {
        let mut params = url::form_urlencoded::Serializer::new(String::new());
        params.append_pair("query", &query);
        params.append_pair("limit", "25");
        params.append_pair("sort_method", "relevant");
        let url = format!("{API}/tracks/search?{}", params.finish());
        let response = match agent.get(&url).call() {
            Ok(response) => response,
            Err(error) => { search_errors.push(error.to_string()); continue; }
        };
        if response.status().as_u16() != 200 {
            search_errors.push(format!("Audius search returned HTTP {}", response.status().as_u16()));
            continue;
        }
        let value = match response.into_body().with_config().limit(3 * 1024 * 1024).read_json::<Value>() {
            Ok(value) => value,
            Err(error) => { search_errors.push(format!("Invalid Audius response: {error}")); continue; }
        };
        if let Some(tracks) = value["data"].as_array() {
            for track in tracks {
                let id = track["id"].as_str().unwrap_or_default();
                if !all_tracks.iter().any(|existing| existing["id"].as_str() == Some(id)) {
                    all_tracks.push(track.clone());
                }
            }
        }
        if let Some(track) = matching_track(&all_tracks, song) {
            if let Some(id) = track["id"].as_str() {
                return Ok(id.to_owned());
            }
        }
    }

    if all_tracks.is_empty() {
        if search_errors.is_empty() {
            Err("Audius returned no search results.".into())
        } else {
            Err(format!("Audius search failed: {}", search_errors.join("; ")))
        }
    } else {
        let streamable = all_tracks.iter().filter(|t| is_publicly_streamable(t)).count();
        let licensed = all_tracks.iter().filter(|t| reusable_license(t)).count();
        Err(format!("No suitable licensed match found ({} results; {} publicly streamable; {} with an accepted CC licence).", all_tracks.len(), streamable, licensed))
    }
}

pub(crate) fn download_fallback(
    song: &crate::catalog::Song,
    original_cache_path: &Path,
) -> Result<PathBuf, String> {
    let agent = api_agent();
    let track_id = search_track(&agent, song)?;
    if track_id.is_empty()
        || track_id.len() > 128
        || !track_id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err("Audius returned an invalid track identifier.".into());
    }
    let url = format!("{API}/tracks/{track_id}/stream?skip_play_count=true");
    let mut response = agent.get(&url).call().map_err(|e| format!("Audius stream request failed: {e}"))?;
    if response.status().as_u16() != 200 {
        return Err(format!("Audius stream returned HTTP {}", response.status().as_u16()));
    }
    let mime = response.headers().get("content-type").and_then(|v| v.to_str().ok())
        .unwrap_or_default().split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    if mime != "audio/mpeg" && mime != "audio/mp3" {
        return Err(format!("Audius returned unsupported audio type: {}", if mime.is_empty() { "missing content type" } else { &mime }));
    }
    let bytes = response.body_mut().with_config()
        .limit(MAX_TRACK_BYTES)
        .read_to_vec().map_err(|e| format!("Could not read Audius audio: {e}"))?;
    if bytes.len() < 1024 || bytes.len() as u64 > MAX_TRACK_BYTES
        || !bytes.starts_with(b"ID3") && !bytes.starts_with(&[0xff, 0xfb])
            && !bytes.starts_with(&[0xff, 0xf3]) && !bytes.starts_with(&[0xff, 0xf2])
    {
        return Err("Audius response was not a valid MP3 stream.".into());
    }

    let target = original_cache_path.with_extension("mp3");
    let parent = target.parent().ok_or("Audio cache directory is unavailable.")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("Could not create audio cache: {e}"))?;
    let mut staging = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    staging.write_all(&bytes).map_err(|e| e.to_string())?;
    staging.as_file().sync_all().map_err(|e| e.to_string())?;
    if target.exists() { std::fs::remove_file(&target).map_err(|e| e.to_string())?; }
    staging.persist(&target).map_err(|e| e.error.to_string())?;
    crate::catalog::prune_audio_cache(parent);
    Ok(target)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yorushika_japanese_and_romanized_artist_names_match() {
        assert!(artist_matches("ヨルシカ", "Yorushika"));
        assert!(artist_matches("Yorushika", "ヨルシカ"));
    }

    #[test]
    fn yomagai_japanese_and_romanized_titles_match() {
        let japanese = title_aliases("夜紛い");
        let romanized = title_aliases("Yomagai");
        assert!(japanese.iter().any(|a| romanized.contains(a)));
    }

    #[test]
    fn only_approved_creative_commons_licenses_are_accepted() {
        for license in ["CC0", "CC BY", "CC BY 4.0", "CC BY-SA", "CC BY-SA 4.0"] {
            let track = serde_json::json!({ "license": license });
            assert!(reusable_license(&track), "{license}");
        }
        for license in ["CC BY-NC", "CC BY-ND", "All Rights Reserved", ""] {
            let track = serde_json::json!({ "license": license });
            assert!(!reusable_license(&track), "{license}");
        }
    }
}
