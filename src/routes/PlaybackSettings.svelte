<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { X } from '@lucide/svelte';
  import Equalizer from './Equalizer.svelte';
  import LyricSourceSettings from './LyricSourceSettings.svelte';
  import type { LyricSettings } from './lyrics-store';
  import type { Translate } from '../i18n';

  type AudioEngine = 'windows' | 'libmpv';
  type AudioEffects = {
    speed: number;
    pitch: number;
    reverb: 'off' | 'room' | 'hall';
    vocalRemoval?: boolean;
    loudnessNormalization?: boolean;
    loudnessTarget?: number;
    crossfadeSeconds?: number;
    silenceTrim?: boolean;
  };
  const defaults: AudioEffects = {
    speed: 1,
    pitch: 0,
    reverb: 'off',
    vocalRemoval: false,
    loudnessNormalization: false,
    crossfadeSeconds: 0,
    silenceTrim: false,
  };

  interface QueuePreferences {
    preventDuplicates: boolean;
    keepShuffle: boolean;
    shuffleEntireQueue: boolean;
  }

  interface Snapshot {
    queuePreferences: QueuePreferences;
    audioEffects: AudioEffects;
    [key: string]: any;
  }

  let {
    audioEngine,
    engineBusy = false,
    changeAudioEngine,
    engineError = '',
    audioTransport = '',
    autoplay = false,
    setAutoplay,
    playback,
    control,
    busy = false,
    lyricSettings,
    changeLyricSettings,
    blockedArtists,
    changeBlockedArtists,
    translate: t,
  }: {
    audioEngine: { engine: AudioEngine; mpvAvailable: boolean } | null;
    engineBusy?: boolean;
    changeAudioEngine: (engine: AudioEngine) => void;
    engineError?: string;
    audioTransport?: string;
    autoplay?: boolean;
    setAutoplay: (value: boolean) => void;
    playback: Snapshot;
    control: (command: any) => Promise<any>;
    busy?: boolean;
    lyricSettings: LyricSettings;
    changeLyricSettings: (settings: LyricSettings) => void;
    blockedArtists: string[];
    changeBlockedArtists: (names: string[]) => void;
    translate: Translate;
  } = $props();

  const effects = $derived(playback.audioEffects ?? defaults);
  const effectsDisabled = $derived(busy || audioEngine?.engine !== 'libmpv' || (!!audioTransport && audioTransport !== 'idle' && !audioTransport.startsWith('libmpv')));
  const setEffects = (patch: Partial<AudioEffects>) => control({ type: 'audio_effects', value: { ...effects, ...patch } });
  let artist = $state('');
  type AlarmCfg = { enabled: boolean; time: string; daily: boolean; source: string };
  let alarm = $state<AlarmCfg>((() => {
    try {
      const parsed = JSON.parse(localStorage.getItem('next-music-alarm') ?? 'null');
      if (parsed && typeof parsed.time === 'string') {
        return { enabled: Boolean(parsed.enabled), time: parsed.time, daily: parsed.daily !== false, source: parsed.source || 'favorites' };
      }
    } catch {}
    return { enabled: false, time: '07:30', daily: true, source: 'favorites' };
  })());
  let localPlaylistChoices = $state<{ id: string; name: string }[]>((() => {
    try {
      const parsed = JSON.parse(localStorage.getItem('desktop-local-playlists') ?? '[]');
      return Array.isArray(parsed) ? parsed.filter((p): p is { id: string; name: string } => typeof p?.id === 'string' && typeof p?.name === 'string') : [];
    } catch { return []; }
  })());

  function saveAlarm(next: AlarmCfg) {
    alarm = next;
    try { localStorage.setItem('next-music-alarm', JSON.stringify(next)); } catch {}
  }

  type KaraokeStatus = {
    modelTier: string;
    modelInstalled: boolean;
    modelBytes: number;
    cacheLimitMb: number;
    cacheBytes: number;
    processor: string;
    preferredGpu?: string;
    statusText: string;
  };
  let karaoke = $state<KaraokeStatus & { vocalMix?: number }>({
    modelTier: 'inst_hq5',
    modelInstalled: false,
    modelBytes: 0,
    cacheLimitMb: 2048,
    cacheBytes: 0,
    processor: 'auto',
    preferredGpu: '',
    statusText: '本次会话尚未启用',
    vocalMix: 0,
  });
  let karaokeBusy = $state(false);
  let karaokeMsg = $state('');

  let sponsorBlockEnabled = $state((() => {
    try { return localStorage.getItem('next-sponsorblock') !== '0'; } catch { return true; }
  })());
  function toggleSponsorBlock(val: boolean) {
    sponsorBlockEnabled = val;
    try { localStorage.setItem('next-sponsorblock', val ? '1' : '0'); } catch {}
    window.dispatchEvent(new Event('ytm-sponsorblock-changed'));
  }

  let audioDevices = $state<{ name: string; description: string }[]>([
    { name: 'auto', description: '系统默认输出设备' },
  ]);
  let audioOutput = $state<{ device: string; exclusive: boolean }>({
    device: 'auto',
    exclusive: false,
  });
  let audioOutBusy = $state(false);
  let streamMode = $state('auto');
  let audioError = $state('');
  async function saveQuality(mode: string) {
    if (audioOutBusy) return;
    audioOutBusy = true;
    audioError = '';
    try { await invoke('set_stream_mode', { mode }); streamMode = mode; }
    catch (e) { audioError = String(e); }
    finally { audioOutBusy = false; }
  }

  async function refreshAudioOutput() {
    if (!isTauri()) return;
    try {
      const [devs, cur] = await Promise.all([
        invoke<{ name: string; description: string }[]>('list_audio_devices'),
        invoke<{ device: string; exclusive: boolean }>('get_audio_output'),
      ]);
      if (Array.isArray(devs) && devs.length) audioDevices = devs;
      if (cur) audioOutput = cur;
    } catch {}
  }

  async function saveAudioOutput(device: string, exclusive: boolean) {
    if (!isTauri() || audioOutBusy) return;
    audioOutBusy = true;
    try {
      audioOutput = await invoke<{ device: string; exclusive: boolean }>('set_audio_output', {
        device,
        exclusive,
      });
      audioError = '';
    } catch (e) { audioError = String(e); } finally {
      audioOutBusy = false;
    }
  }

  function formatKaraokeBytes(bytes: number): string {
    if (!Number.isFinite(bytes) || bytes <= 0) return '0 KB';
    const mb = bytes / (1024 * 1024);
    if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
    return mb >= 1 ? `${mb.toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
  }

  async function refreshKaraoke() {
    if (!isTauri()) return;
    try { karaoke = await invoke<KaraokeStatus>('karaoke_status'); } catch {}
  }

  async function saveKaraoke(nextTier = karaoke.modelTier, nextLimit = karaoke.cacheLimitMb, nextProc = karaoke.processor, nextMix = karaoke.vocalMix ?? 0) {
    if (!isTauri()) return;
    karaokeMsg = '';
    try {
      karaoke = await invoke<KaraokeStatus & { vocalMix?: number }>('karaoke_save_config', {
        modelTier: nextTier,
        cacheLimitMb: nextLimit,
        processor: nextProc,
        vocalMix: nextMix,
      });
    } catch (e) { karaokeMsg = String(e); }
  }

  async function downloadKaraokeModel() {
    if (!isTauri() || karaokeBusy) return;
    karaokeBusy = true;
    karaokeMsg = '';
    try {
      karaoke = await invoke<KaraokeStatus & { vocalMix?: number }>('karaoke_download_model');
      karaokeMsg = 'AI 人声分离模型下载完成。';
    } catch (e) {
      karaokeMsg = String(e);
    } finally {
      karaokeBusy = false;
    }
  }

  async function clearKaraokeCache() {
    if (!isTauri() || karaokeBusy) return;
    karaokeBusy = true;
    karaokeMsg = '';
    try {
      karaoke = await invoke<KaraokeStatus & { vocalMix?: number }>('karaoke_clear_cache');
    } catch (e) {
      karaokeMsg = String(e);
    } finally {
      karaokeBusy = false;
    }
  }

  onMount(() => {
    void refreshKaraoke();
    void refreshAudioOutput();
    if (isTauri()) void invoke<string>('stream_mode').then(v => streamMode = v).catch(() => {});
  });
  function blockArtist(event: SubmitEvent) {
    event.preventDefault();
    const name = artist.trim();
    if (!name || blockedArtists.length >= 100) return;
    changeBlockedArtists([...blockedArtists, name]);
    artist = '';
  }
  let priorities = $state<{name: string; weight: number | undefined}[]>([]);
  let channelReady = $state(false);
  let savingChannels = $state(false);
  let channelError = $state('');
  let savedChannels = $state('');
  const channelText = $derived(priorities.filter(row => row.name.trim()).map(row => row.name.trim() + '=' + row.weight).join('\n'));

  onMount(() => {
    if (!isTauri()) return;
    void invoke<string>('youtube_channel_weights', {value: null}).then(text => {
      priorities = text.split(/\r?\n/).filter(line => line.trim()).map(line => {
        const pos = line.lastIndexOf('=');
        return pos < 0 ? {name: line.trim(), weight: 40} :
          {name: line.slice(0,pos).trim(), weight: Number(line.slice(pos+1))};
      });
      savedChannels = channelText;
      channelReady = true;
    }).catch(err => channelError = String(err));
  });
  async function saveChannels(event: SubmitEvent) {
    event.preventDefault();
    savingChannels = true;
    channelError = '';
    try {
      savedChannels = await invoke<string>('youtube_channel_weights', {value: channelText});
      priorities = priorities.filter(row => row.name.trim());
    } catch (err) { channelError = String(err); }
    finally { savingChannels = false; }
  }
</script>

<div class="playback-settings-container">
  {#if audioError}<p role="alert">{audioError}</p>{/if}
  <div class="settings-group">
    <label class="setting-row">
      <span><strong>{t('在线音质')}</strong><small>{t('从下一次加载的串流生效，自动模式会在连续加载缓慢时降低码率。')}</small></span>
      <select class="speed-select" value={streamMode} disabled={audioOutBusy} onchange={e => void saveQuality(e.currentTarget.value)}>
        <option value="auto">{t('自动')}</option>
        <option value="high">{t('最高可用')}</option>
        <option value="balanced">{t('均衡')} · 160 kbps</option>
        <option value="data">{t('省流量')} · 80 kbps</option>
      </select>
    </label>
  </div>
  <div class="settings-group">
    <label class="setting-row">
      <span>
        <strong>{t('自动播放相似歌曲')}</strong>
        <small>{t('待播清单播放完毕时，自动推荐并连续播放相似风格的曲目。')}</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={autoplay}
        onchange={e => setAutoplay(e.currentTarget.checked)}
      />
    </label>

    <label class="setting-row">
      <span><strong>{t('播放速度')}</strong><small>{t('使用 libmpv 时调整速度并保留原音高。')}</small></span>
      <select class="speed-select" aria-label={t('播放速度')} value={effects.speed} disabled={effectsDisabled}
        onchange={e => setEffects({ speed: Number(e.currentTarget.value) })}>
        {#each [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2] as speed}
          <option value={speed}>{speed}×</option>
        {/each}
      </select>
    </label>
    <label class="setting-row">
      <span><strong>{t('音高')}</strong><small>{t('以半音为单位调整。播放速度保持当前值。')}</small></span>
      <select class="speed-select" aria-label={t('音高')} value={effects.pitch} disabled={effectsDisabled}
        onchange={e => setEffects({ pitch: Number(e.currentTarget.value) })}>
        {#each Array.from({length:25}, (_, i) => i - 12) as pitch}
          <option value={pitch}>{pitch > 0 ? '+' : ''}{pitch}</option>
        {/each}
      </select>
    </label>
    <label class="setting-row">
      <span><strong>{t('空间音效')}</strong><small>{t('为音乐添加房间或大厅混响。')}</small></span>
      <select class="speed-select" aria-label={t('空间音效')} value={effects.reverb} disabled={effectsDisabled}
        onchange={e => setEffects({ reverb: e.currentTarget.value as AudioEffects['reverb'] })}>
        <option value="off">{t('关闭')}</option><option value="room">{t('房间')}</option><option value="hall">{t('大厅')}</option>
      </select>
    </label>
    <label class="setting-row">
      <span><strong>{t('卡拉 OK · 人声消除')}</strong><small>{t('削弱歌曲人声保留伴奏，适合跟唱（需使用 libmpv 引擎）。')}</small></span>
      <input
        type="checkbox"
        role="switch"
        disabled={effectsDisabled}
        checked={Boolean(effects.vocalRemoval)}
        onchange={e => setEffects({ vocalRemoval: e.currentTarget.checked })}
      />
    </label>
    <label class="setting-row">
      <span><strong>{t('响度均衡 (EBU R128)')}</strong><small>{t('自动平衡不同歌曲与专辑的播放音量大小。')}</small></span>
      <input
        type="checkbox"
        role="switch"
        disabled={effectsDisabled}
        checked={Boolean(effects.loudnessNormalization)}
        onchange={e => setEffects({ loudnessNormalization: e.currentTarget.checked })}
      />
    </label>
    <label class="setting-row">
      <span><strong>{t('目标响度')}</strong></span>
      <select class="speed-select" value={effects.loudnessTarget ?? -14} disabled={effectsDisabled || !effects.loudnessNormalization} onchange={e => setEffects({loudnessTarget: Number(e.currentTarget.value)})}>
        {#each [-14,-16,-18] as level}<option value={level}>{level} LUFS</option>{/each}
      </select>
    </label>
    <label class="setting-row">
      <span><strong>{t('交叉淡入淡出切歌 (Crossfade)')}</strong><small>{t('曲目结尾平滑混音过渡到下一首。')}</small></span>
      <select class="speed-select" aria-label={t('交叉淡入淡出')} value={effects.crossfadeSeconds ?? 0} disabled={busy}
        onchange={e => setEffects({ crossfadeSeconds: Number(e.currentTarget.value) })}>
        {#each [0, 2, 4, 6, 8, 10, 12] as secs}
          <option value={secs}>{secs === 0 ? t('关闭') : t(`${secs} 秒`)}</option>
        {/each}
      </select>
    </label>
    <label class="setting-row">
      <span><strong>{t('SponsorBlock 跳过 MV 非音乐片段')}</strong><small>{t('自动跳过 MV 冗长前奏、口白、赞助与片尾静默。')}</small></span>
      <input
        type="checkbox"
        role="switch"
        checked={sponsorBlockEnabled}
        onchange={e => toggleSponsorBlock(e.currentTarget.checked)}
      />
    </label>
    <label class="setting-row">
      <span><strong>{t('首尾静音裁剪（真无缝衔接）')}</strong><small>{t('自动检测并跳过曲目开头空白静音（需使用 libmpv 引擎）。')}</small></span>
      <input
        type="checkbox"
        role="switch"
        disabled={effectsDisabled}
        checked={Boolean(effects.silenceTrim)}
        onchange={e => setEffects({ silenceTrim: e.currentTarget.checked })}
      />
    </label>
    <label class="setting-row">
      <span><strong>{t('指定音频输出声卡')}</strong><small>{t('独立指定音乐输出设备，游戏走音箱、音乐走耳机互不干扰（libmpv WASAPI）。')}</small></span>
      <select
        class="speed-select"
        aria-label={t('指定音频输出声卡')}
        value={audioOutput.device}
        disabled={audioOutBusy || audioEngine?.engine !== 'libmpv'}
        onchange={e => void saveAudioOutput(e.currentTarget.value, audioOutput.exclusive)}
      >
        {#each audioDevices as dev (dev.name)}
          <option value={dev.name}>{dev.name === 'auto' ? t('系统默认输出设备') : (dev.description || dev.name)}</option>
        {/each}
      </select>
    </label>
    <label class="setting-row">
      <span><strong>{t('WASAPI 独占直通模式')}</strong><small>{t('绕过 Windows 系统混音器直通声卡，降低失真（开启时其他软件可能无声）。')}</small></span>
      <input
        type="checkbox"
        role="switch"
        disabled={audioOutBusy || audioEngine?.engine !== 'libmpv'}
        checked={audioOutput.exclusive}
        onchange={e => void saveAudioOutput(audioOutput.device, e.currentTarget.checked)}
      />
    </label>
    <button class="setting-row" disabled={effectsDisabled} onclick={() => setEffects(defaults)}>{t('重置音效')}</button>

    <label class="setting-row">
      <span>
        <strong>{t('防止待播清單出現重複歌曲')}</strong>
        <small>{t('避免將當前待播清單中已存在的歌曲重複加入。')}</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        disabled={busy}
        checked={playback.queuePreferences?.preventDuplicates}
        onchange={e =>
          control({
            type: 'queue_preferences',
            value: { ...playback.queuePreferences, preventDuplicates: e.currentTarget.checked },
          })}
      />
    </label>



    <label class="setting-row">
      <span>
        <strong>{t('跨待播清單維持隨機播放狀態')}</strong>
        <small>{t('關閉時，隨機播放僅對當前隊列生效；當您開啟新專輯或播放清單時，將會恢復依序播放。')}</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        disabled={busy}
        checked={playback.queuePreferences?.keepShuffle}
        onchange={e =>
          control({
            type: 'queue_preferences',
            value: { ...playback.queuePreferences, keepShuffle: e.currentTarget.checked },
          })}
      />
    </label>

    <label class="setting-row">
      <span>
        <strong>{t('隨機播放整個待播清單')}</strong>
        <small>{t('隨機播放時，將透過「加入待播清單」手動加入的歌曲與播放清單混合；關閉時則會排在播放清單之後播放。「接著播放」一律享有最高優先級。')}</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        disabled={busy}
        checked={playback.queuePreferences?.shuffleEntireQueue}
        onchange={e => control({
          type: 'queue_preferences',
          value: { ...playback.queuePreferences, shuffleEntireQueue: e.currentTarget.checked },
        })}
      />
    </label>
  </div>

  {#if isTauri()}
    <form class="settings-group blocked-card" onsubmit={saveChannels}>
      <h3 class="settings-group-title">{t('YouTube 备用频道权重')}</h3>
      <p class="blocked-desc">{t('输入频道名称、@账号或频道 ID。权重越高，匹配的影片越优先。歌词影片额外加 300 分。')}</p>
      {#each priorities as row, i}
        <div class="artist-form channel-row">
          <input aria-label={t('频道')} placeholder="Channel / @handle / UC…" maxlength="120" disabled={savingChannels} bind:value={row.name} />
          <label>{t('权重')} <input type="number" min="0" max="100" step="1" required disabled={savingChannels} bind:value={row.weight} /></label>
          <button type="button" aria-label={t('删除') + ' ' + row.name} disabled={savingChannels} onclick={() => priorities.splice(i,1)}><X size={14}/></button>
        </div>
      {/each}
      <div class="artist-form">
        <button type="button" disabled={!channelReady || savingChannels || priorities.length >= 100}
          onclick={() => priorities.push({name:'',weight:40})}>+ {t('频道')}</button>
        <button type="submit" disabled={!channelReady || savingChannels || savedChannels === channelText}>{t('保存')}</button>
        {#if channelReady && !savingChannels && savedChannels === channelText && savedChannels}<small role="status">✓ {t('已保存')}</small>{/if}
      </div>
      {#if channelError}<small role="alert">{channelError}</small>{/if}
    </form>
  {/if}

  <div class="settings-group">
    <h3 class="settings-group-title">{t('屏蔽艺人')}</h3>
    <div class="blocked-card">
      <p class="blocked-desc">{t('屏蔽后，该艺人的歌曲会从搜索推荐、首页推荐和自动播放的候选中隐藏。')}</p>
      <form class="artist-form" onsubmit={blockArtist}>
        <input aria-label={t('艺人名称')} placeholder={t('输入完整艺人名称')} maxlength="100" bind:value={artist}/>
        <button type="submit" disabled={!artist.trim() || blockedArtists.length >= 100}>{t('添加')}</button>
      </form>
      <div class="artist-list">
        {#each blockedArtists as name, index (name)}
          <button aria-label={'取消屏蔽 ' + name} onclick={() => changeBlockedArtists(blockedArtists.filter((_, i) => i !== index))}>{name}<X size={14}/></button>
        {/each}
      </div>
    </div>
  </div>

  <!-- KARAOKE 实验性功能 -->
  <div class="settings-group">
    <h3 class="settings-group-title">KARAOKE <span class="exp-badge">{t('实验性功能')}</span></h3>
    <div class="karaoke-card">
      <div class="karaoke-row">
        <div>
          <strong>{t('AI 模型 (AI model)')}</strong>
          <small>{t('选择人声消除分离模型档位。下载一次即可离线运行。')}</small>
        </div>
        <select
          class="speed-select"
          value={karaoke.modelTier}
          disabled={karaokeBusy}
          onchange={e => void saveKaraoke(e.currentTarget.value, karaoke.cacheLimitMb, karaoke.processor)}
        >
          <option value="inst_hq5">{t('Inst HQ 5 · 推荐高精度伴奏 (56.3 MB)')}</option>
          <option value="voc_ft">{t('Voc FT · 精调深度人声消除 (63.7 MB)')}</option>
          <option value="standard">Standard · Inst HQ 3 (66.8 MB)</option>
          <option value="kim_vocal">{t('Kim Vocal 2 · 深度人声分离 (66.8 MB)')}</option>
          <option value="karaoke">{t('Karaoke 2 · 消主唱保留和声 (66.8 MB)')}</option>
          <option value="light">Light · Inst 1 (49.2 MB)</option>
        </select>
      </div>
      <div class="karaoke-sub-row">
        <small>{karaoke.modelInstalled ? t(`已安装 (${formatKaraokeBytes(karaoke.modelBytes)})`) : t('未安装 (Not installed)')}</small>
        <button class="karaoke-primary-btn" disabled={karaokeBusy} onclick={() => void downloadKaraokeModel()}>
          {t(karaokeBusy ? '下载中…' : karaoke.modelInstalled ? '重新下载' : '下载模型')}
        </button>
      </div>
      <div class="karaoke-row">
        <div>
          <strong>{t('默认导唱人声保留比例')} · {Math.round((karaoke.vocalMix ?? 0) * 100)}%</strong>
          <small>{t('0% 为纯伴奏，15%–30% 可保留轻柔原唱导唱方便跟唱。')}</small>
        </div>
        <input
          type="range"
          min="0"
          max="100"
          step="5"
          value={Math.round((karaoke.vocalMix ?? 0) * 100)}
          onchange={e => void saveKaraoke(karaoke.modelTier, karaoke.cacheLimitMb, karaoke.processor, Number(e.currentTarget.value) / 100)}
        />
      </div>

      <div class="karaoke-row">
        <div>
          <strong>{t('缓存容量上限 (Cache size limit)')}</strong>
          <small>{t('处理好的伴奏版本缓存在磁盘；超出上限时自动淘汰最早缓存。')}</small>
        </div>
        <select
          class="speed-select"
          value={String(karaoke.cacheLimitMb)}
          onchange={e => void saveKaraoke(karaoke.modelTier, Number(e.currentTarget.value), karaoke.processor)}
        >
          <option value="512">512 MB</option>
          <option value="1024">1 GB</option>
          <option value="2048">2 GB</option>
          <option value="5120">5 GB</option>
        </select>
      </div>

      <div class="karaoke-row">
        <div>
          <strong>{t('已用缓存空间 (Cache in use)')}</strong>
          <small>{t('已生成卡拉 OK 伴奏版本占用的磁盘空间。')}</small>
        </div>
        <div class="karaoke-inline">
          <small>{formatKaraokeBytes(karaoke.cacheBytes)}</small>
          <button class="karaoke-outline-btn" disabled={karaokeBusy || karaoke.cacheBytes === 0} onclick={() => void clearKaraokeCache()}>
            {t('清除缓存')}
          </button>
        </div>
      </div>

      <div class="karaoke-row">
        <div>
          <strong>{t('推理处理器 (Processor)')}</strong>
          <small>{t('默认优先使用 NVIDIA / AMD 独立显卡加速，无独显时自动回退核显或 CPU。')}{#if karaoke.preferredGpu} · {karaoke.preferredGpu}{/if}</small>
        </div>
        <select
          class="speed-select"
          value={karaoke.processor}
          onchange={e => void saveKaraoke(karaoke.modelTier, karaoke.cacheLimitMb, e.currentTarget.value)}
        >
          <option value="auto">{t('Auto (优先 NVIDIA / AMD 独显)')}</option>
          <option value="gpu">{t('GPU (DirectML 独显优先)')}</option>
          <option value="cpu">CPU</option>
        </select>
      </div>

      <div class="karaoke-row last">
        <div>
          <strong>{t('运行状态 (Status)')}</strong>
          <small>{t('当前卡拉 OK 模型运行设备或未启用原因。')}</small>
        </div>
        <small class="karaoke-status">{t(karaokeMsg || karaoke.statusText)}</small>
      </div>
    </div>
  </div>

  <!-- 音樂鬧鐘 -->
  <div class="settings-group">
    <h3 class="settings-group-title">{t('音乐闹钟')}</h3>
    <label class="setting-row">
      <span>
        <strong>{t('启用定时唤醒播放')}</strong>
        <small>{t('在指定时间自动开始播放选定歌单或收藏曲目（需保持应用在后台运行）。')}</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={alarm.enabled}
        onchange={e => saveAlarm({ ...alarm, enabled: e.currentTarget.checked })}
      />
    </label>
    {#if alarm.enabled}
      <div class="setting-row">
        <strong>{t('唤醒时间')}</strong>
        <input
          type="time"
          class="speed-select"
          value={alarm.time}
          onchange={e => saveAlarm({ ...alarm, time: e.currentTarget.value || '07:30' })}
        />
      </div>
      <label class="setting-row">
        <span><strong>{t('每天重复')}</strong><small>{t('关闭后仅触发一次。')}</small></span>
        <input
          type="checkbox"
          role="switch"
          checked={alarm.daily}
          onchange={e => saveAlarm({ ...alarm, daily: e.currentTarget.checked })}
        />
      </label>
      <label class="setting-row">
        <strong>{t('唤醒播放来源')}</strong>
        <select
          class="speed-select"
          value={alarm.source}
          onchange={e => saveAlarm({ ...alarm, source: e.currentTarget.value })}
        >
          <option value="favorites">{t('我喜欢的收藏')}</option>
          <option value="history">{t('最近常听记录')}</option>
          {#each localPlaylistChoices as pl (pl.id)}
            <option value={pl.id}>{t('本地歌单')} · {pl.name}</option>
          {/each}
        </select>
      </label>
    {/if}
  </div>

  <!-- 歌詞設定 -->
  <div class="settings-group">
    <h3 class="settings-group-title">{t('歌词')}</h3>
    <LyricSourceSettings settings={lyricSettings} onchange={changeLyricSettings} translate={t} />
  </div>

</div>

<style>
  .channel-row input[type="number"] { width: 80px; }
  .channel-row label { white-space: nowrap; }
  .channel-row > input { width: 0; }
  .channel-row button { display: grid; place-items: center; }
  .playback-settings-container { display:grid; gap:20px; }
  .settings-group { display:grid; gap:7px; }
  .settings-group-title { color:var(--muted); margin:0 0 2px; font-size:13px; }
  .blocked-card { background:var(--card); border-radius:12px; padding:12px; }
  .blocked-desc { margin:0 0 10px; color:var(--muted); }
  .artist-form,.artist-list { display:flex; flex-wrap:wrap; align-items:center; gap:8px; }
  .artist-form > input { flex:1; min-width:min(180px,100%); }
  .speed-select,.artist-form input,.artist-form button,.artist-list button {
    background:var(--card); color:var(--ink); padding:6px 10px; min-height:34px;
    border-radius:9px; border:1px solid var(--border);
  }
  .artist-list button { display:inline-flex; align-items:center; gap:6px; margin-top:8px; }
  .exp-badge { display: inline-block; margin-left: 6px; padding: 1px 8px; border-radius: 999px; font-size: 11px; background: color-mix(in srgb, var(--accent) 18%, var(--card)); color: var(--accent); }
  .karaoke-card { background: var(--card); border: 1px solid var(--border); border-radius: 12px; padding: 6px 14px; display: flex; flex-direction: column; }
  .karaoke-row { display: flex; align-items: center; justify-content: space-between; gap: 14px; padding: 12px 0; border-bottom: 1px solid var(--border); }
  .karaoke-row.last { border-bottom: none; }
  .karaoke-row strong { display: block; font-size: 13px; }
  .karaoke-row small { display: block; font-size: 11.5px; color: var(--muted); margin-top: 2px; }
  .karaoke-sub-row { display: flex; align-items: center; justify-content: space-between; padding: 0 0 12px; border-bottom: 1px solid var(--border); }
  .karaoke-sub-row small { font-size: 12px; color: var(--muted); }
  .karaoke-inline { display: flex; align-items: center; gap: 10px; }
  .karaoke-primary-btn { padding: 6px 16px; border-radius: 999px; background: var(--accent); color: var(--on-accent); font-weight: 600; font-size: 12px; border: none; cursor: pointer; }
  .karaoke-outline-btn { padding: 6px 14px; border-radius: 999px; background: transparent; color: var(--ink); border: 1px solid var(--border); font-size: 12px; cursor: pointer; }
  .karaoke-status { text-align: right; color: var(--ink); }
</style>
