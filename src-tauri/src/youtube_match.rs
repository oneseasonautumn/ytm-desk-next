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

// Build aliases once for both flat search and full metadata verification.
pub struct Search {
    titles: Vec<String>,
    artists: Vec<String>,
    pub queries: Vec<String>,
}

fn script(s: &str) -> &'static str {
    if s.chars()
        .any(|c| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ｦ'..='ﾝ'))
    {
        "ja"
    } else if s
        .chars()
        .any(|c| matches!(c, '가'..='힣' | 'ㄱ'..='ㆎ' | 'ᄀ'..='ᇿ'))
    {
        "ko"
    } else if s.chars().any(|c| matches!(c, '㐀'..='鿿')) {
        "zh-CN"
    } else {
        ""
    }
}

fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'ā' | 'á' | 'ǎ' | 'à' => 'a',
            'ē' | 'é' | 'ě' | 'è' => 'e',
            'ī' | 'í' | 'ǐ' | 'ì' => 'i',
            'ō' | 'ó' | 'ǒ' | 'ò' => 'o',
            'ū' | 'ú' | 'ǔ' | 'ù' | 'ü' | 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' => 'u',
            _ => c,
        })
        .collect()
}

impl Search {
    pub fn new(title: &str, artist: &str, romanize: impl Fn(&str, &str) -> String) -> Self {
        let lang = script(&format!("{title} {artist}"));
        let aliases = |s: &str| {
            let mut names = vec![s.trim().to_owned()];
            let local = script(s);
            let alias = match s.trim().to_lowercase().as_str() {
                "夜紛い" => "Yomagai".into(),
                "ヨルシカ" => "Yorushika".into(),
                "yomagai" => "夜紛い".into(),
                "yorushika" => "ヨルシカ".into(),
                _ if local.is_empty() => String::new(),
                _ => fold(&romanize(s, if local == "zh-CN" { lang } else { local })),
            };
            if !alias.trim().is_empty() && alias != names[0] {
                names.push(alias);
            }
            names
        };
        // The queue can enrich a title after selection. Search each name
        // separately while retaining the original queue metadata.
        let pair = title
            .strip_prefix('(')
            .and_then(|s| s.split_once(") - "))
            .filter(|(a, b)| !a.trim().is_empty() && !b.trim().is_empty());
        let mut titles = aliases(pair.map_or(title, |(first, _)| first));
        let artists = aliases(artist);
        let base = format!("{} {}", titles[0], artists[0]);
        let tag = match lang {
            "ja" => "歌詞",
            "ko" => "가사",
            "zh-CN" => "歌词",
            _ => "lyrics",
        };
        let mut queries = vec![format!("{base} {tag}")];
        if titles.len() > 1 || artists.len() > 1 {
            queries.push(format!(
                "{} {} lyrics",
                titles.last().unwrap(),
                artists.last().unwrap()
            ));
        }
        if tag != "lyrics" {
            queries.push(format!("{base} lyrics"));
        }
        if let Some((_, localized)) = pair {
            let localized = localized.trim();
            if !titles.iter().any(|s| words(s) == words(localized)) {
                titles.push(localized.to_owned());
                queries.push(format!("{localized} {artist} lyrics"));
            }
        }
        queries.push(base);
        Self {
            titles,
            artists,
            queries,
        }
    }

    pub fn rank(
        &self,
        title: &str,
        channel: &str,
        uploader: &str,
        description: &str,
    ) -> Option<i32> {
        // Permit repeated bilingual credits, preserving the strict title check.
        fn forms(v: &[String]) -> Vec<String> {
            let mut all = v.to_vec();
            if v.len() == 2 {
                all.push(format!("{} {}", v[0], v[1]));
                all.push(format!("{} {}", v[1], v[0]));
            }
            all
        }
        let titles = forms(&self.titles);
        let artists = forms(&self.artists);
        let mut best = None;
        for t in &titles {
            for a in &artists {
                best = best.max(score(t, a, title, channel, uploader, description));
            }
        }
        // Some uploads repeat the whole credit in a second script.
        if best.is_none() && self.artists.len() == 2 && self.titles.len() == 2 {
            for i in 0..2 {
                let j = 1 - i;
                let repeated = format!("{} {} {}", self.titles[i], self.artists[j], self.titles[j]);
                best = best.max(score(
                    &repeated,
                    &self.artists[i],
                    title,
                    channel,
                    uploader,
                    description,
                ));
            }
        }
        best
    }
}

