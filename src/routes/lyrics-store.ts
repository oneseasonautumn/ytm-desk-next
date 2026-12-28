import { Channel, invoke } from '@tauri-apps/api/core';

export type TimedWord = { text: string; start: number; end: number };
export type LyricLine = { time: number; text: string; translation?: string; romanization?: string; words?: TimedWord[]; romanizationWords?: TimedWord[]; background?: boolean; voice?: string };
export type LyricVersion = { id: string; name: string; synced: boolean; lines: LyricLine[] };

export type LyricSourceKind = 'syllable' | 'word' | 'line' | 'text' | 'local';

export interface LyricSourceDef {
  id: string;
  name: string;
  kind: LyricSourceKind;
  kindLabel: '音节' | '逐字' | '逐行' | '文本' | '本地';
  provider: string;
}

export const lyricSources: Record<string, LyricSourceDef> = {
  better_syllable: { id: 'better_syllable', name: 'Better Lyrics', kind: 'syllable', kindLabel: '音节', provider: 'better' },
  lyricsplus_syllable: { id: 'lyricsplus_syllable', name: 'LyricsPlus', kind: 'syllable', kindLabel: '音节', provider: 'lyricsplus' },
  unison_syllable: { id: 'unison_syllable', name: 'Unison', kind: 'syllable', kindLabel: '音节', provider: 'unison' },
  binilyrics_syllable: { id: 'binilyrics_syllable', name: 'BiniLyrics', kind: 'syllable', kindLabel: '音节', provider: 'binilyrics' },
  unison_word: { id: 'unison_word', name: 'Unison', kind: 'word', kindLabel: '逐字', provider: 'unison' },
  better_portato_word: { id: 'better_portato_word', name: 'Better Lyrics Portato', kind: 'word', kindLabel: '逐字', provider: 'better_portato' },
  musixmatch_word: { id: 'musixmatch_word', name: 'Musixmatch', kind: 'word', kindLabel: '逐字', provider: 'musixmatch' },
  better_line: { id: 'better_line', name: 'Better Lyrics', kind: 'line', kindLabel: '逐行', provider: 'better' },
  lyricsplus_line: { id: 'lyricsplus_line', name: 'LyricsPlus', kind: 'line', kindLabel: '逐行', provider: 'lyricsplus' },
  unison_line: { id: 'unison_line', name: 'Unison', kind: 'line', kindLabel: '逐行', provider: 'unison' },
  youtube_captions_line: { id: 'youtube_captions_line', name: 'YouTube Captions', kind: 'line', kindLabel: '逐行', provider: 'captions' },
  binilyrics_line: { id: 'binilyrics_line', name: 'BiniLyrics', kind: 'line', kindLabel: '逐行', provider: 'binilyrics' },
  kugou_line: { id: 'kugou_line', name: 'KuGou', kind: 'line', kindLabel: '逐行', provider: 'kugou' },
  zemer_line: { id: 'zemer_line', name: 'Zemer', kind: 'line', kindLabel: '逐行', provider: 'zemer' },
  lrclib_line: { id: 'lrclib_line', name: 'LRCLIB', kind: 'line', kindLabel: '逐行', provider: 'lrclib' },
  better_legato_line: { id: 'better_legato_line', name: 'Better Lyrics Legato', kind: 'line', kindLabel: '逐行', provider: 'better_legato' },
  musixmatch_line: { id: 'musixmatch_line', name: 'Musixmatch', kind: 'line', kindLabel: '逐行', provider: 'musixmatch' },
  youtube_music_text: { id: 'youtube_music_text', name: 'YouTube Music', kind: 'text', kindLabel: '文本', provider: 'youtube' },
  unison_text: { id: 'unison_text', name: 'Unison', kind: 'text', kindLabel: '文本', provider: 'unison' },
  lrclib_text: { id: 'lrclib_text', name: 'LRCLIB', kind: 'text', kindLabel: '文本', provider: 'lrclib' },
  legacy: { id: 'legacy', name: '缓存歌词 / 已保存版本', kind: 'local', kindLabel: '缓存' as any, provider: 'legacy' },
};

