<script lang="ts">
  import { onMount } from 'svelte';
  import { Check, Copy, Download, Sparkles, X } from '@lucide/svelte';
  import type { Translate } from '../i18n';

  type PosterLine = {
    text: string;
    translation?: string;
    romanization?: string;
  };

  let {
    title,
    artist,
    artwork = '',
    lines = [],
    initialIndex = 0,
    translate: t = (s: string) => s,
    onclose,
    onnotify = () => {},
  }: {
    title: string;
    artist: string;
    artwork?: string;
    lines: PosterLine[];
    initialIndex?: number;
    translate?: Translate;
    onclose: () => void;
    onnotify?: (msg: string) => void;
  } = $props();

  type ThemeStyle = 'glass' | 'vinyl' | 'editorial' | 'fluid';
  let style = $state<ThemeStyle>('glass');
  let showTranslation = $state(true);
  let selectedIndices = $state<number[]>([]);
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let artImg = $state<HTMLImageElement | null>(null);
  let copying = $state(false);
  let copied = $state(false);

  onMount(() => {
    const start = Math.max(0, Math.min(initialIndex, Math.max(0, lines.length - 1)));
    const init: number[] = [];
    for (let i = start; i < Math.min(lines.length, start + 3); i++) {
      if (lines[i]?.text?.trim()) init.push(i);
    }
    if (!init.length && lines.length) init.push(0);
    selectedIndices = init;
  });

  $effect(() => {
    const src = artwork;
    if (!src) {
      artImg = null;
      return;
    }
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => {
      artImg = img;
    };
    img.onerror = () => {
      artImg = null;
    };
    img.src = src;
  });

  function toggleLine(idx: number) {
    if (selectedIndices.includes(idx)) {
      if (selectedIndices.length > 1) {
        selectedIndices = selectedIndices.filter(i => i !== idx);
      }
    } else if (selectedIndices.length < 6) {
      selectedIndices = [...selectedIndices, idx].sort((a, b) => a - b);
    }
  }

  function wrapLines(ctx: CanvasRenderingContext2D, text: string, maxWidth: number): string[] {
    const out: string[] = [];
    let current = '';
    for (const ch of text) {
      const test = current + ch;
      if (ctx.measureText(test).width > maxWidth && current) {
        out.push(current);
        current = ch;
      } else {
        current = test;
      }
    }
    if (current) out.push(current);
    return out;
  }

  function drawRoundedRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
    ctx.beginPath();
    ctx.moveTo(x + r, y);
    ctx.arcTo(x + w, y, x + w, y + h, r);
    ctx.arcTo(x + w, y + h, x, y + h, r);
    ctx.arcTo(x, y + h, x, y, r);
    ctx.arcTo(x, y, x + w, y, r);
    ctx.closePath();
  }

  function renderPoster() {
    const canvas = canvasEl;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const W = 1080;
    const H = 1440;
    canvas.width = W;
    canvas.height = H;

    // Background per style
    if (style === 'glass') {
      const grad = ctx.createLinearGradient(0, 0, W, H);
      grad.addColorStop(0, '#141926');
      grad.addColorStop(0.5, '#1e2538');
      grad.addColorStop(1, '#0e111a');
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, W, H);
      if (artImg) {
        ctx.save();
        ctx.filter = 'blur(72px) saturate(1.6) brightness(0.65)';
        ctx.drawImage(artImg, -120, -120, W + 240, H + 240);
        ctx.restore();
      }
      ctx.fillStyle = 'rgba(10, 12, 20, 0.42)';
      ctx.fillRect(0, 0, W, H);
      // Inner glass card
      drawRoundedRect(ctx, 76, 88, W - 152, H - 176, 44);
      ctx.fillStyle = 'rgba(255, 255, 255, 0.09)';
      ctx.fill();
      ctx.lineWidth = 2;
      ctx.strokeStyle = 'rgba(255, 255, 255, 0.18)';
      ctx.stroke();
    } else if (style === 'vinyl') {
      const grad = ctx.createRadialGradient(W * 0.5, H * 0.25, 80, W * 0.5, H * 0.4, 960);
      grad.addColorStop(0, '#2a2420');
      grad.addColorStop(1, '#0c0b0b');
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, W, H);
      // Vinyl disc behind cover
      ctx.save();
      ctx.beginPath();
      ctx.arc(W * 0.5 + 120, 310, 196, 0, Math.PI * 2);
      ctx.fillStyle = '#111111';
      ctx.fill();
      for (let r = 90; r <= 185; r += 12) {
        ctx.beginPath();
        ctx.arc(W * 0.5 + 120, 310, r, 0, Math.PI * 2);
        ctx.strokeStyle = 'rgba(255,255,255,0.06)';
        ctx.lineWidth = 1.5;
        ctx.stroke();
      }
      ctx.restore();
    } else if (style === 'editorial') {
      ctx.fillStyle = '#f6f3ec';
      ctx.fillRect(0, 0, W, H);
      ctx.strokeStyle = 'rgba(25, 24, 22, 0.12)';
      ctx.lineWidth = 2;
      ctx.strokeRect(56, 56, W - 112, H - 112);
    } else {
      // fluid
      const grad = ctx.createLinearGradient(0, 0, W, H);
      grad.addColorStop(0, '#4f46e5');
      grad.addColorStop(0.45, '#9333ea');
      grad.addColorStop(1, '#ec4899');
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, W, H);
      if (artImg) {
        ctx.save();
        ctx.globalAlpha = 0.45;
        ctx.filter = 'blur(88px) saturate(2.1)';
        ctx.drawImage(artImg, -100, -100, W + 200, H + 200);
        ctx.restore();
      }
      ctx.fillStyle = 'rgba(12, 8, 22, 0.34)';
      ctx.fillRect(0, 0, W, H);
    }

    const darkInk = style === 'editorial';
    const primaryColor = darkInk ? '#18181b' : '#ffffff';
    const mutedColor = darkInk ? 'rgba(24, 24, 27, 0.62)' : 'rgba(255, 255, 255, 0.72)';

    // Artwork
    const artX = style === 'vinyl' ? W * 0.5 - 240 : 128;
    const artY = style === 'vinyl' ? 136 : 148;
    const artSize = style === 'vinyl' ? 348 : 220;
    ctx.save();
    drawRoundedRect(ctx, artX, artY, artSize, artSize, 28);
    ctx.clip();
    if (artImg) {
      ctx.drawImage(artImg, artX, artY, artSize, artSize);
    } else {
      ctx.fillStyle = darkInk ? '#e2dfd7' : 'rgba(255,255,255,0.14)';
      ctx.fillRect(artX, artY, artSize, artSize);
    }
    ctx.restore();

    // Track header
    ctx.textBaseline = 'top';
    if (style === 'vinyl') {
      ctx.textAlign = 'center';
      ctx.fillStyle = primaryColor;
      ctx.font = '700 44px "Segoe UI", "Microsoft YaHei", sans-serif';
      ctx.fillText(title.slice(0, 32), W / 2, 524);
      ctx.fillStyle = mutedColor;
      ctx.font = '500 30px "Segoe UI", "Microsoft YaHei", sans-serif';
      ctx.fillText(artist.slice(0, 42), W / 2, 586);
      ctx.textAlign = 'left';
    } else {
      ctx.fillStyle = primaryColor;
      ctx.font = '700 44px "Segoe UI", "Microsoft YaHei", sans-serif';
      const titleLines = wrapLines(ctx, title || 'YTM Desk', W - 520).slice(0, 2);
      titleLines.forEach((ln, i) => ctx.fillText(ln, 384, 174 + i * 56));
      ctx.fillStyle = mutedColor;
      ctx.font = '500 30px "Segoe UI", "Microsoft YaHei", sans-serif';
      ctx.fillText((artist || '').slice(0, 42), 384, 174 + titleLines.length * 56 + 14);
    }

    // Divider quote accent
    const lyricStartY = style === 'vinyl' ? 676 : 444;
    ctx.fillStyle = darkInk ? 'rgba(24,24,27,0.18)' : 'rgba(255,255,255,0.22)';
    ctx.font = '700 96px Georgia, serif';
    ctx.fillText('“', 120, lyricStartY - 38);

    // Lyrics body
    let cursorY = lyricStartY + 34;
    const maxW = W - 256;
    const chosen = selectedIndices.map(i => lines[i]).filter(Boolean);
    for (const item of chosen) {
      ctx.fillStyle = primaryColor;
      ctx.font = '700 46px "Segoe UI", "Microsoft YaHei", sans-serif';
      const wrapped = wrapLines(ctx, item.text, maxW);
      for (const ln of wrapped) {
        if (cursorY > H - 220) break;
        ctx.fillText(ln, 128, cursorY);
        cursorY += 64;
      }
      if (showTranslation && item.translation?.trim()) {
        ctx.fillStyle = mutedColor;
        ctx.font = '500 30px "Segoe UI", "Microsoft YaHei", sans-serif';
        const tWrapped = wrapLines(ctx, item.translation.trim(), maxW);
        for (const tln of tWrapped) {
          if (cursorY > H - 200) break;
          ctx.fillText(tln, 128, cursorY);
          cursorY += 42;
        }
      }
      cursorY += 24;
    }

    // Footer watermark
    ctx.fillStyle = darkInk ? 'rgba(24,24,27,0.45)' : 'rgba(255,255,255,0.48)';
    ctx.font = '600 24px "Segoe UI", sans-serif';
    ctx.fillText('YTM DESK NEXT · LYRIC CARD', 128, H - 142);
  }

  $effect(() => {
    // Reactively re-render canvas whenever options or selection change
    void style;
    void showTranslation;
    void selectedIndices;
    void artImg;
    void title;
    void artist;
    renderPoster();
  });

  async function copyImage() {
    if (!canvasEl || copying) return;
    copying = true;
    try {
      const blob = await new Promise<Blob | null>(resolve => canvasEl!.toBlob(resolve, 'image/png'));
      if (!blob) throw new Error('无法生成图片');
      await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]);
      copied = true;
      onnotify(t('歌词海报已复制到剪贴板'));
      setTimeout(() => (copied = false), 2000);
    } catch {
      onnotify(t('当前系统限制剪贴板写入图片，请使用保存 PNG'));
    } finally {
      copying = false;
    }
  }

  function downloadPng() {
    if (!canvasEl) return;
    const url = canvasEl.toDataURL('image/png');
    const a = document.createElement('a');
    a.href = url;
    a.download = `${(title || 'lyric-poster').replace(/[\\/:*?"<>|]/g, '_')}.png`;
    a.click();
    onnotify(t('已保存歌词海报 PNG'));
  }