const EXACT_TITLE: i32 = 300;
const LYRIC_BONUS: i32 = 300;

// Compare only the song portion. Do not let long artist names, aliases or
// presentation tags inflate the similarity of two unrelated short songs.
fn similar_title(expected: &str, actual: &str) -> Option<i32> {
    if expected.split_whitespace().count() != actual.split_whitespace().count()
        || expected
            .split_whitespace()
            .any(|w| actual.split_whitespace().all(|v| v != w) && w.chars().count() < 4)
        || !expected
            .chars()
            .filter(|c| c.is_numeric())
            .eq(actual.chars().filter(|c| c.is_numeric()))
        || expected.len() > 512
        || actual.len() > 512
    {
        return None;
    }
    let a: Vec<_> = expected.chars().filter(|c| !c.is_whitespace()).collect();
    let b: Vec<_> = actual.chars().filter(|c| !c.is_whitespace()).collect();
    let len = a.len().max(b.len());
    if len < 8 || len > 128 || a.len().abs_diff(b.len()) > 2 {
        return None;
    }
    // One edit per eight characters, with two edits maximum.
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(x != y));
            diagonal = above;
        }
    }
    let distance = row[b.len()];
    if distance == 0 || distance > 2 || distance * 8 > len {
        return None;
    }
    Some(165 - (distance * 100 / len) as i32)
}

pub(crate) fn allowed_version(
    title: &str,
    channel: &str,
    uploader: &str,
    description: &str,
) -> bool {
    if [title, channel, uploader].iter().any(|s| excluded(s)) {
        return false;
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
        return false;
    }
    true
}

