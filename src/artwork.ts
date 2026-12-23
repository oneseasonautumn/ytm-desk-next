const cdnRoots = ['googleusercontent.com', 'ggpht.com', 'ytimg.com'];
const exactImageHosts = new Set(['music.youtube.com', 'www.gstatic.com', 'music.gstatic.com']);

export type Cover = {
  id?: string;
  cover?: string;
  localCover?: string;
  coverAlternatives?: string[];
  /** Separate album-art URL, used in place of a music video's own thumbnail when present. */
  albumCover?: string;
  kind?: string;
};

let offlineArtworkPreferred = false;
const localCoverRegistry = new Map<string, string>();

function notifyArtworkUpdated() {
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new CustomEvent('ytm-offline-covers-updated'));
  }
}

export function setOfflineArtworkPreferred(offline: boolean) {
  if (offlineArtworkPreferred === offline) return;
  offlineArtworkPreferred = offline;
  notifyArtworkUpdated();
}

export function setLocalCoverRegistry(entries: Record<string, string>) {
  localCoverRegistry.clear();
  for (const [id, url] of Object.entries(entries)) {
    if (id && url) localCoverRegistry.set(id, url);
  }
  notifyArtworkUpdated();
}

export function registerLocalCover(id: string, url: string) {
  if (id && url) {
    localCoverRegistry.set(id, url);
    notifyArtworkUpdated();
  }
}

export function getLocalCover(id?: string): string | undefined {
  return id ? localCoverRegistry.get(id) : undefined;
}

export function isLocalAssetUrl(raw?: string): boolean {
  if (!raw) return false;
  if (raw.startsWith('data:image/')) return true;
  if (raw.length > 4096) return false;
  try {
    const url = new URL(raw);
    return (
      url.protocol === 'asset:' ||
      ((url.protocol === 'http:' || url.protocol === 'https:') &&
        (url.hostname === 'asset.localhost' || url.hostname === 'tauri.localhost'))
    );
  } catch {
    return false;
  }
}

export function safeArtwork(raw?: string): string | undefined {
  if (!raw) return undefined;
  if (isLocalAssetUrl(raw)) return raw;
  if (raw.length > 4096) return undefined;
  try {
    const url = new URL(raw.startsWith('//') ? `https:${raw}` : raw);
    if (url.protocol !== 'https:' || url.port || url.username || url.password) return undefined;
    if (exactImageHosts.has(url.hostname) || cdnRoots.some(root =>
      url.hostname === root || url.hostname.endsWith(`.${root}`))) return url.href;
  } catch {
    return undefined;
  }
  return undefined;
}

export function upgradeArtworkUrl(raw: string, size = 1200): string {
  try {
    const u = new URL(raw);
    const host = u.hostname.toLowerCase();
    if (host.endsWith('googleusercontent.com') || host.endsWith('ggpht.com')) {
      let href = u.href;
      if (/=w\d+-h\d+/i.test(href)) {
        href = href.replace(/=w\d+-h\d+[^/?#\s]*/i, `=w${size}-h${size}-l90-rj`);
        return href;
      }
      if (/=s\d+/i.test(href)) {
        href = href.replace(/=s\d+[^/?#\s]*/i, `=s${size}-c-no`);
        return href;
      }
    }
    if (host === 'i.ytimg.com' || host.endsWith('.ytimg.com')) {
      const m = u.pathname.match(/^\/vi(_webp)?\/([\w-]{11})\/(default|mqdefault|hqdefault|sddefault)\.(jpg|webp)$/i);
      if (m) {
        return `https://i.ytimg.com/vi/${m[2]}/maxresdefault.jpg`;
      }
    }
  } catch {
    return raw;
  }
  return raw;
}

export function artworkSources(item?: Cover | null, other?: Cover | null): string[] {
  const localItem = item?.localCover || getLocalCover(item?.id);
  const localOther = other?.localCover || getLocalCover(other?.id);
  // For music videos, prefer the track's album art over the video's own thumbnail/frame.
  const isVideo = item?.kind === 'video';
  const albumFirst = isVideo ? [item?.albumCover, other?.albumCover] : [];
  const remoteCandidates = [...albumFirst, item?.cover, ...(item?.coverAlternatives ?? []), other?.cover, ...(other?.coverAlternatives ?? [])];
  const candidates = offlineArtworkPreferred
    ? [localItem, localOther, ...remoteCandidates]
    : [...remoteCandidates, localItem, localOther];
  const values: string[] = [];
  for (const raw of candidates) {
    const clean = safeArtwork(raw);
    if (!clean) continue;
    if (isLocalAssetUrl(clean)) {
      values.push(clean);
      continue;
    }
    const upgraded = safeArtwork(upgradeArtworkUrl(clean));
    if (upgraded && upgraded !== clean) values.push(upgraded);
    values.push(clean);
  }
  // Skip the per-video YouTube thumbnail fallback for music videos when album art is available,
  // so the video's own frame doesn't show up in place of the album cover.
  const hasAlbumArt = isVideo && albumFirst.some(url => !!safeArtwork(url));
  if (!offlineArtworkPreferred && !hasAlbumArt && item?.id && /^[\w-]{11}$/.test(item.id)) {
    values.push(
      `https://i.ytimg.com/vi/${item.id}/maxresdefault.jpg`,
      `https://i.ytimg.com/vi/${item.id}/sddefault.jpg`,
      `https://i.ytimg.com/vi/${item.id}/hqdefault.jpg`
    );
  }
  return [...new Set(values.map(safeArtwork).filter((url): url is string => !!url))].slice(0, 6);
}
