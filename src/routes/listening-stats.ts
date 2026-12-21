import { trackArtist } from './recommendation';
import { safeSetItem } from './storage-quota';

type Count = { title: string; artist: string; count: number };
export type Day = { date: string; seconds: number; starts: number; tracks: Record<string, Count> };

const key = 'next-listening-stats-v1';
const retention = 366;
const MAX_TRACKS_PER_DAY = 60;
const STATS_TARGET_BYTES = 512_000;
const empty = (date: string): Day => ({ date, seconds: 0, starts: 0, tracks: {} });
let storageEpoch = 0;

function dayKey(date: Date) {
  return [date.getFullYear(), date.getMonth() + 1, date.getDate()]
    .map((value, index) => String(value).padStart(index ? 2 : 4, '0')).join('-');
}

function trimTrackMap(tracks: Record<string, Count>, limit: number): Record<string, Count> {
  const entries = Object.entries(tracks)
    .filter(([, t]) => t && typeof t.count === 'number' && t.count > 0)
    .sort((a, b) => b[1].count - a[1].count)
    .slice(0, limit);
  const out: Record<string, Count> = {};
  for (const [id, t] of entries) {
    const cleanId = id.slice(0, 80);
    out[cleanId] = {
      title: String(t.title ?? '').slice(0, 120),
      artist: String(t.artist ?? '').slice(0, 80),
      count: Math.max(1, Math.round(t.count)),
    };
  }
  return out;
}

export function compactStatsDays(input: Day[], maxBytes = STATS_TARGET_BYTES): Day[] {
  const byDate = new Map<string, Day>();
  for (const row of input) {
    if (!row || !/^\d{4}-\d{2}-\d{2}$/.test(row.date)) continue;
    const prev = byDate.get(row.date);
    const secs = typeof row.seconds === 'number' && Number.isFinite(row.seconds) ? Math.max(0, row.seconds) : 0;
    const starts = typeof row.starts === 'number' && Number.isFinite(row.starts) ? Math.max(0, row.starts) : 0;
    if (!prev) {
      byDate.set(row.date, {
        date: row.date,
        seconds: Math.round(secs * 10) / 10,
        starts: Math.round(starts),
        tracks: row.tracks && typeof row.tracks === 'object' ? trimTrackMap(row.tracks, MAX_TRACKS_PER_DAY) : {},
      });
    } else {
      prev.seconds = Math.round((prev.seconds + secs) * 10) / 10;
      prev.starts = Math.round(prev.starts + starts);
      if (row.tracks && typeof row.tracks === 'object') {
        for (const [tid, t] of Object.entries(row.tracks)) {
          if (!t || typeof t.count !== 'number' || t.count <= 0) continue;
          const cleanId = tid.slice(0, 80);
          const existing = prev.tracks[cleanId];
          prev.tracks[cleanId] = {
            title: String(t.title ?? existing?.title ?? '').slice(0, 120),
            artist: String(t.artist ?? existing?.artist ?? '').slice(0, 80),
            count: Math.max(1, Math.round((existing?.count ?? 0) + t.count)),
          };
        }
        prev.tracks = trimTrackMap(prev.tracks, MAX_TRACKS_PER_DAY);
      }
    }
  }

  let result = [...byDate.values()]
    .sort((a, b) => b.date.localeCompare(a.date))
    .slice(0, retention);

  // If still above budget, progressively trim per-day track lists on older days first
  // while keeping every day's starts and seconds totals intact.
  const tiers: [number, number][] = [
    [90, 25],
    [30, 30],
    [0, 20],
    [0, 10],
    [0, 5],
  ];
  let serialized = JSON.stringify(result);
  for (const [minAgeIndex, limit] of tiers) {
    if (serialized.length <= maxBytes) break;
    result = result.map((day, idx) =>
      idx >= minAgeIndex ? { ...day, tracks: trimTrackMap(day.tracks, limit) } : day,
    );
    serialized = JSON.stringify(result);
  }
  return result;
}

export function readStats(): Day[] {
  try {
    const data: unknown = JSON.parse(localStorage.getItem(key) ?? '[]');
    if (Array.isArray(data)) return data.filter(row => /^\d{4}-\d{2}-\d{2}$/.test(row?.date) && typeof row.seconds === 'number' && typeof row.starts === 'number' && row.tracks && typeof row.tracks === 'object').slice(0, retention);
  } catch {}
  return [];
}

export function writeStats(input: Day[]): { ok: boolean; days: Day[] } {
  const budgets = [STATS_TARGET_BYTES, 128_000, 48_000];
  let compacted = compactStatsDays(input, budgets[0]);
  for (let i = 0; i < budgets.length; i++) {
    if (i > 0) compacted = compactStatsDays(compacted, budgets[i]);
    if (safeSetItem(key, JSON.stringify(compacted))) {
      storageEpoch++;
      return { ok: true, days: compacted };
    }
  }
  return { ok: false, days: compacted };
}

