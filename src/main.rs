#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod monitor;
mod platform;
mod settings;

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Local;
use monitor::app_usage::{
    format_duration, AppUsageSnapshot, AppUsageStore, AppUsageTracker,
};
use monitor::device::{format_uptime, DeviceCollector, DeviceSnapshot};
use monitor::music::{select_music_snapshot, MediaAction, MusicSnapshot};
use monitor::network::{NetworkCollector, NetworkSnapshot};
use monitor::notifications::NotificationsSnapshot;
use monitor::open_apps::{merge_ordered_windows, reorder_window, OpenAppWindow};
use monitor::performance::{kill_process, PerformanceCollector, PerformanceSnapshot};
use monitor::storage::{
    format_bytes_gb, format_rate, list_drive_entries, StorageCollector, StorageSnapshot,
};
use monitor::system_info::collect_system_info;
use settings::{page_key_to_index, page_key_to_label, theme_label, Settings, ALL_PAGE_IDS};
use slint::winit_030::WinitWindowAccessor;
use slint::{
    Image, LogicalSize, Model, ModelRc, PhysicalPosition, RenderingState, Rgba8Pixel,
    SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel,
};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let initial = Settings::load();
    let app = AppWindow::new()?;

    // Restore saved position if present
    if let (Some(x), Some(y)) = (initial.window_x, initial.window_y) {
        app.window().set_position(PhysicalPosition::new(x, y));
    }

    // Apply initial UI properties
    app.set_is_always_on_top(initial.always_on_top);
    app.set_click_through(initial.click_through);
    app.set_card_opacity(initial.clamped_transparency());
    app.set_theme_id(SharedString::from(initial.theme.as_str()));
    app.set_theme_label(SharedString::from(theme_label(&initial.theme)));
    app.set_auto_rotate(initial.auto_rotate);
    app.set_rotation_interval_secs(initial.rotation_interval_secs as i32);
    app.set_pause_on_hover(initial.pause_on_hover);
    app.set_low_disk_threshold(initial.low_disk_threshold_percent.round() as i32);
    app.set_refresh_interval_ms(initial.refresh_interval_ms as i32);
    app.set_idle_timeout_secs(initial.idle_timeout_secs as i32);
    app.set_start_with_os(initial.start_with_os);
    app.set_ping_enabled(initial.ping_enabled);
    app.set_ping_host(SharedString::from(initial.ping_host.as_str()));
    apply_page_order(&app, &initial);
    apply_click_through(&app, initial.click_through);

    let settings_state = Arc::new(Mutex::new(initial.clone()));
    let stop_flag = Arc::new(AtomicBool::new(false));
    let refresh_ms = Arc::new(AtomicU64::new(initial.refresh_interval_ms));
    let low_disk_threshold_bits =
        Arc::new(AtomicU32::new(initial.low_disk_threshold_percent.to_bits()));
    let idle_timeout_secs = Arc::new(AtomicU64::new(initial.idle_timeout_secs));
    let ping_enabled = Arc::new(AtomicBool::new(initial.ping_enabled));
    let ping_host = Arc::new(Mutex::new(initial.ping_host.clone()));
    let selected_music_source = Arc::new(Mutex::new("Auto".to_string()));
    let open_apps_order = Arc::new(Mutex::new(Vec::<u64>::new()));
    let cached_open_apps = Arc::new(Mutex::new(Vec::<OpenAppWindow>::new()));

    let compact_origin = Arc::new(Mutex::new(Option::<PhysicalPosition>::None));

    // Music source selection and playback controls
    {
        let app_weak = app.as_weak();
        let src_ref = Arc::clone(&selected_music_source);
        app.on_music_select_source(move |src| {
            let chosen = src.to_string();
            if let Ok(mut g) = src_ref.lock() {
                *g = chosen.clone();
            }
            let weak = app_weak.clone();
            thread::spawn(move || {
                let sessions = platform::list_media_sessions();
                let snap = select_music_snapshot(&sessions, &chosen);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak.upgrade() {
                        apply_music(&app, &snap);
                    }
                });
            });
        });
    }
    {
        let app_weak = app.as_weak();
        let src_ref = Arc::clone(&selected_music_source);
        let spawn_ctrl = move |action: MediaAction| {
            let chosen = src_ref
                .lock()
                .map(|g| g.clone())
                .unwrap_or_else(|_| "Auto".to_string());
            let weak = app_weak.clone();
            thread::spawn(move || {
                platform::media_control_action(&chosen, action);
                thread::sleep(Duration::from_millis(120));
                let sessions = platform::list_media_sessions();
                let snap = select_music_snapshot(&sessions, &chosen);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak.upgrade() {
                        apply_music(&app, &snap);
                    }
                });
            });
        };
        let prev_ctrl = spawn_ctrl.clone();
        app.on_music_previous(move || prev_ctrl(MediaAction::Previous));
        let play_ctrl = spawn_ctrl.clone();
        app.on_music_play_pause(move || play_ctrl(MediaAction::PlayPause));
        app.on_music_next(move || spawn_ctrl(MediaAction::Next));
    }
    {
        let order_ref = Arc::clone(&open_apps_order);
        app.on_open_tab_slot(move |idx| {
            let target_id = order_ref
                .lock()
                .ok()
                .and_then(|order| order.get(idx as usize).copied());
            if let Some(id) = target_id {
                thread::spawn(move || {
                    platform::focus_open_window(id);
                });
            }
        });
    }
    {
        let app_weak = app.as_weak();
        let order_ref = Arc::clone(&open_apps_order);
        let cache_ref = Arc::clone(&cached_open_apps);
        app.on_close_open_app(move |idx| {
            let target_id = order_ref
                .lock()
                .ok()
                .and_then(|order| order.get(idx as usize).copied());
            if let Some(id) = target_id {
                if let (Ok(mut order), Ok(mut cache)) = (order_ref.lock(), cache_ref.lock()) {
                    order.retain(|&x| x != id);
                    cache.retain(|w| w.id != id);
                    if let Some(app) = app_weak.upgrade() {
                        apply_open_apps(&app, &cache);
                    }
                }
                thread::spawn(move || {
                    platform::close_open_window(id);
                });
            }
        });
    }
    {
        let app_weak = app.as_weak();
        app.on_end_task(move |pid| {
            let weak = app_weak.clone();
            thread::spawn(move || {
                if kill_process(pid as u32) {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(app) = weak.upgrade() {
                            remove_pid_from_models(&app, pid);
                        }
                    });
                }
            });
        });
    }
    {
        let app_weak = app.as_weak();
        app.on_clear_notifications(move || {
            let weak = app_weak.clone();
            thread::spawn(move || {
                let res = platform::clear_notifications();
                let snap = match res {
                    Ok(()) => NotificationsSnapshot::empty(None),
                    Err(msg) => {
                        let mut s = platform::read_notifications();
                        s.status_note = Some(msg);
                        s
                    }
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak.upgrade() {
                        apply_notifications(&app, &snap);
                    }
                });
            });
        });
    }
    {
        let app_weak = app.as_weak();
        let order_ref = Arc::clone(&open_apps_order);
        let cache_ref = Arc::clone(&cached_open_apps);
        app.on_reorder_tab(move |from, to| {
            let reordered = if let Ok(mut order) = order_ref.lock() {
                reorder_window(&mut order, from as usize, to as usize)
            } else {
                false
            };
            if reordered {
                let ordered = if let (Ok(mut order), Ok(mut cache)) =
                    (order_ref.lock(), cache_ref.lock())
                {
                    let merged = merge_ordered_windows(cache.clone(), &mut order);
                    *cache = merged.clone();
                    merged
                } else {
                    Vec::new()
                };
                if let Some(app) = app_weak.upgrade() {
                    apply_open_apps(&app, &ordered);
                }
            }
        });
    }

    // Window drag + position persistence + minimize / exit / drive accordion
    {
        let app_weak = app.as_weak();
        let origin_ref = Arc::clone(&compact_origin);
        app.on_minimize_window(move || {
            if let Some(app) = app_weak.upgrade() {
                enter_compact_mode(&app, &origin_ref);
            }
        });
    }
    {
        let stop_ref = Arc::clone(&stop_flag);
        app.on_exit_app(move || {
            stop_ref.store(true, Ordering::Relaxed);
            let _ = slint::quit_event_loop();
        });
    }
    {
        app.on_open_drive_entry(move |drive, name, is_dir| {
            let full_path = std::path::PathBuf::from(drive.as_str()).join(name.as_str());
            let path_str = full_path.to_string_lossy().to_string();
            thread::spawn(move || {
                platform::open_in_file_explorer(&path_str, is_dir);
            });
        });
    }
    {
        let app_weak = app.as_weak();
        app.on_toggle_drive(move |drive_name| {
            let Some(app) = app_weak.upgrade() else {
                return;
            };
            if app.get_expanded_drive() == drive_name {
                app.set_expanded_drive(SharedString::new());
                app.set_expanded_entries(ModelRc::from(Rc::new(VecModel::from(Vec::new()))));
                return;
            }
            app.set_expanded_drive(drive_name.clone());
            let target = drive_name.to_string();
            let weak = app.as_weak();
            thread::spawn(move || {
                let entries = list_drive_entries(&target, 40);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(app) = weak.upgrade() {
                        if app.get_expanded_drive().as_str() == target {
                            let items: Vec<DriveEntryItem> = entries
                                .into_iter()
                                .map(|e| DriveEntryItem {
                                    name: SharedString::from(e.name),
                                    is_dir: e.is_dir,
                                    size_label: SharedString::from(e.size_label),
                                })
                                .collect();
                            app.set_expanded_entries(ModelRc::from(Rc::new(VecModel::from(items))));
                        }
                    }
                });
            });
        });
    }
    {
        let app_weak = app.as_weak();
        let origin_ref = Arc::clone(&compact_origin);
        let st = Arc::clone(&settings_state);
        app.on_drag_window(move |dx, dy| {
            if let Some(app) = app_weak.upgrade() {
                let win = app.window();
                let scale = win.scale_factor();
                let pos = win.position();
                let new_x = pos.x + (dx * scale).round() as i32;
                let new_y = pos.y + (dy * scale).round() as i32;
                win.set_position(PhysicalPosition::new(new_x, new_y));

                if app.get_is_compact() {
                    let down_threshold_px = 75.0 * scale;
                    let should_pop = origin_ref
                        .lock()
                        .ok()
                        .and_then(|o| *o)
                        .map(|orig| (new_y - orig.y) as f32 >= down_threshold_px)
                        .unwrap_or(false);

                    if should_pop {
                        exit_compact_mode(&app, &origin_ref, &st);
                    }
                }
            }
        });
    }
    {
        let app_weak = app.as_weak();
        let origin_ref = Arc::clone(&compact_origin);
        let st = Arc::clone(&settings_state);
        app.on_drag_ended(move || {
            if let Some(app) = app_weak.upgrade() {
                if app.get_is_compact() {
                    // Keep horizontal position along the top bar, snap Y back to top edge
                    if let Ok(mut guard) = origin_ref.lock() {
                        if let Some(orig) = *guard {
                            let cur = app.window().position();
                            let docked = PhysicalPosition::new(cur.x, orig.y);
                            app.window().set_position(docked);
                            *guard = Some(docked);
                        }
                    }
                    return;
                }
                let pos = app.window().position();
                if let Ok(mut guard) = st.lock() {
                    guard.window_x = Some(pos.x);
                    guard.window_y = Some(pos.y);
                    let _ = guard.save();
                }
            }
        });
    }

    // Settings callbacks (apply live + persist to JSON)
    {
        let st = Arc::clone(&settings_state);
        app.on_auto_rotate_changed(move |val| {
            if let Ok(mut g) = st.lock() {
                g.auto_rotate = val;
                let _ = g.save();
            }
        });
    }
    {
        let st = Arc::clone(&settings_state);
        app.on_rotation_interval_changed(move |val| {
            if let Ok(mut g) = st.lock() {
                g.rotation_interval_secs = val.max(1) as u64;
                let _ = g.save();
            }
        });
    }
    {
        let st = Arc::clone(&settings_state);
        app.on_pause_on_hover_changed(move |val| {
            if let Ok(mut g) = st.lock() {
                g.pause_on_hover = val;
                let _ = g.save();
            }
        });
    }
    {
        let st = Arc::clone(&settings_state);
        app.on_always_on_top_changed(move |val| {
            if let Ok(mut g) = st.lock() {
                g.always_on_top = val;
                let _ = g.save();
            }
        });
    }
    {
        let app_weak = app.as_weak();
        let st = Arc::clone(&settings_state);
        app.on_click_through_changed(move |val| {
            if let Some(app) = app_weak.upgrade() {
                // Only engage click-through once Settings is closed so the user
                // isn't locked out of toggling it back off or closing Settings.
                apply_click_through(&app, val && !app.get_settings_open());
            }
            if let Ok(mut g) = st.lock() {
                g.click_through = val;
                let _ = g.save();
            }
        });
    }
    {
        let app_weak = app.as_weak();
        let st = Arc::clone(&settings_state);
        app.on_settings_toggled(move |open| {
            if let Some(app) = app_weak.upgrade() {
                let want_click_through = st.lock().map(|g| g.click_through).unwrap_or(false);
                apply_click_through(&app, want_click_through && !open);
            }
        });
    }
    {
        let st = Arc::clone(&settings_state);
        app.on_card_opacity_changed(move |val| {
            if let Ok(mut g) = st.lock() {
                g.transparency = val;
                let _ = g.save();
            }
        });
    }
    {
        let app_weak = app.as_weak();
        let st = Arc::clone(&settings_state);
        app.on_theme_selected(move |val| {
            let id = val.to_string();
            if let Some(app) = app_weak.upgrade() {
                app.set_theme_label(SharedString::from(theme_label(&id)));
            }
            if let Ok(mut g) = st.lock() {
                g.theme = id;
                let _ = g.save();
            }
        });
    }
    {
        let st = Arc::clone(&settings_state);
        let threshold_ref = Arc::clone(&low_disk_threshold_bits);
        app.on_low_disk_threshold_changed(move |val| {
            threshold_ref.store((val as f32).to_bits(), Ordering::Relaxed);
            if let Ok(mut g) = st.lock() {
                g.low_disk_threshold_percent = val as f32;
                let _ = g.save();
            }
        });
    }
    {
        let st = Arc::clone(&settings_state);
        let refresh_ref = Arc::clone(&refresh_ms);
        app.on_refresh_interval_changed(move |val| {
            let clamped = val.max(500) as u64;
            refresh_ref.store(clamped, Ordering::Relaxed);
            if let Ok(mut g) = st.lock() {
                g.refresh_interval_ms = clamped;
                let _ = g.save();
            }
        });
    }
    {
        let st = Arc::clone(&settings_state);
        let idle_ref = Arc::clone(&idle_timeout_secs);
        app.on_idle_timeout_changed(move |val| {
            let clamped = val.max(30) as u64;
            idle_ref.store(clamped, Ordering::Relaxed);
            if let Ok(mut g) = st.lock() {
                g.idle_timeout_secs = clamped;
                let _ = g.save();
            }
        });
    }
    {
        let st = Arc::clone(&settings_state);
        app.on_start_with_os_changed(move |val| {
            let _ = platform::set_autostart(val);
            if let Ok(mut g) = st.lock() {
                g.start_with_os = val;
                let _ = g.save();
            }
        });
    }
    {
        let st = Arc::clone(&settings_state);
        let ping_ref = Arc::clone(&ping_enabled);
        app.on_ping_enabled_changed(move |val| {
            ping_ref.store(val, Ordering::Relaxed);
            if let Ok(mut g) = st.lock() {
                g.ping_enabled = val;
                let _ = g.save();
            }
        });
    }
    {
        let st = Arc::clone(&settings_state);
        let host_ref = Arc::clone(&ping_host);
        app.on_ping_host_changed(move |val| {
            let host = val.to_string();
            if let Ok(mut h) = host_ref.lock() {
                *h = host.clone();
            }
            if let Ok(mut g) = st.lock() {
                g.ping_host = host;
                let _ = g.save();
            }
        });
    }
    {
        let app_weak = app.as_weak();
        let st = Arc::clone(&settings_state);
        app.on_toggle_page(move |idx| {
            if let Ok(mut g) = st.lock() {
                let mut list = combined_page_list(&g);
                let currently_enabled_count = list.iter().filter(|(_, e)| *e).count();
                if let Some((_, enabled)) = list.get_mut(idx as usize) {
                    if !(*enabled && currently_enabled_count <= 1) {
                        *enabled = !*enabled;
                    }
                }
                g.enabled_pages = list
                    .into_iter()
                    .filter_map(|(k, e)| if e { Some(k) } else { None })
                    .collect();
                let _ = g.save();
                if let Some(app) = app_weak.upgrade() {
                    apply_page_order(&app, &g);
                }
            }
        });
    }
    {
        let app_weak = app.as_weak();
        let st = Arc::clone(&settings_state);
        app.on_move_page(move |idx, delta| {
            if let Ok(mut g) = st.lock() {
                let mut list = combined_page_list(&g);
                let from = idx as isize;
                let to = from + delta as isize;
                if from >= 0 && to >= 0 && (to as usize) < list.len() && (from as usize) < list.len()
                {
                    list.swap(from as usize, to as usize);
                    g.enabled_pages = list
                        .into_iter()
                        .filter_map(|(k, e)| if e { Some(k) } else { None })
                        .collect();
                    let _ = g.save();
                    if let Some(app) = app_weak.upgrade() {
                        apply_page_order(&app, &g);
                    }
                }
            }
        });
    }

    // System tray / menu bar icon
    let tray_menu = Menu::new();
    let show_item = MenuItem::new("Show/Hide", true, None);
    let settings_item = MenuItem::new("Settings", true, None);
    let quit_item = MenuItem::new("Quit", true, None);
    let _ = tray_menu.append_items(&[&show_item, &settings_item, &quit_item]);

    let _tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip("PCHelper")
        .with_icon(build_tray_icon())
        .build()
        .ok();

    let show_id = show_item.id().clone();
    let settings_id = settings_item.id().clone();
    let quit_id = quit_item.id().clone();

    let tray_timer = Timer::default();
    {
        let app_weak = app.as_weak();
        let st = Arc::clone(&settings_state);
        let stop_ref = Arc::clone(&stop_flag);
        tray_timer.start(
            TimerMode::Repeated,
            Duration::from_millis(150),
            move || {
                while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(app) = app_weak.upgrade() {
                            app.window().with_winit_window(|w| {
                                w.set_visible(true);
                                w.set_minimized(false);
                                let _ = w.set_cursor_hittest(true);
                                w.focus_window();
                            });
                            if app.get_click_through() {
                                app.set_click_through(false);
                                app.set_settings_open(true);
                                if let Ok(mut g) = st.lock() {
                                    g.click_through = false;
                                    let _ = g.save();
                                }
                            }
                        }
                    }
                }

                while let Ok(event) = MenuEvent::receiver().try_recv() {
                    if event.id == show_id {
                        if let Some(app) = app_weak.upgrade() {
                            app.window().with_winit_window(|w| {
                                let visible = w.is_visible().unwrap_or(true);
                                let minimized = w.is_minimized().unwrap_or(false);
                                if !visible || minimized {
                                    w.set_visible(true);
                                    w.set_minimized(false);
                                    w.focus_window();
                                } else {
                                    w.set_visible(false);
                                }
                            });
                        }
                    } else if event.id == settings_id {
                        if let Some(app) = app_weak.upgrade() {
                            app.window().with_winit_window(|w| {
                                w.set_visible(true);
                                w.set_minimized(false);
                                let _ = w.set_cursor_hittest(true);
                                w.focus_window();
                            });
                            app.set_click_through(false);
                            app.set_settings_open(true);
                            if let Ok(mut g) = st.lock() {
                                g.click_through = false;
                                let _ = g.save();
                            }
                        }
                    } else if event.id == quit_id {
                        stop_ref.store(true, Ordering::Relaxed);
                        let _ = slint::quit_event_loop();
                    }
                }
            },
        );
    }

    // Track widget UI render FPS + monitor refresh rate (Hz)
    let frame_counter = Arc::new(AtomicU32::new(0));
    {
        let fc = Arc::clone(&frame_counter);
        let _ = app.window().set_rendering_notifier(move |state, _| {
            if matches!(state, RenderingState::AfterRendering) {
                fc.fetch_add(1, Ordering::Relaxed);
            }
        });
    }
    let display_hz = Arc::new(AtomicU32::new(0));
    app.window().with_winit_window(|w| {
        if let Some(hz) = w
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .map(|mhz| (mhz as f64 / 1000.0).round() as u32)
        {
            display_hz.store(hz, Ordering::Relaxed);
        }
    });
    let fps_timer = Timer::default();
    {
        let app_weak = app.as_weak();
        let fc = Arc::clone(&frame_counter);
        let hz_ref = Arc::clone(&display_hz);
        fps_timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            let fps = fc.swap(0, Ordering::Relaxed);
            let hz = hz_ref.load(Ordering::Relaxed);
            if let Some(app) = app_weak.upgrade() {
                let label = if hz > 0 {
                    format!("{fps} FPS / {hz} Hz")
                } else {
                    format!("{fps} FPS")
                };
                app.set_fps_label(SharedString::from(label));
            }
        });
    }

    // Populate System Info page once on a background thread
    {
        let weak = app.as_weak();
        thread::spawn(move || {
            let info = collect_system_info();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(app) = weak.upgrade() {
                    app.set_sys_model(SharedString::from(info.model));
                    app.set_sys_os(SharedString::from(info.os_label));
                    app.set_sys_cpu_name(SharedString::from(info.cpu_name));
                    app.set_sys_cpu_detail(SharedString::from(info.cpu_detail));
                    app.set_sys_ram_detail(SharedString::from(info.ram_detail));
                    app.set_sys_gpu_detail(SharedString::from(info.gpu_detail));
                    app.set_sys_arch_host(SharedString::from(info.arch_host));
                }
            });
        });
    }

    // Background threads
    let stats_handle = spawn_stats_collector(
        app.as_weak(),
        Arc::clone(&stop_flag),
        Arc::clone(&refresh_ms),
        Arc::clone(&low_disk_threshold_bits),
        Arc::clone(&selected_music_source),
    );
    let tracker_handle = spawn_app_and_network_collector(
        app.as_weak(),
        Arc::clone(&stop_flag),
        Arc::clone(&idle_timeout_secs),
        Arc::clone(&ping_enabled),
        Arc::clone(&ping_host),
        Arc::clone(&open_apps_order),
        Arc::clone(&cached_open_apps),
    );

    let result = app.run();

    stop_flag.store(true, Ordering::Relaxed);
    if let Some(h) = stats_handle {
        let _ = h.join();
    }
    if let Some(h) = tracker_handle {
        let _ = h.join();
    }

    result
}

