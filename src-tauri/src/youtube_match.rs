// Pure policy for metadata returned by YouTube search and video inspection.
fn words(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn artist(detail: &str) -> &str {
    detail
        .split(['•', '·', '|'])
        .map(str::trim)
        .find(|p| {
            !p.is_empty()
                && !matches!(
                    p.to_lowercase().as_str(),
                    "song" | "video" | "single" | "歌曲" | "影片" | "视频" | "曲"
                )
                && p.chars().any(char::is_alphabetic)
        })
        .unwrap_or("")
}

pub fn allow_search(error: &str) -> bool {
    // Premium-only errors can trigger a separate public search. Preserve
    // the existing exclusions for other or mixed access restrictions.
    let e = error
        .to_lowercase()
        .replace("premium subscription", "premium")
        .replace("premium memberships", "premium")
        .replace("premium membership", "premium")
        .replace("premium members", "premium")
        .replace("premium member", "premium");
    ![
        "member",
        "subscription",
        "paid",
        "purchase",
        "payment",
        "private",
        "restricted",
        "age restricted",
        "sign in",
        "sign-in",
        "login required",
        "authentication",
        "not authorized",
        "unauthorized",
        "geo",
        "region",
        "country",
    ]
    .iter()
    .any(|m| e.contains(m))
}

fn excluded(s: &str) -> bool {
    let lower = s.to_lowercase();
    let w = words(&lower);
    w.split_whitespace().any(|v| {
        matches!(
            v,
            "cover"
                | "covers"
                | "covered"
                | "karaoke"
                | "instrumental"
                | "remix"
                | "nightcore"
                | "slowed"
                | "speedup"
                | "spedup"
                | "acoustic"
                | "reverb"
                | "tribute"
                | "reaction"
                | "mashup"
                | "reupload"
                | "rendition"
                | "parody"
        )
    }) || [
        "sped up",
        "speed up",
        "sing along",
        "カバー",
        "カヴァー",
        "歌ってみた",
        "弾いてみた",
        "翻唱",
        "翻彈",
        "翻弹",
        "翻奏",
        "伴奏",
        "改編",
        "改编",
        "커버",
        "カラオケ",
        "翻自",
    ]
    .iter()
    .any(|m| lower.contains(m))
}

pub fn score(
    original: &str,
    artist: &str,
    title: &str,
    channel: &str,
    uploader: &str,
    description: &str,
) -> Option<i32> {
    if [title, channel, uploader].iter().any(|s| excluded(s)) {
        return None;
    }
    let desc = description.to_lowercase();
    if [
        "my cover",
        "our cover",
        "cover by",
        "covered by",
        "cover version",
        "#cover",
        "翻唱",
        "歌ってみた",
        "커버",
    ]
    .iter()
    .any(|m| desc.contains(m))
    {
        return None;
    }
    let song = words(original);
    let artist = words(artist);
    if song.is_empty() || artist.is_empty() {
        return None;
    }
    let artist_channel = [channel, uploader].iter().any(|s| {
        let name = words(s);
        name == artist
            || [" topic", " official", " vevo", "vevo", " official channel"]
                .iter()
                .any(|suffix| name.strip_suffix(suffix) == Some(artist.as_str()))
    });
    // Accept only the expected song and artist, plus known presentation labels.
    // A substring match alone would accept sequels and same-title songs.
    let mut t = words(title);
    let mut lyrics = false;
    for tag in [
        "official lyric video",
        "official lyrics video",
        "lyric video",
        "lyrics video",
        "with lyrics",
        "lyrics",
        "lyric",
        "歌詞付き",
        "動態歌詞",
        "动态歌词",
        "歌詞",
        "歌词",
        "字幕",
        "가사",
        "letra",
        "lirik",
        "official music video",
        "official audio",
        "official video",
        "music video",
        "official",
        "audio",
        "mv",
        "hd",
        "4k",
    ] {
        if t == song || t == format!("{artist} {song}") || t == format!("{song} {artist}") {
            break;
        }
        let padded = format!(" {t} ");
        let stripped = padded.replace(&format!(" {tag} "), " ");
        if stripped != padded {
            lyrics |= tag.contains("lyric") || !tag.is_ascii() || matches!(tag, "letra" | "lirik");
            t = stripped.trim().to_owned();
        }
    }
    let credited = t == format!("{artist} {song}") || t == format!("{song} {artist}");
    if !credited && !(artist_channel && t == song) {
        return None;
    }
    Some(100 + 60 * i32::from(lyrics) + 30 * i32::from(artist_channel))
}

pub fn eligible(availability: &str, live: &str, inspected: bool) -> bool {
    (availability == "public" || (!inspected && availability.is_empty()))
        && matches!(live, "" | "not_live")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rank(t: &str, c: &str) -> Option<i32> {
        score("Blue", "A Star", t, c, "", "")
    }
    #[test]
    fn premium_and_other_failures() {
        assert!(allow_search("This track requires YouTube Music Premium"));
        assert!(allow_search("YouTube Premium subscription required"));
        assert!(allow_search("YouTube Music Premium members only"));
        assert!(allow_search("network timeout"));
        for e in [
            "Premium private video",
            "age-restricted",
            "sign in",
            "members only",
            "country",
        ] {
            assert!(!allow_search(e));
        }
    }
    #[test]
    fn public_only() {
        assert!(eligible("", "", false));
        assert!(eligible("public", "not_live", true));
        for a in ["", "unlisted", "private", "premium_only", "subscriber_only"] {
            assert!(!eligible(a, "", true));
        }
        assert!(!eligible("public", "is_live", false));
    }
    #[test]
    fn artist_field() {
        assert_eq!(artist("Song • A Star • Album • 3:50"), "A Star");
        assert_eq!(artist("歌曲 · 星星 · 专辑"), "星星");
        assert_eq!(artist("3:01"), "");
    }
    #[test]
    fn lyric_priority() {
        let a = rank("Blue (Official Lyric Video)", "A Star").unwrap();
        let b = rank("A Star - Blue [Lyrics]", "Lyrics Hub").unwrap();
        let c = rank("Blue (Official Audio)", "A Star - Topic").unwrap();
        assert!(a > b && b > c);
    }
    #[test]
    fn rejects_covers() {
        for label in [
            "COVER",
            "Covered by X",
            "翻唱",
            "歌ってみた",
            "커버",
            "sped up",
            "karaoke",
        ] {
            assert_eq!(rank(&format!("A Star - Blue (Lyrics) {label}"), "X"), None);
        }
        assert_eq!(rank("A Star - Blue Lyrics", "My Covers"), None);
        assert_eq!(
            score(
                "Blue",
                "A Star",
                "A Star - Blue Lyrics",
                "X",
                "",
                "My cover of Blue"
            ),
            None
        );
    }
    #[test]
    fn no_weak_matches() {
        for t in [
            "Blue Lyrics",
            "A Star - Blue Moon",
            "Another - Blue",
            "A Star - Blues",
            "A Star - Blue live",
        ] {
            assert_eq!(rank(t, "Random"), None);
        }
        assert_eq!(score("Blue", "", "Blue", "X", "", ""), None);
    }
    #[test]
    fn multilingual() {
        assert_eq!(
            score("星空", "小雨", "小雨 - 星空【动态歌词】", "频道", "", ""),
            Some(160)
        );
        assert_eq!(
            score("Discover", "X", "X - Discover (Lyrics)", "Z", "", ""),
            Some(160)
        );
    }
}
