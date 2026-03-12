mod epd;
pub mod surface;

// ──────────────────────────────────────────────────────────
// Android-only: Boox e-reader entry point
// ──────────────────────────────────────────────────────────

/// Default data directory on Boox devices.
/// Boox runs Android, so we use the app's external storage.
/// The NativeActivity sets the current directory to the app's
/// internal data dir; books go on shared storage.
#[cfg(target_os = "android")]
const BOOX_LIBRARY_PATH: &str = "/storage/emulated/0/Books";

/// Fallback library path (internal storage root).
#[cfg(target_os = "android")]
const BOOX_LIBRARY_FALLBACK: &str = "/storage/emulated/0";

/// Settings file location inside the app's data directory.
#[cfg(target_os = "android")]
const BOOX_SETTINGS_PATH: &str = "/storage/emulated/0/Plato/Settings.toml";

/// Directory for Plato data (fonts, dictionaries, etc.) on the device.
#[cfg(target_os = "android")]
const BOOX_DATA_DIR: &str = "/storage/emulated/0/Plato";

#[cfg(target_os = "android")]
fn ensure_data_dirs() {
    use std::fs;
    use std::path::Path;

    for dir in &[BOOX_DATA_DIR, BOOX_LIBRARY_PATH] {
        if !Path::new(dir).exists() {
            if let Err(e) = fs::create_dir_all(dir) {
                log::warn!("Can't create {}: {}", dir, e);
            }
        }
    }
}

/// Write a default Settings.toml if none exists.
#[cfg(target_os = "android")]
fn ensure_settings() {
    use std::path::Path;
    use std::fs;

    let path = Path::new(BOOX_SETTINGS_PATH);
    if path.exists() {
        return;
    }

    // Ensure parent directory exists
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).ok();
    }

    let default_settings = format!(
r#"selected_library = 0

[[libraries]]
name = "Books"
path = "{lib}"
mode = "database"
sort_method = "opened"
first_column = "title_and_author"
second_column = "progress"
thumbnail_previews = true

[[libraries.hooks]]
path = "Articles"
program = "/data/data/com.plato.boox/bin/readeck_fetcher/readeck_fetcher"
sort_method = "added"
first_column = "title_and_author"
second_column = "progress"

[[libraries.hooks]]
path = "OPDS"
program = "/data/data/com.plato.boox/bin/opds_fetcher/opds_fetcher"
sort_method = "added"
first_column = "title_and_author"
second_column = "progress"

[[libraries]]
name = "SD Card"
path = "/storage/emulated/0"
mode = "database"
sort_method = "opened"
first_column = "title_and_author"
second_column = "progress"
thumbnail_previews = true
"#,
        lib = BOOX_LIBRARY_PATH
    );

    match fs::write(path, &default_settings) {
        Ok(()) => log::info!("Created default settings at {}", BOOX_SETTINGS_PATH),
        Err(e) => log::error!("Can't write settings: {}", e),
    }
}

#[cfg(target_os = "android")]
fn build_context(fb: Box<dyn plato_core::framebuffer::Framebuffer>)
    -> Result<plato_core::context::Context, plato_core::anyhow::Error>
{
    use plato_core::anyhow::Context as ResultExt;
    use plato_core::battery::{Battery, BooxBattery};
    use plato_core::frontlight::{Frontlight, LightLevels, BooxFrontlight};
    use plato_core::lightsensor::LightSensor;
    use plato_core::helpers::load_toml;
    use plato_core::settings::Settings;
    use plato_core::library::Library;
    use plato_core::font::Fonts;
    use plato_core::context::Context;

    let settings = load_toml::<Settings, _>(BOOX_SETTINGS_PATH)
        .context("can't load settings")?;

    if settings.libraries.is_empty() {
        return Err(plato_core::anyhow::format_err!("no libraries configured"));
    }

    let library_settings = &settings.libraries[settings.selected_library];
    let library = Library::new(&library_settings.path, library_settings.mode)?;

    let battery: Box<dyn Battery> = Box::new(BooxBattery::new()?);
    let frontlight = Box::new(BooxFrontlight::new(0.0, 0.0)) as Box<dyn Frontlight>;
    let lightsensor = Box::new(0u16) as Box<dyn LightSensor>;
    let fonts = Fonts::load().context("can't load fonts")?;

    Ok(Context::new(fb, None, library, settings,
                    fonts, battery, frontlight, lightsensor))
}

// ──────────────────────────────────────────────────────────
// Touch input: Android MotionEvent → Plato DeviceEvent::Finger
// ──────────────────────────────────────────────────────────