export const defaultSourceOrder: string[] = [
  'legacy',
  'better_syllable',
  'lyricsplus_syllable',
  'unison_syllable',
  'binilyrics_syllable',
  'unison_word',
  'better_portato_word',
  'musixmatch_word',
  'better_line',
  'lyricsplus_line',
  'unison_line',
  'youtube_captions_line',
  'binilyrics_line',
  'kugou_line',
  'zemer_line',
  'lrclib_line',
  'better_legato_line',
  'musixmatch_line',
  'youtube_music_text',
  'unison_text',
  'lrclib_text',
];

export const lyricProviders: Record<string, string> = {
  legacy: '已保存的版本',
  lrclib: 'LRCLIB',
  youtube: 'YouTube Music',
  ...Object.fromEntries(Object.values(lyricSources).map(s => [s.id, s.name])),
};

export type LyricProvider = string;

export type LyricSettings = {
  order: string[];
  disabled: string[];
  preferTimed: boolean;
  preferWord: boolean;
  enhancedLyrics: boolean;
  translation: boolean;
  romanization: boolean;
};

export const defaultLyricSettings: LyricSettings = {
  order: [...defaultSourceOrder],
  disabled: [],
  preferTimed: true,
  preferWord: true,
  enhancedLyrics: true,
  translation: true,
  romanization: true,
};

type Cached = { saved: number; rows: LyricVersion[]; queried?: string[] };
type Preferences = { source?: string; offset?: number };
const cacheKey = 'next-lyrics-cache';
const preferenceKey = 'next-lyrics-preferences';
const settingsKey = 'next-lyrics-settings';
type Progress = (rows: LyricVersion[]) => void;
type Job = { task: Promise<LyricVersion[]>; rows: LyricVersion[]; watchers: Set<Progress>; forced: boolean };
const pending = new Map<string, Job>();
let cacheEpoch = 0;

export function readLyricSettings(): LyricSettings {
  const value = (load<unknown>(settingsKey) as Partial<LyricSettings>) ?? {};
  const savedOrder = Array.isArray(value.order) ? value.order : [];
  const mappedSavedOrder = savedOrder.map(k => {
    if (k === 'lrclib') return 'lrclib_line';
    if (k === 'youtube') return 'youtube_music_text';
    return k;
  });
  const order = [...new Set([...mappedSavedOrder.filter(k => Object.hasOwn(lyricSources, k)), ...defaultSourceOrder])];
  const disabled = Array.isArray(value.disabled)
    ? value.disabled.map(k => (k === 'lrclib' ? 'lrclib_line' : k === 'youtube' ? 'youtube_music_text' : k))
        .filter(k => Object.hasOwn(lyricSources, k))
    : [];
  return {
    order,
    disabled,
    preferTimed: value.preferTimed !== false,
    preferWord: value.preferWord !== false,
    enhancedLyrics: value.enhancedLyrics !== false,
    translation: value.translation !== false,
    romanization: value.romanization !== false,
  };
}

export function storeLyricSettings(settings: LyricSettings) {
  localStorage.setItem(settingsKey, JSON.stringify(settings));
}

export function enabledOnlineProviders(settings: LyricSettings): string[] {
  return settings.order.filter(id => id !== 'legacy' && !settings.disabled.includes(id));
}