</script>

<div class="poster-backdrop" role="presentation" onclick={onclose}>
  <div class="poster-modal" role="dialog" aria-modal="true" tabindex="-1" aria-label={t('歌词海报')} onclick={e => e.stopPropagation()} onkeydown={e => { if (e.key === 'Escape' && !e.defaultPrevented && !e.isComposing) { e.preventDefault(); e.stopPropagation(); onclose(); } }}>
    <header class="poster-head">
      <div class="poster-title">
        <Sparkles size={16} />
        <span>{t('歌词海报生成器')}</span>
      </div>
      <button type="button" class="poster-close" onclick={onclose} aria-label={t('关闭')}>
        <X size={16} />
      </button>
    </header>

    <div class="poster-body">
      <div class="poster-preview">
        <canvas bind:this={canvasEl} class="poster-canvas"></canvas>
      </div>

      <div class="poster-controls">
        <div class="poster-section">
          <div class="poster-label">{t('视觉风格')}</div>
          <div class="poster-chips">
            {#each [
              { id: 'glass', label: t('玻璃拟态') },
              { id: 'vinyl', label: t('黑胶胶片') },
              { id: 'editorial', label: t('极简杂志') },
              { id: 'fluid', label: t('流体渐变') },
            ] as item (item.id)}
              <button
                type="button"
                class="poster-chip"
                class:active={style === item.id}
                onclick={() => (style = item.id as ThemeStyle)}
              >
                {item.label}
              </button>
            {/each}
          </div>
        </div>

        <label class="poster-toggle">
          <input type="checkbox" bind:checked={showTranslation} />
          <span>{t('包含歌词翻译')}</span>
        </label>

        <div class="poster-section poster-lines-box">
          <div class="poster-label">{t('选择歌词（最多 6 句）')} · {selectedIndices.length}/6</div>
          <div class="poster-line-list">
            {#each lines as ln, idx (idx)}
              {#if ln.text?.trim()}
                <button
                  type="button"
                  class="poster-line-item"
                  class:selected={selectedIndices.includes(idx)}
                  onclick={() => toggleLine(idx)}
                >
                  <span class="poster-line-main">{ln.text}</span>
                  {#if ln.translation?.trim()}
                    <span class="poster-line-sub">{ln.translation}</span>
                  {/if}
                </button>
              {/if}
            {/each}
          </div>
        </div>

        <div class="poster-actions">
          <button type="button" class="poster-btn primary" onclick={() => void copyImage()} disabled={copying}>
            {#if copied}
              <Check size={15} />
              <span>{t('已复制')}</span>
            {:else}
              <Copy size={15} />
              <span>{t('复制图片')}</span>
            {/if}
          </button>
          <button type="button" class="poster-btn" onclick={downloadPng}>
            <Download size={15} />
            <span>{t('保存 PNG')}</span>
          </button>
        </div>
      </div>
    </div>
  </div>
</div>

<style>
  .poster-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1200;
    background: rgba(0, 0, 0, 0.68);
    backdrop-filter: blur(12px);
    display: grid;
    place-items: center;
    padding: 20px;
  }
  .poster-modal {
    width: min(920px, 95vw);
    max-height: 90vh;
    border-radius: 20px;
    background: var(--surface, #16181f);
    border: 1px solid rgba(255, 255, 255, 0.12);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.55);
  }
  .poster-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 18px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }
  .poster-title {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 700;
    font-size: 14px;
  }
  .poster-close {
    background: transparent;
    border: 0;
    color: inherit;
    opacity: 0.72;
    cursor: pointer;
    padding: 6px;
    border-radius: 8px;
  }
  .poster-close:hover {
    opacity: 1;
    background: rgba(255, 255, 255, 0.08);
  }
  .poster-body {
    display: grid;
    grid-template-columns: 340px 1fr;
    gap: 20px;
    padding: 18px;
    overflow: hidden;
    min-height: 0;
  }
  .poster-preview {
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.25);
    border-radius: 14px;
    padding: 12px;
  }
  .poster-canvas {
    width: 100%;
    max-height: 540px;
    aspect-ratio: 3 / 4;
    border-radius: 12px;
    object-fit: contain;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.42);
  }
  .poster-controls {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-height: 0;
  }
  .poster-label {
    font-size: 12px;
    opacity: 0.68;
    margin-bottom: 8px;
    font-weight: 600;
  }
  .poster-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .poster-chip {
    border: 1px solid rgba(255, 255, 255, 0.14);
    background: rgba(255, 255, 255, 0.05);
    color: inherit;
    padding: 6px 12px;
    border-radius: 999px;
    font-size: 12px;
    cursor: pointer;
  }
  .poster-chip.active {
    background: var(--accent, #ff3b5c);
    border-color: transparent;
    color: #fff;
    font-weight: 600;
  }
  .poster-toggle {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    cursor: pointer;
  }
  .poster-lines-box {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .poster-line-list {
    flex: 1;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-right: 4px;
    max-height: 310px;
  }
  .poster-line-item {
    text-align: left;
    border: 1px solid rgba(255, 255, 255, 0.08);
    background: rgba(255, 255, 255, 0.03);
    color: inherit;
    padding: 8px 10px;
    border-radius: 10px;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .poster-line-item.selected {
    border-color: var(--accent, #ff3b5c);
    background: rgba(255, 59, 92, 0.16);
  }
  .poster-line-main {
    font-size: 13px;
    font-weight: 500;
  }
  .poster-line-sub {
    font-size: 11px;
    opacity: 0.65;
  }
  .poster-actions {
    display: flex;
    gap: 10px;
    padding-top: 4px;
  }
  .poster-btn {
    flex: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 10px 14px;
    border-radius: 10px;
    border: 1px solid rgba(255, 255, 255, 0.14);
    background: rgba(255, 255, 255, 0.06);
    color: inherit;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
  }
  .poster-btn.primary {
    background: var(--accent, #ff3b5c);
    border-color: transparent;
    color: #fff;
  }
  @media (max-width: 720px) {
    .poster-body {
      grid-template-columns: 1fr;
    }
  }
</style>