fn apply_click_through(app: &AppWindow, enabled: bool) {
    app.window().with_winit_window(|w| {
        let _ = w.set_cursor_hittest(!enabled);
    });
}

fn enter_compact_mode(app: &AppWindow, compact_origin: &Arc<Mutex<Option<PhysicalPosition>>>) {
    app.set_settings_open(false);
    app.set_is_compact(true);
    app.window().set_size(LogicalSize::new(260.0, 34.0));

    let mut dock_pos = PhysicalPosition::new(120, 0);
    app.window().with_winit_window(|w| {
        if let Some(mon) = w.current_monitor() {
            let m_pos = mon.position();
            let m_size = mon.size();
            let pill_w = (260.0 * w.scale_factor()).round() as i32;
            dock_pos = PhysicalPosition::new(
                m_pos.x + ((m_size.width as i32 - pill_w) / 2).max(0),
                m_pos.y,
            );
        }
    });
    app.window().set_position(dock_pos);
    if let Ok(mut guard) = compact_origin.lock() {
        *guard = Some(dock_pos);
    }
}

fn exit_compact_mode(
    app: &AppWindow,
    compact_origin: &Arc<Mutex<Option<PhysicalPosition>>>,
    settings_state: &Arc<Mutex<Settings>>,
) {
    app.set_is_compact(false);
    app.window().set_size(LogicalSize::new(360.0, 220.0));
    if let Ok(mut guard) = compact_origin.lock() {
        *guard = None;
    }
    let pos = app.window().position();
    if let Ok(mut g) = settings_state.lock() {
        g.window_x = Some(pos.x);
        g.window_y = Some(pos.y);
        let _ = g.save();
    }
}