export function lyricProvider(row: LyricVersion): string {
  if (row.id.startsWith('legacy:')) return 'legacy';
  if (row.id === 'better:syllable') return 'better_syllable';
  if (row.id === 'lyricsplus:syllable') return 'lyricsplus_syllable';
  if (row.id === 'unison:syllable') return 'unison_syllable';
  if (row.id === 'binilyrics:syllable') return 'binilyrics_syllable';
  if (row.id === 'unison:word') return 'unison_word';
  if (row.id === 'better_portato:word' || row.id.startsWith('qq:')) return 'better_portato_word';
  if (row.id === 'musixmatch:word') return 'musixmatch_word';
  if (row.id === 'better:line') return 'better_line';
  if (row.id === 'lyricsplus:line') return 'lyricsplus_line';
  if (row.id === 'unison:line') return 'unison_line';
  if (row.id === 'captions:line' || row.id.startsWith('captions')) return 'youtube_captions_line';
  if (row.id === 'binilyrics:line' || row.id.startsWith('binimum:')) return 'binilyrics_line';
  if (row.id === 'kugou:line') return 'kugou_line';
  if (row.id === 'zemer:line' || row.id === 'zemer:text') return 'zemer_line';
  if (row.id === 'lrclib-synced' || row.id === 'lrclib:line') return 'lrclib_line';
  if (row.id === 'better_legato:line' || row.id.startsWith('kugou:')) return 'better_legato_line';
  if (row.id === 'musixmatch:line') return 'musixmatch_line';
  if (row.id === 'youtube' || row.id === 'youtube:text') return 'youtube_music_text';
  if (row.id === 'unison:text') return 'unison_text';
  if (row.id === 'lrclib-text' || row.id === 'lrclib:text') return 'lrclib_text';

  // Fallbacks by content type
  if (row.lines.some(l => l.words && l.words.length > 0)) {
    if (row.name.toLowerCase().includes('unison')) return 'unison_word';
    if (row.name.toLowerCase().includes('musixmatch')) return 'musixmatch_word';
    return 'better_portato_word';
  }
  if (row.synced) {
    if (row.name.toLowerCase().includes('unison')) return 'unison_line';
    if (row.name.toLowerCase().includes('caption')) return 'youtube_captions_line';
    return 'lrclib_line';
  }
  if (row.name.toLowerCase().includes('lrclib')) return 'lrclib_text';
  return 'youtube_music_text';
}

export function timelineValid(row: LyricVersion, duration: number) {
  if (!row.synced) return true;
  let latest = 0;
  for (const {time} of row.lines) {
    if (!Number.isFinite(time) || time < -2 || time + 5 < latest) return false;
    latest = Math.max(latest, time);
  }
  return !(duration > 0 && latest > duration + Math.max(10, duration * 0.1));
}

export function sortLyrics(rows: LyricVersion[], settings: LyricSettings, duration = 0) {
  const invalid = new Set(rows.filter(row => !timelineValid(row, duration)));
  const hasWords = (row: LyricVersion) => row.lines.some(line => line.words && line.words.length > 0);
  const rank = (row: LyricVersion) => {
    if (hasWords(row)) return 3; // Word/syllable
    if (row.synced) return 2;    // Line synced
    return 1;                    // Plain text
  };

  return rows
    .filter(row => !settings.disabled.includes(lyricProvider(row)))
    .sort((a, b) => {
      if (invalid.has(a) !== invalid.has(b)) return invalid.has(a) ? 1 : -1;
      const provA = lyricProvider(a);
      const provB = lyricProvider(b);
      const idxA = settings.order.indexOf(provA);
      const idxB = settings.order.indexOf(provB);
      const orderA = idxA === -1 ? 999 : idxA;
      const orderB = idxB === -1 ? 999 : idxB;

      // Cached/saved lyrics always keep highest priority when placed at top / enabled.
      if (provA === 'legacy' && provB !== 'legacy' && orderA <= orderB) return -1;
      if (provB === 'legacy' && provA !== 'legacy' && orderB <= orderA) return 1;

      if (settings.preferWord) {
        const rankDiff = rank(b) - rank(a);
        if (rankDiff !== 0) return rankDiff;
        return orderA - orderB;
      }
      if (settings.preferTimed) {
        const timedA = a.synced ? 1 : 0;
        const timedB = b.synced ? 1 : 0;
        if (timedB !== timedA) return timedB - timedA;
      }
      return orderA - orderB;
    });
}

