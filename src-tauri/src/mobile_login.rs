use crate::browser_sync::Item;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

#[tauri::command]
pub async fn mobile_library(
    app: AppHandle,
    playlist: Option<String>,
    fresh: Option<bool>,
) -> Result<Vec<Item>, String> {
    if crate::desktop_settings::is_offline_mode(&app) {
        return Err("离线模式下无法登录，请先关闭离线模式或恢复网络连接".into());
    }
    if app.get_webview_window("music-account").is_some() {
        return Err("请先完成已打开的账号窗口".into());
    }
    let is_fresh = fresh.unwrap_or(false);
    if is_fresh {
        let app_clear = app.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            crate::account::clear_music_account_session(&app_clear);
        })
        .await;
    }
    let page = match &playlist {
        Some(id) if super::browser_sync::valid(id) => {
            format!("https://music.youtube.com/playlist?list={id}")
        }
        Some(_) => return Err("歌单编号无效".into()),
        None => "https://music.youtube.com/library/playlists".to_owned(),
    };
    let mut login = url::Url::parse(if is_fresh {
        "https://accounts.google.com/AccountChooser"
    } else {
        "https://accounts.google.com/ServiceLogin"
    })
    .unwrap();
    login.query_pairs_mut().append_pair("continue", &page);
    let initial_url = if is_fresh {
        url::Url::parse("about:blank").unwrap()
    } else {
        login.clone()
    };
    let mut builder = WebviewWindowBuilder::new(&app, "music-account", WebviewUrl::External(initial_url))
        .title("YTM Desk · 登录 YouTube Music（登录后自动同步）")
        .inner_size(900., 700.)
        .data_directory(
            app.path()
                .app_local_data_dir()
                .map_err(|e| e.to_string())?
                .join("music-account"),
        )
        .on_navigation(|u| {
            u.as_str() == "about:blank"
                || (u.scheme() == "https"
                    && u.host_str().is_some_and(|h| {
                        h == "google.com"
                            || h.ends_with(".google.com")
                            || h == "youtube.com"
                            || h.ends_with(".youtube.com")
                    }))
        });
    #[cfg(not(target_os = "windows"))]
    {
        builder = builder.user_agent(crate::COMPAT_WEBVIEW_UA);
    }
    let win = builder.build().map_err(|e| e.to_string())?;
    if is_fresh {
        let _ = win.clear_all_browsing_data();
        let _ = win.navigate(login);
    }
    let collect = include_str!("../browser-sync/collect.js");
    let script = format!(
        r#"(()=>{{
        if(location.origin!=='https://music.youtube.com')return null;
        if(!document.body)return null;
        const collectNow=()=>{{
            const rows=({collect})({expected});
            const img=document.querySelector('ytmusic-nav-bar ytmusic-settings-button img#img, ytmusic-masthead ytmusic-settings-button img, #avatar-btn img#img, ytmusic-settings-button img');
            const avatar=img?.src&&/^https:\/\//i.test(img.src)?img.src:'';
            const name=(window.ytcfg?.get?.('ACCOUNT_NAME')||'').trim();
            const loggedIn=window.ytcfg?.get?.('LOGGED_IN')===true||Boolean(avatar)||Boolean(name);
            return {{rows,profile:{{name,avatar}},loggedIn}};
        }};
        let button=document.getElementById('desk-finish-library');
        if(!button){{
            button=document.createElement('button');button.id='desk-finish-library';button.textContent='等待登录完成后自动同步…';
            button.style.cssText='position:fixed;z-index:2147483647;bottom:92px;right:24px;background:#cbbfff;color:#211b30;border:0;border-radius:18px;padding:12px 20px;font:600 15px sans-serif;cursor:pointer;box-shadow:0 8px 24px rgba(0,0,0,.35)';
            document.body.append(button);
            button.onclick=()=>{{try{{const data=collectNow();if(data.rows.length||data.loggedIn)button.dataset.rows=JSON.stringify({{rows:data.rows,profile:data.profile}});else button.textContent='请先完成 Google 登录，登录后将自动同步';}}catch(e){{button.textContent=e.message}}}};
        }}
        if(!button.dataset.rows){{
            try{{
                const data=collectNow();
                if(data.loggedIn){{
                    const now=Date.now();
                    if(!window.__deskAutoLoginAt)window.__deskAutoLoginAt=now;
                    if(data.rows.length>0){{
                        if(!window.__deskRowsFoundAt)window.__deskRowsFoundAt=now;
                        button.textContent='登录成功，正在自动同步（'+data.rows.length+' 项）…';
                        if(now-window.__deskRowsFoundAt>=900){{
                            button.dataset.rows=JSON.stringify({{rows:data.rows,profile:data.profile}});
                        }}
                    }}else{{
                        button.textContent='已登录，正在读取歌单…';
                        if(now-window.__deskAutoLoginAt>=4500){{
                            button.dataset.rows=JSON.stringify({{rows:[],profile:data.profile}});
                        }}
                    }}
                }}
            }}catch(_e){{}}
        }}
        return button.dataset.rows?JSON.parse(button.dataset.rows):null;
    }})()"#,
        expected = serde_json::to_string(&playlist).unwrap()
    );
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(600);
        while Instant::now() < deadline {
            if app.get_webview_window("music-account").is_none() {
                return Err("已关闭登录窗口".into());
            }
            if win
                .url()
                .ok()
                .is_some_and(|u| u.host_str() == Some("music.youtube.com"))
            {
                let (tx, rx) = std::sync::mpsc::channel();
                if win
                    .eval_with_callback(&script, move |result| {
                        let _ = tx.send(result);
                    })
                    .is_ok()
                {
                    if let Ok(raw) = rx.recv_timeout(Duration::from_secs(2)) {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                            if let Ok(items) = serde_json::from_value::<Vec<Item>>(val["rows"].clone()) {
                                let p_name = val["profile"]["name"].as_str().unwrap_or_default();
                                let p_avatar = val["profile"]["avatar"].as_str().unwrap_or_default();
                                let profile = if !p_avatar.is_empty() || !p_name.is_empty() {
                                    crate::account::save_profile(&app_handle, p_name, p_avatar)
                                } else {
                                    crate::account::AccountProfile::default()
                                };
                                if let Ok(dir) = app_handle.path().app_local_data_dir() {
                                    let _ = std::fs::create_dir_all(dir.join("music-account"));
                                }
                                crate::discovery::clear_auth_cache();
                                crate::account::emit_account_changed(&app_handle, true, false, profile);
                                let _ = win.close();
                                return Ok(items);
                            }
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(700));
        }
        let _ = win.close();
        Err("等待登录超时，请重新打开".into())
    })
    .await
    .map_err(|_| "登录窗口中断".to_string())?
}

