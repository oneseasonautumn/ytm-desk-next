use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

const PLAYER_CONFIG_URLS: [&str; 2] = [
    "https://raw.githubusercontent.com/MetrolistGroup/faraday/master/registry/player_configs.json",
    "https://raw.githubusercontent.com/ZemerTeam/zemer-cipher/master/library/src/main/assets/player_configs.json",
];
const IFRAME_API_URL: &str = "https://www.youtube.com/iframe_api";
const N_PROBE_INPUT: &str = "KdrqFlzJXl9EcCwlmEy";

#[derive(Clone, Debug)]
pub(crate) struct PlayerConfig {
    pub(crate) player_id: String,
    pub(crate) sig_expr: String,
    pub(crate) n_class: String,
    pub(crate) sts: u64,
}

#[derive(Default)]
pub(crate) struct DecodeResult {
    pub(crate) signatures: HashMap<String, String>,
    pub(crate) n_params: HashMap<String, String>,
}

#[derive(Default)]
struct CipherState {
    player_id: Option<String>,
    player_id_at: Option<Instant>,
    configs: HashMap<String, (String, String, u64)>,
    retry_at: Option<Instant>,
    patched_scripts: HashMap<String, PathBuf>,
}

static STATE: OnceLock<Mutex<CipherState>> = OnceLock::new();

fn state() -> &'static Mutex<CipherState> {
    STATE.get_or_init(|| Mutex::new(CipherState::default()))
}

pub(crate) fn cipher_agent() -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .max_redirects(3)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_recv_response(Some(Duration::from_secs(15)))
        .timeout_recv_body(Some(Duration::from_secs(40)))
        .timeout_global(Some(Duration::from_secs(50)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    builder.build().into()
}

fn cache_dir_for(app: Option<&AppHandle>) -> Option<PathBuf> {
    let dir = app?.path().app_local_data_dir().ok()?.join("player-cache");
    let _ = fs::create_dir_all(&dir);
    Some(dir)
}

fn load_disk_configs(app: Option<&AppHandle>) -> HashMap<String, (String, String, u64)> {
    let Some(path) = cache_dir_for(app).map(|d| d.join("player_configs.json")) else {
        return HashMap::new();
    };
    let Ok(text) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    parse_player_configs(&text)
}

fn save_disk_configs(app: Option<&AppHandle>, configs: &HashMap<String, (String, String, u64)>) {
    let Some(path) = cache_dir_for(app).map(|d| d.join("player_configs.json")) else {
        return;
    };
    if configs.is_empty() {
        return;
    }
    let mut players = serde_json::Map::new();
    for (hash, (sig, n_class, sts)) in configs {
        players.insert(
            hash.clone(),
            serde_json::json!({ "sig": sig, "nClass": n_class, "sts": sts }),
        );
    }
    let doc = serde_json::json!({ "schemaVersion": 1, "players": players });
    if let Ok(bytes) = serde_json::to_vec(&doc) {
        let _ = crate::resume::write(&path, &bytes);
    }
}

fn load_disk_player_id(app: Option<&AppHandle>) -> Option<String> {
    let path = cache_dir_for(app)?.join("player_id.txt");
    let meta = fs::metadata(&path).ok()?;
    let modified = meta.modified().ok()?;
    if modified.elapsed().ok()? > Duration::from_secs(6 * 3600) {
        return None;
    }
    let id = fs::read_to_string(path).ok()?.trim().to_owned();
    (id.len() == 8 && id.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))).then_some(id)
}

fn save_disk_player_id(app: Option<&AppHandle>, player_id: &str) {
    if let Some(path) = cache_dir_for(app).map(|d| d.join("player_id.txt")) {
        let _ = crate::resume::write(&path, player_id.as_bytes());
    }
}