fn combined_page_list(settings: &Settings) -> Vec<(String, bool)> {
    let mut list: Vec<(String, bool)> = Vec::new();
    for key in &settings.enabled_pages {
        if page_key_to_index(key).is_some() && !list.iter().any(|(k, _)| k == key) {
            list.push((key.clone(), true));
        }
    }
    for &key in &ALL_PAGE_IDS {
        if !list.iter().any(|(k, _)| k == key) {
            list.push((key.to_string(), false));
        }
    }
    list
}

fn apply_page_order(app: &AppWindow, settings: &Settings) {
    let indices = settings.ordered_page_indices();
    let labels: Vec<SharedString> = indices
        .iter()
        .map(|&i| {
            let key = ALL_PAGE_IDS.get(i as usize).copied().unwrap_or("storage");
            SharedString::from(page_key_to_label(key))
        })
        .collect();

    app.set_active_page_indices(ModelRc::from(Rc::new(VecModel::from(indices))));
    app.set_active_page_labels(ModelRc::from(Rc::new(VecModel::from(labels))));
    app.set_active_slot(0);

    let configs: Vec<PageConfigItem> = combined_page_list(settings)
        .into_iter()
        .map(|(id, enabled)| PageConfigItem {
            label: SharedString::from(page_key_to_label(&id)),
            id: SharedString::from(id),
            enabled,
        })
        .collect();
    app.set_page_configs(ModelRc::from(Rc::new(VecModel::from(configs))));
}

