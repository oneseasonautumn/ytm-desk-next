use base64::{Engine, engine::general_purpose::{STANDARD, URL_SAFE}};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

const CREATE_URL: &str = "https://www.youtube.com/api/jnn/v1/Create";
const GENERATE_IT_URL: &str = "https://www.youtube.com/api/jnn/v1/GenerateIT";
const GOOGLE_API_KEY: &str = "AIzaSyDyT5W0Jh49F30Pqqtyfdf7pDLFKLJoAnw";
const REQUEST_KEY: &str = "O43z0dpjhgX20SCx4KAo";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const STREAM_ENGINE_HTML: &str = r#"<!DOCTYPE html>
<html lang="en"><head><title></title><script>
function loadBotGuard(challengeData) {
  this.vm = this[challengeData.globalName];
  this.program = challengeData.program;
  this.vmFunctions = {};
  if (!this.vm || !this.vm.a) throw new Error('BotGuard VM unavailable');
  const cb = function (asyncFn) { this.vmFunctions = { asyncSnapshotFunction: asyncFn }; };
  this.vm.a(this.program, cb, true, this.userInteractionElement, function () {}, [[], []]);
  return new Promise(function (resolve, reject) {
    let i = 0;
    const id = setInterval(function () {
      if (this.vmFunctions && this.vmFunctions.asyncSnapshotFunction) {
        clearInterval(id);
        resolve(this);
      } else if (++i >= 8000) {
        clearInterval(id);
        reject('asyncSnapshotFunction timeout');
      }
    }, 1);
  });
}
function runBotGuard(challengeData) {
  const code = challengeData.interpreterJavascript.privateDoNotAccessOrElseSafeScriptWrappedValue;
  if (!code) throw new Error('Missing BotGuard VM');
  new Function(code)();
  const webPoSignalOutput = [];
  return loadBotGuard({ globalName: challengeData.globalName, globalObj: this, program: challengeData.program })
    .then(function (bg) {
      return new Promise(function (resolve, reject) {
        if (!bg.vmFunctions.asyncSnapshotFunction) return reject('No snapshot fn');
        bg.vmFunctions.asyncSnapshotFunction(resolve, [undefined, undefined, webPoSignalOutput, undefined]);
      });
    })
    .then(function (resp) {
      window.webPoSignalOutput = webPoSignalOutput;
      return { botguardResponse: resp };
    });
}
window.__ytmStartBg = function (challengeJson) {
  window.__ytmBgStatus = 'pending';
  window.__ytmBgResp = '';
  try {
    runBotGuard(challengeJson).then(function (r) {
      window.__ytmBgResp = r.botguardResponse || '';
      window.__ytmBgStatus = window.__ytmBgResp ? 'ready' : 'error';
    }, function (e) {
      window.__ytmBgStatus = 'error';
      window.__ytmBgErr = String(e);
    });
  } catch (e) {
    window.__ytmBgStatus = 'error';
    window.__ytmBgErr = String(e);
  }
};
window.__ytmInitMinter = function (itBytes) {
  try {
    window.poMinter = window.webPoSignalOutput[0](new Uint8Array(itBytes));
    return typeof window.poMinter === 'function';
  } catch (e) {
    return false;
  }
};
window.__ytmMint = function (idBytes) {
  try {
    if (typeof window.poMinter !== 'function') return '';
    const t = window.poMinter(new Uint8Array(idBytes));
    if (!(t instanceof Uint8Array)) return '';
    return Array.from(t).join(',');
  } catch (e) {
    return '';
  }
};
window.__ytmMintB64Url = function (text) {
  try {
    if (typeof window.poMinter !== 'function') return '';
    const enc = new TextEncoder().encode(text);
    const t = window.poMinter(enc);
    if (!(t instanceof Uint8Array)) return '';
    let bin = '';
    for (let i = 0; i < t.length; i++) bin += String.fromCharCode(t[i]);
    return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_');
  } catch (e) {
    return '';
  }
};
window.__ytmGetCookie = function (name) {
  const parts = (document.cookie || '').split(';');
  for (const p of parts) {
    const idx = p.indexOf('=');
    if (idx > 0 && p.slice(0, idx).trim() === name) return p.slice(idx + 1).trim();
  }
  return '';
};
window.__ytmAuthHeader = async function () {
  const origin = 'https://music.youtube.com';
  const sapisid = window.__ytmGetCookie('__Secure-3PAPISID') || window.__ytmGetCookie('SAPISID');
  if (!sapisid) return '';
  const ts = Math.floor(Date.now() / 1000);
  const data = new TextEncoder().encode(ts + ' ' + sapisid + ' ' + origin);
  const digest = await crypto.subtle.digest('SHA-1', data);
  const hex = Array.from(new Uint8Array(digest)).map(b => b.toString(16).padStart(2, '0')).join('');
  return 'SAPISIDHASH ' + ts + '_' + hex + ' SAPISID1PHASH ' + ts + '_' + hex + ' SAPISID3PHASH ' + ts + '_' + hex;
};
window.__ytmRes = Object.create(null);
window.__ytmSolveCipherUrl = function (rawFormat, videoPot) {
  let finalUrl = rawFormat.url || '';
  if (!finalUrl && rawFormat.signatureCipher) {
    const qp = new URLSearchParams(rawFormat.signatureCipher);
    const s = qp.get('s');
    const sp = qp.get('sp') || 'signature';
    const base = qp.get('url');
    if (s && base && typeof window._cipherSigFunc === 'function') {
      const solved = window._cipherSigFunc(s);
      if (solved) {
        const u = new URL(base);
        u.searchParams.set(sp, solved);
        finalUrl = u.toString();
      }
    }
  }
  if (!finalUrl) return '';
  try {
    const u = new URL(finalUrl);
    const nVal = u.searchParams.get('n');
    if (nVal && typeof window._nTransformFunc === 'function') {
      const solvedN = window._nTransformFunc(nVal);
      if (solvedN && solvedN !== nVal) u.searchParams.set('n', solvedN);
    }
    if (videoPot) u.searchParams.set('pot', videoPot);
    return u.toString();
  } catch (e) {
    return finalUrl;
  }
};
window.__ytmResolveTrack = function (reqId, videoId, sts, visitorData, sessionPot) {
  (async function () {
    try {
      const auth = await window.__ytmAuthHeader();
      const videoPot = window.__ytmMintB64Url(videoId) || '';
      const headers = {
        'Content-Type': 'application/json',
        'X-Origin': 'https://music.youtube.com',
        'X-YouTube-Client-Name': '67',
        'X-YouTube-Client-Version': '1.20251119.01.00',
      };
      if (auth) headers['Authorization'] = auth;
      if (visitorData) headers['X-Goog-Visitor-Id'] = visitorData;
      const body = {
        context: {
          client: {
            clientName: 'WEB_REMIX',
            clientVersion: '1.20251119.01.00',
            hl: 'en',
            gl: 'US',
            ...(visitorData ? { visitorData } : {}),
          },
        },
        videoId,
        playbackContext: {
          contentPlaybackContext: {
            html5Preference: 'HTML5_PREF_WANTS',
            signatureTimestamp: sts,
          },
        },
        ...(sessionPot ? { serviceIntegrityDimensions: { poToken: sessionPot } } : {}),
      };
      const resp = await fetch('https://music.youtube.com/youtubei/v1/player?prettyPrint=false', {
        method: 'POST',
        credentials: 'include',
        headers,
        body: JSON.stringify(body),
      });
      if (!resp.ok) {
        window.__ytmRes[reqId] = { ok: false, err: 'HTTP ' + resp.status };
        return;
      }
      const data = await resp.json();
      const status = data?.playabilityStatus?.status || '';
      const isLive = !!data?.videoDetails?.isLive;
      const hlsManifestUrl = data?.streamingData?.hlsManifestUrl || '';
      if (status !== 'OK' && !isLive) {
        window.__ytmRes[reqId] = { ok: false, err: status + ' ' + (data?.playabilityStatus?.reason || ''), signedIn: !!auth };
        return;
      }
      const rawFormats = Array.isArray(data?.streamingData?.adaptiveFormats) ? data.streamingData.adaptiveFormats : [];
      const formats = [];
      for (const f of rawFormats) {
        const mime = String(f.mimeType || '');
        if (!mime.startsWith('audio/')) continue;
        if (f.isDrc === true) continue;
        if (f.audioTrack && f.audioTrack.audioIsDefault === false) continue;
        const solvedUrl = window.__ytmSolveCipherUrl(f, videoPot);
        if (!solvedUrl) continue;
        formats.push({
          url: solvedUrl,
          mimeType: mime,
          itag: f.itag,
          bitrate: f.bitrate,
          averageBitrate: f.averageBitrate,
          audioSampleRate: f.audioSampleRate,
          audioChannels: f.audioChannels,
          audioQuality: f.audioQuality,
          contentLength: f.contentLength,
        });
      }
      window.__ytmRes[reqId] = {
        ok: true,
        signedIn: !!auth,
        hasPot: !!videoPot,
        isLive,
        hlsManifestUrl,
        formats,
      };
    } catch (e) {
      window.__ytmRes[reqId] = { ok: false, err: String(e) };
    }
  })();
};
</script></head><body></body></html>"#;