fn extract_player_id(body: &str) -> Option<String> {
    for needle in ["/player/", "\\/player\\/"] {
        let mut rest = body;
        while let Some(pos) = rest.find(needle) {
            let after = &rest[pos + needle.len()..];
            let hash: String = after
                .chars()
                .take_while(|c| c.is_ascii_hexdigit() || c.is_ascii_lowercase())
                .take(8)
                .collect();
            if hash.len() == 8
                && after
                    .get(hash.len()..)
                    .is_some_and(|s| s.starts_with('/') || s.starts_with("\\/"))
            {
                return Some(hash);
            }
            rest = after;
        }
    }
    None
}

fn valid_ident(s: &str, max_len: usize) -> bool {
    !s.is_empty()
        && s.len() <= max_len
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '$' || c == '_')
}

fn valid_sig_expr(sig: &str) -> bool {
    let Some((name, args)) = sig.split_once('(') else {
        return false;
    };
    let Some(args) = args.strip_suffix(",INPUT)") else {
        return false;
    };
    if !valid_ident(name, 8) {
        return false;
    }
    let mut parts = args.split(',');
    let (Some(a), Some(b), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    a.parse::<u64>().is_ok() && b.parse::<u64>().is_ok()
}

fn parse_player_configs(json_text: &str) -> HashMap<String, (String, String, u64)> {
    let mut out = HashMap::new();
    let Ok(root) = serde_json::from_str::<Value>(json_text) else {
        return out;
    };
    if root["schemaVersion"].as_u64() != Some(1) {
        return out;
    }
    let Some(players) = root["players"].as_object() else {
        return out;
    };
    for (hash, obj) in players {
        if hash.len() != 8 || !hash.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')) {
            continue;
        }
        let Some(sig) = obj["sig"].as_str().filter(|s| valid_sig_expr(s)) else {
            continue;
        };
        let Some(n_class) = obj["nClass"].as_str().filter(|s| valid_ident(s, 8)) else {
            continue;
        };
        let Some(sts) = obj["sts"].as_u64().filter(|&s| s > 0) else {
            continue;
        };
        let tuple = (sig.to_owned(), n_class.to_owned(), sts);
        out.insert(hash.clone(), tuple.clone());
        if let Some(aliases) = obj["aliases"].as_array() {
            for alias in aliases.iter().filter_map(Value::as_str) {
                if alias.len() == 8 && alias.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')) {
                    out.insert(alias.to_owned(), tuple.clone());
                }
            }
        }
    }
    out
}

// Only the updater takes this lock. Readers can use the last complete pair throughout a refresh.
static CONFIG_REFRESH: Mutex<()> = Mutex::new(());

fn load_startup_pair(app: &AppHandle) -> Option<PlayerConfig> {
    let _guard = CONFIG_REFRESH.lock().ok()?;
    if let Some(cfg) = cached_player_config() { return Some(cfg); }
    let id = load_disk_player_id(Some(app))?;
    let configs = load_disk_configs(Some(app));
    configs.get(&id)?;
    {
        let mut cache = state().lock().ok()?;
        cache.configs = configs;
        cache.player_id = Some(id);
    }
    cached_player_config()
}

pub(crate) fn warm_async(app: AppHandle) {
    std::thread::spawn(move || {
        let disk = load_startup_pair(&app);
        if let Some(cfg) = disk.clone() {
            let handle = app.clone();
            std::thread::spawn(move || { let _ = ensure_patched_script(&handle, &cfg); });
        }
        let agent = cipher_agent();
        if let Some(cfg) = current_player_config_with_app(Some(&app), &agent) {
            if disk.as_ref().is_none_or(|old| old.player_id != cfg.player_id || old.sts != cfg.sts) {
                let _ = ensure_patched_script(&app, &cfg);
            }
        }
    });
}

pub(crate) fn cached_player_config() -> Option<PlayerConfig> {
    state().lock().ok().and_then(|g| {
        let pid = g.player_id.as_ref()?;
        let (sig, n_class, sts) = g.configs.get(pid)?;
        Some(PlayerConfig {
            player_id: pid.clone(),
            sig_expr: sig.clone(),
            n_class: n_class.clone(),
            sts: *sts,
        })
    })
}