fn build_tray_icon() -> Icon {
    let bytes = include_bytes!("../assets/icons/widget-icon-32.png");
    let img = image::load_from_memory(bytes)
        .expect("valid embedded tray PNG")
        .into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).expect("valid tray icon")
}

fn spawn_stats_collector(
    app_weak: slint::Weak<AppWindow>,
    stop_flag: Arc<AtomicBool>,
    refresh_ms: Arc<AtomicU64>,
    low_disk_threshold_bits: Arc<AtomicU32>,
    selected_music_source: Arc<Mutex<String>>,
) -> Option<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name("monitor-collector".to_string())
        .spawn(move || {
            let mut perf = PerformanceCollector::new();
            let mut storage = StorageCollector::new();
            let mut device = DeviceCollector::new();

            perf.prime();
            let warmup = PerformanceCollector::warmup_interval();
            thread::sleep(warmup);

            let mut last_sample = Instant::now() - warmup;
            let mut prev_storage: Option<StorageSnapshot> = None;
            let mut prev_perf: Option<PerformanceSnapshot> = None;
            let mut prev_device: Option<DeviceSnapshot> = None;
            let mut prev_notifs: Option<NotificationsSnapshot> = None;
            let mut prev_music: Option<MusicSnapshot> = None;

            while !stop_flag.load(Ordering::Relaxed) {
                let now = Instant::now();
                let elapsed_secs = now.duration_since(last_sample).as_secs_f64().max(0.1);
                last_sample = now;

                let (perf_snap, read_bps, write_bps) = perf.collect(elapsed_secs);
                let threshold = f32::from_bits(low_disk_threshold_bits.load(Ordering::Relaxed));
                let storage_snap = storage.collect(threshold, read_bps, write_bps);
                let device_snap = device.collect();
                let notif_snap = platform::read_notifications();
                let preferred_src = selected_music_source
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_else(|_| "Auto".to_string());
                let music_snap =
                    select_music_snapshot(&platform::list_media_sessions(), &preferred_src);

                let s_changed = prev_storage.as_ref() != Some(&storage_snap);
                let p_changed = prev_perf.as_ref() != Some(&perf_snap);
                let d_changed = prev_device.as_ref() != Some(&device_snap);
                let n_changed = prev_notifs.as_ref() != Some(&notif_snap);
                let m_changed = prev_music.as_ref() != Some(&music_snap);

                if s_changed || p_changed || d_changed || n_changed || m_changed {
                    let s_up = if s_changed {
                        prev_storage = Some(storage_snap.clone());
                        Some(storage_snap)
                    } else {
                        None
                    };
                    let p_up = if p_changed {
                        prev_perf = Some(perf_snap.clone());
                        Some(perf_snap)
                    } else {
                        None
                    };
                    let d_up = if d_changed {
                        prev_device = Some(device_snap.clone());
                        Some(device_snap)
                    } else {
                        None
                    };
                    let n_up = if n_changed {
                        prev_notifs = Some(notif_snap.clone());
                        Some(notif_snap)
                    } else {
                        None
                    };
                    let m_up = if m_changed {
                        prev_music = Some(music_snap.clone());
                        Some(music_snap)
                    } else {
                        None
                    };

                    let weak = app_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(app) = weak.upgrade() {
                            if let Some(s) = s_up {
                                apply_storage(&app, &s);
                            }
                            if let Some(p) = p_up {
                                apply_performance(&app, &p);
                            }
                            if let Some(d) = d_up {
                                apply_device(&app, &d);
                            }
                            if let Some(n) = n_up {
                                apply_notifications(&app, &n);
                            }
                            if let Some(m) = m_up {
                                apply_music(&app, &m);
                            }
                        }
                    });
                }

                let min_ms = PerformanceCollector::warmup_interval().as_millis() as u64;
                let target_ms = refresh_ms.load(Ordering::Relaxed).max(min_ms);
                sleep_interruptible(target_ms, &stop_flag);
            }
        })
        .ok()
}

