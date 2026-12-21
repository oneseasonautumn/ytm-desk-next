use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalTrackItem {
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalPlaylistResult {
    pub source: String,
    pub name: String,
    pub tracks: Vec<ExternalTrackItem>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDiagInput {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub artist: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDiagReport {
    pub duplicate_indices: Vec<usize>,
    pub invalid_indices: Vec<usize>,
    pub clean_count: usize,
}

fn build_http_agent() -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(12)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    builder.build().into()
}

fn extract_digits_after(input: &str, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(pos) = input.find(key) {
            let rest = &input[pos + key.len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.len() >= 4 {
                return Some(digits);
            }
        }
    }
    None
}

fn extract_spotify_playlist_id(url: &str) -> Option<String> {
    let pos = url.find("/playlist/")?;
    let rest = &url[pos + 10..];
    let id: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    if id.len() >= 10 {
        Some(id)
    } else {
        None
    }
}

const MAX_IMPORT_TRACKS: usize = 1000;

fn fetch_netease(agent: &ureq::Agent, id: &str) -> Result<ExternalPlaylistResult, String> {
    let urls = [
        format!("https://music.163.com/api/v6/playlist/detail?id={id}&n=1000"),
        format!("https://music.163.com/api/playlist/detail?id={id}"),
    ];
    for url in urls {
        if let Ok(mut resp) = agent
            .get(&url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .header("Referer", "https://music.163.com/")
            .call()
        {
            if !resp.status().is_success() {
                continue;
            }
            if let Ok(val) = resp.body_mut().read_json::<serde_json::Value>() {
                let pl = val.get("playlist").or_else(|| val.get("result"));
                if let Some(pl) = pl {
                    let name = pl["name"].as_str().unwrap_or("网易云歌单").to_string();
                    let mut tracks = Vec::new();
                    if let Some(arr) = pl["tracks"].as_array() {
                        for row in arr.iter().take(MAX_IMPORT_TRACKS) {
                            let title = row["name"].as_str().unwrap_or("").trim().to_string();
                            if title.is_empty() {
                                continue;
                            }
                            let artist = row["ar"]
                                .as_array()
                                .or_else(|| row["artists"].as_array())
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|x| x["name"].as_str())
                                        .collect::<Vec<_>>()
                                        .join(" / ")
                                })
                                .unwrap_or_default();
                            tracks.push(ExternalTrackItem { title, artist });
                        }
                    }
                    if !tracks.is_empty() {
                        return Ok(ExternalPlaylistResult {
                            source: "网易云音乐".into(),
                            name,
                            tracks,
                        });
                    }
                }
            }
        }
    }
    Err("无法解析网易云歌单（请确认歌单为公开状态）".into())
}