#[derive(Clone, Debug)]
pub(crate) struct PoTokens {
    pub(crate) session: String,
    pub(crate) video: String,
}

#[derive(Default)]
struct EngineState {
    session: Option<Session>,
    failed_until: Option<Instant>,
    loaded_player_id: String,
    video_tokens: HashMap<String, (Instant, String)>,
}

#[derive(Clone)]
struct Session {
    visitor: String,
    token: String,
    expires_at: Instant,
    scope: Option<[u8; 32]>,
    restored: bool,
}

impl Session {
    fn is_live(&self) -> bool {
        self.expires_at > Instant::now()
    }
}

static STATE: OnceLock<Mutex<EngineState>> = OnceLock::new();
static BOOT_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static REQ_SEQ: AtomicU64 = AtomicU64::new(1);

fn state() -> &'static Mutex<EngineState> {
    STATE.get_or_init(|| Mutex::new(EngineState::default()))
}

fn boot_lock() -> &'static Mutex<()> {
    BOOT_LOCK.get_or_init(|| Mutex::new(()))
}

pub(crate) fn clear_session(app: &AppHandle) {
    let Ok(_boot) = boot_lock().lock() else { return };
    crate::playback_proof::clear(app);
    if let Ok(mut current) = state().lock() {
        *current = EngineState::default();
    }
}