fn spawn_app_and_network_collector(
    app_weak: slint::Weak<AppWindow>,
    stop_flag: Arc<AtomicBool>,
    idle_timeout_secs: Arc<AtomicU64>,
    ping_enabled: Arc<AtomicBool>,
    ping_host: Arc<Mutex<String>>,
    open_apps_order: Arc<Mutex<Vec<u64>>>,
    cached_open_apps: Arc<Mutex<Vec<OpenAppWindow>>>,
) -> Option<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name("app-network-collector".to_string())
        .spawn(move || {
            let store = Settings::data_dir()
                .map(|d| d.join("app_usage.db"))
                .and_then(|p| AppUsageStore::open(&p).ok())
                .unwrap_or_else(|| AppUsageStore::open_in_memory().expect("in-memory sqlite"));
            let tracker = AppUsageTracker::new(store);
            let mut network = NetworkCollector::new();

            let mut last_tick = Instant::now();
            let mut last_ping_at = Instant::now() - Duration::from_secs(10);
            let mut cached_ping_ms: Option<u32> = None;
            let mut prev_app: Option<AppUsageSnapshot> = None;
            let mut prev_net: Option<NetworkSnapshot> = None;
            let mut prev_open_apps: Option<Vec<OpenAppWindow>> = None;

            while !stop_flag.load(Ordering::Relaxed) {
                sleep_interruptible(1000, &stop_flag);
                if stop_flag.load(Ordering::Relaxed) {
                    break;
                }

                let now = Instant::now();
                let elapsed_secs = now.duration_since(last_tick).as_secs_f64().max(0.5);
                last_tick = now;

                // App usage tick
                let today = Local::now().date_naive();
                let locked = platform::is_screen_locked();
                let idle = platform::idle_seconds();
                let threshold = idle_timeout_secs.load(Ordering::Relaxed);
                let active_app = if !locked && idle < threshold {
                    platform::active_app_name()
                } else {
                    None
                };
                tracker.tick(
                    today,
                    active_app.as_deref(),
                    locked,
                    idle,
                    threshold,
                    elapsed_secs.round().max(1.0) as u64,
                );
                let app_snap = tracker.snapshot(today, 5);

                // Network + optional ping (off by default)
                let do_ping = ping_enabled.load(Ordering::Relaxed);
                if !do_ping {
                    cached_ping_ms = None;
                } else if now.duration_since(last_ping_at) >= Duration::from_secs(4) {
                    last_ping_at = now;
                    let host = ping_host
                        .lock()
                        .map(|h| h.clone())
                        .unwrap_or_else(|_| "1.1.1.1".to_string());
                    cached_ping_ms = platform::ping_host_ms(&host);
                }
                let net_snap = network.collect(elapsed_secs, do_ping, cached_ping_ms);

                // Open desktop application windows
                let raw_windows = platform::list_open_windows();
                let open_apps = if let Ok(mut order) = open_apps_order.lock() {
                    merge_ordered_windows(raw_windows, &mut order)
                } else {
                    raw_windows
                };
                if let Ok(mut cache) = cached_open_apps.lock() {
                    *cache = open_apps.clone();
                }

                let a_changed = prev_app.as_ref() != Some(&app_snap);
                let n_changed = prev_net.as_ref() != Some(&net_snap);
                let o_changed = prev_open_apps.as_ref() != Some(&open_apps);

                if a_changed || n_changed || o_changed {
                    let a_up = if a_changed {
                        prev_app = Some(app_snap.clone());
                        Some(app_snap)
                    } else {
                        None
                    };
                    let n_up = if n_changed {
                        prev_net = Some(net_snap.clone());
                        Some(net_snap)
                    } else {
                        None
                    };
                    let o_up = if o_changed {
                        prev_open_apps = Some(open_apps.clone());
                        Some(open_apps)
                    } else {
                        None
                    };

                    let weak = app_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(app) = weak.upgrade() {
                            if let Some(a) = a_up {
                                apply_app_usage(&app, &a);
                            }
                            if let Some(n) = n_up {
                                apply_network(&app, &n);
                            }
                            if let Some(o) = o_up {
                                apply_open_apps(&app, &o);
                            }
                        }
                    });
                }
            }
        })
        .ok()
}