/// Convert Android MotionEvents into Plato's DeviceEvent::Finger events
/// and feed them into the gesture recognizer thread.
///
/// This bridges Android's touch model (Down/Move/Up/PointerDown/PointerUp)
/// to Plato's input model (Finger { Down/Motion/Up, id, position, time }).
/// Plato's gesture recognizer (gesture.rs) then converts these into
/// GestureEvents (Tap, Swipe, Hold, Pinch, etc.).
#[cfg(target_os = "android")]
fn dispatch_motion_event(
    me: &android_activity::input::MotionEvent,
    device_tx: &std::sync::mpsc::Sender<plato_core::input::DeviceEvent>,
) {
    use android_activity::input::MotionAction;
    use plato_core::input::{DeviceEvent, FingerStatus};
    use plato_core::geom::Point;

    let action = me.action();
    let time_ns = me.event_time();
    let time_secs = time_ns as f64 / 1_000_000_000.0;

    match action {
        MotionAction::Down => {
            // Primary finger down — always pointer index 0
            let p = me.pointer_at_index(0);
            device_tx.send(DeviceEvent::Finger {
                id: p.pointer_id(),
                time: time_secs,
                status: FingerStatus::Down,
                position: Point::new(p.x() as i32, p.y() as i32),
            }).ok();
        }
        MotionAction::PointerDown => {
            // Secondary finger down — the new pointer's index
            let idx = me.pointer_index();
            let p = me.pointer_at_index(idx);
            device_tx.send(DeviceEvent::Finger {
                id: p.pointer_id(),
                time: time_secs,
                status: FingerStatus::Down,
                position: Point::new(p.x() as i32, p.y() as i32),
            }).ok();
        }
        MotionAction::Move => {
            // All active pointers may have moved
            for idx in 0..me.pointer_count() {
                let p = me.pointer_at_index(idx);
                device_tx.send(DeviceEvent::Finger {
                    id: p.pointer_id(),
                    time: time_secs,
                    status: FingerStatus::Motion,
                    position: Point::new(p.x() as i32, p.y() as i32),
                }).ok();
            }
        }
        MotionAction::Up => {
            // Last finger up — pointer index 0
            let p = me.pointer_at_index(0);
            device_tx.send(DeviceEvent::Finger {
                id: p.pointer_id(),
                time: time_secs,
                status: FingerStatus::Up,
                position: Point::new(p.x() as i32, p.y() as i32),
            }).ok();
        }
        MotionAction::PointerUp => {
            // Secondary finger up
            let idx = me.pointer_index();
            let p = me.pointer_at_index(idx);
            device_tx.send(DeviceEvent::Finger {
                id: p.pointer_id(),
                time: time_secs,
                status: FingerStatus::Up,
                position: Point::new(p.x() as i32, p.y() as i32),
            }).ok();
        }
        MotionAction::Cancel => {
            // Treat cancel as all fingers up
            for idx in 0..me.pointer_count() {
                let p = me.pointer_at_index(idx);
                device_tx.send(DeviceEvent::Finger {
                    id: p.pointer_id(),
                    time: time_secs,
                    status: FingerStatus::Up,
                    position: Point::new(p.x() as i32, p.y() as i32),
                }).ok();
            }
        }
        _ => {}
    }
}

/// Convert Android KeyEvents into Plato events.
/// Maps Back → Event::Back, Power → DeviceEvent::Button(Power).
#[cfg(target_os = "android")]
fn dispatch_key_event(
    ke: &android_activity::input::KeyEvent,
    hub: &std::sync::mpsc::Sender<plato_core::view::Event>,
) -> android_activity::InputStatus {
    use android_activity::input::{KeyAction, Keycode};
    use android_activity::InputStatus;
    use plato_core::view::Event;
    use plato_core::input::{DeviceEvent, ButtonCode, ButtonStatus};

    let action = ke.action();
    let code = ke.key_code();

    match (code, action) {
        (Keycode::Back, KeyAction::Up) => {
            hub.send(Event::Back).ok();
            InputStatus::Handled
        }
        (Keycode::Power, action) => {
            let time_secs = ke.event_time() as f64 / 1_000_000_000.0;
            let status = match action {
                KeyAction::Down => ButtonStatus::Pressed,
                KeyAction::Up => ButtonStatus::Released,
                _ => return InputStatus::Unhandled,
            };
            hub.send(Event::Device(DeviceEvent::Button {
                time: time_secs,
                code: ButtonCode::Power,
                status,
            })).ok();
            InputStatus::Handled
        }
        (Keycode::VolumeUp, KeyAction::Up) => {
            // Volume up = page back (like Kobo's page buttons)
            hub.send(Event::Device(DeviceEvent::Button {
                time: ke.event_time() as f64 / 1_000_000_000.0,
                code: ButtonCode::Backward,
                status: ButtonStatus::Released,
            })).ok();
            InputStatus::Handled
        }
        (Keycode::VolumeDown, KeyAction::Up) => {
            // Volume down = page forward
            hub.send(Event::Device(DeviceEvent::Button {
                time: ke.event_time() as f64 / 1_000_000_000.0,
                code: ButtonCode::Forward,
                status: ButtonStatus::Released,
            })).ok();
            InputStatus::Handled
        }
        _ => InputStatus::Unhandled,
    }
}

