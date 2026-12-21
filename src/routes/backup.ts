import { safeSetItem } from './storage-quota';

export type CsvTrackQuery = {
  title: string;
  artist: string;
  query: string;
};

const BACKUP_PREFIXES = [
  'next-',
  'desk-',
  'lyric-',
  'manual-lyric:',
  'desktop-local-playlists',
  'local-playlists',
  'offline-songs',
  'history',
  'favorites',
  'smart-downloads',
  'playback-',
  'eq-',
  'audio-',
  'browser-library:',
];

export function exportBackupJson(): string {
  const data: Record<string, string> = {};
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (!key) continue;
    if (BACKUP_PREFIXES.some(p => key === p || key.startsWith(p))) {
      const val = localStorage.getItem(key);
      if (val !== null) data[key] = val;
    }
  }
  return JSON.stringify(
    {
      format: 'ytm-desk-next-backup-v1',
      exportedAt: new Date().toISOString(),
      count: Object.keys(data).length,
      data,
    },
    null,
    2,
  );
}

export function importBackupJson(raw: string): number {
  const parsed = JSON.parse(raw) as { format?: string; data?: Record<string, unknown> };
  if (!parsed || typeof parsed !== 'object' || !parsed.data || typeof parsed.data !== 'object') {
    throw new Error('备份文件格式无效');
  }
  let restored = 0;
  for (const [key, val] of Object.entries(parsed.data)) {
    if (typeof val === 'string' && key.length <= 200) {
      if (safeSetItem(key, val)) restored++;
    }
  }
  return restored;
}

function splitCsvLine(line: string): string[] {
  const out: string[] = [];
  let cur = '';
  let inQuotes = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (ch === '"') {
      if (inQuotes && line[i + 1] === '"') {
        cur += '"';
        i++;
      } else {
        inQuotes = !inQuotes;
      }
    } else if (ch === ',' && !inQuotes) {
      out.push(cur.trim());
      cur = '';
    } else {
      cur += ch;
    }
  }
  out.push(cur.trim());
  return out;
}

export function parseCsvTracks(raw: string): CsvTrackQuery[] {
  const lines = raw
    .replace(/^\uFEFF/, '')
    .split(/\r?\n/)
    .map(l => l.trim())
    .filter(Boolean);
  if (!lines.length) return [];

  const first = splitCsvLine(lines[0]).map(h => h.toLowerCase());
  const titleIdx = first.findIndex(h =>
    ['track name', 'title', 'song', 'name', '歌曲', '歌名', '曲名'].some(k => h.includes(k)),
  );
  const artistIdx = first.findIndex(h =>
    ['artist name(s)', 'artist', 'artists', 'singer', '歌手', '艺人'].some(k => h.includes(k)),
  );
  const hasHeader = titleIdx !== -1 || artistIdx !== -1;
  const start = hasHeader ? 1 : 0;
  const tCol = titleIdx !== -1 ? titleIdx : 0;
  const aCol = artistIdx !== -1 ? artistIdx : 1;

  const tracks: CsvTrackQuery[] = [];
  for (let i = start; i < lines.length; i++) {
    const cols = splitCsvLine(lines[i]);
    const title = (cols[tCol] ?? '').trim();
    const artist = (cols[aCol] ?? '').trim();
    const query = [title, artist].filter(Boolean).join(' ').trim();
    if (query) tracks.push({ title: title || query, artist, query });
  }
  return tracks;
}