pub(crate) fn current_player_config_with_app(
    app: Option<&AppHandle>,
    agent: &ureq::Agent,
) -> Option<PlayerConfig> {
    let _guard = match CONFIG_REFRESH.try_lock() {
        Ok(guard) => guard,
        Err(_) => {
            if let Some(cfg) = cached_player_config() { return Some(cfg); }
            CONFIG_REFRESH.lock().ok()?
        }
    };
    let mut configs = {
        let cache = state().lock().ok()?;
        let fresh = cache.player_id_at.is_some_and(|at| at.elapsed() < Duration::from_secs(1800));
        if fresh || cache.retry_at.is_some_and(|at| at > Instant::now()) {
            drop(cache);
            return cached_player_config();
        }
        cache.configs.clone()
    };
    let start = Instant::now();
    if configs.is_empty() { configs = load_disk_configs(app); }
    let fetched = agent.get(IFRAME_API_URL)
        .config().timeout_global(Some(Duration::from_secs(4))).build()
        .header("User-Agent", "Mozilla/5.0").call().ok()
        .and_then(|mut r| r.body_mut().with_config().limit(512 * 1024).read_to_string().ok())
        .and_then(|text| extract_player_id(&text));
    let candidate = fetched.clone().or_else(|| load_disk_player_id(app));
    let mut changed = false;
    if let Some(id) = &candidate {
        if !configs.contains_key(id) {
            for url in PLAYER_CONFIG_URLS {
                if let Some(text) = agent.get(url)
                    .config().timeout_global(Some(Duration::from_secs(4))).build()
                    .header("User-Agent", "YTM-Desk-Next/1.1").call().ok()
                    .and_then(|mut r| r.body_mut().with_config().limit(1024 * 1024).read_to_string().ok())
                {
                    let registry = parse_player_configs(&text);
                    if registry.contains_key(id) {
                        configs.extend(registry);
                        changed = true;
                        break;
                    }
                }
            }
        }
    }
    let matched = candidate.filter(|id| configs.contains_key(id));
    let success = fetched.is_some() && matched.is_some();
    if let Some(id) = &matched {
        if changed { save_disk_configs(app, &configs); }
        if success { save_disk_player_id(app, id); }
    }
    {
        let mut cache = state().lock().ok()?;
        if let Some(id) = matched {
            cache.player_id = Some(id);
            cache.configs = configs;
        }
        cache.player_id_at = success.then(Instant::now);
        cache.retry_at = (!success).then(|| Instant::now() + Duration::from_secs(20));
    }
    let result = cached_player_config();
    if let Some(app) = app {
        crate::logger::log_event(app, "audio.config", serde_json::json!({
            "refreshed":success, "available":result.is_some(), "elapsedMs":start.elapsed().as_millis()
        }));
    }
    result
}

const YT_GLOBALS_PRELUDE: &str = r#"if(typeof globalThis.XMLHttpRequest==='undefined'){globalThis.XMLHttpRequest={prototype:{}};}
if(typeof URL==='undefined'){globalThis.location={hash:'',host:'www.youtube.com',hostname:'www.youtube.com',href:'https://www.youtube.com/watch?v=yt-dlp-wins',origin:'https://www.youtube.com',password:'',pathname:'/watch',port:'',protocol:'https:',search:'?v=yt-dlp-wins',username:''};}else{globalThis.location=new URL('https://www.youtube.com/watch?v=yt-dlp-wins');}
if(typeof globalThis.document==='undefined'){globalThis.document=Object.create(null);}
if(typeof globalThis.navigator==='undefined'){globalThis.navigator=Object.create(null);}
if(typeof globalThis.self==='undefined'){globalThis.self=globalThis;}
if(typeof globalThis.window==='undefined'){globalThis.window=globalThis;}
globalThis._yt_player=globalThis._yt_player||{};
if(typeof globalThis.Intl==='undefined'){const NumberFormat=function(l,o){this.options=o||{};};NumberFormat.supportedLocalesOf=function(l){return Array.isArray(l)?l:[l];};NumberFormat.prototype.format=function(v){let f=String(v);const m=this.options.minimumIntegerDigits||0;while(f.length<m)f='0'+f;return f;};const DateTimeFormat=function(){};DateTimeFormat.prototype.resolvedOptions=function(){return{timeZone:'UTC'};};DateTimeFormat.prototype.format=function(v){return String(v);};globalThis.Intl={NumberFormat,DateTimeFormat};}
"#;