fn sleep_interruptible(total_ms: u64, stop_flag: &AtomicBool) {
    let mut slept = 0u64;
    while slept < total_ms && !stop_flag.load(Ordering::Relaxed) {
        let step = (total_ms - slept).min(100);
        thread::sleep(Duration::from_millis(step));
        slept += step;
    }
}

fn apply_storage(app: &AppWindow, snap: &StorageSnapshot) {
    let items: Vec<DriveItem> = snap
        .drives
        .iter()
        .map(|d| DriveItem {
            name: SharedString::from(d.name.as_str()),
            used_label: SharedString::from(format!(
                "{} / {}",
                format_bytes_gb(d.used_bytes),
                format_bytes_gb(d.total_bytes)
            )),
            percent: (d.used_percent / 100.0).clamp(0.0, 1.0),
            low_space: d.is_low_space,
        })
        .collect();

    // Update existing VecModel rows in place when drive list hasn't changed so
    // expanded accordion scroll position is preserved across refreshes.
    let current = app.get_drives();
    let same_drives = current.row_count() == items.len()
        && items
            .iter()
            .enumerate()
            .all(|(i, item)| current.row_data(i).is_some_and(|c| c.name == item.name));

    if same_drives {
        if let Some(vec_model) = current.as_any().downcast_ref::<VecModel<DriveItem>>() {
            for (i, item) in items.into_iter().enumerate() {
                if vec_model.row_data(i).as_ref() != Some(&item) {
                    vec_model.set_row_data(i, item);
                }
            }
        }
    } else {
        app.set_drives(ModelRc::from(Rc::new(VecModel::from(items))));
    }

    app.set_disk_activity(SharedString::from(format!(
        "Read {}  |  Write {}",
        format_rate(snap.read_bytes_per_sec),
        format_rate(snap.write_bytes_per_sec)
    )));
}

