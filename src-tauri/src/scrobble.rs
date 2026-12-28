use crate::catalog::Song;
use keyring::Entry;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LASTFM_API: &str = "https://ws.audioscrobbler.com/2.0/";
const LISTENBRAINZ_API: &str = "https://api.listenbrainz.org/1";

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Listenbrainz,
    Lastfm,
}

impl Provider {
    fn index(self) -> usize {
        self as usize
    }
    fn keyring(self) -> Result<Entry, String> {
        let key = match self {
            Self::Listenbrainz => "listenbrainz",
            Self::Lastfm => "lastfm",
        };
        Entry::new("YTM Desk Next", key).map_err(|_| "无法打开 Windows 凭据管理器".into())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Account {
    name: String,
    token: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    secret: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    listenbrainz: Option<String>,
    lastfm: Option<String>,
    lastfm_pending: bool,
    queued: usize,
    listenbrainz_result: Option<&'static str>,
    lastfm_result: Option<&'static str>,
}

struct Play {
    generation: u64,
    sample: (Instant, f64, bool),
    started: u64,
    seconds: f64,
    submitted: bool,
}

struct Listen {
    title: String,
    artist: String,
    started: u64,
}

struct Job {
    provider: Provider,
    listen: Arc<Listen>,
    ready: Instant,
    retries: u8,
}

#[derive(Default)]
struct State {
    accounts: [Option<Account>; 2],
    pending: Option<Account>,
    revisions: [u64; 2],
    results: [Option<&'static str>; 2],
    play: Option<Play>,
    jobs: VecDeque<Job>,
    sending: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Scrobbler(Arc<Mutex<State>>);

impl Scrobbler {
    pub(crate) fn load() -> Self {
        let service = Self::default();
        if let Ok(mut state) = service.0.lock() {
            for provider in [Provider::Listenbrainz, Provider::Lastfm] {
                state.accounts[provider.index()] = provider
                    .keyring()
                    .ok()
                    .and_then(|entry| entry.get_password().ok())
                    .and_then(|password| serde_json::from_str(&password).ok());
            }
        }
        service
    }

    pub(crate) fn enabled(&self) -> bool {
        self.0
            .lock()
            .is_ok_and(|state| state.accounts.iter().any(Option::is_some))
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>, String> {
        self.0.lock().map_err(|_| "收听同步暂不可用".into())
    }

    pub(crate) fn observe(
        &self,
        generation: u64,
        song: Option<&Song>,
        position: f64,
        duration: Option<f64>,
        playing: bool,
    ) {
        let now = Instant::now();
        let Ok(mut state) = self.0.lock() else { return };
        let listen = if let Some((song, duration)) =
            song.zip(duration).filter(|(_, duration)| *duration > 30.0)
        {
            let sample = (now, position, playing);
            if state
                .play
                .as_ref()
                .is_some_and(|play| play.generation != generation)
            {
                state.play = None;
            }
            if playing && state.play.is_none() {
                let started = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |time| time.as_secs());
                state.play = Some(Play {
                    generation,
                    sample,
                    started,
                    seconds: 0.0,
                    submitted: false,
                });
            }
            state.play.as_mut().and_then(|play| {
                let (previous, last_position, was_playing) =
                    std::mem::replace(&mut play.sample, sample);
                let elapsed = now.saturating_duration_since(previous).as_secs_f64();
                let advanced = position - last_position;
                if playing
                    && was_playing
                    && elapsed <= 3.0
                    && advanced > 0.0
                    && advanced <= elapsed + 0.6
                {
                    play.seconds += advanced.min(elapsed);
                }
                let artist = crate::lyrics::artist_name(&song.detail);
                if play.submitted || play.seconds < (duration / 2.0).min(240.0) || artist.is_empty()
                {
                    return None;
                }
                play.submitted = true;
                Some(Arc::new(Listen {
                    title: song.title.clone(),
                    artist: artist.into(),
                    started: play.started,
                }))
            })
        } else {
            state.play = None;
            None
        };
        if let Some(listen) = listen {
            for provider in [Provider::Listenbrainz, Provider::Lastfm] {
                if state.accounts[provider.index()].is_some() && state.jobs.len() < 100 {
                    state.jobs.push_back(Job {
                        provider,
                        listen: Arc::clone(&listen),
                        ready: now,
                        retries: 0,
                    });
                }
            }
        }
        if state.sending {
            return;
        }
        let Some(index) = state.jobs.iter().position(|job| job.ready <= now) else {
            return;
        };
        let Some(mut job) = state.jobs.remove(index) else {
            return;
        };
        let index = job.provider.index();
        let Some(account) = state.accounts[index].clone() else {
            return;
        };
        let revision = state.revisions[index];
        state.sending = true;
        drop(state);
        let service = self.clone();
        std::thread::spawn(move || {
            let result = submit(&job, &account);
            if let Ok(mut state) = service.0.lock() {
                state.sending = false;
                if revision != state.revisions[index] {
                    return;
                }
                state.results[index] = Some(match result {
                    Ok(()) => "已同步",
                    Err(true) if job.retries < 3 && state.jobs.len() < 100 => {
                        job.retries += 1;
                        job.ready = Instant::now() + Duration::from_secs(300);
                        state.jobs.push_back(job);
                        "暂时无法提交，稍后重试"
                    }
                    Err(_) => "提交失败，请检查授权或网络",
                });
            }
        });
    }
}

impl State {
    fn status(&self) -> Status {
        Status {
            listenbrainz: self.accounts[0].as_ref().map(|value| value.name.clone()),
            lastfm: self.accounts[1].as_ref().map(|value| value.name.clone()),
            lastfm_pending: self.pending.is_some(),
            queued: self.jobs.len() + usize::from(self.sending),
            listenbrainz_result: self.results[0],
            lastfm_result: self.results[1],
        }
    }

    fn save(&mut self, provider: Provider, account: Option<Account>) -> Result<Status, String> {
        let entry = provider.keyring()?;
        if let Some(value) = &account {
            let password = serde_json::to_string(value).map_err(|_| "无法保存收听服务凭据")?;
            entry
                .set_password(&password)
                .map_err(|_| "无法保存收听服务凭据")?;
        } else {
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => (),
                Err(_) => return Err("无法移除收听服务凭据".into()),
            }
        }
        let index = provider.index();
        self.accounts[index] = account;
        self.results[index] = None;
        self.revisions[index] = self.revisions[index].wrapping_add(1);
        self.jobs.retain(|job| job.provider != provider);
        if self.accounts.iter().all(Option::is_none) {
            self.play = None;
        }
        Ok(self.status())
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .into()
}

fn reply(response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, bool> {
    let mut response = response.map_err(|error| match error {
        ureq::Error::StatusCode(code) => code == 429 || code >= 500,
        _ => true,
    })?;
    response
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_json()
        .map_err(|_| true)
}

fn last_request(
    account: &Account,
    method: &'static str,
    fields: &[(&'static str, &str)],
) -> Result<Value, bool> {
    let mut params = BTreeMap::from([("api_key", account.key.as_str()), ("method", method)]);
    params.extend(fields.iter().copied());
    let mut to_sign: String = params
        .iter()
        .flat_map(|(key, value)| [*key, *value])
        .collect();
    to_sign.push_str(&account.secret);
    let signature = format!("{:x}", md5::compute(to_sign));
    params.insert("api_sig", &signature);
    params.insert("format", "json");
    let response = if method.starts_with("auth.") {
        let mut endpoint = url::Url::parse(LASTFM_API).map_err(|_| false)?;
        endpoint.query_pairs_mut().extend_pairs(params);
        agent().get(endpoint.as_str()).call()
    } else {
        agent().post(LASTFM_API).send_form(params)
    };
    let result = reply(response)?;
    if let Some(error) = result["error"].as_u64() {
        return Err(matches!(error, 8 | 11 | 16 | 29));
    }
    Ok(result)
}

fn submit(job: &Job, account: &Account) -> Result<(), bool> {
    let Listen {
        title,
        artist,
        started,
    } = job.listen.as_ref();
    match job.provider {
        Provider::Listenbrainz => {
            let body = json!({"listen_type":"single", "payload":[{"listened_at":started,
                "track_metadata":{"artist_name":artist, "track_name":title,
                    "additional_info":{"submission_client":"YTM Desk Next"}}}]});
            reply(
                agent()
                    .post(format!("{LISTENBRAINZ_API}/submit-listens"))
                    .header("Authorization", format!("Token {}", account.token))
                    .send_json(body),
            )?;
        }
        Provider::Lastfm => {
            let response = last_request(
                account,
                "track.scrobble",
                &[
                    ("artist", artist),
                    ("track", title),
                    ("timestamp", &started.to_string()),
                    ("sk", &account.token),
                ],
            )?;
            let accepted = &response["scrobbles"]["@attr"]["accepted"];
            if accepted.as_u64() != Some(1) && accepted.as_str() != Some("1") {
                return Err(false);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn listening_sync_status(
    service: tauri::State<'_, Scrobbler>,
) -> Result<Status, String> {
    Ok(service.lock()?.status())
}

#[tauri::command]
pub(crate) async fn listenbrainz_connect(
    token: String,
    service: tauri::State<'_, Scrobbler>,
) -> Result<Status, String> {
    let service = service.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let token = token.trim().to_owned();
        if !(8..=128).contains(&token.len())
            || !token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err("请输入有效的 ListenBrainz 用户令牌".into());
        }
        let response = reply(
            agent()
                .get(format!("{LISTENBRAINZ_API}/validate-token"))
                .header("Authorization", format!("Token {token}"))
                .call(),
        )
        .map_err(|_| "无法验证 ListenBrainz 用户令牌")?;
        let name = response["user_name"]
            .as_str()
            .filter(|_| response["valid"].as_bool() == Some(true))
            .ok_or("ListenBrainz 用户令牌无效")?
            .to_owned();
        service.lock()?.save(
            Provider::Listenbrainz,
            Some(Account {
                name,
                token,
                key: String::new(),
                secret: String::new(),
            }),
        )
    })
    .await
    .map_err(|_| "ListenBrainz 授权任务已停止")?
}

#[tauri::command]
pub(crate) async fn lastfm_authorize(
    key: String,
    secret: String,
    service: tauri::State<'_, Scrobbler>,
) -> Result<Status, String> {
    let service = service.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (key, secret) = (key.trim().to_owned(), secret.trim().to_owned());
        if [&key, &secret]
            .iter()
            .any(|value| value.len() != 32 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err("请输入 Last.fm API Key 和 Shared Secret".into());
        }
        let mut account = Account {
            name: String::new(),
            token: String::new(),
            key,
            secret,
        };
        let response = last_request(&account, "auth.getToken", &[])
            .map_err(|_| "无法从 Last.fm 获取授权令牌")?;
        account.token = response["token"]
            .as_str()
            .filter(|token| !token.is_empty())
            .ok_or("Last.fm 未返回授权令牌")?
            .into();
        let mut address = url::Url::parse("https://www.last.fm/api/auth/")
            .map_err(|_| "无法生成 Last.fm 授权地址")?;
        address
            .query_pairs_mut()
            .append_pair("api_key", &account.key)
            .append_pair("token", &account.token);
        open::that(address.as_str()).map_err(|_| "无法打开 Last.fm 授权页面")?;
        let mut state = service.lock()?;
        state.pending = Some(account);
        Ok(state.status())
    })
    .await
    .map_err(|_| "Last.fm 授权任务已停止")?
}

#[tauri::command]
pub(crate) async fn lastfm_finish(service: tauri::State<'_, Scrobbler>) -> Result<Status, String> {
    let service = service.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut account = service
            .lock()?
            .pending
            .clone()
            .ok_or("请先打开 Last.fm 授权页面")?;
        let token = account.token.clone();
        let response = last_request(&account, "auth.getSession", &[("token", &token)])
            .map_err(|_| "Last.fm 尚未授权或令牌已过期，可重新打开授权页面")?;
        account.name = response["session"]["name"]
            .as_str()
            .ok_or("Last.fm 未返回账号名")?
            .into();
        account.token = response["session"]["key"]
            .as_str()
            .filter(|key| !key.is_empty())
            .ok_or("Last.fm 未返回会话凭据")?
            .into();
        let mut state = service.lock()?;
        if state
            .pending
            .as_ref()
            .is_none_or(|pending| pending.token != token)
        {
            return Err("Last.fm 授权已变更".into());
        }
        state.save(Provider::Lastfm, Some(account))?;
        state.pending = None;
        Ok(state.status())
    })
    .await
    .map_err(|_| "Last.fm 授权任务已停止")?
}

#[tauri::command]
pub(crate) fn listening_sync_disconnect(
    provider: Provider,
    service: tauri::State<'_, Scrobbler>,
) -> Result<Status, String> {
    let mut state = service.lock()?;
    if provider == Provider::Lastfm {
        state.pending = None;
    }
    state.save(provider, None)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CloudListen {
    listened_at: u64,
    title: String,
    artist: String,
    video_id: String,
}

#[tauri::command]
pub(crate) async fn listenbrainz_pull_recap(
    service: tauri::State<'_, Scrobbler>,
    count: Option<u32>,
) -> Result<Vec<CloudListen>, String> {
    let account = {
        let state = service.lock()?;
        state.accounts[Provider::Listenbrainz.index()]
            .clone()
            .ok_or("请先在「设置 → 记录」连接 ListenBrainz")?
    };
    let limit = count.unwrap_or(200).clamp(1, 500);
    tauri::async_runtime::spawn_blocking(move || {
        let mut url = url::Url::parse(&format!(
            "{LISTENBRAINZ_API}/user/{}/listens",
            url::form_urlencoded::byte_serialize(account.name.as_bytes()).collect::<String>()
        ))
        .map_err(|_| "ListenBrainz 用户名无效")?;
        url.query_pairs_mut().append_pair("count", &limit.to_string());
        let mut resp = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(12)))
            .build()
            .new_agent()
            .get(url.as_str())
            .header("Authorization", &format!("Token {}", account.token))
            .call()
            .map_err(|_| "无法连接 ListenBrainz 获取云端记录")?;
        let val: Value = resp
            .body_mut()
            .with_config()
            .limit(4_000_000)
            .read_json()
            .map_err(|_| "ListenBrainz 响应格式无效")?;
        let listens = val
            .pointer("/payload/listens")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::with_capacity(listens.len());
        for item in listens {
            let listened_at = item["listened_at"].as_u64().unwrap_or(0);
            let meta = &item["track_metadata"];
            let title = meta["track_name"].as_str().unwrap_or("").trim().to_owned();
            let artist = meta["artist_name"].as_str().unwrap_or("").trim().to_owned();
            let yt = meta
                .pointer("/additional_info/youtube_id")
                .or_else(|| meta.pointer("/additional_info/origin_url"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let video_id = if yt.len() == 11 {
                yt.to_owned()
            } else if let Some(pos) = yt.find("v=") {
                yt[pos + 2..].chars().take(11).collect()
            } else {
                String::new()
            };
            if listened_at > 0 && !title.is_empty() {
                out.push(CloudListen {
                    listened_at,
                    title,
                    artist,
                    video_id,
                });
            }
        }
        Ok(out)
    })
    .await
    .map_err(|_| "拉取 ListenBrainz 记录被中断")?
}