const creditPrefixRe = /^(?:作[词詞曲]|填[词詞]|谱曲|譜曲|[词詞曲歌唄唱]|[编編]曲|演唱|原唱|翻唱|歌手|主唱|和[声聲]|伴唱|制作人?|製作人?|[监監]制|混音|母[带帶]|[录錄]音|[统統][筹籌]|企[划劃]|出品|[发發]行|吉他|[贝貝]斯|鼓手?|弦[乐樂]|[钢鋼]琴|[词詞]曲|翻[译譯]|校[对對]|[时時][间間][轴軸]|LRC制作|歌[词詞]制作|OP|SP|Lyrics?(?:\s+by)?|Composed(?:\s+by)?|Arranged(?:\s+by)?|Written(?:\s+by)?|Produced(?:\s+by)?|Vocals?|Music|Lyricist|Composer|Arranger|Mix(?:ing)?|Master(?:ing)?)\s*[:：]/i;
const interludeWordRe = /^(?:[间間]奏中?|前奏|尾奏|[纯純]音[乐樂](?:[，,\s]*[请請]欣[赏賞])?|此歌曲[为為][没沒]有填[词詞]的[纯純]音[乐樂].*|伴奏|音[乐樂]|music|instrumental|interlude|intro|outro|solo|guitar\s+solo|piano\s+solo|break)$/i;
const hasAlphaNumOrCjkRe = /[\p{L}\p{N}]/u;
const japaneseKanaRe = /[\u3040-\u30ff]/;
const chinesePinyinToneRe = /[áǎàéěèíǐìóǒòúǔùǖǘǚǜ]/;

export function isJapaneseLyrics(lines: readonly LyricLine[]): boolean {
  return lines.some(l => japaneseKanaRe.test((l.text ?? '').normalize('NFKC')));
}

export function hasDirtyJapanesePinyin(lines: readonly LyricLine[]): boolean {
  if (!isJapaneseLyrics(lines)) return false;
  return lines.some(
    l =>
      chinesePinyinToneRe.test(l.romanization ?? '') ||
      (l.romanizationWords?.some(w => chinesePinyinToneRe.test(w.text ?? '')) ?? false)
  );
}

export function sanitizeJapaneseRomanization(lines: LyricLine[]): LyricLine[] {
  if (!hasDirtyJapanesePinyin(lines)) return lines;
  return lines.map(l => {
    const dirtyRom = chinesePinyinToneRe.test(l.romanization ?? '');
    const dirtyWords = l.romanizationWords?.some(w => chinesePinyinToneRe.test(w.text ?? '')) ?? false;
    if (!dirtyRom && !dirtyWords) return l;
    const { romanization: _r, romanizationWords: _rw, ...rest } = l;
    return rest;
  });
}

