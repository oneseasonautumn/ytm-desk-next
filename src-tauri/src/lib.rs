mod account;
mod audio_relay;
mod audio_source;
mod stream_mode;
mod browser_sync;
mod catalog;
mod youtube_match;
mod cipher;
mod desktop_settings;
mod discord;
mod discovery;
mod hotkeys;
mod karaoke;
mod keyboard_rgb;
mod lan_hub;
mod listen_together;
mod lyrics;
mod lyrics_extra;
mod local_music;
mod logger;
mod mobile_login;
mod native_audio;
mod now_widget;
mod offline;
mod overlay;
mod phone;
mod playback;
mod playlist_tools;
mod potoken;
mod playback_proof;
mod power_save;
mod resume;
mod runtime_deps;
mod scrobble;
mod secret_store;
mod settings_tools;
mod update_verify;
mod single_instance;
mod spectrum;
mod sponsorblock;
mod windows_media;

use playback::{Command, Playback, Snapshot};
use std::path::PathBuf;
use tauri::State;

#[cfg(not(target_os = "windows"))]
pub(crate) const COMPAT_WEBVIEW_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Safari/605.1.15";

#[inline]
pub(crate) fn hide_console_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

#[tauri::command]
async fn playback_state(
    playback: State<'_, Playback>,
    presence: State<'_, discord::Presence>,
) -> Result<Snapshot, String> {
    let state = playback.request(Command::Snapshot).await?;
    presence.update(&state);
    Ok(state)
}

#[tauri::command]
async fn add_audio(paths: Vec<PathBuf>, playback: State<'_, Playback>) -> Result<Snapshot, String> {
    playback.request(Command::Add(paths)).await
}

#[tauri::command]
async fn control_playback(
    command: Command,
    playback: State<'_, Playback>,
) -> Result<Snapshot, String> {
    if matches!(command, Command::Add(_)) {
        return Err("Use the file picker to add media.".into());
    }
    playback.request(command).await
}

// Only open this fork's workflow. Official installers replace the custom player.
#[tauri::command]
fn open_fallback_builds() -> Result<(), String> {
    open::that("https://github.com/oneseasonautumn/ytm-desk-next/actions/workflows/fallback-update.yml")
        .map_err(|e| e.to_string())
}