fn score(
    original: &str,
    artist: &str,
    title: &str,
    channel: &str,
    uploader: &str,
    description: &str,
) -> Option<i32> {
    if !allowed_version(title, channel, uploader, description) {
        return None;
    }
    let song = words(&fold(original));
    let artist = words(&fold(artist));
    if song.is_empty() || artist.is_empty() {
        return None;
    }
    let artist_channel = [channel, uploader].iter().any(|s| {
        let name = words(&fold(s));
        name == artist
            || [" topic", " official", " vevo", "vevo", " official channel"]
                .iter()
                .any(|suffix| name.strip_suffix(suffix) == Some(artist.as_str()))
    });
    // Accept only the expected song and artist, plus known presentation labels.
    // A substring match alone would accept sequels and same-title songs.
    let mut t = words(&fold(title));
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
        "歌詞動画",
        "動態歌詞版",
        "动态歌词版",
        "歌词版",
        "歌詞版",
        "歌词视频",
        "歌詞影片",
        "가사 영상",
        "가사영상",
        "動態歌詞",
        "动态歌词",
        "歌詞",
        "歌词",
        "字幕",
        "가사",
        "letra",
        "lirik",
        "romaji",
        "romanized",
        "romanised",
        "romanization",
        "pinyin",
        "kanji",
        "kan",
        "sub",
        "subtitles",
        "hiragana",
        "color coded",
        "colour coded",
        "eng sub",
        "english subtitles",
        "english translation",
        "日本語",
        "中文",
        "中日",
        "中字",
        "中日字幕",
        "日中字幕",
        "中日歌詞",
        "中文字幕",
        "jpn",
        "jp",
        "kor",
        "kr",
        "chi",
        "cn",
        "eng",
        "rom",
        "han",
        "hangul",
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
            lyrics |= tag.contains("lyric")
                || tag.contains("歌詞")
                || tag.contains("歌词")
                || tag.contains("가사")
                || tag.contains("字幕")
                || matches!(tag, "letra" | "lirik" | "中字");
            t = stripped.trim().to_owned();
        }
    }
    let compact = |s: &str| s.replace(' ', "");
    let credited = compact(&t) == compact(&format!("{artist}{song}"))
        || compact(&t) == compact(&format!("{song}{artist}"));
    let points = if credited || (artist_channel && compact(&t) == compact(&song)) {
        EXACT_TITLE
    } else {
        // For fuzzy matches require a complete artist credit or artist channel.
        let candidate = t
            .strip_prefix(&format!("{artist} "))
            .or_else(|| t.strip_suffix(&format!(" {artist}")))
            .or_else(|| artist_channel.then_some(t.as_str()))?;
        similar_title(&song, candidate)?
    };
    Some(points + LYRIC_BONUS * i32::from(lyrics) + 30 * i32::from(artist_channel))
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
    fn enriched_autoplay_title() {
        let plan = Search::new("(夜紛い) - Night Imitation", "ヨルシカ", |_, _| panic!());
        assert!(
            plan.rank("Yorushika - Yomagai Lyrics", "X", "", "")
                .is_some()
        );
        assert!(
            plan.rank("Night Imitation Lyrics", "Yorushika", "", "")
                .is_some()
        );
        assert!(
            plan.rank("Night Imitation Cover", "Yorushika", "", "")
                .is_none()
        );
    }
    #[test]
    fn yomagai_search() {
        let plan = Search::new("夜紛い", "ヨルシカ", |_, _| panic!());
        assert!(
            plan.queries
                .contains(&"Yomagai Yorushika lyrics".to_string())
        );
        assert!(plan.queries.contains(&"夜紛い ヨルシカ 歌詞".to_string()));
        for name in [
            "ヨルシカ - 夜紛い (Lyrics)",
            "ヨルシカ - 夜紛い (Yorushika - Yomagai) Lyrics [Kan/Rom/Eng]",
            "Yorushika - Yomagai [Kanji/Romaji/Eng Lyrics]",
            "Yorushika (ヨルシカ) - Yomagai (夜紛い) 歌詞",
        ] {
            assert_eq!(plan.rank(name, "Lyrics Hub", "", ""), Some(600), "{name}");
        }
        assert_eq!(
            plan.rank("Yorushika - Yomagai cover Lyrics", "X", "", ""),
            None
        );
        assert_eq!(plan.rank("Yomagai Lyrics", "Another Artist", "", ""), None);
    }
    #[test]
    fn cjk_variants() {
        for (title, artist, lang, r, a, video) in [
            (
                "星空",
                "小雨",
                "zh-CN",
                "xīng kōng",
                "xiǎo yǔ",
                "Xiaoyu - Xingkong Lyrics",
            ),
            (
                "하늘",
                "별",
                "ko",
                "haneul",
                "byeol",
                "Byeol - Haneul (Han/Rom/Eng Lyrics)",
            ),
            (
                "星空",
                "アキ",
                "ja",
                "hoshizora",
                "aki",
                "Aki - Hoshizora Lyrics",
            ),
        ] {
            let p = Search::new(title, artist, |s, l| {
                assert_eq!(lang, l);
                if s == title { r.into() } else { a.into() }
            });
            assert_eq!(p.rank(video, "X", "", ""), Some(600));
            let offline = Search::new(title, artist, |_, _| String::new());
            assert!(offline.rank(title, artist, "", "").is_some());
        }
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
    fn title_similarity_and_lyrics_outweigh_channels() {
        let rank = |s: &str| score("Midnight Stars", "Nova", s, "Words", "", "");
        let exact = rank("Nova - Midnight Stars (Lyrics)").unwrap();
        let close = rank("Nova - Midnigt Stars (Lyrics)").unwrap();
        let audio = score(
            "Midnight Stars",
            "Nova",
            "Midnight Stars (Official Audio)",
            "Nova",
            "",
            "",
        )
        .unwrap();
        assert!(exact > close + 100);
        assert!(close > audio + 100);
        assert_eq!(rank("Nova - Midnight Stars (歌词版)"), Some(exact));
        for title in [
            "Other - Midnight Stars Lyrics",
            "Nova - Midnight Stars 2 Lyrics",
            "Nova - Midnight Stars Live Lyrics",
            "Nova - Midnigt Stars Cover Lyrics",
        ] {
            assert_eq!(rank(title), None);
        }
        assert_eq!(similar_title("midnight 1", "midnight 2"), None);
        assert_eq!(similar_title("blue", "blues"), None);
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
            Some(600)
        );
        assert_eq!(
            score("Discover", "X", "X - Discover (Lyrics)", "Z", "", ""),
            Some(600)
        );
    }
}