fn apply_performance(app: &AppWindow, snap: &PerformanceSnapshot) {
    app.set_cpu_label(SharedString::from(format!("{:.1}%", snap.cpu_percent)));

    let cores: Vec<f32> = snap
        .per_core_percent
        .iter()
        .map(|v| (v / 100.0).clamp(0.0, 1.0))
        .collect();
    app.set_per_core(ModelRc::from(Rc::new(VecModel::from(cores))));

    let gib = 1024.0 * 1024.0 * 1024.0;
    let ram_used_gb = snap.ram_used_bytes as f64 / gib;
    let ram_total_gb = snap.ram_total_bytes as f64 / gib;
    let ram_ratio = if snap.ram_total_bytes > 0 {
        (snap.ram_used_bytes as f64 / snap.ram_total_bytes as f64) as f32
    } else {
        0.0
    };
    app.set_ram_label(SharedString::from(format!(
        "{:.1} / {:.1} GB",
        ram_used_gb, ram_total_gb
    )));
    app.set_ram_percent(ram_ratio.clamp(0.0, 1.0));
    app.set_gpu_label(SharedString::from(snap.gpu_summary.as_str()));
    app.set_temp_label(SharedString::from(
        snap.temp_summary.as_deref().unwrap_or(""),
    ));

    let top_cpu: Vec<ProcessItem> = snap
        .top_cpu
        .iter()
        .map(|p| ProcessItem {
            pid: p.pid as i32,
            name: SharedString::from(p.name.as_str()),
            value_label: SharedString::from(format!("{:.1}%", p.cpu_percent)),
        })
        .collect();
    app.set_top_cpu(ModelRc::from(Rc::new(VecModel::from(top_cpu))));

    let top_ram: Vec<ProcessItem> = snap
        .top_ram
        .iter()
        .map(|p| {
            let label = if p.memory_mb >= 1024 {
                format!("{:.1} GB", p.memory_mb as f64 / 1024.0)
            } else {
                format!("{} MB", p.memory_mb)
            };
            ProcessItem {
                pid: p.pid as i32,
                name: SharedString::from(p.name.as_str()),
                value_label: SharedString::from(label),
            }
        })
        .collect();
    app.set_top_ram(ModelRc::from(Rc::new(VecModel::from(top_ram))));
}