function normForMatch(s: string): string {
  return s.toLowerCase().replace(/[\s\-–—·•'’"`()（）【】[\].,!?，。！？/\\]+/g, '');
}

export const INTERLUDE_MARK = '♪ ♪ ♪';

/**
 * Remove non-lyric LRC credit/metadata headers (e.g. "Title - Artist", "词：...", "曲：...")
 * and normalize instrumental/interlude placeholder lines (e.g. "间奏", "...", blank timed lines)
 * plus silent intro/mid-song instrumental gaps into clean music-note markers ("♪ ♪ ♪")
 * without translation or romanization.
 */
export function cleanLyricLines(
  lines: LyricLine[],
  songTitle?: string,
  songArtist?: string,
  synced = true,
): LyricLine[] {
  if (!lines.length) return lines;
  const titleNorm = songTitle ? normForMatch(songTitle) : '';
  const artistNorm = songArtist ? normForMatch(songArtist) : '';

  const out: LyricLine[] = [];
  for (let idx = 0; idx < lines.length; idx++) {
    const line = lines[idx];
    const normalizedText = (line.text ?? '').normalize('NFKC');
    const raw = normalizedText.trim();

    const stripped = raw
      .replace(/^[\s\[\]()【】（）<>《》♪♫♬🎵🎶~～\-–—·•.…*\/\\|]+/, '')
      .replace(/[\s\[\]()【】（）<>《》♪♫♬🎵🎶~～\-–—·•.…*\/\\|]+$/, '')
      .trim();

    // 1. Interlude / instrumental / pure-symbol / blank timed line -> clean "♪ ♪ ♪" (deduped)
    if (!raw || !stripped || !hasAlphaNumOrCjkRe.test(stripped) || interludeWordRe.test(stripped)) {
      if (synced && Number.isFinite(line.time) && out[out.length - 1]?.text !== INTERLUDE_MARK) {
        out.push({ time: line.time, text: INTERLUDE_MARK });
      }
      continue;
    }

    // 2. Explicit credit lines ("词：中村航", "曲：上松範康", "Lyrics by: ...", etc.) -> remove
    if (creditPrefixRe.test(stripped)) continue;

    // 3. Leading "Title - Artist" / "Artist - Title" header line in first 3 lines (t <= 20s) -> remove
    if (idx < 3 && (line.time <= 20 || !Number.isFinite(line.time))) {
      const lineNorm = normForMatch(stripped);
      if (titleNorm && artistNorm && lineNorm.includes(titleNorm) && lineNorm.includes(artistNorm) && lineNorm.length <= titleNorm.length + artistNorm.length + 12) {
        continue;
      }
      if (titleNorm && lineNorm === titleNorm && /^.+\s[-–—]\s.+$/.test(stripped)) {
        continue;
      }
    }

    const normalizedLine: LyricLine =
      normalizedText !== line.text || line.words?.some(w => w.text.normalize('NFKC') !== w.text)
        ? {
            ...line,
            text: normalizedText,
            ...(line.words ? { words: line.words.map(w => ({ ...w, text: w.text.normalize('NFKC') })) } : {}),
          }
        : line;
    out.push(normalizedLine);
  }

  let finalLines = out;

  // 4. Synthesize "♪ ♪ ♪" for silent intro & mid-song gaps on synced lyrics
  if (synced && out.length > 0) {
    const synthesized: LyricLine[] = [];
    const pushInterlude = (time: number) => {
      if (synthesized[synthesized.length - 1]?.text !== INTERLUDE_MARK) {
        synthesized.push({ time: Math.max(0, Math.round(time * 1000) / 1000), text: INTERLUDE_MARK });
      }
    };

    const first = out[0];
    if (first.text !== INTERLUDE_MARK && Number.isFinite(first.time) && first.time >= 8) {
      pushInterlude(0);
    }

    for (let i = 0; i < out.length; i++) {
      const cur = out[i];
      if (cur.text === INTERLUDE_MARK) {
        pushInterlude(cur.time);
        continue;
      }
      synthesized.push(cur);

      const next = out[i + 1];
      if (
        next &&
        next.text !== INTERLUDE_MARK &&
        Number.isFinite(cur.time) &&
        Number.isFinite(next.time)
      ) {
        const lastWord = cur.words?.length ? cur.words[cur.words.length - 1] : undefined;
        const rawWordEnd =
          lastWord && Number.isFinite(lastWord.end) && lastWord.end > cur.time ? lastWord.end : null;
        const explicitEnd =
          rawWordEnd !== null && rawWordEnd < next.time - 0.05
            ? rawWordEnd
            : lastWord && Number.isFinite(lastWord.start) && lastWord.start >= cur.time
              ? Math.min(next.time, lastWord.start + 2.0)
              : null;
        if (explicitEnd !== null) {
          if (next.time - explicitEnd >= 7) {
            pushInterlude(explicitEnd + 0.8);
          }
        } else {
          const gap = next.time - cur.time;
          if (gap >= 14) {
            pushInterlude(cur.time + Math.min(6.5, gap * 0.35));
          }
        }
      }
    }
    finalLines = synthesized;
  }

  // Drop trailing interlude marker if it sits at the very end
  while (finalLines.length > 1 && finalLines[finalLines.length - 1].text === INTERLUDE_MARK) {
    finalLines.pop();
  }

  const result = finalLines.some(l => l.text !== INTERLUDE_MARK) ? finalLines : lines;
  return sanitizeJapaneseRomanization(result);
}

function load<T>(key: string): Record<string, T> {
  try { return JSON.parse(localStorage.getItem(key) ?? '{}') ?? {}; }
  catch { return {}; }
}

function save<T>(key: string, id: string, value: T, limit: number, maxBytes = 750_000) {
  try {
    const entries = Object.entries(load<T>(key)).filter(([track]) => track !== id);
    const list: [string, T][] = [[id, value], ...entries.slice(0, limit - 1)];
    let payload = JSON.stringify(Object.fromEntries(list));
    while (payload.length > maxBytes && list.length > 1) {
      list.pop();
      payload = JSON.stringify(Object.fromEntries(list));
    }
    if (payload.length <= maxBytes) {
      localStorage.setItem(key, payload);
    }
  } catch { /* Keep the active track usable if the profile storage is full. */ }
}

export function cachedLyrics(id: string) {
  const entry = load<Cached>(cacheKey)[id];
  if (!entry || !Array.isArray(entry.rows)) return entry;
  if (!entry.rows.some(row => hasDirtyJapanesePinyin(row.lines))) return entry;
  return {
    ...entry,
    rows: entry.rows.map(row =>
      hasDirtyJapanesePinyin(row.lines)
        ? { ...row, lines: sanitizeJapaneseRomanization(row.lines) }
        : row
    ),
    // Mark queried empty so freshLyrics treats dirty Japanese-Pinyin cache as stale for re-fetch
    queried: [],
  };
}

export function lyricsCacheStats() {
  const content = localStorage.getItem(cacheKey);
  return {tracks: Object.keys(load<Cached>(cacheKey)).length, bytes: new TextEncoder().encode(content ?? '').length};
}

export function invalidateLyrics(id: string) {
  const values = load<Cached>(cacheKey);
  delete values[id];
  try { localStorage.setItem(cacheKey, JSON.stringify(values)); } catch {}
  for (const key of pending.keys()) if (key.startsWith(id + ':')) pending.delete(key);
}

export function clearLyricsCache() {
  localStorage.removeItem(cacheKey);
  cacheEpoch++;
  pending.clear();
}

function saveLyrics(id: string, rows: LyricVersion[], queried: string[]) {
  if (rows.length && JSON.stringify(rows).length <= 96_000) save(cacheKey, id, { saved: Date.now(), rows, queried }, 30, 750_000);
}

export function freshLyrics(entry: Cached | undefined, providers: string[]) {
  return Boolean(
    entry &&
    Array.isArray(entry.rows) &&
    entry.rows.length > 0 &&
    !entry.rows.some(row => hasDirtyJapanesePinyin(row.lines)) &&
    Date.now() - entry.saved < 7 * 86400_000 &&
    providers.every(provider => (entry.queried ?? []).includes(provider))
  );
}

export function mergeLyrics(batch: LyricVersion[], previous: LyricVersion[]) {
  const ids = new Set(batch.map(row => row.id));
  return [...batch, ...previous.filter(row => !ids.has(row.id))];
}

export function fetchLyrics(
  song: {id: string; title: string; detail: string; cover: string},
  duration: number | null,
  providers: string[],
  forceRefresh = false,
  progress?: Progress,
  offlineOnly = false,
) {
  const key = song.id + ':' + (offlineOnly ? 'offline:' : '') + [...providers].sort().join(',');
  const inflight = pending.get(key);
  if (inflight && (!forceRefresh || inflight.forced)) {
    if (progress) {
      inflight.watchers.add(progress);
      if (inflight.rows.length) progress(inflight.rows);
    }
    return inflight.task;
  }
  const epoch = cacheEpoch;
  const onProgress = new Channel<LyricVersion[]>();
  const job: Job = {
    rows: [], watchers: new Set(progress ? [progress] : []), forced: forceRefresh,
    task: invoke<{versions: LyricVersion[]; cacheable: boolean}>('song_lyrics', {song, duration, providers, forceRefresh, offlineOnly, onProgress})
      .then(({versions: rows, cacheable}) => {
        if (cacheable && !offlineOnly && epoch === cacheEpoch && pending.get(key) === job) saveLyrics(song.id, rows, providers);
        return rows;
      })
      .finally(() => {
        job.watchers.clear();
        if (pending.get(key) === job) pending.delete(key);
      }),
  };
  pending.set(key, job);
  onProgress.onmessage = batch => {
    if (pending.get(key) !== job || epoch !== cacheEpoch || !batch.length) return;
    job.rows = mergeLyrics(batch, job.rows);
    for (const notify of job.watchers) notify(job.rows);
  };
  return job.task;
}

export function prefetchLyrics(song: Parameters<typeof fetchLyrics>[0], providers: string[], offline = false) {
  if (offline) return;
  if (providers.length && !freshLyrics(cachedLyrics(song.id), providers)) void fetchLyrics(song, null, providers).catch(() => {});
}

export function lyricPreferences(id: string) { return load<Preferences>(preferenceKey)[id] ?? {}; }

export function saveLyricPreferences(id: string, source: string, offset: number) {
  if (id) save(preferenceKey, id, {source, offset}, 1500);
}
