/**
 * Safe localStorage helpers that prevent QuotaExceededError by evicting
 * expendable, re-fetchable caches (playlist track caches & in-browser lyrics cache)
 * while preserving all user data (listening stats, favorites, local playlists,
 * manual lyrics, shortcuts, and settings).
 */

const COLLECTION_CACHE_PREFIXES = ['browser-library-v3:', 'browser-library:'] as const;
const PROTECTED_LIBRARY_KEYS = new Set(['browser-library:lists']);
const EXPENDABLE_EXACT_KEYS = ['lyrics-cache-v2', 'lyrics-cache-v1', 'lyrics-cache'];
const MAX_COLLECTION_CACHE_KEYS = 8;
const MAX_COLLECTION_CACHE_BYTES = 64_000;

export function isQuotaError(err: unknown): boolean {
  if (!err || typeof err !== 'object') return false;
  const e = err as { name?: string; code?: number; message?: string };
  if (
    e.name === 'QuotaExceededError' ||
    e.name === 'NS_ERROR_DOM_QUOTA_REACHED' ||
    e.code === 22 ||
    e.code === 1014
  ) {
    return true;
  }
  return typeof e.message === 'string' && /quota/i.test(e.message);
}

function isExpendableCollectionKey(key: string): boolean {
  if (PROTECTED_LIBRARY_KEYS.has(key)) return false;
  return COLLECTION_CACHE_PREFIXES.some(prefix => key.startsWith(prefix));
}

function listSizedKeys(predicate: (key: string) => boolean): { key: string; bytes: number }[] {
  const out: { key: string; bytes: number }[] = [];
  try {
    for (let i = 0; i < localStorage.length; i++) {
      const k = localStorage.key(i);
      if (!k || !predicate(k)) continue;
      const v = localStorage.getItem(k);
      out.push({ key: k, bytes: (k.length + (v?.length ?? 0)) * 2 });
    }
  } catch {}
  return out.sort((a, b) => b.bytes - a.bytes);
}

/**
 * Evicts expendable caches (largest first) to free localStorage space.
 * Never removes user-owned data such as stats, favorites, playlists, or settings.
 */
export function evictExpendableCaches(preserveKeys?: ReadonlySet<string>, targetBytes = 1_500_000): number {
  let freed = 0;

  // 1. Evict re-fetchable per-playlist track caches (largest first)
  const collectionKeys = listSizedKeys(
    k => isExpendableCollectionKey(k) && !preserveKeys?.has(k),
  );
  for (const item of collectionKeys) {
    try {
      localStorage.removeItem(item.key);
      freed += item.bytes;
    } catch {}
    if (freed >= targetBytes) return freed;
  }

  // 2. Evict in-browser lyrics cache (re-fetchable & persisted on disk in Tauri)
  for (const k of EXPENDABLE_EXACT_KEYS) {
    if (preserveKeys?.has(k)) continue;
    try {
      const v = localStorage.getItem(k);
      if (v !== null) {
        localStorage.removeItem(k);
        freed += (k.length + v.length) * 2;
      }
    } catch {}
    if (freed >= targetBytes) return freed;
  }

  return freed;
}

/**
 * Writes a key to localStorage, automatically evicting expendable caches
 * and retrying once if QuotaExceededError occurs. Never throws.
 */
export function safeSetItem(
  key: string,
  value: string,
  opts?: { preserveKeys?: Iterable<string>; evictOnQuota?: boolean },
): boolean {
  try {
    localStorage.setItem(key, value);
    return true;
  } catch (err) {
    if (!isQuotaError(err) || opts?.evictOnQuota === false) return false;
  }

  const preserve = new Set<string>([key]);
  if (opts?.preserveKeys) {
    for (const k of opts.preserveKeys) preserve.add(k);
  }
  const needed = Math.max(512_000, value.length * 3);
  evictExpendableCaches(preserve, needed);

  try {
    localStorage.setItem(key, value);
    return true;
  } catch {
    return false;
  }
}

type CacheableTrack = {
  id: string;
  title: string;
  detail?: string;
  cover?: string;
  kind?: string;
  artistId?: string;
};

/**
 * Persists a bounded, compact preview of playlist/collection tracks in localStorage
 * so opening large playlists (1,000+ songs) never exhausts the ~5 MB origin quota.
 */
export function writeCollectionCache<T extends CacheableTrack>(
  cacheKey: string,
  rows: T[],
  maxRows = 120,
): boolean {
  if (!rows.length) return false;

  // Enforce a hard cap on how many playlist track caches live in localStorage
  if (isExpendableCollectionKey(cacheKey)) {
    const existing = listSizedKeys(k => isExpendableCollectionKey(k) && k !== cacheKey);
    while (existing.length >= MAX_COLLECTION_CACHE_KEYS) {
      const victim = existing.shift();
      if (!victim) break;
      try { localStorage.removeItem(victim.key); } catch {}
    }
  }

  const compact = rows.slice(0, maxRows).map(r => {
    const cover = typeof r.cover === 'string' && !r.cover.startsWith('data:') ? r.cover : '';
    return {
      id: r.id,
      title: r.title.slice(0, 160),
      detail: (r.detail ?? '').slice(0, 160),
      cover,
      ...(r.kind ? { kind: r.kind } : {}),
      ...(r.artistId ? { artistId: r.artistId } : {}),
    };
  });

  let payload = JSON.stringify(compact);
  if (payload.length > MAX_COLLECTION_CACHE_BYTES) {
    const ratio = MAX_COLLECTION_CACHE_BYTES / payload.length;
    const trimmedCount = Math.max(15, Math.floor(compact.length * ratio * 0.9));
    payload = JSON.stringify(compact.slice(0, trimmedCount));
  }

  // Never evict user data for a playlist preview cache; only evict older collection caches
  try {
    localStorage.setItem(cacheKey, payload);
    return true;
  } catch (err) {
    if (!isQuotaError(err)) return false;
    const existing = listSizedKeys(k => isExpendableCollectionKey(k) && k !== cacheKey);
    for (const victim of existing.slice(0, 4)) {
      try { localStorage.removeItem(victim.key); } catch {}
    }
    try {
      localStorage.setItem(cacheKey, payload);
      return true;
    } catch {
      return false;
    }
  }
}