#[tauri::command]
pub async fn account_home(
    app: AppHandle,
    more_after: Option<usize>,
    mixes: Option<bool>,
    library: Option<String>,
) -> Result<Vec<crate::discovery::Shelf>, String> {
    static ACCOUNT_HOME_LOCK: std::sync::OnceLock<tauri::async_runtime::Mutex<()>> = std::sync::OnceLock::new();
    let _account_lock = ACCOUNT_HOME_LOCK
        .get_or_init(|| tauri::async_runtime::Mutex::new(()))
        .lock()
        .await;
    let directory = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("music-account");
    if !directory.exists() {
        return Ok(vec![]);
    }
    // macOS WKWebView shares one cookie store; without a live session cookie the embedded
    // YouTube Music page would just render guest content, so report "not signed in".
    #[cfg(target_os = "macos")]
    {
        let probe_app = app.clone();
        let signed_in = tauri::async_runtime::spawn_blocking(move || {
            crate::discovery::shared_store_has_session(&probe_app)
        })
        .await
        .unwrap_or(false);
        if !signed_in {
            return Ok(vec![]);
        }
    }
    let mixes = mixes.unwrap_or(false);
    let (label, url) = match library.as_deref() {
        Some("playlists") => (
            "account-library",
            "https://music.youtube.com/library/playlists",
        ),
        Some("history") => (
            "account-library",
            "https://music.youtube.com/browse/FEmusic_history",
        ),
        Some("recap") => (
            "account-library",
            "https://music.youtube.com/browse/FEmusic_listening_review",
        ),
        Some(_) => return Err("音乐库分类无效".into()),
        None if mixes => (
            "account-mixes",
            "https://music.youtube.com/browse/FEmusic_mixed_for_you",
        ),
        None => ("account-feed", "https://music.youtube.com/"),
    };
    let win = if let Some(window) = app.get_webview_window(label) {
        if more_after.is_none() {
            window
                .navigate(url.parse().unwrap())
                .map_err(|e| e.to_string())?;
        }
        window
    } else if more_after.is_some() {
        return Err("账号首页已关闭，请先刷新推荐".into());
    } else {
        let mut builder = WebviewWindowBuilder::new(&app, label, WebviewUrl::External(url.parse().unwrap()))
            .visible(false)
            .focused(false)
            .data_directory(directory)
            .on_navigation(|u| u.scheme() == "https" && u.host_str() == Some("music.youtube.com"));
        #[cfg(not(target_os = "windows"))]
        {
            builder = builder.user_agent(crate::COMPAT_WEBVIEW_UA);
        }
        builder.build().map_err(|e| e.to_string())?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(if more_after.is_some() { 10 } else { 18 });
        if more_after.is_some() {
            win.eval(r#"(() => {
              const browse = document.querySelector('ytmusic-browse-response');
              const scroller = document.scrollingElement || document.documentElement || document.body;
              if (scroller) {
                scroller.scrollTop = scroller.scrollHeight;
                window.scrollTo(0, scroller.scrollHeight);
                window.dispatchEvent(new Event('scroll'));
              }
              const cont = browse?.querySelector('ytmusic-continuation-item-renderer');
              if (cont) {
                cont.scrollIntoView({ block: 'end' });
                cont.querySelector('button, tp-yt-paper-button')?.click();
              } else {
                const last = [...(browse?.querySelectorAll('ytmusic-carousel-shelf-renderer, ytmusic-shelf-renderer') ?? [])].at(-1);
                last?.scrollIntoView({ block: 'end' });
              }
            })()"#).map_err(|e| e.to_string())?;
        }
        let script = include_str!("account_home.js");
        let app_handle = app.clone();
        let mut result = if more_after.is_some() {Ok(vec![])} else {Err("未读取到账号推荐，请检查应用内登录状态后重试".into())};
        while Instant::now() < deadline {
            let (tx, rx) = std::sync::mpsc::channel();
            if win.eval_with_callback(script, move |raw| { let _ = tx.send(raw); }).is_err() { break; }
            if let Ok(raw) = rx.recv_timeout(Duration::from_secs(2)) {
                if let Ok(data) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(p) = data.get("profile").filter(|p| !p.is_null()) {
                        let name = p["name"].as_str().unwrap_or_default();
                        let avatar = p["avatar"].as_str().unwrap_or_default();
                        if !avatar.is_empty() || !name.is_empty() {
                            let _ = crate::account::save_profile(&app_handle, name, avatar);
                        }
                    }
                    let source = data.get("shelves").unwrap_or(&data);
                    let rows = crate::discovery::home_shelves(source);
                    if rows.len() > more_after.unwrap_or(0) {
                        if more_after.is_none() && crate::account::load_profile(&app_handle).name.is_empty() {
                            std::thread::sleep(Duration::from_millis(750));
                            let (tx2, rx2) = std::sync::mpsc::channel();
                            if win.eval_with_callback(script, move |r| { let _ = tx2.send(r); }).is_ok() {
                                if let Ok(raw2) = rx2.recv_timeout(Duration::from_secs(2)) {
                                    if let Ok(d2) = serde_json::from_str::<serde_json::Value>(&raw2) {
                                        if let Some(p2) = d2.get("profile").filter(|p| !p.is_null()) {
                                            let n2 = p2["name"].as_str().unwrap_or_default();
                                            let a2 = p2["avatar"].as_str().unwrap_or_default();
                                            if !n2.is_empty() || !a2.is_empty() {
                                                let _ = crate::account::save_profile(&app_handle, n2, a2);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        result = Ok(rows);
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(650));
        }
        if mixes || library.is_some() || (more_after.is_none() && result.is_err()) { let _ = win.close(); }
        result
    }).await.map_err(|_| "读取账号首页中断".to_string())?
}

#[tauri::command]
pub async fn account_collection(app: AppHandle, id: String) -> Result<Vec<crate::discovery::Item>, String> {
    let clean = id.trim();
    if clean.is_empty() {
        return Err("合辑 ID 为空".into());
    }
    // Prefer authenticated YouTube Music browse API with full continuation pagination
    if let Ok(tracks) = crate::discovery::collection_tracks(app.clone(), clean.to_owned()).await {
        if !tracks.is_empty() {
            return Ok(tracks);
        }
    }
    let url = if clean == "LM" || clean == "VLLM" {
        "https://music.youtube.com/playlist?list=LM".to_string()
    } else if let Some(pl) = clean.strip_prefix("VL") {
        format!("https://music.youtube.com/playlist?list={pl}")
    } else if clean.starts_with("PL") || clean.starts_with("RD") || clean.starts_with("OLAK") {
        format!("https://music.youtube.com/playlist?list={clean}")
    } else {
        format!("https://music.youtube.com/browse/{clean}")
    };
    let directory = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("music-account");
    let win = if let Some(window) = app.get_webview_window("account-collection") {
        window.navigate(url.parse().map_err(|_| "无效链接".to_string())?).map_err(|e| e.to_string())?;
        window
    } else {
        let mut builder = WebviewWindowBuilder::new(&app, "account-collection", WebviewUrl::External(url.parse().map_err(|_| "无效链接".to_string())?))
            .visible(false)
            .focused(false)
            .data_directory(directory)
            .on_navigation(|u| u.scheme() == "https" && u.host_str() == Some("music.youtube.com"));
        #[cfg(not(target_os = "windows"))]
        {
            builder = builder.user_agent(crate::COMPAT_WEBVIEW_UA);
        }
        builder.build().map_err(|e| e.to_string())?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let deadline = Instant::now() + Duration::from_secs(15);
        let script = include_str!("account_home.js");
        let mut tracks: Vec<crate::discovery::Item> = Vec::new();
        while Instant::now() < deadline {
            let (tx, rx) = std::sync::mpsc::channel();
            if win.eval_with_callback(script, move |raw| { let _ = tx.send(raw); }).is_err() {
                break;
            }
            if let Ok(raw) = rx.recv_timeout(Duration::from_secs(2)) {
                if let Ok(data) = serde_json::from_str::<serde_json::Value>(&raw) {
                    let source = data.get("shelves").unwrap_or(&data);
                    let rows = crate::discovery::home_shelves(source);
                    let flat: Vec<crate::discovery::Item> = rows.into_iter().flat_map(|s| s.items).collect();
                    if !flat.is_empty() {
                        tracks = flat;
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(550));
        }
        let _ = win.close();
        if tracks.is_empty() {
            Err("未能从账号会话读取到曲目".into())
        } else {
            Ok(tracks)
        }
    })
    .await
    .map_err(|_| "读取合辑中断".to_string())?
}

#[tauri::command]
pub async fn open_ytm_web_player(app: AppHandle, video_id: Option<String>) -> Result<(), String> {
    let target = match video_id.as_deref().filter(|id| crate::catalog::valid_id(id)) {
        Some(id) => format!("https://music.youtube.com/watch?v={id}"),
        None => "https://music.youtube.com/".to_owned(),
    };
    if let Some(existing) = app.get_webview_window("ytm-web") {
        let _ = existing.navigate(target.parse().unwrap());
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }
    let directory = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("music-account");
    let _ = std::fs::create_dir_all(&directory);
    let mut builder = WebviewWindowBuilder::new(&app, "ytm-web", WebviewUrl::External(target.parse().unwrap()))
        .title("YouTube Music 官网播放与互动 (MV / 点赞 / 历史同步)")
        .inner_size(1100.0, 740.0)
        .center()
        .data_directory(directory)
        .on_navigation(|u| {
            u.scheme() == "https"
                && u.host_str().is_some_and(|h| {
                    h == "google.com"
                        || h.ends_with(".google.com")
                        || h == "youtube.com"
                        || h.ends_with(".youtube.com")
                        || h == "youtu.be"
                })
        });
    #[cfg(not(target_os = "windows"))]
    {
        builder = builder.user_agent(crate::COMPAT_WEBVIEW_UA);
    }
    builder.build().map_err(|e| e.to_string())?;
    crate::discovery::clear_auth_cache();
    crate::logger::log_event(&app, "ytm_web.open", serde_json::json!({}));
    Ok(())
}

#[tauri::command]
pub async fn mobile_logout(app: AppHandle) -> Result<(), String> {
    use tauri::Emitter;
    for label in [
        "music-account",
        "account-feed",
        "account-mixes",
        "account-library",
        "account-collection",
        "ytm-web",
        "botguard-minter",
        "ytm-auth-probe",
    ] {
        if let Some(win) = app.get_webview_window(label) {
            let _ = win.close();
        }
    }
    // Invalidate the session server-side and let Google expire its own cookies. Plain cookie
    // deletion alone can miss HttpOnly/partitioned entries in the shared WKWebView store.
    {
        use tauri::{WebviewUrl, WebviewWindowBuilder};
        if let Some(old) = app.get_webview_window("account-logout") {
            let _ = old.close();
        }
        let url = "https://accounts.google.com/Logout?continue=https%3A%2F%2Fmusic.youtube.com%2F";
        let mut builder = WebviewWindowBuilder::new(
            &app,
            "account-logout",
            WebviewUrl::External(url.parse().map_err(|_| "无效链接".to_string())?),
        )
        .visible(false)
        .focused(false)
        .on_navigation(|u| {
            u.scheme() == "https"
                && u.host_str().is_some_and(|h| {
                    h == "google.com"
                        || h.ends_with(".google.com")
                        || h == "youtube.com"
                        || h.ends_with(".youtube.com")
                })
        });
        #[cfg(not(target_os = "windows"))]
        {
            builder = builder.user_agent(crate::COMPAT_WEBVIEW_UA);
        }
        if builder.build().is_ok() {
            let wait_app = app.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                std::thread::sleep(Duration::from_millis(2500));
                for _ in 0..10 {
                    if !crate::discovery::shared_store_has_session(&wait_app) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
            })
            .await;
            if let Some(win) = app.get_webview_window("account-logout") {
                let _ = win.close();
            }
        }
    }
    if let Some(main_win) = app.get_webview_window("main") {
        if let Ok(cookies) = main_win.cookies() {
            for cookie in cookies {
                let dom = cookie.domain().unwrap_or_default().trim_start_matches('.');
                if dom == "youtube.com"
                    || dom.ends_with(".youtube.com")
                    || dom == "google.com"
                    || dom.ends_with(".google.com")
                    || dom == "googleusercontent.com"
                    || dom.ends_with(".googleusercontent.com")
                    || dom == "ytimg.com"
                    || dom.ends_with(".ytimg.com")
                {
                    let _ = main_win.delete_cookie(cookie);
                }
            }
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        if let Ok(dir) = app.path().app_local_data_dir() {
            let _ = std::fs::remove_dir_all(dir.join("music-account"));
            let _ = std::fs::remove_file(dir.join("account-profile.json"));
        }
        let _ = crate::offline::update_snapshot_blocking(&app, |snap| {
            snap.home_shelves.clear();
            snap.playlists.clear();
            snap.playlist_tracks.clear();
        });
        crate::discovery::clear_auth_cache();
        crate::potoken::clear_session(&app);
        let _ = app.emit(
            "account-profile-updated",
            crate::account::AccountProfile::default(),
        );
        crate::logger::log_event(&app, "account.mobile_logout", serde_json::json!({}));
        Ok(())
    })
    .await
    .map_err(|_| "退出登录中断".to_string())?
}
