use crate::{
    catalog::{Song, play_song, queue_path, valid_id},
    playback::{Command, Playback, QueueMode, Snapshot},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, ChildStdin, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};
use tauri::{AppHandle, Manager, State};

#[derive(Default)]
pub(crate) struct Phone(Mutex<Option<Link>>);

type Input = Arc<Mutex<ChildStdin>>;
type SharedJson = Arc<Mutex<Value>>;
type RpcMap = Arc<Mutex<HashMap<u64, mpsc::Sender<Result<Value, String>>>>>;

struct Link {
    child: Child,
    input: Input,
    status: SharedJson,
    remote_status: SharedJson,
    rpc_pending: RpcMap,
    rpc_seq: Arc<AtomicU64>,
}

fn send(input: &Input, value: Value) -> Result<(), String> {
    let mut input = input.lock().map_err(|e| e.to_string())?;
    writeln!(input, "{value}").map_err(|e| e.to_string())?;
    input.flush().map_err(|e| e.to_string())
}

fn ensure_bridge(app: &AppHandle, phone: &State<'_, Phone>) -> Result<(Input, SharedJson, SharedJson, RpcMap, Arc<AtomicU64>), String> {
    let mut guard = phone.0.lock().map_err(|e| e.to_string())?;
    if let Some(current) = guard.as_mut() {
        if current.child.try_wait().map_err(|e| e.to_string())?.is_none() {
            return Ok((
                Arc::clone(&current.input),
                Arc::clone(&current.status),
                Arc::clone(&current.remote_status),
                Arc::clone(&current.rpc_pending),
                Arc::clone(&current.rpc_seq),
            ));
        }
    }

    let script = app
        .path()
        .resource_dir()
        .map_err(|e| e.to_string())?
        .join("connect/bridge.cjs");
    if !script.is_file() {
        return Err("找不到设备连接组件。".into());
    }

    let store_path = app
        .path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("connect-store.json");

    let node_bin = crate::runtime_deps::ensure_node_exe(app)
        .map_err(|e| format!("设备连接运行库自动安装失败：{e}"))?;

    let mut child = std::process::Command::new(&node_bin)
        .creation_flags(0x08000000)
        .env("YTM_CONNECT_STORE", &store_path)
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("无法启动设备连接服务：{e}"))?;

    let input = Arc::new(Mutex::new(child.stdin.take().ok_or("设备连接输入不可用")?));
    let stdout = child.stdout.take().ok_or("设备连接输出不可用")?;
    let status = Arc::new(Mutex::new(json!({"message": "连接服务已就绪"})));
    let remote_status = Arc::new(Mutex::new(json!({
        "connectedHost": null,
        "code": null,
        "busy": false,
        "error": null,
        "warning": null,
        "snapshot": null,
        "queue": null,
        "pairedIds": []
    })));
    let rpc_pending: RpcMap = Arc::new(Mutex::new(HashMap::new()));
    let rpc_seq = Arc::new(AtomicU64::new(1));

    let worker_input = Arc::clone(&input);
    let worker_status = Arc::clone(&status);
    let worker_remote = Arc::clone(&remote_status);
    let worker_rpc = Arc::clone(&rpc_pending);
    let app_handle = app.clone();

    std::thread::spawn(move || {
        let mut remote_load = None;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            match event["type"].as_str() {
                Some("notice" | "confirm") => {
                    if let Ok(mut st) = worker_status.lock() {
                        *st = event;
                    }
                }
                Some("remote-state") => {
                    if let Ok(mut st) = worker_remote.lock() {
                        *st = event["state"].clone();
                    }
                }
                Some("rpc-reply") => {
                    if let Some(id) = event["rpcId"].as_u64() {
                        let sender = worker_rpc.lock().ok().and_then(|mut map| map.remove(&id));
                        if let Some(tx) = sender {
                            let res = if let Some(err) = event["error"].as_str() {
                                Err(err.to_owned())
                            } else {
                                Ok(event["value"].clone())
                            };
                            let _ = tx.send(res);
                        }
                    }
                }
                Some("command") => {
                    let request = event["request"].clone();
                    let reply = match execute(&app_handle, &worker_input, &mut remote_load, event) {
                        Ok(Some(value)) => json!({"request": request, "value": value}),
                        Ok(None) => continue,
                        Err(error) => json!({"request": request, "error": error}),
                    };
                    let _ = send(&worker_input, reply);
                }
                _ => {}
            }
        }
        if let Ok(mut st) = worker_status.lock() {
            *st = json!({"message": "设备连接服务已停止"});
        }
    });

    *guard = Some(Link {
        child,
        input: Arc::clone(&input),
        status: Arc::clone(&status),
        remote_status: Arc::clone(&remote_status),
        rpc_pending: Arc::clone(&rpc_pending),
        rpc_seq: Arc::clone(&rpc_seq),
    });

    Ok((input, status, remote_status, rpc_pending, rpc_seq))
}