fn remove_pid_from_models(app: &AppWindow, pid: i32) {
    let filter_model = |model: ModelRc<ProcessItem>| -> ModelRc<ProcessItem> {
        let items: Vec<ProcessItem> = (0..model.row_count())
            .filter_map(|i| model.row_data(i))
            .filter(|p| p.pid != pid)
            .collect();
        ModelRc::from(Rc::new(VecModel::from(items)))
    };
    app.set_top_cpu(filter_model(app.get_top_cpu()));
    app.set_top_ram(filter_model(app.get_top_ram()));
}

fn apply_app_usage(app: &AppWindow, snap: &AppUsageSnapshot) {
    let map_list = |entries: &[monitor::app_usage::AppUsageEntry]| -> ModelRc<AppUsageItem> {
        let max_secs = entries.first().map(|e| e.active_seconds).unwrap_or(1).max(1);
        let items: Vec<AppUsageItem> = entries
            .iter()
            .map(|e| AppUsageItem {
                name: SharedString::from(e.app_name.as_str()),
                duration_label: SharedString::from(format_duration(e.active_seconds)),
                ratio: (e.active_seconds as f32 / max_secs as f32).clamp(0.0, 1.0),
            })
            .collect();
        ModelRc::from(Rc::new(VecModel::from(items)))
    };

    app.set_today_apps(map_list(&snap.today));
    app.set_week_apps(map_list(&snap.this_week));
}

fn apply_network(app: &AppWindow, snap: &NetworkSnapshot) {
    app.set_download_label(SharedString::from(format_rate(snap.download_bytes_per_sec)));
    app.set_upload_label(SharedString::from(format_rate(snap.upload_bytes_per_sec)));
    app.set_net_history(ModelRc::from(Rc::new(VecModel::from(
        snap.history_normalized.clone(),
    ))));

    let ping_str = if !snap.ping_enabled {
        "Ping: Off".to_string()
    } else if let Some(ms) = snap.ping_ms {
        format!("{ms} ms")
    } else {
        "Timeout".to_string()
    };
    app.set_ping_label(SharedString::from(ping_str));
}

fn apply_device(app: &AppWindow, snap: &DeviceSnapshot) {
    app.set_uptime_label(SharedString::from(format_uptime(snap.uptime_seconds)));
    app.set_last_boot_label(SharedString::from(snap.last_boot_display.as_str()));
    app.set_has_battery(snap.has_battery);
    app.set_battery_percent((snap.battery_percent / 100.0).clamp(0.0, 1.0));
    app.set_battery_label(SharedString::from(format!("{:.0}%", snap.battery_percent)));
    app.set_battery_detail(SharedString::from(snap.battery_time_remaining.as_str()));
}

fn apply_notifications(app: &AppWindow, snap: &NotificationsSnapshot) {
    app.set_notif_count(snap.count as i32);
    app.set_notif_status_note(SharedString::from(
        snap.status_note.as_deref().unwrap_or(""),
    ));
    let items: Vec<NotificationRowItem> = snap
        .items
        .iter()
        .map(|n| NotificationRowItem {
            app_name: SharedString::from(n.app_name.as_str()),
            title: SharedString::from(n.title.as_str()),
            body: SharedString::from(n.body.as_str()),
        })
        .collect();
    app.set_notif_items(ModelRc::from(Rc::new(VecModel::from(items))));
}

fn apply_music(app: &AppWindow, snap: &MusicSnapshot) {
    let srcs: Vec<SharedString> = snap.sources.iter().map(|s| SharedString::from(s.as_str())).collect();
    app.set_music_sources(ModelRc::from(Rc::new(VecModel::from(srcs))));
    app.set_music_selected_source(SharedString::from(snap.selected_source.as_str()));
    app.set_music_title(SharedString::from(snap.title.as_str()));
    app.set_music_artist(SharedString::from(snap.artist.as_str()));
    app.set_music_source_label(SharedString::from(snap.source_label.as_str()));
    app.set_music_is_playing(snap.is_playing);
    app.set_music_has_session(snap.has_session);
}

fn apply_open_apps(app: &AppWindow, windows: &[OpenAppWindow]) {
    let items: Vec<TabCardItem> = windows
        .iter()
        .map(|w| {
            let (preview, has_preview) = match &w.preview_rgba {
                Some((pw, ph, bytes)) => {
                    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(bytes, *pw, *ph);
                    (Image::from_rgba8(buf), true)
                }
                None => (Image::default(), false),
            };
            TabCardItem {
                app_name: SharedString::from(w.app_name.as_str()),
                title: SharedString::from(w.title.as_str()),
                preview,
                has_preview,
            }
        })
        .collect();
    app.set_tab_cards(ModelRc::from(Rc::new(VecModel::from(items))));
}