pub(crate) fn ensure_patched_script(app: &AppHandle, cfg: &PlayerConfig) -> Option<PathBuf> {
    static BUILD: Mutex<()> = Mutex::new(());
    let _guard = BUILD.lock().ok()?;
    if let Ok(guard) = state().lock() {
        if let Some(path) = guard.patched_scripts.get(&cfg.player_id) {
            if path.is_file() {
                return Some(path.clone());
            }
        }
    }
    let cache_dir = app.path().app_local_data_dir().ok()?.join("player-cache");
    let _ = fs::create_dir_all(&cache_dir);
    let target = cache_dir.join(format!("{}_{}_v2.js", cfg.player_id, cfg.sts));
    if !target.is_file() {
        let legacy = cache_dir.join(format!("{}_{}.js", cfg.player_id, cfg.sts));
        if legacy.is_file() {
            if let Ok(old_code) = fs::read_to_string(&legacy) {
                if let Some(pos) = old_code.find("var _yt_player=") {
                    if old_code.contains("window._cipherSigFunc=")
                        && old_code.contains("window._nTransformFunc=")
                    {
                        let upgraded = format!("{YT_GLOBALS_PRELUDE}{}", &old_code[pos..]);
                        let _ = crate::resume::write(&target, upgraded.as_bytes());
                    }
                }
            }
        }
    }
    if !target.is_file() {
        let started = Instant::now();
        let agent = cipher_agent();
        let player_url = format!(
            "https://www.youtube.com/s/player/{}/player_ias.vflset/en_GB/base.js",
            cfg.player_id
        );
        let code = match agent
            .get(&player_url)
            .header("User-Agent", "Mozilla/5.0")
            .header("Referer", "https://www.youtube.com/")
            .call()
            .and_then(|mut resp| {
                resp.body_mut()
                    .with_config()
                    .limit(8 * 1024 * 1024)
                    .read_to_string()
            }) {
            Ok(c) => c,
            Err(e) => {
                crate::logger::log_event(
                    app,
                    "cipher.script_failed",
                    serde_json::json!({
                        "playerId": cfg.player_id,
                        "err": e.to_string(),
                        "elapsedMs": started.elapsed().as_millis() as u64,
                    }),
                );
                return None;
            }
        };

        let sig_body = cfg.sig_expr.replace("INPUT", "sig");
        let n_body = format!(
            "(function(n){{try{{var u=new g.{}('https://x.googlevideo.com/videoplayback?n='+n,true);var t=u.get('n');return(t&&t!==n)?t:n;}}catch(e){{return n;}}}})(n)",
            cfg.n_class
        );
        let exports = format!(
            ";window._cipherSigFunc=function(sig){{try{{return {sig_body};}}catch(e){{return null;}}}};window._nTransformFunc=function(n){{try{{return {n_body};}}catch(e){{return n;}}}};"
        );
        let patched = if let Some(idx) = code.rfind("})(_yt_player);") {
            let mut s = String::with_capacity(
                YT_GLOBALS_PRELUDE.len() + code.len() + exports.len() + 16,
            );
            s.push_str(YT_GLOBALS_PRELUDE);
            s.push_str(&code[..idx]);
            s.push_str(&exports);
            s.push_str(&code[idx..]);
            s
        } else {
            format!("{YT_GLOBALS_PRELUDE}{code}\n{exports}")
        };
        let _ = crate::resume::write(&target, patched.as_bytes());
        crate::logger::log_event(
            app,
            "cipher.script_ready",
            serde_json::json!({
                "playerId": cfg.player_id,
                "bytes": patched.len(),
                "elapsedMs": started.elapsed().as_millis() as u64,
            }),
        );
    }
    if target.is_file() {
        if let Ok(mut guard) = state().lock() {
            guard.patched_scripts.insert(cfg.player_id.clone(), target.clone());
        }
        Some(target)
    } else {
        None
    }
}