fn call_rpc(
    input: &Input,
    rpc_pending: &RpcMap,
    rpc_seq: &Arc<AtomicU64>,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    let rpc_id = rpc_seq.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    if let Ok(mut map) = rpc_pending.lock() {
        map.insert(rpc_id, tx);
    }
    if let Err(err) = send(input, json!({"rpcId": rpc_id, "method": method, "params": params})) {
        if let Ok(mut map) = rpc_pending.lock() {
            map.remove(&rpc_id);
        }
        return Err(err);
    }
    match rx.recv_timeout(timeout) {
        Ok(res) => res,
        Err(_) => {
            if let Ok(mut map) = rpc_pending.lock() {
                map.remove(&rpc_id);
            }
            Err("设备连接操作超时".into())
        }
    }
}

#[tauri::command]
pub(crate) fn phone_start(app: AppHandle, phone: State<'_, Phone>) -> Result<Value, String> {
    let (_input, status, ..) = ensure_bridge(&app, &phone)?;
    let msg = json!({"message": "手机连接服务已开启，已配对设备可直接发现并连接"});
    if let Ok(mut st) = status.lock() {
        if st.is_null() || (st["type"] != "confirm" && st["code"].is_null()) {
            *st = msg.clone();
        }
        return Ok(st.clone());
    }
    Ok(msg)
}

#[tauri::command]
pub(crate) fn phone_open(app: AppHandle, phone: State<'_, Phone>) -> Result<Value, String> {
    let (input, status, ..) = ensure_bridge(&app, &phone)?;
    send(&input, json!({"open": true}))?;
    if let Ok(mut st) = status.lock() {
        *st = json!({"message": "90 秒内可在其他设备（手机或电脑）选择此电脑配对"});
    }
    Ok(json!({"message": "正在开启配对"}))
}