pub fn run() {
    let _instance_guard = match single_instance::acquire_or_focus() {
        Some(guard) => guard,
        None => return,
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            use tauri::Manager;
            single_instance::spawn_wake_listener(app.handle().clone());
            settings_tools::load_proxy(app.handle());
            let cache = catalog::OnlineCache::new(app.handle())?;
            stream_mode::init(app.handle());
            cache.load_engine(app.handle());
            app.manage(cache);
            app.manage(desktop_settings::DesktopSettings::load(app.handle()));
            app.manage(overlay::OverlayState::load(app.handle()));
            app.manage(now_widget::NowWidgetState::load(app.handle()));
            overlay::spawn_hotkeys(app.handle().clone());
            cipher::warm_async(app.handle().clone());
            potoken::warm_async(app.handle().clone());
            runtime_deps::warm_async(app.handle().clone());
            logger::log_event(
                app.handle(),
                "startup",
                serde_json::json!({ "version": env!("CARGO_PKG_VERSION") }),
            );
            app.manage(scrobble::Scrobbler::load());
            let playback = Playback::spawn(app.handle().clone());
            let hotkeys = hotkeys::Hotkeys::default();
            hotkeys.restore(app.handle(), playback.clone());
            app.manage(playback);
            app.manage(hotkeys);
            lan_hub::spawn(app.handle().clone());
            desktop_settings::setup(app.handle())?;
            Ok(())
        })
        .manage(discord::Presence::spawn())
        .manage(phone::Phone::default())
        .manage(listen_together::ListenTogether::default())
        .manage(offline::OfflineBatchState::default())
        .on_window_event(|window, event| {
            use tauri::Manager;
            if window.label() != "main" {
                return;
            }
            match event {
                tauri::WindowEvent::Resized(size) => {
                    let minimized = (size.width == 0 && size.height == 0)
                        || window.is_minimized().unwrap_or(false);
                    let visible = window.is_visible().unwrap_or(true);
                    power_save::set_background_mode(window.app_handle(), minimized || !visible);
                }
                tauri::WindowEvent::Focused(focused) => {
                    let minimized = window.is_minimized().unwrap_or(false);
                    let visible = window.is_visible().unwrap_or(true);
                    if *focused && !minimized && visible {
                        power_save::set_background_mode(window.app_handle(), false);
                    } else if !*focused && (minimized || !visible) {
                        power_save::set_background_mode(window.app_handle(), true);
                    }
                }
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    window.state::<Playback>().checkpoint();
                    if window
                        .state::<desktop_settings::DesktopSettings>()
                        .current()
                        .close_to_tray
                    {
                        if window.hide().is_ok() {
                            api.prevent_close();
                            power_save::set_background_mode(window.app_handle(), true);
                        }
                    } else {
                        desktop_settings::remove_notice(window.app_handle());
                        window.app_handle().exit(0);
                    }
                }
                _ => {}
            }
        })
        .invoke_handler({
            let dispatch: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
                mobile_login::account_home,
                mobile_login::account_collection,
                mobile_login::mobile_library,
                mobile_login::mobile_logout,
                mobile_login::open_ytm_web_player,
                browser_sync::browser_library,
                browser_sync::show_extension,
                account::google_status,
                account::google_import,
                account::google_login,
                account::google_logout,
                account::google_accounts,
                account::google_switch_account,
                account::google_library,
                account::cloud_playlist_create,
                account::cloud_playlist_rename,
                account::cloud_playlist_delete,
                account::cloud_playlist_add_item,
                account::cloud_playlist_remove_item,
                account::cloud_playlist_move_item,
                account::account_profile,
                account::account_status,
                account::account_logout,
                account::account_switch,
                catalog::search_music,
                local_music::scan_local_music,
                local_music::play_local_tracks,
                discovery::search_suggestions,
                discovery::search_suggestions_rich,
                discovery::search_unified,
                discovery::report_ytm_playback,
                catalog::save_offline_song,
                catalog::list_offline_songs,
                catalog::remove_offline_song,
                offline::get_offline_cover_data_url,
                offline::load_offline_library_snapshot,
                offline::save_offline_library_snapshot,
                offline::save_offline_playlist_tracks,
                offline::download_tracks_offline,
                offline::cancel_offline_batch,
                offline::offline_batch_status,
                offline::backfill_offline_assets,
                desktop_settings::set_offline_mode,
                desktop_settings::set_better_lyrics_daily_auto,
                catalog::audio_engine,
                native_audio::list_audio_devices,
                native_audio::get_audio_output,
                native_audio::set_audio_output,
                sponsorblock::sponsorblock_segments,
                spectrum::spectrum_bands,
                spectrum::spectrum_stop,
                playlist_tools::parse_external_playlist,
                playlist_tools::diagnose_playlist_tracks,
                lan_hub::lan_hub_info,
                lan_hub::lan_sync_get,
                lan_hub::lan_sync_merge,
                desktop_settings::desktop_settings,
                desktop_settings::desktop_icon,
                desktop_settings::wallpaper_palette,
                desktop_settings::artwork_accent,
                desktop_settings::list_monitors,
                desktop_settings::immersive_display_mode,
                desktop_settings::set_floating_widgets_suppressed,
                desktop_settings::window_control,
                keyboard_rgb::keyboard_rgb_status,
                keyboard_rgb::keyboard_rgb_set_color,
                keyboard_rgb::keyboard_rgb_rhythm_config,
                discovery::browse_shelves,
                discovery::browse_explore_section,
                discovery::discover_cards,
                discovery::discover_artist,
                discovery::browse_section_more,
                discovery::collection_tracks,
                discovery::collection_details,
                discovery::radio_tracks,
                discovery::track_comments,
                stream_mode::stream_mode,
                stream_mode::set_stream_mode,
                stream_mode::network_quality,
                audio_source::track_quality,
                lyrics::song_lyrics,
                lyrics::legacy_lyrics,
                lyrics::lyrics_cache_info,
                lyrics::list_cached_lyrics,
                lyrics::get_cached_lyric_detail,
                lyrics::delete_cached_lyric,
                lyrics::migrate_electron_cache,
                lyrics::clear_disk_lyrics_cache,
                lyrics_extra::ai_config,
                lyrics_extra::ai_save,
                lyrics_extra::ai_test,
                lyrics_extra::get_netease_link,
                lyrics_extra::set_netease_link,
                lyrics_extra::enrich_lyrics,
                lyrics_extra::manual_lyrics_search,
                lyrics_extra::manual_lyrics_fetch,
                lyrics_extra::better_lyrics_auth,
                lyrics_extra::better_lyrics_status,
                lyrics_extra::better_lyrics_clear,
                lyrics_extra::ensure_daily_better_lyrics_verify,
                lyrics_extra::get_track_source_choice,
                lyrics_extra::list_track_sources,
                lyrics_extra::select_track_source,
                overlay::overlay_config,
                overlay::overlay_ready,
                overlay::overlay_sync,
                overlay::overlay_edit,
                overlay::overlay_lock,
                overlay::overlay_fit,
                overlay::overlay_reset,
                overlay::overlay_close,
                overlay::overlay_drag,
                overlay::overlay_start_drag,
                overlay::overlay_nudge,
                overlay::overlay_offset_delta,
                now_widget::now_widget_status,
                now_widget::now_widget_ready,
                now_widget::now_widget_toggle,
                now_widget::now_widget_edit,
                now_widget::now_widget_lock,
                now_widget::now_widget_close,
                now_widget::now_widget_config,
                now_widget::now_widget_fit,
                now_widget::now_widget_start_drag,
                now_widget::now_widget_nudge,
                now_widget::now_widget_sync,
                logger::open_logs_folder,
                logger::read_recent_logs,
                discord::set_discord_presence,
                hotkeys::global_hotkeys,
                settings_tools::storage_overview,
                settings_tools::storage_breakdown,
                settings_tools::proxy_config,
                settings_tools::clear_audio_cache,
                settings_tools::clear_web_cache,
                settings_tools::open_offline_folder,
                settings_tools::open_lyrics_editor,
                settings_tools::export_lrc,
                settings_tools::save_diagnostics_report,
                settings_tools::check_app_update,
                open_fallback_builds,
                settings_tools::autoeq_search,
                settings_tools::autoeq_fetch,
                karaoke::karaoke_status,
                karaoke::karaoke_save_config,
                karaoke::karaoke_download_model,
                karaoke::karaoke_clear_cache,
                karaoke::karaoke_prepare_and_play,
                karaoke::karaoke_set_vocal_mix,
                karaoke::karaoke_set_key_tempo,
                karaoke::karaoke_pitch_map,
                scrobble::listening_sync_status,
                scrobble::listenbrainz_connect,
                scrobble::lastfm_authorize,
                scrobble::lastfm_finish,
                scrobble::listening_sync_disconnect,
                scrobble::listenbrainz_pull_recap,
                phone::phone_start,
                phone::phone_open,
                phone::phone_status,
                phone::phone_decide,
                phone::remote_discover,
                phone::remote_connect,
                phone::remote_disconnect,
                phone::remote_status,
                phone::remote_command,
                phone::remote_transfer_to_remote,
                phone::remote_transfer_to_pc,
                lyrics::connect_sync::publish_favorites,
                phone::resolve_song_meta,
                phone::resolve_original_titles,
                runtime_deps::check_runtime_dependencies,
                listen_together::lt_status,
                listen_together::lt_create_room,
                listen_together::lt_join_room,
                listen_together::lt_leave_room,
                listen_together::lt_approve_join,
                listen_together::lt_reject_join,
                listen_together::lt_kick_user,
                listen_together::lt_transfer_host,
                listen_together::lt_suggest_current,
                listen_together::lt_approve_suggestion,
                listen_together::lt_reject_suggestion,
                listen_together::lt_request_sync,
                listen_together::lt_set_options,
                catalog::fallback_songs,
                catalog::youtube_channel_weights,
                catalog::play_online_song,
                catalog::queue_collection,
                catalog::prepare_radio_song,
                catalog::prefetch_online_song,
                discovery::account_history,
                discovery::account_playlists,
                discovery::account_playlist_add_song,
                discovery::collection_page,
                playback_state,
                add_audio,
                control_playback
            ];
            move |request| {
                let webview = request.message.webview();
                let label = webview.label();
                let cmd = request.message.command();
                let allowed_extra = (label == "overlay"
                    && matches!(
                        cmd,
                        "overlay_config"
                            | "overlay_ready"
                            | "overlay_lock"
                            | "overlay_fit"
                            | "overlay_reset"
                            | "overlay_close"
                            | "overlay_drag"
                            | "overlay_start_drag"
                            | "overlay_nudge"
                            | "overlay_offset_delta"
                    ))
                    || (label == "now-widget"
                        && matches!(
                            cmd,
                            "now_widget_status"
                                | "now_widget_ready"
                                | "now_widget_config"
                                | "now_widget_fit"
                                | "now_widget_lock"
                                | "now_widget_close"
                                | "now_widget_start_drag"
                                | "now_widget_nudge"
                        ));
                if label != "main" && !allowed_extra {
                    request.resolver.reject("Local window required");
                    true
                } else {
                    dispatch(request)
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("could not start YTM Desk");
}