export function createListeningStats() {
  let days: Day[] | null = null;
  let seenEpoch = -1;
  let pending = false;
  let lastSave = 0;
  function today() {
    if (!days || seenEpoch !== storageEpoch) {
      days = readStats();
      seenEpoch = storageEpoch;
    }
    const date = dayKey(new Date());
    let row = days.find(item => item.date === date);
    if (!row) {
      row = empty(date);
      days = [row, ...days].sort((a, b) => b.date.localeCompare(a.date)).slice(0, retention);
    }
    return row;
  }
  function flush() {
    if (!pending || !days) return;
    const res = writeStats(days);
    days = res.days;
    seenEpoch = storageEpoch;
    if (res.ok) pending = false;
    lastSave = Date.now();
  }
  return {
    start(song: { id: string; title: string; detail: string }) {
      const day = today();
      const id = 'song-' + song.id;
      const track = day.tracks[id];
      day.starts++;
      if (track) track.count++;
      else if (Object.keys(day.tracks).length < 60) {
        day.tracks[id] = { title: song.title.slice(0, 150), artist: trackArtist(song.detail).slice(0, 120), count: 1 };
      }
      pending = true;
      if (Date.now() - lastSave >= 15000) flush();
    },
    listen(seconds: number) {
      if (seconds <= 0 || seconds > 2) return;
      today().seconds += seconds;
      pending = true;
      if (Date.now() - lastSave >= 15000) flush();
    },
    flush,
  };
}

export function periodStats(days: Day[], length: number) {
  const now = new Date();
  const cutoff = new Date(now.getFullYear(), now.getMonth(), now.getDate() - length + 1);
  const dates = days.filter(day => day.date >= dayKey(cutoff) && day.date <= dayKey(now));
  const tracks = new Map<string, Count>();
  const artists = new Map<string, number>();
  let starts = 0;
  let seconds = 0;
  const activity = new Set<string>();
  for (const day of dates) {
    starts += day.starts;
    seconds += day.seconds;
    if (day.starts || day.seconds) activity.add(day.date);
    for (const [id, track] of Object.entries(day.tracks)) {
      tracks.set(id, { ...track, count: track.count + (tracks.get(id)?.count ?? 0) });
      if (track.artist) artists.set(track.artist, (artists.get(track.artist) ?? 0) + track.count);
    }
  }
  return {
    starts,
    seconds,
    days: activity.size,
    songs: [...tracks.values()].sort((a, b) => b.count - a.count).slice(0, 10),
    artists: [...artists].sort((a, b) => b[1] - a[1]).slice(0, 10),
    activity: Array.from({ length: Math.min(length, 30) }, (_, index) => {
      const date = dayKey(new Date(now.getFullYear(), now.getMonth(), now.getDate() - Math.min(length, 30) + index + 1));
      const day = dates.find(row => row.date === date);
      return { date, seconds: day?.seconds ?? 0 };
    }),
  };
}

export function yearlyRecap(days: Day[], year = new Date().getFullYear()) {
  const prefix = `${year}-`;
  const dates = days.filter(day => day.date.startsWith(prefix));
  const tracks = new Map<string, Count & { id: string }>();
  const artists = new Map<string, number>();
  const monthSeconds = Array.from({ length: 12 }, (_, idx) => ({
    month: `${idx + 1}月`,
    seconds: 0,
    starts: 0,
  }));
  let starts = 0;
  let seconds = 0;
  let activeDays = 0;

  for (const day of dates) {
    starts += day.starts;
    seconds += day.seconds;
    if (day.starts || day.seconds) activeDays++;
    const mIdx = Number(day.date.slice(5, 7)) - 1;
    if (mIdx >= 0 && mIdx < 12) {
      monthSeconds[mIdx].seconds += day.seconds;
      monthSeconds[mIdx].starts += day.starts;
    }
    for (const [key, track] of Object.entries(day.tracks)) {
      const id = key.startsWith('song-') ? key.slice(5) : key;
      const prev = tracks.get(id);
      tracks.set(id, {
        id,
        title: track.title,
        artist: track.artist,
        count: track.count + (prev?.count ?? 0),
      });
      if (track.artist) {
        artists.set(track.artist, (artists.get(track.artist) ?? 0) + track.count);
      }
    }
  }

  return {
    year,
    starts,
    seconds,
    days: activeDays,
    songs: [...tracks.values()].sort((a, b) => b.count - a.count).slice(0, 25),
    artists: [...artists.entries()].sort((a, b) => b[1] - a[1]).slice(0, 15),
    months: monthSeconds,
  };
}