#[tauri::command]
pub(crate) fn phone_status(phone: State<'_, Phone>) -> Result<Value, String> {
    let link = phone.0.lock().map_err(|e| e.to_string())?;
    let Some(link) = link.as_ref() else {
        return Ok(Value::Null);
    };
    link.status
        .lock()
        .map(|status| status.clone())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn phone_decide(
    request: u64,
    accept: bool,
    phone: State<'_, Phone>,
) -> Result<(), String> {
    let link = phone.0.lock().map_err(|e| e.to_string())?;
    let link = link.as_ref().ok_or("设备连接已结束")?;
    let mut status = link.status.lock().map_err(|e| e.to_string())?;
    if status["type"] != "confirm" || status["request"].as_u64() != Some(request) {
        return Err("这次配对已结束".into());
    }
    send(&link.input, json!({"request": request, "value": accept}))?;
    *status = json!({"message": "正在完成配对"});
    Ok(())
}

#[tauri::command]
pub(crate) async fn remote_discover(app: AppHandle, phone: State<'_, Phone>) -> Result<Value, String> {
    let (input, _, _, rpc_pending, rpc_seq) = ensure_bridge(&app, &phone)?;
    tauri::async_runtime::spawn_blocking(move || {
        call_rpc(
            &input,
            &rpc_pending,
            &rpc_seq,
            "discover",
            json!({"timeoutMs": 1400}),
            Duration::from_secs(6),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn remote_connect(
    app: AppHandle,
    host: Value,
    phone: State<'_, Phone>,
) -> Result<Value, String> {
    let (input, _, _, rpc_pending, rpc_seq) = ensure_bridge(&app, &phone)?;
    tauri::async_runtime::spawn_blocking(move || {
        call_rpc(
            &input,
            &rpc_pending,
            &rpc_seq,
            "pair-connect",
            json!({"host": host}),
            Duration::from_secs(95),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn remote_disconnect(app: AppHandle, phone: State<'_, Phone>) -> Result<Value, String> {
    let (input, _, _, rpc_pending, rpc_seq) = ensure_bridge(&app, &phone)?;
    tauri::async_runtime::spawn_blocking(move || {
        call_rpc(
            &input,
            &rpc_pending,
            &rpc_seq,
            "disconnect",
            json!({}),
            Duration::from_secs(5),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn remote_status(phone: State<'_, Phone>) -> Result<Value, String> {
    let link = phone.0.lock().map_err(|e| e.to_string())?;
    let Some(link) = link.as_ref() else {
        return Ok(json!({
            "connectedHost": null,
            "code": null,
            "busy": false,
            "error": null,
            "warning": null,
            "snapshot": null,
            "queue": null,
            "pairedIds": []
        }));
    };
    link.remote_status
        .lock()
        .map(|s| s.clone())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn remote_command(
    app: AppHandle,
    action: String,
    id: Option<String>,
    value: Option<u64>,
    context: Option<String>,
    phone: State<'_, Phone>,
) -> Result<Value, String> {
    let (input, _, _, rpc_pending, rpc_seq) = ensure_bridge(&app, &phone)?;
    let timeout = if matches!(
        action.as_str(),
        "play-track" | "receive" | "queue-play" | "next" | "previous" | "queue-add" | "queue-add-next"
    ) {
        Duration::from_secs(38)
    } else {
        Duration::from_secs(10)
    };
    tauri::async_runtime::spawn_blocking(move || {
        call_rpc(
            &input,
            &rpc_pending,
            &rpc_seq,
            "command",
            json!({"action": action, "id": id, "value": value, "context": context}),
            timeout,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn remote_transfer_to_remote(
    app: AppHandle,
    phone: State<'_, Phone>,
) -> Result<Value, String> {
    let playback = app.state::<Playback>().inner().clone();
    let snap = playback.request(Command::Snapshot).await?;
    let song = snap.current_song.as_ref().ok_or("当前没有正在播放的本地歌曲")?;
    if !valid_id(&song.id) {
        return Err("当前曲目仅限本地文件，无法流转到远程设备".into());
    }
    let position_ms = (snap.position.max(0.0) * 1000.0).round() as u64;
    let (input, _, _, rpc_pending, rpc_seq) = ensure_bridge(&app, &phone)?;
    let song_id = song.id.clone();
    let queue = queue_context(&snap);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let status = call_rpc(&input, &rpc_pending, &rpc_seq, "command", json!({"action":"status"}), Duration::from_secs(8))?;
        let mut payload = json!({"action":"receive","id":song_id,"value":position_ms});
        if status["handoffQueue"] == true { payload["context"] = json!(queue.to_string()); }
        call_rpc(
            &input,
            &rpc_pending,
            &rpc_seq,
            "command",
            payload,
            Duration::from_secs(38),
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    if result["id"] != song.id || result["playing"] != true { return Err("接收端尚未开始播放".into()); }
    if playback.request(Command::Snapshot).await?.current_song.as_ref().map(|s| &s.id) == Some(&song.id) {
        playback.request(Command::Pause).await?;
    }
    Ok(result)
}

#[tauri::command]
pub(crate) async fn remote_transfer_to_pc(
    app: AppHandle,
    phone: State<'_, Phone>,
) -> Result<Value, String> {
    let (input, _, _, rpc_pending, rpc_seq) = ensure_bridge(&app, &phone)?;
    let remote = {
        let input = Arc::clone(&input);
        let rpc_pending = Arc::clone(&rpc_pending);
        let rpc_seq = Arc::clone(&rpc_seq);
        tauri::async_runtime::spawn_blocking(move || {
            call_rpc(
                &input,
                &rpc_pending,
                &rpc_seq,
                "command",
                json!({"action": "status"}),
                Duration::from_secs(10),
            )
        })
        .await
        .map_err(|e| e.to_string())??
    };
    let id = remote["id"]
        .as_str()
        .filter(|s| valid_id(s))
        .ok_or("远程设备当前没有可接力的在线歌曲")?
        .to_owned();
    let pos_ms = remote["positionMs"].as_u64().unwrap_or(0);
    let queue = {
        let (link, pending, seq) = (input.clone(), rpc_pending.clone(), rpc_seq.clone());
        tauri::async_runtime::spawn_blocking(move || call_rpc(&link,&pending,&seq,"command",json!({"action":"queue"}),Duration::from_secs(6)))
            .await.ok().and_then(Result::ok).unwrap_or_default()
    };
    let playback = app.state::<Playback>().inner().clone();
    let snap = receive_song(&app, &id, &queue).await?;
    if !snap.playing || snap.current_song.as_ref().map(|s| &s.id) != Some(&id) {
        return Err("电脑尚未开始播放".into());
    }
    if pos_ms > 0 {
        let _ = playback.request(Command::Seek(pos_ms as f64 / 1000.0)).await;
    }
    let _ = tauri::async_runtime::spawn_blocking(move || {
        call_rpc(
            &input,
            &rpc_pending,
            &rpc_seq,
            "command",
            json!({"action": "release", "id": id}),
            Duration::from_secs(8),
        )
    })
    .await;
    Ok(state(&snap))
}

fn queue_context(snap: &Snapshot) -> Value {
    let first = snap.index.unwrap_or(0).saturating_sub(50);
    let items: Vec<_> = snap.queue_songs.iter().enumerate().skip(first).take(150).filter_map(|(i,s)| {
        let s = s.as_ref().filter(|s| valid_id(&s.id))?;
        Some(json!({"id":s.id,"title":s.title.chars().take(120).collect::<String>(),"artist":s.detail.chars().take(100).collect::<String>(),"selected":Some(i)==snap.index}))
    }).collect();
    json!({"items":items})
}

fn unpack_queue(id: &str, queue: &Value) -> Option<(Vec<Song>,usize)> {
    let rows = queue["items"].as_array()?;
    let selected = rows.iter().position(|v| v["selected"] == true && v["id"] == id)?;
    let mut index = None;
    let mut tracks = vec![];
    for (i,v) in rows.iter().enumerate().skip(selected.saturating_sub(50)).take(150) {
        let Some(video) = v["id"].as_str().filter(|v| valid_id(v)) else { continue };
        if selected == i { index = Some(tracks.len()); }
        tracks.push(Song{id:video.into(),title:v["title"].as_str().unwrap_or(video).chars().take(180).collect(),
            detail:v["artist"].as_str().unwrap_or("").chars().take(160).collect(),cover:format!("https://i.ytimg.com/vi/{video}/hqdefault.jpg")});
    }
    Some((tracks,index?))
}

async fn receive_song(app: &AppHandle,id:&str, queue:&Value) -> Result<Snapshot,String> {
    if let Some((songs,index)) = unpack_queue(id,queue) {
        return crate::catalog::queue_collection(app.clone(),songs,QueueMode::Play,Some(index),Some(false),app.state::<Playback>()).await;
    }
    play_song(app.clone(),lookup_song(id.to_owned()).await,app.state::<Playback>().inner().clone()).await
}

#[test]
fn handoff_keeps_duplicates_and_selected_index() {
    let queue=json!({"items":[{"id":"local"},{"id":"01234567890"},{"id":"01234567890","selected":true}]});
    assert_eq!(unpack_queue("01234567890",&queue).unwrap().1,1);
    assert!(unpack_queue("01234567891",&queue).is_none());
}

pub(crate) fn state(snapshot: &Snapshot) -> Value {
    let song = snapshot.current_song.as_ref();
    use std::hash::{Hash,Hasher};
    let mut revision=std::collections::hash_map::DefaultHasher::new();
    snapshot.queue_ids.hash(&mut revision);
    snapshot.index.hash(&mut revision);
    snapshot.shuffle.hash(&mut revision);
    snapshot.repeat_one.hash(&mut revision);
    snapshot.repeat_all.hash(&mut revision);
    json!({
        "lyricsRevision":crate::lyrics::connect_sync::revision(),"handoffQueue":true, "queueRevision":revision.finish().to_string(), "librarySync":true,
        "id": song.map(|s| s.id.as_str()).unwrap_or_default(),
        "title": song.map(|s| s.title.as_str()).unwrap_or_default(),
        "artist": song.map(|s| s.detail.as_str()).unwrap_or_default(),
        "playing": snapshot.playing,
        "wasPlaying": snapshot.playing,
        "volume": (snapshot.volume * 100.0).round() as u32,
        "positionMs": (snapshot.position * 1000.0) as u64,
        "durationMs": (snapshot.duration.unwrap_or(0.0) * 1000.0) as u64,
    })
}

struct RemoteLoad {
    finished: mpsc::Receiver<()>,
    reported: Value,
}

fn execute(
    app: &AppHandle,
    output: &Input,
    remote_load: &mut Option<RemoteLoad>,
    event: Value,
) -> Result<Option<Value>, String> {
    let playback = app.state::<Playback>().inner().clone();
    let action = event["action"].as_str().unwrap_or_default();
    if matches!(action,"lyrics-sources"|"lyrics-select"|"lyrics-current"|"lyrics-cache-record"|"lyrics-cache-page"|"lyrics-put"|"favorites-sync") {
        let app=app.clone();
        let output=Arc::clone(output);
        tauri::async_runtime::spawn_blocking(move || {
            let request=&event["request"];
            let response=match crate::lyrics::connect_sync::request(&app,&event) {
                Ok(value)=>json!({"request":request,"value":value}),
                Err(error)=>json!({"request":request,"error":error})
            };
            let _=self::send(&output,response);
        });
        return Ok(None)
    }
    let send = |command| playback.request_blocking(command);
    let id = event["id"].as_str().filter(|id| valid_id(id));
    let value = event["value"].as_u64().unwrap_or_default();
    if let Some(load) = remote_load {
        if matches!(load.finished.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            return if action == "status" {
                Ok(Some(load.reported.clone()))
            } else {
                Err("电脑正在加载歌曲".into())
            };
        }
        *remote_load = None;
    }
    let snapshot = match action {
        "status" => send(Command::Snapshot)?,
        "play" => send(Command::Toggle)?,
        "resume" => send(Command::Resume)?,
        "pause" => send(Command::Pause)?,
        "release" => {
            let before = send(Command::Snapshot)?;
            if id.is_none() || before.current_song.as_ref().map(|song| song.id.as_str()) != id {
                return Err("当前播放的歌曲已改变".into());
            }
            let mut result = state(&send(Command::Pause)?);
            result["wasPlaying"] = json!(before.playing);
            return Ok(Some(result));
        }
        "next" => {
            let current = send(Command::Snapshot)?;
            let has_next_item = current.index.is_some_and(|i| i + 1 < current.queue.len());
            if has_next_item {
                let snap = send(Command::Next)?;
                maybe_refill_remote_radio(app, &playback, &snap);
                snap
            } else if let Some(seed) = current.current_song.as_ref().map(|s| s.id.clone()).filter(|id| valid_id(id)) {
                let app = app.clone();
                let playback = playback.clone();
                let output = Arc::clone(output);
                let request = event["request"].clone();
                tauri::async_runtime::spawn(async move {
                    let response = match crate::discovery::radio_tracks(seed).await {
                        Ok(items) => {
                            let existing: std::collections::HashSet<String> = current
                                .queue_ids
                                .iter()
                                .flatten()
                                .cloned()
                                .collect();
                            let fresh: Vec<Song> = items
                                .into_iter()
                                .filter(|it| !existing.contains(&it.id))
                                .map(|it| Song {
                                    id: it.id,
                                    title: it.title,
                                    detail: it.detail,
                                    cover: it.cover,
                                })
                                .take(15)
                                .collect();
                            if let Some(first) = fresh.first().cloned() {
                                let rest: Vec<Song> = fresh.into_iter().skip(1).collect();
                                match play_song(app.clone(), first, playback.clone()).await {
                                    Ok(snap) => {
                                        if !rest.is_empty() {
                                            let queued: Vec<_> = rest
                                                .into_iter()
                                                .filter_map(|s| queue_path(&app, &s.id).ok().map(|p| (p, s)))
                                                .collect();
                                            if !queued.is_empty() {
                                                let _ = playback
                                                    .request(Command::QueueOnline(queued, QueueMode::Append, 0, false, None))
                                                    .await;
                                            }
                                        }
                                        json!({"request": request, "value": state(&snap)})
                                    }
                                    Err(e) => json!({"request": request, "error": e}),
                                }
                            } else {
                                json!({"request": request, "value": state(&current)})
                            }
                        }
                        Err(_) => json!({"request": request, "value": state(&current)}),
                    };
                    let _ = self::send(&output, response);
                });
                return Ok(None);
            } else {
                send(Command::Next)?
            }
        }
        "previous" => send(Command::Previous)?,
        "seek" => send(Command::Seek(value as f64 / 1000.0))?,
        "volume-set" => send(Command::Volume(value.min(100) as f32 / 100.0))?,
        "queue-shuffle" => send(Command::Shuffle)?,
        "queue-repeat" => send(Command::CycleRepeat)?,
        "queue" => {
            let snapshot = send(Command::Snapshot)?;
            let items: Vec<_> = snapshot
                .queue
                .iter()
                .zip(&snapshot.queue_ids)
                .enumerate()
                .filter_map(|(index, (title, qid))| {
                    let vid = qid.as_ref()?;
                    let artist = snapshot
                        .queue_songs
                        .get(index)
                        .and_then(|s| s.as_ref())
                        .map(|s| s.detail.as_str())
                        .unwrap_or("");
                    Some(json!({
                        "id": vid,
                        "title": title,
                        "artist": artist,
                        "index": index,
                        "selected": snapshot.index == Some(index)
                    }))
                })
                .collect();
            let repeat = if snapshot.repeat_one {
                "one"
            } else if snapshot.repeat_all {
                "all"
            } else {
                "off"
            };
            return Ok(Some(
                json!({"items": items, "options": {"shuffle": {"pressed": snapshot.shuffle}, "repeat": {"pressed": repeat != "off", "mode": repeat}}}),
            ));
        }
        "queue-play" => {
            let snapshot = send(Command::Snapshot)?;
            let index = usize::try_from(value).map_err(|e| e.to_string())?;
            if id.is_none() || snapshot.queue_ids.get(index).and_then(Option::as_deref) != id {
                return Err("队列已更新".into());
            }
            send(Command::Play(index))?
        }
        "queue-add" | "queue-add-next" => {
            let track_id = id.ok_or("无效歌曲")?.to_owned();
            let app = app.clone();
            let output = Arc::clone(output);
            let request = event["request"].clone();
            let mode = if action == "queue-add-next" {
                QueueMode::Next
            } else {
                QueueMode::Append
            };
            tauri::async_runtime::spawn(async move {
                let song = lookup_song(track_id).await;
                let response = match queue_path(&app, &song.id) {
                    Ok(path) => match playback
                        .request(Command::QueueOnline(vec![(path, song)], mode, 0, false, None))
                        .await
                    {
                        Ok(snap) => json!({"request": request, "value": state(&snap)}),
                        Err(e) => json!({"request": request, "error": e}),
                    },
                    Err(e) => json!({"request": request, "error": e}),
                };
                let _ = self::send(&output, response);
            });
            return Ok(None);
        }
        "play-track" | "receive" => {
            let id = id.ok_or("无效歌曲")?.to_owned();
            let queue = event["context"].as_str().filter(|_| action=="receive").and_then(|v| serde_json::from_str(v).ok()).unwrap_or_default();
            let app = app.clone();
            let output = Arc::clone(output);
            let request = event["request"].clone();
            let snapshot = send(Command::Snapshot)?;
            let (signal, finished) = mpsc::channel();
            tauri::async_runtime::spawn(async move {
                let response = match receive_song(&app,&id,&queue).await {
                    Ok(result)
                        if result.playing
                            && result
                                .current_song
                                .as_ref()
                                .is_some_and(|current| current.id == id) =>
                    {
                        let result = if value > 0 {
                            playback
                                .request(Command::Seek(value as f64 / 1000.0))
                                .await
                                .unwrap_or(result)
                        } else {
                            result
                        };
                        maybe_refill_remote_radio(&app, &playback, &result);
                        json!({"request": request, "value": state(&result)})
                    }
                    _ => json!({"request": request, "error": "电脑无法播放这首歌"}),
                };
                let _ = signal.send(());
                let _ = self::send(&output, response);
            });
            *remote_load = Some(RemoteLoad {
                finished,
                reported: state(&snapshot),
            });
            return Ok(None);
        }
        _ => return Err("桌面端暂未提供这项遥控功能".into()),
    };
    if action == "status" {
        maybe_refill_remote_radio(app, &playback, &snapshot);
    }
    Ok(Some(state(&snapshot)))
}

fn maybe_refill_remote_radio(app: &AppHandle, playback: &Playback, snap: &Snapshot) {
    static LAST_SEED: std::sync::OnceLock<Mutex<Option<(String, std::time::Instant)>>> = std::sync::OnceLock::new();
    let Some(cur) = snap.current_song.as_ref() else { return };
    if !valid_id(&cur.id) || snap.repeat_one {
        return;
    }
    let idx = snap.index.unwrap_or(0);
    let remaining = snap.queue.len().saturating_sub(idx + 1);
    if remaining >= 3 {
        return;
    }
    let seed = cur.id.clone();
    let lock = LAST_SEED.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        if let Some((ref prev, at)) = *guard {
            if prev == &seed && at.elapsed() < Duration::from_secs(90) {
                return;
            }
        }
        *guard = Some((seed.clone(), std::time::Instant::now()));
    }
    let app = app.clone();
    let playback = playback.clone();
    let existing_ids: std::collections::HashSet<String> = snap
        .queue_ids
        .iter()
        .flatten()
        .cloned()
        .collect();
    tauri::async_runtime::spawn(async move {
        let Ok(items) = crate::discovery::radio_tracks(seed).await else { return };
        let queued: Vec<_> = items
            .into_iter()
            .filter(|it| !existing_ids.contains(&it.id))
            .take(12)
            .filter_map(|it| {
                let song = Song {
                    id: it.id,
                    title: it.title,
                    detail: it.detail,
                    cover: it.cover,
                };
                queue_path(&app, &song.id).ok().map(|p| (p, song))
            })
            .collect();
        if !queued.is_empty() {
            let _ = playback
                .request(Command::QueueOnline(queued, QueueMode::Append, 0, false, None))
                .await;
        }
    });
}

pub(crate) async fn lookup_song(id: String) -> Song {
    let fallback = id.clone();
    let work = tauri::async_runtime::spawn_blocking(move || {
        let mut builder = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(4)));
        if let Some(proxy_url) = crate::settings_tools::current_proxy() {
            if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
                builder = builder.proxy(Some(proxy));
            }
        }
        let agent: ureq::Agent = builder.build().into();
        let url = format!(
            "https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={id}&format=json"
        );
        let metadata = agent
            .get(&url)
            .call()
            .ok()
            .and_then(|mut r| {
                r.body_mut()
                    .with_config()
                    .limit(16_384)
                    .read_json::<Value>()
                    .ok()
            })
            .unwrap_or_default();
        Song {
            title: metadata["title"].as_str().unwrap_or(&id).to_owned(),
            detail: metadata["author_name"].as_str().unwrap_or("").to_owned(),
            cover: format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"),
            id,
        }
    })
    .await;
    work.unwrap_or_else(|_| Song {
        title: fallback.clone(),
        id: fallback,
        detail: String::new(),
        cover: String::new(),
    })
}

#[tauri::command]
pub(crate) async fn resolve_song_meta(id: String) -> Song {
    lookup_song(id).await
}

static ORIG_TITLE_CACHE: std::sync::OnceLock<Mutex<HashMap<String, String>>> =
    std::sync::OnceLock::new();
static ORIG_CACHE_LOADED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn orig_cache_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("original-titles.json"))
}

fn ensure_orig_cache(app: &AppHandle) -> &'static Mutex<HashMap<String, String>> {
    let cell = ORIG_TITLE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if !ORIG_CACHE_LOADED.swap(true, Ordering::AcqRel) {
        if let Some(path) = orig_cache_path(app) {
            if let Ok(raw) = std::fs::read_to_string(&path) {
                if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&raw) {
                    if let Ok(mut guard) = cell.lock() {
                        guard.extend(map);
                    }
                }
            }
        }
    }
    cell
}

fn persist_orig_cache(app: &AppHandle, cache: &HashMap<String, String>) {
    if let Some(path) = orig_cache_path(app) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // Keep cache bounded cleanly at ~4000 entries
        if cache.len() <= 4000 {
            if let Ok(body) = serde_json::to_string(cache) {
                let _ = std::fs::write(path, body);
            }
        }
    }
}

fn norm_title_cmp(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn clean_oembed_title(raw: &str, artist: &str) -> String {
    let mut s = raw
        .replace("&amp;", "&")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&nbsp;", " ")
        .trim()
        .to_owned();
    let artist_clean = crate::lyrics::clean_song_artist(artist);
    if !artist_clean.is_empty() {
        for sep in [" - ", " / ", " – ", " — "] {
            let prefix = format!("{artist_clean}{sep}");
            if s.to_lowercase().starts_with(&prefix.to_lowercase()) {
                let rest = s[prefix.len()..].trim();
                if !rest.is_empty() {
                    s = rest.to_owned();
                    break;
                }
            }
        }
    }
    // Strip trailing MV/Official bracket tags without touching real musical version tags like (MyGO!!!!! ver.)
    crate::lyrics::clean_song_title(&s)
}

pub(crate) fn format_bilingual_title(original: &str, localized: &str, artist: &str) -> String {
    let loc = localized.trim();
    if loc.is_empty() {
        return original.trim().to_owned();
    }
    // Already formatted as (orig) - localized
    if loc.starts_with('(') && loc.contains(") - ") {
        return loc.to_owned();
    }
    let orig = clean_oembed_title(original, artist);
    if orig.is_empty() {
        return loc.to_owned();
    }
    let n_orig = norm_title_cmp(&orig);
    let n_loc = norm_title_cmp(loc);
    if n_orig.is_empty() || n_orig == n_loc {
        return loc.to_owned();
    }
    // Avoid duplicating when one is purely an extended MV caption of the same script
    let orig_non_ascii = orig.chars().any(|c| !c.is_ascii());
    let loc_non_ascii = loc.chars().any(|c| !c.is_ascii());
    if orig_non_ascii == loc_non_ascii && (n_orig.contains(&n_loc) || n_loc.contains(&n_orig)) {
        return loc.to_owned();
    }
    format!("({orig}) - {loc}")
}

fn fetch_oembed_title_sync(id: &str) -> Option<(String, String)> {
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    let agent: ureq::Agent = builder.build().into();
    let url = format!(
        "https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={id}&format=json"
    );
    let metadata = agent
        .get(&url)
        .call()
        .ok()
        .and_then(|mut r| {
            r.body_mut()
                .with_config()
                .limit(16_384)
                .read_json::<Value>()
                .ok()
        })?;
    let title = metadata["title"].as_str()?.trim();
    if title.is_empty() || title == id {
        return None;
    }
    let author = metadata["author_name"].as_str().unwrap_or("").trim();
    Some((title.to_owned(), author.to_owned()))
}

pub(crate) fn apply_cached_bilingual_title(app: &AppHandle, song: &mut Song) -> bool {
    if !valid_id(&song.id) {
        return true;
    }
    let cell = ensure_orig_cache(app);
    if let Ok(guard) = cell.lock() {
        if let Some(orig) = guard.get(&song.id) {
            if !orig.is_empty() {
                song.title = format_bilingual_title(orig, &song.title, &song.detail);
            }
            return true;
        }
    }
    false
}

pub(crate) fn spawn_title_enrichment(
    app: AppHandle,
    playback: Playback,
    songs: Vec<Song>,
) {
    if songs.is_empty() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let cell = ensure_orig_cache(&app);
        let mut updated_cache = false;
        for song in songs.into_iter().take(16) {
            if !valid_id(&song.id) {
                continue;
            }
            let cached = cell.lock().ok().and_then(|g| g.get(&song.id).cloned());
            let orig = match cached {
                Some(v) => v,
                None => {
                    let id_clone = song.id.clone();
                    let fetched = tauri::async_runtime::spawn_blocking(move || {
                        fetch_oembed_title_sync(&id_clone)
                    })
                    .await
                    .ok()
                    .flatten();
                    match fetched {
                        Some((t, _)) => {
                            if let Ok(mut g) = cell.lock() {
                                g.insert(song.id.clone(), t.clone());
                                updated_cache = true;
                            }
                            t
                        }
                        None => continue,
                    }
                }
            };
            let formatted = format_bilingual_title(&orig, &song.title, &song.detail);
            if formatted != song.title {
                let _ = playback
                    .request(Command::UpdateSongTitle(song.id.clone(), formatted))
                    .await;
            }
        }
        if updated_cache {
            if let Ok(g) = cell.lock() {
                persist_orig_cache(&app, &g);
            }
        }
    });
}

#[tauri::command]
pub(crate) async fn resolve_original_titles(
    app: AppHandle,
    songs: Vec<Song>,
) -> HashMap<String, String> {
    let cell = ensure_orig_cache(&app);
    let mut out = HashMap::new();
    let mut missing = Vec::new();
    {
        if let Ok(guard) = cell.lock() {
            for song in songs.into_iter().take(20) {
                if !valid_id(&song.id) {
                    continue;
                }
                if let Some(orig) = guard.get(&song.id) {
                    let formatted = format_bilingual_title(orig, &song.title, &song.detail);
                    if formatted != song.title {
                        out.insert(song.id, formatted);
                    }
                } else {
                    missing.push(song);
                }
            }
        }
    }
    if missing.is_empty() {
        return out;
    }
    let mut handles = Vec::new();
    for song in missing.into_iter().take(12) {
        handles.push(tauri::async_runtime::spawn_blocking(move || {
            let fetched = fetch_oembed_title_sync(&song.id);
            (song, fetched)
        }));
    }
    let mut changed = false;
    for h in handles {
        if let Ok((song, Some((orig, _)))) = h.await {
            if let Ok(mut guard) = cell.lock() {
                guard.insert(song.id.clone(), orig.clone());
                changed = true;
            }
            let formatted = format_bilingual_title(&orig, &song.title, &song.detail);
            if formatted != song.title {
                out.insert(song.id, formatted);
            }
        }
    }
    if changed {
        if let Ok(guard) = cell.lock() {
            persist_orig_cache(&app, &guard);
        }
    }
    out
}