// ──────────────────────────────────────────────────────────
// Android entry point — loaded by NativeActivity
// ──────────────────────────────────────────────────────────

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    use plato_core::device::CURRENT_DEVICE;

    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Debug)
            .with_tag("PlatoBoox"),
    );

    log::info!("Plato Boox starting on {}", CURRENT_DEVICE.model);
    log::info!("Display: {}x{} @ {} PPI",
        CURRENT_DEVICE.dims.0, CURRENT_DEVICE.dims.1, CURRENT_DEVICE.dpi);

    if let Err(e) = run_android(app) {
        log::error!("Plato Boox fatal error: {:#}", e);
    }
}

#[cfg(target_os = "android")]
fn run_android(app: android_activity::AndroidApp) -> Result<(), plato_core::anyhow::Error> {
    use std::sync::{Arc, Mutex};
    use std::sync::mpsc;
    use std::collections::VecDeque;
    use std::time::Duration;
    use android_activity::{MainEvent, PollEvent, InputStatus};
    use plato_core::anyhow::Context as ResultExt;
    use plato_core::framebuffer::{Framebuffer, BooxFramebuffer};
    use plato_core::device::CURRENT_DEVICE;
    use plato_core::view::{View, Event, EntryId, ViewId, AppCmd, RenderData, RenderQueue, UpdateData};
    use plato_core::view::{handle_event, process_render_queue, wait_for_all};
    use plato_core::view::common::transfer_notifications;
    use plato_core::view::home::Home;
    use plato_core::view::reader::Reader;
    use plato_core::view::dialog::Dialog;
    use plato_core::view::frontlight::FrontlightWindow;
    use plato_core::view::menu::{Menu, MenuKind};
    use plato_core::view::common::{locate, locate_by_id, overlapping_rectangle};
    use plato_core::view::notification::Notification;
    use plato_core::view::calculator::Calculator;
    use plato_core::view::sketch::Sketch;
    use plato_core::view::touch_events::TouchEvents;
    use plato_core::view::rotation_values::RotationValues;
    use plato_core::view::dictionary::Dictionary as DictionaryApp;
    use plato_core::document::sys_info_as_html;
    use plato_core::gesture::gesture_events;
    use plato_core::framebuffer::UpdateMode;
    use plato_core::input::DeviceEvent;
    use surface::AndroidSurfaceBridge;

    struct HistoryItem {
        view: Box<dyn View>,
        rotation: i8,
        monochrome: bool,
        dithered: bool,
    }

    const CLOCK_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
    const BATTERY_REFRESH_INTERVAL: Duration = Duration::from_secs(299);

    // Set up data directories and default settings
    log::info!("[startup] Phase 1: data dirs + settings");
    ensure_data_dirs();
    ensure_settings();

    // Set working directory to Plato data dir (for fonts, dictionaries, etc.)
    std::env::set_current_dir(BOOX_DATA_DIR).ok();

    log::info!("[startup] Phase 2: framebuffer");
    let mut fb = BooxFramebuffer::new(
        CURRENT_DEVICE.dims.0,
        CURRENT_DEVICE.dims.1,
    );

    // Wait for the native window to become available.
    // On Boox devices, the system (EAC) may Stop the activity immediately after
    // the first launch. The user taps the app icon again, the activity resumes,
    // and only then does the NativeWindow surface get created. We must survive
    // these Stop→Resume cycles patiently.
    log::info!("[startup] Phase 3: waiting for native window");
    let mut native_window = None;
    loop {
        app.poll_events(Some(Duration::from_millis(500)), |event| {
            match event {
                PollEvent::Main(MainEvent::InitWindow { .. }) => {
                    log::info!("[startup] InitWindow event received");
                    native_window = app.native_window();
                }
                PollEvent::Main(MainEvent::Resume { .. }) => {
                    log::info!("[startup] Resume — checking for native window");
                    if native_window.is_none() {
                        native_window = app.native_window();
                    }
                }
                PollEvent::Main(MainEvent::Destroy) => {
                    log::info!("[startup] Destroy event — exiting");
                }
                _ => {}
            }
        });
        // Proactively check — window may appear without an explicit InitWindow event
        if native_window.is_none() {
            native_window = app.native_window();
        }
        if native_window.is_some() {
            break;
        }
    }

    let nw = native_window.context("no native window")?;
    log::info!("[startup] Phase 4: JNI + surface bridge");

    // Get JVM and activity references for EPD bridge
    let jvm = Arc::new(unsafe {
        jni::JavaVM::from_raw(app.vm_as_ptr() as *mut _)
            .context("can't create JavaVM from pointer")?
    });
    let (activity_ref, activity_ref_main) = {
        let mut env = jvm.attach_current_thread()?;
        let activity_ptr = app.activity_as_ptr();
        let obj = unsafe { jni::objects::JObject::from_raw(activity_ptr as *mut _) };
        let ref1 = env.new_global_ref(&obj)?;
        let ref2 = env.new_global_ref(&obj)?;
        (ref1, ref2)
    };

    // Create and attach the surface bridge
    let bridge = unsafe {
        AndroidSurfaceBridge::new(
            nw.ptr().as_ptr() as *mut _,
            jvm.clone(),
            activity_ref,
        )
    };
    let bridge = Arc::new(Mutex::new(bridge));
    fb.set_bridge(bridge);

    let fb: Box<dyn Framebuffer> = Box::new(fb);
    log::info!("[startup] Phase 5: build context");
    let mut context = build_context(fb).context("can't build context")?;

    // On Android the device manages its own network — always report online
    // so fetchers don't try to control wifi and block on stdin.
    context.online = true;

    log::info!("[startup] Phase 6: patch hook paths");
    // Patch hook program paths to point to native lib dir (fetcher .so files)
    {
        let native_lib_dir = match (|| -> Result<String, plato_core::anyhow::Error> {
            let mut env = jvm.attach_current_thread()?;
            let app_info = env.call_method(
                &activity_ref_main,
                "getApplicationInfo",
                "()Landroid/content/pm/ApplicationInfo;",
                &[],
            )?.l()?;
            let native_lib_dir_jstr = env.get_field(
                &app_info,
                "nativeLibraryDir",
                "Ljava/lang/String;",
            )?.l()?;
            let s: String = env.get_string((&native_lib_dir_jstr).into())?.into();
            Ok(s)
        })() {
            Ok(dir) => dir,
            Err(_) => {
                // Fallback: find the lib dir by scanning /data/app
                let mut fallback = String::new();
                if let Ok(entries) = std::fs::read_dir("/data/app") {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.to_string_lossy().contains("com.plato.boox") {
                            let lib = p.join("lib/arm64");
                            if lib.exists() {
                                fallback = lib.to_string_lossy().into_owned();
                                break;
                            }
                        }
                    }
                }
                fallback
            }
        };

        if !native_lib_dir.is_empty() {
            let selected = context.settings.selected_library;
            for hook in &mut context.settings.libraries[selected].hooks {
                let name = hook.path.to_string_lossy().to_string();
                let fetcher_name = match name.as_str() {
                    "Articles" => Some("libreadeck_fetcher.so"),
                    "OPDS" => Some("libopds_fetcher.so"),
                    _ => None,
                };
                if let Some(fetcher) = fetcher_name {
                    let new_path = std::path::PathBuf::from(&native_lib_dir).join(fetcher);
                    if new_path.exists() {
                        hook.program = new_path;
                    }
                }
            }
        }
    }

    context.fb.set_inverted(context.settings.inverted);
    context.batch_import();
    context.load_dictionaries();
    context.load_keyboard_layouts();

    // ── Input pipeline ──────────────────────────────────────
    //
    // Android MotionEvent → dispatch_motion_event() → device_tx
    //                                                     ↓
    //                                            gesture_events()
    //                                              (recognizer thread)
    //                                                     ↓
    //                                            Event::Gesture(...)
    //                                                     ↓
    //                                                hub (tx/rx)
    //                                                     ↓
    //                                            handle_event() / view

    // Channel for raw DeviceEvents (touch → gesture recognizer)
    let (device_tx, device_rx) = mpsc::channel::<DeviceEvent>();

    // Gesture recognizer: converts DeviceEvent stream → Event stream
    let gesture_rx = gesture_events(device_rx);

    // Main event hub
    let (tx, rx) = mpsc::channel();

    // Forward gesture events into the main hub
    let tx_gesture = tx.clone();
    std::thread::spawn(move || {
        while let Ok(evt) = gesture_rx.recv() {
            tx_gesture.send(evt).ok();
        }
    });

    // Clock tick thread
    let tx_clock = tx.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(CLOCK_REFRESH_INTERVAL);
            tx_clock.send(Event::ClockTick).ok();
        }
    });

    // Battery tick thread
    let tx_batt = tx.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(BATTERY_REFRESH_INTERVAL);
            tx_batt.send(Event::BatteryTick).ok();
        }
    });

    log::info!("[startup] Phase 7: initial battery + frontlight poll");
    // Poll battery BEFORE creating the Home view so the initial value is correct
    {
        use plato_core::battery::boox::{BOOX_BATTERY_CAPACITY, BOOX_BATTERY_STATUS};
        use std::sync::atomic::Ordering;
        if let Ok(mut env) = jvm.attach_current_thread() {
            if let Ok(cap) = env.call_method(&activity_ref_main, "getBatteryCapacity", "()I", &[]) {
                if let Ok(v) = cap.i() {
                    BOOX_BATTERY_CAPACITY.store(v, Ordering::Relaxed);
                    log::info!("Initial battery capacity: {}%", v);
                }
            }
            if let Ok(status) = env.call_method(&activity_ref_main, "getBatteryStatus", "()I", &[]) {
                if let Ok(v) = status.i() {
                    BOOX_BATTERY_STATUS.store(v, Ordering::Relaxed);
                    log::info!("Initial battery status: {}", v);
                }
            }
        }
    }

    // Poll frontlight state from Android so the slider shows actual device values
    {
        use plato_core::frontlight::Frontlight;
        if let Ok(mut env) = jvm.attach_current_thread() {
            if let Ok(br) = env.call_method(&activity_ref_main, "getFrontlightBrightness", "()I", &[]) {
                if let Ok(v) = br.i() {
                    if v >= 0 {
                        context.frontlight.set_intensity(v as f32);
                        log::info!("Initial frontlight brightness: {}%", v);
                    }
                }
            }
            if let Ok(wm) = env.call_method(&activity_ref_main, "getFrontlightWarmth", "()I", &[]) {
                if let Ok(v) = wm.i() {
                    if v >= 0 {
                        context.frontlight.set_warmth(v as f32);
                        log::info!("Initial frontlight warmth: {}%", v);
                    }
                }
            }
        }
        // Clear the atomics so the initial read doesn't trigger a JNI write-back
        use plato_core::frontlight::boox::{BOOX_BRIGHTNESS, BOOX_WARMTH};
        BOOX_BRIGHTNESS.store(-1, std::sync::atomic::Ordering::Relaxed);
        BOOX_WARMTH.store(-1, std::sync::atomic::Ordering::Relaxed);
    }

    // Create initial view (Home screen)
    log::info!("[startup] Phase 8: creating Home view");
    let mut rq = RenderQueue::new();
    let mut view: Box<dyn View> = Box::new(
        Home::new(context.fb.rect(), &tx, &mut rq, &mut context)?
    );
    log::info!("[startup] Phase 9: Home view created, entering main loop");
    let mut updating: Vec<UpdateData> = Vec::new();
    let mut bus = VecDeque::with_capacity(4);
    let mut history: Vec<HistoryItem> = Vec::new();

    tx.send(Event::WakeUp).ok();

    log::info!("Entering main event loop");

    let mut running = true;

    let window_changed = Arc::new(std::sync::atomic::AtomicBool::new(false));

    while running {
        // Poll Android lifecycle events
        let tx_lifecycle = tx.clone();
        let wc = window_changed.clone();
        app.poll_events(Some(Duration::from_millis(16)), |event| {
            match event {
                PollEvent::Main(MainEvent::Destroy) => {
                    log::info!("Activity Destroy — quitting");
                    tx_lifecycle.send(Event::Quit).ok();
                }
                PollEvent::Main(MainEvent::InitWindow { .. }) => {
                    log::info!("Main loop: new window received");
                    wc.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                PollEvent::Main(MainEvent::TerminateWindow { .. }) => {
                    log::info!("TerminateWindow — window lost (may be temporary)");
                }
                _ => {}
            }
        });

        // Handle window recreation (e.g., after Boox EAC stop/resume)
        if window_changed.load(std::sync::atomic::Ordering::Relaxed) {
            window_changed.store(false, std::sync::atomic::Ordering::Relaxed);
            if let Some(new_window) = app.native_window() {
                let window_ptr = new_window.ptr().as_ptr() as *mut libc::c_void;
                context.fb.update_bridge_window(window_ptr);
                // Force a full redraw by re-rendering the entire view
                rq.add(RenderData::new(view.id(), context.fb.rect(), UpdateMode::Full));
                log::info!("Window recreated, queued full redraw");
            }
        }

        // Process input events from Android's input queue
        match app.input_events_iter() {
            Ok(mut iter) => {
                loop {
                    let device_tx_ref = &device_tx;
                    let tx_ref = &tx;
                    let has_more = iter.next(|ie| {
                        match ie {
                            android_activity::input::InputEvent::MotionEvent(ref me) => {
                                dispatch_motion_event(me, device_tx_ref);
                                InputStatus::Handled
                            }
                            android_activity::input::InputEvent::KeyEvent(ref ke) => {
                                dispatch_key_event(ke, tx_ref)
                            }
                            _ => InputStatus::Unhandled
                        }
                    });
                    if !has_more {
                        break;
                    }
                }
            }
            Err(e) => {
                log::error!("input_events_iter() error: {:?}", e);
            }
        }

        // Drain Plato's event bus — handle app-level events that swap views
        while let Ok(evt) = rx.try_recv() {
            match evt {
                Event::Quit => {
                    log::info!("Quit event received, exiting");
                    running = false;
                    break;
                }

                Event::Open(info) => {
                    log::info!("Opening: {:?}", info.file.path);

                    // Intercept OPDS stub .txt files: trigger download instead of opening reader
                    let mut intercepted = false;
                    if info.file.kind == "txt" {
                        let abs_path = context.library.home.join(&info.file.path);
                        if let Ok(content) = std::fs::read_to_string(&abs_path) {
                            if let Some(line) = content.lines().find(|l| l.starts_with("OPDS_DOWNLOAD:")) {
                                let opds_id = format!("opds:{}", line.trim_start_matches("OPDS_DOWNLOAD:"));
                                log::info!("OPDS stub detected, triggering download: {}", opds_id);
                                let evt = Event::Select(EntryId::DownloadOpds(info.file.path.clone(), opds_id));
                                handle_event(view.as_mut(), &evt, &tx, &mut bus, &mut rq, &mut context);
                                intercepted = true;
                            }
                        }
                    }

                    if !intercepted {
                        let rotation = context.display.rotation;
                        let dithered = context.fb.dithered();
                        if let Some(reader_info) = info.reader.as_ref() {
                            context.fb.set_dithered(reader_info.dithered);
                        } else {
                            context.fb.set_dithered(
                                context.settings.reader.dithered_kinds.contains(&info.file.kind));
                        }
                        let path = info.file.path.clone();
                        if let Some(r) = Reader::new(context.fb.rect(), *info, &tx, &mut context) {
                            let mut next_view = Box::new(r) as Box<dyn View>;
                            transfer_notifications(view.as_mut(), next_view.as_mut(), &mut rq, &mut context);
                            history.push(HistoryItem {
                                view,
                                rotation,
                                monochrome: context.fb.monochrome(),
                                dithered,
                            });
                            view = next_view;
                            log::info!("Reader created for {:?}", path);
                        } else {
                            log::error!("Failed to create reader for {:?}", path);
                            context.fb.set_dithered(dithered);
                            handle_event(view.as_mut(), &Event::Invalid(path), &tx, &mut bus, &mut rq, &mut context);
                        }
                    }
                }

                Event::OpenHtml(ref html, ref link_uri) => {
                    view.children_mut().retain(|child| !child.is::<Menu>());
                    let r = Reader::from_html(context.fb.rect(), html, link_uri.as_deref(), &tx, &mut context);
                    let mut next_view = Box::new(r) as Box<dyn View>;
                    transfer_notifications(view.as_mut(), next_view.as_mut(), &mut rq, &mut context);
                    history.push(HistoryItem {
                        view,
                        rotation: context.display.rotation,
                        monochrome: context.fb.monochrome(),
                        dithered: context.fb.dithered(),
                    });
                    view = next_view;
                }

                Event::Back => {
                    if let Some(item) = history.pop() {
                        view = item.view;
                        if item.monochrome != context.fb.monochrome() {
                            context.fb.set_monochrome(item.monochrome);
                        }
                        if item.dithered != context.fb.dithered() {
                            context.fb.set_dithered(item.dithered);
                        }
                        view.handle_event(&Event::Reseed, &tx, &mut bus, &mut rq, &mut context);
                    } else if view.is::<Home>() {
                        // Forward Back to Home view so it can navigate to parent directory
                        handle_event(view.as_mut(), &evt, &tx, &mut bus, &mut rq, &mut context);
                    } else {
                        running = false;
                        break;
                    }
                }

                Event::Select(EntryId::Launch(app_cmd)) => {
                    view.children_mut().retain(|child| !child.is::<Menu>());
                    let monochrome = context.fb.monochrome();
                    let next_view_result: Result<Box<dyn View>, _> = match app_cmd {
                        AppCmd::Sketch => {
                            context.fb.set_monochrome(true);
                            Ok(Box::new(Sketch::new(context.fb.rect(), &mut rq, &mut context)))
                        },
                        AppCmd::Calculator => {
                            Calculator::new(context.fb.rect(), &tx, &mut rq, &mut context)
                                .map(|c| Box::new(c) as Box<dyn View>)
                        },
                        AppCmd::Dictionary { ref query, ref language } => {
                            Ok(Box::new(DictionaryApp::new(context.fb.rect(), query,
                                                           language, &tx, &mut rq, &mut context)))
                        },
                        AppCmd::TouchEvents => {
                            Ok(Box::new(TouchEvents::new(context.fb.rect(), &mut rq, &mut context)))
                        },
                        AppCmd::RotationValues => {
                            Ok(Box::new(RotationValues::new(context.fb.rect(), &mut rq, &mut context)))
                        },
                    };
                    match next_view_result {
                        Ok(mut next_view) => {
                            transfer_notifications(view.as_mut(), next_view.as_mut(), &mut rq, &mut context);
                            history.push(HistoryItem {
                                view,
                                rotation: context.display.rotation,
                                monochrome,
                                dithered: context.fb.dithered(),
                            });
                            view = next_view;
                        },
                        Err(e) => {
                            log::error!("Failed to launch applet: {}", e);
                            let msg = format!("Can't launch applet: {}", e);
                            let notif = Notification::new(msg, &tx, &mut rq, &mut context);
                            view.children_mut().push(Box::new(notif) as Box<dyn View>);
                        },
                    }
                }

                Event::Select(EntryId::About) => {
                    let dialog = Dialog::new(ViewId::AboutDialog,
                                             None,
                                             format!("Plato {}", env!("CARGO_PKG_VERSION")),
                                             &mut context);
                    rq.add(RenderData::new(dialog.id(), *dialog.rect(), UpdateMode::Gui));
                    view.children_mut().push(Box::new(dialog) as Box<dyn View>);
                }

                Event::Select(EntryId::SystemInfo) => {
                    view.children_mut().retain(|child| !child.is::<Menu>());
                    let html = sys_info_as_html();
                    let r = Reader::from_html(context.fb.rect(), &html, None, &tx, &mut context);
                    let mut next_view = Box::new(r) as Box<dyn View>;
                    transfer_notifications(view.as_mut(), next_view.as_mut(), &mut rq, &mut context);
                    history.push(HistoryItem {
                        view,
                        rotation: context.display.rotation,
                        monochrome: context.fb.monochrome(),
                        dithered: context.fb.dithered(),
                    });
                    view = next_view;
                }

                Event::Show(ViewId::Frontlight) => {
                    if !context.settings.frontlight {
                        context.set_frontlight(true);
                        view.handle_event(&Event::ToggleFrontlight, &tx, &mut bus, &mut rq, &mut context);
                    }
                    let flw = FrontlightWindow::new(&mut context);
                    rq.add(RenderData::new(flw.id(), *flw.rect(), UpdateMode::Gui));
                    view.children_mut().push(Box::new(flw) as Box<dyn View>);
                }

                Event::Close(ViewId::Frontlight) => {
                    if let Some(index) = locate::<FrontlightWindow>(view.as_ref()) {
                        let rect = *view.child(index).rect();
                        view.children_mut().remove(index);
                        rq.add(RenderData::expose(rect, UpdateMode::Gui));
                    }
                }

                Event::Close(id) => {
                    if let Some(index) = locate_by_id(view.as_ref(), id) {
                        let rect = *view.child(index).rect();
                        view.children_mut().remove(index);
                        rq.add(RenderData::expose(rect, UpdateMode::Gui));
                    }
                }

                Event::Select(EntryId::ToggleInverted) => {
                    context.fb.toggle_inverted();
                    rq.add(RenderData::new(view.id(), context.fb.rect(), UpdateMode::Full));
                }

                Event::Select(EntryId::ToggleDithered) => {
                    context.fb.toggle_dithered();
                    rq.add(RenderData::new(view.id(), context.fb.rect(), UpdateMode::Full));
                }

                Event::TogglePresetMenu(rect, index) => {
                    if let Some(index) = locate_by_id(view.as_ref(), ViewId::PresetMenu) {
                        let rect = *view.child(index).rect();
                        view.children_mut().remove(index);
                        rq.add(RenderData::expose(rect, UpdateMode::Gui));
                    } else {
                        let preset_menu = Menu::new(rect, ViewId::PresetMenu, MenuKind::Contextual,
                                                    vec![plato_core::view::EntryKind::Command(
                                                        "Remove".to_string(),
                                                        EntryId::RemovePreset(index))],
                                                    &mut context);
                        rq.add(RenderData::new(preset_menu.id(), *preset_menu.rect(), UpdateMode::Gui));
                        view.children_mut().push(Box::new(preset_menu) as Box<dyn View>);
                    }
                }

                _ => {
                    handle_event(view.as_mut(), &evt, &tx, &mut bus, &mut rq, &mut context);
                }
            }

            // Process secondary events from the bus
            while let Some(ce) = bus.pop_front() {
                match ce {
                    Event::Open(_) | Event::OpenHtml(..) | Event::Back |
                    Event::Select(EntryId::About) | Event::Select(EntryId::SystemInfo) |
                    Event::Select(EntryId::Launch(..)) |
                    Event::Show(ViewId::Frontlight) | Event::Close(_) |
                    Event::Select(EntryId::ToggleInverted) | Event::Select(EntryId::ToggleDithered) => {
                        // Re-queue app-level events from bus back to main hub
                        tx.send(ce).ok();
                    }
                    _ => {
                        handle_event(view.as_mut(), &ce, &tx, &mut bus, &mut rq, &mut context);
                    }
                }
            }
        }

        // Flush render queue → framebuffer → e-ink display
        process_render_queue(view.as_mut(), &mut rq, &mut context, &mut updating);

        // Sync frontlight changes to Android via JNI
        {
            use plato_core::frontlight::boox::{BOOX_BRIGHTNESS, BOOX_WARMTH};
            use std::sync::atomic::Ordering;

            let br = BOOX_BRIGHTNESS.swap(-1, Ordering::Relaxed);
            if br >= 0 {
                if let Ok(mut env) = jvm.attach_current_thread() {
                    env.call_method(&activity_ref_main, "setFrontlightBrightness", "(I)V",
                        &[jni::objects::JValue::Int(br)]).ok();
                }
            }
            let wm = BOOX_WARMTH.swap(-1, Ordering::Relaxed);
            if wm >= 0 {
                if let Ok(mut env) = jvm.attach_current_thread() {
                    env.call_method(&activity_ref_main, "setFrontlightWarmth", "(I)V",
                        &[jni::objects::JValue::Int(wm)]).ok();
                }
            }
        }

        // Poll battery state from Android via JNI
        {
            use plato_core::battery::boox::{BOOX_BATTERY_CAPACITY, BOOX_BATTERY_STATUS};
            use std::sync::atomic::Ordering;
            use std::time::Instant;

            static mut LAST_BATTERY_POLL: Option<Instant> = None;
            let now = Instant::now();
            let should_poll = unsafe {
                match LAST_BATTERY_POLL {
                    Some(last) => now.duration_since(last) >= Duration::from_secs(30),
                    None => true,
                }
            };
            if should_poll {
                unsafe { LAST_BATTERY_POLL = Some(now); }
                if let Ok(mut env) = jvm.attach_current_thread() {
                    if let Ok(cap) = env.call_method(&activity_ref_main, "getBatteryCapacity", "()I", &[]) {
                        if let Ok(v) = cap.i() {
                            BOOX_BATTERY_CAPACITY.store(v, Ordering::Relaxed);
                        }
                    }
                    if let Ok(status) = env.call_method(&activity_ref_main, "getBatteryStatus", "()I", &[]) {
                        if let Ok(v) = status.i() {
                            BOOX_BATTERY_STATUS.store(v, Ordering::Relaxed);
                        }
                    }
                }
            }
        }
    }

    Ok(())
}