fn youtube_base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut norm = s.replace('-', "+").replace('_', "/").replace('.', "=");
    while !norm.len().is_multiple_of(4) {
        norm.push('=');
    }
    STANDARD.decode(norm.as_bytes()).ok()
}

fn parse_challenge(raw: &str) -> Option<Value> {
    let scrambled: Value = serde_json::from_str(raw).ok()?;
    let data = if let Some(s) = scrambled.get(1).and_then(Value::as_str) {
        let bytes: Vec<u8> = youtube_base64_decode(s)?
            .into_iter()
            .map(|b| b.wrapping_add(97))
            .collect();
        serde_json::from_slice::<Value>(&bytes).ok()?
    } else {
        scrambled.get(0)?.clone()
    };
    let text = |i: usize| data.get(i).and_then(Value::as_str).unwrap_or_default();
    let first_text = |i: usize| {
        data.get(i)?
            .as_array()?
            .iter()
            .find_map(Value::as_str)
    };
    Some(json!({
        "messageId": text(0),
        "interpreterJavascript": {
            "privateDoNotAccessOrElseSafeScriptWrappedValue": first_text(1).unwrap_or_default(),
            "privateDoNotAccessOrElseTrustedResourceUrlWrappedValue": first_text(2).unwrap_or_default(),
        },
        "interpreterHash": text(3),
        "program": text(4),
        "globalName": text(5),
        "clientExperimentsStateBlob": text(7),
    }))
}

fn eval_json(win: &tauri::WebviewWindow, js: &str, timeout: Duration) -> Option<Value> {
    let (tx, rx) = mpsc::channel();
    win.eval_with_callback(js, move |raw| {
        let _ = tx.send(raw);
    })
    .ok()?;
    let raw = rx.recv_timeout(timeout).ok()?;
    serde_json::from_str(&raw).ok()
}

fn mint_in_window(win: &tauri::WebviewWindow, identifier: &str) -> Option<String> {
    let id_bytes: Vec<u8> = identifier.as_bytes().to_vec();
    let arr_json = serde_json::to_string(&id_bytes).ok()?;
    let js = format!("window.__ytmMint({arr_json})");
    let val = eval_json(win, &js, Duration::from_secs(2))?;
    let csv = val.as_str()?.trim();
    if csv.is_empty() {
        return None;
    }
    let bytes: Option<Vec<u8>> = csv
        .split(',')
        .map(|part| part.trim().parse::<u8>().ok())
        .collect();
    Some(URL_SAFE.encode(bytes?))
}

pub(crate) fn warm_async(app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(350));
        let _ = ensure_engine_ready(&app, false);
    });
}