pub(crate) fn patched_browser_script(app: &AppHandle, cfg: &PlayerConfig) -> Option<String> {
    let path = ensure_patched_script(app, cfg)?;
    let full = fs::read_to_string(path).ok()?;
    let stripped = full.strip_prefix(YT_GLOBALS_PRELUDE).unwrap_or(&full);
    Some(format!(
        "window._yt_player=window._yt_player||{{}};window.__ytmPlayerErr='';try{{\n{stripped}\n}}catch(e){{window.__ytmPlayerErr=String(e&&(e.stack||e));}}"
    ))
}

pub(crate) fn decode_with_qjs(
    app: &AppHandle,
    tools: &Path,
    cfg: &PlayerConfig,
    signatures: &[String],
    n_params: &[String],
) -> Option<DecodeResult> {
    if signatures.is_empty() && n_params.is_empty() {
        return Some(DecodeResult::default());
    }
    let qjs = tools.join("qjs.exe");
    if !qjs.is_file() {
        return None;
    }
    let player_js = ensure_patched_script(app, cfg)?;
    let runner_dir = tempfile::tempdir().ok()?;
    let runner_path = runner_dir.path().join("solve.js");
    let sig_json = serde_json::to_string(signatures).ok()?;
    let n_json = serde_json::to_string(n_params).ok()?;
    let runner_code = format!(
        "const probe=window._nTransformFunc({probe:?});if(!probe||probe==={probe:?}||probe.length<5){{throw new Error('probe failed');}}\nconst sigIn={sig_json};const nIn={n_json};const signatures={{}};const n_params={{}};for(const s of sigIn){{const r=window._cipherSigFunc(s);if(r&&typeof r==='string')signatures[s]=r;}}for(const n of nIn){{const r=window._nTransformFunc(n);if(r&&typeof r==='string'&&r!==n)n_params[n]=r;}}console.log(JSON.stringify({{signatures,n_params}}));",
        probe = N_PROBE_INPUT
    );
    fs::write(&runner_path, runner_code).ok()?;

    let mut command = std::process::Command::new(qjs);
    command
        .creation_flags(0x08000000)
        .args(["--memory-limit", "196608", "--stack-size", "8192", "-I"])
        .arg(&player_js)
        .arg(&runner_path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().ok()?;
    let out_pipe = child.stdout.take();
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = out_pipe {
            let _ = r.by_ref().take(128 * 1024).read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(4);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_thread.join();
                return None;
            }
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    if !status.success() {
        return None;
    }
    let parsed: Value = serde_json::from_slice(&stdout).ok()?;
    let mut result = DecodeResult::default();
    if let Some(obj) = parsed["signatures"].as_object() {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                result.signatures.insert(k.clone(), s.to_owned());
            }
        }
    }
    if let Some(obj) = parsed["n_params"].as_object() {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                result.n_params.insert(k.clone(), s.to_owned());
            }
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_faraday_player_configs_and_extracts_id() {
        assert_eq!(
            extract_player_id("https://www.youtube.com/s/player/89742f12/www-widgetapi.vflset/www-widgetapi.js").as_deref(),
            Some("89742f12")
        );
        let parsed = parse_player_configs(
            r#"{"schemaVersion":1,"players":{"89742f12":{"sig":"abc(1,2,INPUT)","nClass":"Ncl","sts":20300,"aliases":["a1b2c3d4"]}}}"#,
        );
        assert_eq!(parsed.get("a1b2c3d4").map(|t| t.2), Some(20300));
    }
}
