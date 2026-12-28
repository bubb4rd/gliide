//! The gliide desktop app: Tauri commands over the resume crates (ARCHITECTURE.md, M4).
//!
//! `commands` is the bridge; the modules under it hold the work and run without a webview (`App::open` with any
//! [`state::Emit`]), which is how they're smoke-tested.

pub mod background;
pub mod benchmark;
pub mod clip;
mod commands;
pub mod cover;
pub mod debrief;
pub mod dig;
pub mod dto;
pub mod entry;
pub mod error;
pub mod export;
pub mod feed;
pub mod folder;
pub mod home_chat;
mod ics;
pub mod import;
pub mod jobs;
pub mod library;
pub mod live;
pub mod logo;
pub mod notify;
pub mod place;
pub mod prep;
pub mod review;
pub mod rounds;
pub mod settings;
pub mod speech;
pub mod state;
pub mod stories;
pub mod sync;
pub mod templates;
pub mod update;
pub mod usage;
pub mod whats_new;
mod view;
mod window;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tauri::{Emitter, Manager, RunEvent, WindowEvent};

use crate::state::{App, Event};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol(logo::SCHEME, |ctx, request, responder| {
            let Some(state) = ctx.app_handle().try_state::<Arc<App>>() else {
                return responder.respond(
                    tauri::http::Response::builder()
                        .status(tauri::http::StatusCode::SERVICE_UNAVAILABLE)
                        .body(Vec::new())
                        .unwrap_or_default(),
                );
            };
            let app = Arc::clone(&state);
            let path = request.uri().path().to_owned();
            tauri::async_runtime::spawn_blocking(move || responder.respond(logo::respond(&app, &path)));
        })
        .setup(|app| {
            let dir = state::data_dir().ok_or("no app data folder available")?;
            let handle = app.handle().clone();
            let emit: state::Emit = Box::new(move |e| {
                let _ = match e {
                    Event::Progress(p) => handle.emit("progress", p),
                    Event::Feed(s) => handle.emit("feed", s),
                    Event::Benchmark(s) => handle.emit("benchmark", s),
                    Event::Clip(j) => handle.emit("clip", j),
                    Event::ProfileClip(p) => handle.emit("profile-clip", p),
                    Event::Logos => handle.emit("logos", ()),
                    Event::Sync(s) => handle.emit("sync", s),
                };
            });
            let state = match App::open(&dir, emit) {
                Ok(state) => Arc::new(state),
                Err(problem) => return cannot_start(app, problem),
            };
            let warm = Arc::clone(&state);
            std::thread::spawn(move || warm.warm());
            tauri::async_runtime::spawn(feed::schedule(Arc::clone(&state)));
            tauri::async_runtime::spawn(logo::fetch_logos(Arc::clone(&state)));
            tauri::async_runtime::spawn(sync::schedule(Arc::clone(&state)));
            let bridge = Arc::new(clip::ClipBridge::new(app.package_info().version.to_string()));
            let bridge_boot = Arc::clone(&bridge);
            let bridge_app = Arc::clone(&state);
            let bridge_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                bridge_boot
                    .reconcile(bridge_app, clip::focus_handle(bridge_handle))
                    .await;
            });
            app.manage(bridge);
            app.manage(state);
            app.manage(state::Startup(None));
            app.manage(update::Updates::new(app.package_info().version.to_string()));
            tauri::async_runtime::spawn(update::schedule(app.handle().clone()));
            notify::setup(app.handle());
            tauri::async_runtime::spawn(notify::schedule(app.handle().clone()));
            window::setup(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::agent_statuses,
            commands::get_settings,
            commands::set_settings,
            commands::extension_bridge_status,
            commands::regenerate_extension_token,
            commands::models,
            commands::notification_permission,
            commands::request_notifications,
            commands::open_notification_settings,
            commands::update_status,
            commands::check_update,
            commands::whats_new,
            commands::dismiss_whats_new,
            commands::install_update,
            commands::startup_problem,
            commands::relaunch,
            commands::library,
            commands::read_import,
            commands::import_view,
            commands::finish_import,
            commands::discard_import,
            commands::add_entry,
            commands::entry,
            commands::edit_entry,
            commands::set_master_options,
            commands::edit_bank,
            commands::create_master,
            commands::edit_master,
            commands::preview_master,
            commands::export_master_pdf,
            commands::home_threads,
            commands::home_thread,
            commands::home_create_thread,
            commands::home_rename_thread,
            commands::home_pin_thread,
            commands::home_delete_thread,
            commands::home_search_threads,
            commands::home_send,
            commands::home_accept,
            commands::home_reject,
            commands::home_tweak,
            commands::home_undo,
            commands::home_profiles,
            commands::home_delete_profile,
            commands::folder,
            commands::folder_pdf,
            commands::jobs,
            commands::add_job,
            commands::open_job,
            commands::delete_job,
            commands::set_salary,
            commands::set_url,
            commands::places,
            commands::start_review,
            commands::prepare_review,
            commands::cancel,
            commands::running,
            commands::decide,
            commands::set_wording,
            commands::add_edit,
            commands::remove_edit,
            commands::toggle_skill,
            commands::undo,
            commands::redo,
            commands::edit_targets,
            commands::rewrite,
            commands::rewrite_line,
            commands::save_variant,
            commands::keep_fact,
            commands::instruct,
            commands::accept,
            commands::reject,
            commands::withdraw,
            commands::settle,
            commands::export_pdf,
            commands::applications,
            commands::set_status,
            commands::set_application_url,
            commands::rounds,
            commands::save_round,
            commands::remove_round,
            commands::restore_rounds,
            commands::read_invite,
            commands::read_invite_file,
            commands::sent_resume,
            commands::prep,
            commands::practice,
            commands::nudge,
            commands::practice_turns,
            commands::keep_claim,
            commands::tell_story,
            commands::story_turns,
            commands::live_start,
            commands::live_session,
            commands::live_runs,
            commands::live_answer,
            commands::live_retry,
            commands::live_take_back,
            commands::live_skip,
            commands::live_end,
            commands::live_read,
            commands::speech_status,
            commands::practice_hints,
            commands::start_listening,
            commands::stop_listening,
            commands::cancel_listening,
            commands::open_speech_settings,
            commands::stories,
            commands::story,
            commands::save_story,
            commands::remove_story,
            commands::dig_questions,
            commands::dig_capture,
            commands::debrief,
            commands::save_debrief,
            commands::read_debrief,
            commands::logos,
            commands::set_logo,
            commands::remove_logo,
            commands::cover,
            commands::write_cover,
            commands::set_cover_part,
            commands::rewrite_cover_paragraph,
            commands::export_cover,
            commands::feed,
            commands::pull_feed,
            commands::search_feed,
            commands::check_feed,
            commands::dismiss_feed,
            commands::open_feed_job,
            commands::feed_settings,
            commands::set_feed_settings,
            commands::open_login_items,
            commands::usage,
            commands::export_usage,
            commands::route_latencies,
            commands::benchmark,
            commands::benchmark_estimate,
            commands::benchmark_start,
            commands::benchmark_resume,
            commands::benchmark_stop,
            commands::sync_status,
            commands::sync_auth_pat,
            commands::sync_device_start,
            commands::sync_device_poll,
            commands::sync_list_repos,
            commands::sync_preview_repo,
            commands::sync_create_repo,
            commands::sync_restore_repo,
            commands::sync_push,
            commands::sync_connect_and_push,
            commands::sync_now,
            commands::sync_disconnect,
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(true) = event
                && let Some(app) = window.app_handle().try_state::<Arc<App>>()
            {
                let app = Arc::clone(&app);
                tauri::async_runtime::spawn(sync::on_focus(app));
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building gliide")
        .run(|handle, event| {
            static EXITING: AtomicBool = AtomicBool::new(false);
            if let RunEvent::ExitRequested { api, .. } = event
                && let Some(app) = handle.try_state::<Arc<App>>()
                && sync::has_pending_quit_flush(&app)
                && !EXITING.swap(true, Ordering::SeqCst)
            {
                api.prevent_exit();
                let app = Arc::clone(&app);
                let handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    sync::flush_on_quit(app).await;
                    handle.exit(0);
                });
            }
        });
}

/// The data couldn't be opened: the window opens on the Startup screen alone (why, and what fixes it: Update gliide,
/// Try again, Show in Finder), with nothing else running. Only the updater and Startup's commands work. Should the
/// window itself fail, a native alert says why and quits once dismissed. Never an error out of setup: that panics
/// where unwinding can't, and macOS reports it as a crash.
fn cannot_start(app: &mut tauri::App, problem: dto::StartupProblem) -> Result<(), Box<dyn std::error::Error>> {
    let detail = problem.detail.clone();
    app.manage(state::Startup(Some(problem)));
    app.manage(update::Updates::new(app.package_info().version.to_string()));
    if let Err(e) = window::setup(app) {
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
        eprintln!("gliide: the window couldn't open ({e})");
        let handle = app.handle().clone();
        app.dialog()
            .message(detail)
            .title("gliide can’t open its data")
            .kind(MessageDialogKind::Error)
            .buttons(MessageDialogButtons::OkCustom("Quit".into()))
            .show(move |_| handle.exit(1));
    }
    Ok(())
}