fn active_session(app: &AppHandle, player_id: &str) -> Option<(tauri::WebviewWindow, Session)> {
    let session = {
        let current = state().lock().ok()?;
        current.session.as_ref()
            .filter(|session| current.loaded_player_id == player_id && session.is_live())?
            .clone()
    };
    let window = app.get_webview_window("botguard-minter")?;
    if let Some(scope) = session.scope {
        if crate::playback_proof::scope(&window) != Some(scope) {
            return None;
        }
    }
    Some((window, session))
}

fn ensure_engine_ready(
    app: &AppHandle,
    refresh_restored: bool,
) -> Option<(tauri::WebviewWindow, Session, crate::cipher::PlayerConfig)> {
    let cipher_http = crate::cipher::cipher_agent();
    let cfg = match crate::cipher::cached_player_config()
        .or_else(|| crate::cipher::current_player_config_with_app(Some(app), &cipher_http))
    {
        Some(c) => c,
        None => {
            crate::logger::log_event(
                app,
                "stream_engine.error",
                json!({ "stage": "cfg", "err": "failed to load player config" }),
            );
            return None;
        }
    };

    if !refresh_restored {
        if let Some((win, session)) = active_session(app, &cfg.player_id) {
            return Some((win, session, cfg));
        }
    }

    let _boot = boot_lock().lock().ok()?;
    if let Some((win, session)) = active_session(app, &cfg.player_id) {
        if !refresh_restored || !session.restored {
            return Some((win, session, cfg));
        }
        crate::playback_proof::clear(app);
        let started = Instant::now();
        let session = renew_session(app, &cipher_http, &win);
        set_session(&cfg.player_id, &session)?;
        crate::logger::log_event(app, "stream_engine.session_refresh", json!({
            "hasPoToken": !session.token.is_empty(),
            "elapsedMs": started.elapsed().as_millis() as u64,
        }));
        return Some((win, session, cfg));
    }

    if state().lock().ok()?.failed_until.is_some_and(|u| Instant::now() < u) {
        return None;
    }
    match bootstrap_engine(app, &cipher_http, &cfg, refresh_restored) {
        Some((win, session)) => Some((win, session, cfg)),
        None => {
            if let Ok(mut g) = state().lock() {
                g.failed_until = Some(Instant::now() + Duration::from_secs(30));
            }
            None
        }
    }
}

fn set_session(player_id: &str, session: &Session) -> Option<()> {
    let mut current = state().lock().ok()?;
    *current = EngineState {
        session: Some(session.clone()),
        loaded_player_id: player_id.to_owned(),
        ..EngineState::default()
    };
    Some(())
}

fn renew_session(app: &AppHandle, agent: &ureq::Agent, win: &tauri::WebviewWindow) -> Session {
    let scope = crate::playback_proof::scope(win);
    let visitor = crate::audio_source::warm_visitor_data();
    let (token, seconds) = bootstrap_botguard_in_window(agent, win, &visitor)
        .unwrap_or_else(|| (String::new(), 60));
    let scope = scope.filter(|scope| crate::playback_proof::scope(win) == Some(*scope));
    if let Some(scope) = scope {
        crate::playback_proof::save(app, scope, &visitor, &token, seconds);
    }
    Session {
        visitor,
        token,
        expires_at: Instant::now() + Duration::from_secs(seconds),
        scope,
        restored: false,
    }
}