fn fetch_qq_music(agent: &ureq::Agent, id: &str) -> Result<ExternalPlaylistResult, String> {
    let url = format!(
        "https://c.y.qq.com/qzone/fcg-bin/fcg_ucc_getcdinfo_byids_cp.fcg?type=1&json=1&utf8=1&onlysong=0&disstid={id}&format=json"
    );
    let mut resp = agent
        .get(&url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .header("Referer", "https://y.qq.com/")
        .call()
        .map_err(|e| format!("请求 QQ 音乐失败: {e}"))?;
    let val = resp
        .body_mut()
        .read_json::<serde_json::Value>()
        .map_err(|_| "解析 QQ 音乐歌单数据失败".to_string())?;
    let cd = val["cdlist"]
        .as_array()
        .and_then(|a| a.first())
        .ok_or("未找到该 QQ 音乐歌单")?;
    let name = cd["dissname"].as_str().unwrap_or("QQ 音乐歌单").to_string();
    let mut tracks = Vec::new();
    if let Some(arr) = cd["songlist"].as_array() {
        for row in arr.iter().take(MAX_IMPORT_TRACKS) {
            let title = row["songname"]
                .as_str()
                .or_else(|| row["name"].as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if title.is_empty() {
                continue;
            }
            let artist = row["singer"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x["name"].as_str())
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            tracks.push(ExternalTrackItem { title, artist });
        }
    }
    if tracks.is_empty() {
        return Err("QQ 音乐歌单为空或设为私密".into());
    }
    Ok(ExternalPlaylistResult {
        source: "QQ 音乐".into(),
        name,
        tracks,
    })
}

fn extract_spotify_embed_token(html: &str) -> Option<String> {
    let key = "\"accessToken\":\"";
    let start = html.find(key)? + key.len();
    let end = html[start..].find('"')? + start;
    let tok = html[start..end].trim();
    if tok.len() >= 20 {
        Some(tok.to_string())
    } else {
        None
    }
}

fn fetch_spotify_pathfinder(
    agent: &ureq::Agent,
    id: &str,
    token: &str,
) -> Option<(String, Vec<ExternalTrackItem>)> {
    let mut name = String::new();
    let mut tracks = Vec::new();
    let mut offset = 0usize;
    let page_size = 100usize;
    let mut total_count = usize::MAX;

    while tracks.len() < MAX_IMPORT_TRACKS && offset < total_count {
        let limit = page_size.min(MAX_IMPORT_TRACKS - tracks.len());
        let body = serde_json::json!({
            "variables": {
                "uri": format!("spotify:playlist:{id}"),
                "offset": offset,
                "limit": limit
            },
            "operationName": "fetchPlaylist",
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": "b39f62e9b566aa849b1780927de1450f47e02c54abf1e66e513f96e849591e41"
                }
            }
        });
        let Ok(mut resp) = agent
            .post("https://api-partner.spotify.com/pathfinder/v1/query")
            .header("Authorization", &format!("Bearer {token}"))
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .send_json(&body)
        else {
            break;
        };
        if !resp.status().is_success() {
            break;
        }
        let Ok(val) = resp.body_mut().read_json::<serde_json::Value>() else {
            break;
        };
        let pl = &val["data"]["playlistV2"];
        if name.is_empty() {
            if let Some(n) = pl["name"].as_str() {
                if !n.trim().is_empty() {
                    name = n.trim().to_string();
                }
            }
        }
        let content = &pl["content"];
        if let Some(tc) = content["totalCount"].as_u64() {
            total_count = (tc as usize).min(MAX_IMPORT_TRACKS);
        }
        let Some(items) = content["items"].as_array() else {
            break;
        };
        if items.is_empty() {
            break;
        }
        for item in items {
            let data = &item["itemV2"]["data"];
            let title = data["name"].as_str().unwrap_or("").trim().to_string();
            if title.is_empty() {
                continue;
            }
            let artist = data["artists"]["items"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|a| a["profile"]["name"].as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            tracks.push(ExternalTrackItem { title, artist });
            if tracks.len() >= MAX_IMPORT_TRACKS {
                break;
            }
        }
        offset += items.len();
        if items.len() < limit {
            break;
        }
    }

    if tracks.is_empty() {
        None
    } else {
        Some((
            if name.is_empty() {
                "Spotify Playlist".to_string()
            } else {
                name
            },
            tracks,
        ))
    }
}

fn fetch_spotify(agent: &ureq::Agent, id: &str) -> Result<ExternalPlaylistResult, String> {
    let url = format!("https://open.spotify.com/embed/playlist/{id}");
    let mut resp = agent
        .get(&url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .call()
        .map_err(|e| format!("请求 Spotify 失败: {e}"))?;
    let html = resp
        .body_mut()
        .read_to_string()
        .map_err(|_| "读取 Spotify 页面失败".to_string())?;

    // Prefer Spotify Pathfinder GraphQL pagination (supports up to 1000 tracks without login)
    if let Some(token) = extract_spotify_embed_token(&html) {
        if let Some((name, tracks)) = fetch_spotify_pathfinder(agent, id, &token) {
            return Ok(ExternalPlaylistResult {
                source: "Spotify".into(),
                name,
                tracks,
            });
        }
    }

    // Fallback to Embed __NEXT_DATA__ (first 100 tracks)
    let marker = r#"<script id="__NEXT_DATA__" type="application/json">"#;
    let start = html
        .find(marker)
        .ok_or("未能读取 Spotify 公开歌单数据")?
        + marker.len();
    let end = html[start..]
        .find("</script>")
        .ok_or("Spotify 数据格式异常")?
        + start;
    let val: serde_json::Value =
        serde_json::from_str(&html[start..end]).map_err(|_| "解析 Spotify JSON 失败".to_string())?;
    let entity = &val["props"]["pageProps"]["state"]["data"]["entity"];
    let name = entity["name"]
        .as_str()
        .or_else(|| entity["title"].as_str())
        .unwrap_or("Spotify Playlist")
        .to_string();
    let mut tracks = Vec::new();
    if let Some(arr) = entity["trackList"].as_array() {
        for row in arr.iter().take(MAX_IMPORT_TRACKS) {
            let title = row["title"].as_str().unwrap_or("").trim().to_string();
            let artist = row["subtitle"].as_str().unwrap_or("").trim().to_string();
            if !title.is_empty() {
                tracks.push(ExternalTrackItem { title, artist });
            }
        }
    }
    if tracks.is_empty() {
        return Err("Spotify 歌单为空或不可公开访问".into());
    }
    Ok(ExternalPlaylistResult {
        source: "Spotify".into(),
        name,
        tracks,
    })
}

fn fetch_apple_music(agent: &ureq::Agent, url: &str) -> Result<ExternalPlaylistResult, String> {
    let mut resp = agent
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .call()
        .map_err(|e| format!("请求 Apple Music 失败: {e}"))?;
    let html = resp
        .body_mut()
        .read_to_string()
        .map_err(|_| "读取 Apple Music 页面失败".to_string())?;
    let mut name = "Apple Music Playlist".to_string();
    let mut tracks = Vec::new();
    let mut cursor = 0usize;
    let marker = r#"type="application/ld+json">"#;
    while let Some(pos) = html[cursor..].find(marker) {
        let start = cursor + pos + marker.len();
        let Some(end_rel) = html[start..].find("</script>") else {
            break;
        };
        let raw = &html[start..start + end_rel];
        cursor = start + end_rel + 9;
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
            if let Some(n) = val["name"].as_str() {
                if !n.trim().is_empty() {
                    name = n.trim().to_string();
                }
            }
            if let Some(arr) = val["track"].as_array() {
                for row in arr.iter().take(MAX_IMPORT_TRACKS) {
                    let title = row["name"].as_str().unwrap_or("").trim().to_string();
                    let artist = row["byArtist"]
                        .as_array()
                        .and_then(|a| a.first())
                        .and_then(|x| x["name"].as_str())
                        .or_else(|| row["byArtist"]["name"].as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if !title.is_empty() {
                        tracks.push(ExternalTrackItem { title, artist });
                    }
                }
            }
        }
    }
    if tracks.is_empty() {
        return Err("未能从 Apple Music 链接提取曲目".into());
    }
    Ok(ExternalPlaylistResult {
        source: "Apple Music".into(),
        name,
        tracks,
    })
}

#[tauri::command]
pub async fn parse_external_playlist(url: String) -> Result<ExternalPlaylistResult, String> {
    let trimmed = url.trim().to_string();
    if trimmed.is_empty() {
        return Err("请输入歌单链接或纯文本曲目列表".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        // Also support pasting plain text lines ("Song - Artist") directly!
        if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
            let mut tracks = Vec::new();
            for line in trimmed.lines() {
                let s = line.trim();
                if s.is_empty() {
                    continue;
                }
                if let Some((a, b)) = s.split_once(" - ").or_else(|| s.split_once(" — ")) {
                    tracks.push(ExternalTrackItem {
                        title: a.trim().to_string(),
                        artist: b.trim().to_string(),
                    });
                } else {
                    tracks.push(ExternalTrackItem {
                        title: s.to_string(),
                        artist: String::new(),
                    });
                }
            }
            if !tracks.is_empty() {
                return Ok(ExternalPlaylistResult {
                    source: "文本导入".into(),
                    name: "导入歌单".into(),
                    tracks,
                });
            }
            return Err("不支持的链接格式，请粘贴 Spotify / 网易云 / QQ 音乐 / Apple Music 歌单链接".into());
        }

        let agent = build_http_agent();
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("music.163.com") || lower.contains("163cn.tv") {
            let id = extract_digits_after(&trimmed, &["id=", "/playlist/"])
                .ok_or("未能在链接中找到网易云歌单 ID")?;
            return fetch_netease(&agent, &id);
        }
        if lower.contains("y.qq.com") || lower.contains("qq.com") {
            let id = extract_digits_after(&trimmed, &["/playlist/", "id=", "disstid="])
                .ok_or("未能在链接中找到 QQ 音乐歌单 ID")?;
            return fetch_qq_music(&agent, &id);
        }
        if lower.contains("spotify.com") {
            let id = extract_spotify_playlist_id(&trimmed)
                .ok_or("未能在链接中找到 Spotify 歌单 ID")?;
            return fetch_spotify(&agent, &id);
        }
        if lower.contains("music.apple.com") {
            return fetch_apple_music(&agent, &trimmed);
        }
        Err("暂不支持该链接平台，支持 Spotify / 网易云 / QQ 音乐 / Apple Music 或直接粘贴「歌名 - 歌手」文本".into())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn diagnose_playlist_tracks(tracks: Vec<PlaylistDiagInput>) -> PlaylistDiagReport {
    let mut seen_ids = HashSet::new();
    let mut seen_norm = HashSet::new();
    let mut duplicate_indices = Vec::new();
    let mut invalid_indices = Vec::new();

    for (idx, row) in tracks.iter().enumerate() {
        let valid = crate::catalog::valid_id(&row.id);
        if !valid {
            invalid_indices.push(idx);
            continue;
        }
        let norm = format!(
            "{}::{}",
            row.title.trim().to_ascii_lowercase(),
            row.artist.trim().to_ascii_lowercase()
        );
        if !seen_ids.insert(row.id.clone()) || (!row.title.trim().is_empty() && !seen_norm.insert(norm)) {
            duplicate_indices.push(idx);
        }
    }
    let clean_count = tracks
        .len()
        .saturating_sub(duplicate_indices.len())
        .saturating_sub(invalid_indices.len());
    PlaylistDiagReport {
        duplicate_indices,
        invalid_indices,
        clean_count,
    }
}