fn bootstrap_engine(
    app: &AppHandle,
    agent: &ureq::Agent,
    cfg: &crate::cipher::PlayerConfig,
    refresh_restored: bool,
) -> Option<(tauri::WebviewWindow, Session)> {
    let started = Instant::now();
    let Some(browser_js) = crate::cipher::patched_browser_script(app, cfg) else {
        crate::logger::log_event(
            app,
            "stream_engine.error",
            json!({ "stage": "browser_js", "playerId": cfg.player_id }),
        );
        return None;
    };

    if let Some(old) = app.get_webview_window("botguard-minter") {
        let _ = old.close();
        std::thread::sleep(Duration::from_millis(60));
    }
    let data_dir = match app.path().app_local_data_dir() {
        Ok(d) => d.join("music-account"),
        Err(e) => {
            crate::logger::log_event(
                app,
                "stream_engine.error",
                json!({ "stage": "data_dir", "err": e.to_string() }),
            );
            return None;
        }
    };
    let win = match WebviewWindowBuilder::new(
        app,
        "botguard-minter",
        WebviewUrl::External("https://music.youtube.com/robots.txt".parse().unwrap()),
    )
    .visible(false)
    .focused(false)
    .data_directory(data_dir)
    .on_navigation(|u| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h == "music.youtube.com" || h == "www.youtube.com" || h.ends_with(".youtube.com"))
    })
    .build()
    {
        Ok(w) => w,
        Err(e) => {
            crate::logger::log_event(
                app,
                "stream_engine.error",
                json!({ "stage": "webview_build", "err": e.to_string() }),
            );
            return None;
        }
    };

    let ready_deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < ready_deadline {
        if let Some(v) = eval_json(&win, "location.origin === 'https://music.youtube.com' && document.readyState", Duration::from_secs(1)) {
            if v.as_str().is_some_and(|s| s == "complete" || s == "interactive") {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let inject_html = format!(
        "(() => {{ document.open(); document.write({}); document.close(); }})();",
        serde_json::to_string(STREAM_ENGINE_HTML).ok()?
    );
    if let Err(e) = win.eval(&inject_html) {
        crate::logger::log_event(
            app,
            "stream_engine.error",
            json!({ "stage": "eval_html", "err": e.to_string() }),
        );
        return None;
    }
    std::thread::sleep(Duration::from_millis(50));

    // Load Faraday patched YouTube player JS ONCE into V8 (0.2ms decipher on every future song!)
    if let Err(e) = win.eval(&browser_js) {
        crate::logger::log_event(
            app,
            "stream_engine.error",
            json!({ "stage": "eval_player_js", "err": e.to_string() }),
        );
        return None;
    }
    let probe = eval_json(
        &win,
        "({ n: typeof window._nTransformFunc === 'function' ? window._nTransformFunc('KdrqFlzJXl9EcCwlmEy') : '', sig: typeof window._cipherSigFunc, err: window.__ytmPlayerErr || '', hasSapisid: Boolean(window.__ytmGetCookie && (window.__ytmGetCookie('__Secure-3PAPISID') || window.__ytmGetCookie('SAPISID'))) })",
        Duration::from_secs(3),
    );
    let n_val = probe
        .as_ref()
        .and_then(|v| v["n"].as_str())
        .unwrap_or_default();
    let has_sapisid = probe
        .as_ref()
        .and_then(|v| v["hasSapisid"].as_bool())
        .unwrap_or(false);
    if n_val.len() < 5 || n_val == "KdrqFlzJXl9EcCwlmEy" {
        crate::logger::log_event(
            app,
            "stream_engine.error",
            json!({
                "stage": "n_probe",
                "probe": probe,
                "elapsedMs": started.elapsed().as_millis() as u64,
            }),
        );
        return None;
    }

    let restored = (!refresh_restored)
        .then(|| crate::playback_proof::scope(&win))
        .flatten()
        .and_then(|scope| {
            let (visitor, token, seconds) = crate::playback_proof::load(app, &scope)?;
            Some(Session {
                visitor,
                token,
                expires_at: Instant::now() + Duration::from_secs(seconds),
                scope: Some(scope),
                restored: true,
            })
        });
    let session = restored.unwrap_or_else(|| {
        crate::playback_proof::clear(app);
        renew_session(app, agent, &win)
    });
    set_session(&cfg.player_id, &session)?;
    crate::logger::log_event(
        app,
        "stream_engine.ready",
        json!({
            "playerId": cfg.player_id,
            "hasPoToken": !session.token.is_empty(),
            "restoredSession": session.restored,
            "hasSapisid": has_sapisid,
            "elapsedMs": started.elapsed().as_millis() as u64,
        }),
    );
    Some((win, session))
}

fn bootstrap_botguard_in_window(
    agent: &ureq::Agent,
    win: &tauri::WebviewWindow,
    visitor_data: &str,
) -> Option<(String, u64)> {
    let challenge_raw = agent
        .post(CREATE_URL)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/json")
        .header("Content-Type", "application/json+protobuf")
        .header("x-goog-api-key", GOOGLE_API_KEY)
        .header("x-user-agent", "grpc-web-javascript/0.1")
        .send(format!("[\"{REQUEST_KEY}\"]"))
        .ok()?
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .ok()?;
    let challenge = parse_challenge(&challenge_raw)?;
    let start_js = format!(
        "window.__ytmStartBg({});",
        serde_json::to_string(&challenge).ok()?
    );
    win.eval(&start_js).ok()?;
    let bg_deadline = Instant::now() + Duration::from_secs(5);
    let mut bg_response = String::new();
    while Instant::now() < bg_deadline {
        if let Some(status) = eval_json(
            win,
            "({s: window.__ytmBgStatus || '', r: window.__ytmBgResp || ''})",
            Duration::from_secs(1),
        ) {
            if status["s"].as_str() == Some("ready") {
                bg_response = status["r"].as_str()?.to_owned();
                break;
            }
            if status["s"].as_str() == Some("error") {
                return None;
            }
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    if bg_response.is_empty() {
        return None;
    }
    let it_raw = agent
        .post(GENERATE_IT_URL)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/json")
        .header("Content-Type", "application/json+protobuf")
        .header("x-goog-api-key", GOOGLE_API_KEY)
        .header("x-user-agent", "grpc-web-javascript/0.1")
        .send(serde_json::to_string(&json!([REQUEST_KEY, bg_response])).ok()?)
        .ok()?
        .body_mut()
        .with_config()
        .limit(256 * 1024)
        .read_to_string()
        .ok()?;
    let generated: Value = serde_json::from_str(&it_raw).ok()?;
    let it_bytes = youtube_base64_decode(generated.get(0)?.as_str()?)?;
    let ttl = generated.get(1).and_then(Value::as_u64).unwrap_or(43_200);
    let init_js = format!(
        "window.__ytmInitMinter({});",
        serde_json::to_string(&it_bytes).ok()?
    );
    let initialized = eval_json(win, &init_js, Duration::from_secs(2))?;
    if initialized.as_bool() != Some(true) {
        return None;
    }
    let session_tok = mint_in_window(win, visitor_data)?;
    let seconds = ttl.saturating_sub((ttl / 10).clamp(1, 600))
        .min(crate::playback_proof::MAX_AGE);
    Some((session_tok, seconds))
}

/// Resolves a track via signed-in WEB_REMIX + BotGuard PoToken + in-memory Faraday V8 cipher.
/// Typically finishes in ~200-400ms with zero external process launches.
pub(crate) fn resolve_web_remix_in_browser(
    app: &AppHandle,
    video_id: &str,
    refresh_restored: bool,
) -> Option<(Value, bool)> {
    let (win, session, cfg) = ensure_engine_ready(app, refresh_restored)?;
    let req_id = format!("r{}", REQ_SEQ.fetch_add(1, Ordering::Relaxed));
    let call_js = format!(
        "window.__ytmResolveTrack({},{},{},{},{});",
        serde_json::to_string(&req_id).ok()?,
        serde_json::to_string(video_id).ok()?,
        cfg.sts,
        serde_json::to_string(&session.visitor).ok()?,
        serde_json::to_string(&session.token).ok()?,
    );
    win.eval(&call_js).ok()?;
    let poll_js = format!(
        "(() => {{ const r = window.__ytmRes[{id}]; if (r) {{ delete window.__ytmRes[{id}]; return r; }} return null; }})()",
        id = serde_json::to_string(&req_id).ok()?
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(val) = eval_json(&win, &poll_js, Duration::from_secs(1)) {
            if !val.is_null() {
                return Some((val, session.restored));
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    None
}

pub(crate) fn tokens_if_warm(
    app: &AppHandle,
    video_id: &str,
    visitor_data: &str,
) -> Option<PoTokens> {
    let now = Instant::now();
    let (session, cached) = {
        let guard = state().lock().ok()?;
        let session = guard.session.as_ref()?;
        if !session.is_live() || session.token.is_empty() || session.visitor != visitor_data
            || session.restored
        {
            return None;
        }
        let cached = guard
            .video_tokens
            .get(video_id)
            .filter(|(exp, _)| now < *exp)
            .map(|(_, video)| video.clone());
        (session.clone(), cached)
    };
    let win = app.get_webview_window("botguard-minter")?;
    if session.scope.is_some_and(|scope| crate::playback_proof::scope(&win) != Some(scope)) {
        return None;
    }
    let video = if let Some(video) = cached {
        video
    } else {
        let video = mint_in_window(&win, video_id)?;
        let mut guard = state().lock().ok()?;
        if guard.session.as_ref()?.expires_at != session.expires_at {
            return None;
        }
        if guard.video_tokens.len() >= 128 {
            guard.video_tokens.clear();
        }
        guard.video_tokens.insert(video_id.to_owned(), (session.expires_at, video.clone()));
        video
    };
    Some(PoTokens { session: session.token, video })
}
