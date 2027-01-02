// Included in the upstream Winc 0.4.0 snapshot test module by the test driver.
// Use only the test listener, test workspace, and Winc's in-memory renderer.
#[cfg(windows)]
fn codescope_hover(app: &mut App, point: (f32, f32), expected: &[&str]) {
    app.on_mouse_move(point.0, point.1);
    // Advance the native delay without sleeping through it on every frame.
    app.overlays.tooltip.last.borrow_mut().take();
    app.overlays.tooltip.since =
        Some(std::time::Instant::now() - app.tooltip_delay() - crate::app::animation::TOOLTIP_FADE);
    paint(app);
    let last = app.overlays.tooltip.last.borrow();
    let label = &last.as_ref().expect("Winc did not paint a tooltip").1;
    for value in expected {
        assert!(label.contains(value), "{value:?} missing in {label:?}");
    }
}

#[cfg(windows)]
#[test]
fn codescope_040_click_and_paint() {
    codescope_graph("en-US", 400, false, false);
}

#[cfg(windows)]
#[test]
fn codescope_040_toolbar() {
    codescope_graph("en-US", 594, true, false);
    codescope_graph("zh-CN", 594, true, false);
}

#[cfg(windows)]
#[test]
fn codescope_040_bookmarks() {
    for locale in ["en-US", "zh-CN"] {
        codescope_graph(locale, 594, true, true);
    }
}

#[cfg(windows)]
fn codescope_graph(locale: &str, width: u32, controls: bool, bookmarks_only: bool) {
    let zh = locale == "zh-CN";
    winc_i18n::set_locale(if zh {
        winc_i18n::Locale::ZhCn
    } else {
        winc_i18n::Locale::EnUs
    });
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    let dir = sample_folder(if !controls {
        "codescope-panel"
    } else if bookmarks_only && zh {
        "codescope-bookmarks-zh"
    } else if bookmarks_only {
        "codescope-bookmarks-en"
    } else if zh {
        "codescope-zh"
    } else {
        "codescope-en"
    });
    let source = if controls {
        "int sample_input(void) {\n    set_channel();\n    start_conversion();\n    wait_ready();\n    return read_channel();\n}\n"
    } else {
        "int sample_input(void) {\n    return read_channel();\n}\n"
    };
    let input = dir.join("sample.c");
    let target = dir.join("温度.c");
    let caller = dir.join("events.c");
    let callee_text = "// temperature\n/*测🚀*/ int read_channel(void) { return 35; }\n";
    let caller_text = "void on_change(void) {\n    sample_input();\n}\n";
    std::fs::write(&input, source).unwrap();
    std::fs::write(&target, callee_text).unwrap();
    std::fs::write(&caller, caller_text).unwrap();
    if controls {
        for name in ["Application", "Drivers", "Libraries", "测试", "build"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        std::fs::write(
            dir.join("adc.c"),
            "void set_channel(void) {}\nvoid start_conversion(void) {}\nvoid wait_ready(void) {}\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("task.c"),
            "#define PERIOD_MS 20\nvoid sample_task(void) { on_change(); }\n",
        )
        .unwrap();
        std::fs::write(&target, "int read_sensor(void) { return 35; }\nint read_channel(void) { return read_sensor(); }\n").unwrap();
    }
    // Two callers, two direct callees, two deeper branches in a second file.
    let pinned_main = concat!(
        "void ControlMode(void) {\n  int mode = 1;\n  mode++;\n  ApplyPins();\n  WakeRadio();\n",
        "  if (mode > 0) {\n    mode += 2;\n  }\n\n",
        "  if (mode > 4) {\n    mode = 4;\n  }\n\n",
        "  if (mode == 1) {\n    mode++;\n  }\n\n",
        "  /* Reset the value */\n  (void)memset((void *)&mode, 0, sizeof(mode));\n}\n",
        "void TimerTick(void) { ControlMode(); }\nvoid UserSwitch(void) { ControlMode(); }\n"
    );
    let pinned_driver = "void ApplyPins(void) { ConfigurePin(); }\nvoid ConfigurePin(void) { WriteRegister(); }\nvoid WriteRegister(void) {}\nvoid WakeRadio(void) { StartClock(); }\nvoid StartClock(void) {}\n";
    if controls {
        std::fs::write(dir.join("control.c"), pinned_main).unwrap();
        std::fs::write(dir.join("driver.c"), pinned_driver).unwrap();
    }
    // Exercise the same long, branched graph at several real content sizes.
    let mut cycle = String::from("void ProcessSensorCycle(void) {\n");
    if controls {
        let calls = [
            "StartChannelConversion",
            "ReadCalibrationData",
            "ValidateSample",
            "FilterTransientNoise",
            "UpdateChannelStatistics",
            "CheckBoundaryConditions",
            "CalculateRollingAverage",
            "PublishSensorStatus",
            "ResetSampleTimer",
            "FlushMeasurementQueue",
            "RecordDiagnosticEvent",
            "NotifySubscribers",
        ];
        let mut defs = String::from(
            "void ConfigurePeripheralClock(void) {}\n\
            void EnableInputChannel(void) {}\nvoid StoreChannelStatistics(void) {}\n",
        );
        for name in calls
            .iter()
            .map(|s| s.to_string())
            .chain((1..=27).map(|i| format!("UpdateChannel_{i:02}")))
        {
            cycle.push_str(&format!("    {name}();\n"));
            let body = match name.as_str() {
                "StartChannelConversion" => "ConfigurePeripheralClock(); EnableInputChannel();",
                "UpdateChannelStatistics" => "StoreChannelStatistics();",
                _ => "",
            };
            defs.push_str(&format!("void {name}(void) {{ {body} }}\n"));
        }
        cycle.push_str("}\nvoid RunMeasurementTask(void) { ProcessSensorCycle(); }\n");
        cycle.push_str("#define SAMPLE_RATE 100\n#ifndef PLATFORM_EXTERNAL\n#if ENABLE_DIAG\ntypedef struct { int state; } SamplingConfig;\nstatic SamplingConfig diagSettings;\n#endif\n#endif\nstatic const int Capacity = 32;\n");
        cycle.push_str("static int Power_gIpaMonitor;\nstatic int Power_gIpaMonitorStartRx;\nstatic int Power_gIpaMonitorStartUs;\n");
        cycle.push_str("void on_sample(void) {}\nvoid configure_callbacks(void) { register_callback(on_sample); handler = on_sample; }\n");
        std::fs::write(dir.join("sampling.c"), &cycle).unwrap();
        std::fs::write(dir.join("channel.c"), defs).unwrap();
    }
    if controls && !zh {
        for (file, src) in [
            ("device.c", "void write_device_register(void) {}\n"),
            (
                "queue.c",
                "void enqueue_packet(void) { write_device_register(); }\n",
            ),
            (
                "transport.c",
                "void send_packet(void) { enqueue_packet(); }\n",
            ),
            (
                "messages.c",
                "void send_buffered_message(void) { send_packet(); }\nvoid flush_outgoing_queue(void) { send_packet(); }\n",
            ),
        ] {
            std::fs::write(dir.join(file), src).unwrap();
        }
    }
    let mut app = codescope_installed(&dir);
    if controls {
        if let Some(file) = std::env::var_os("CODESCOPE_PANEL_THEME") {
            let path = PathBuf::from(file);
            let (themes, _) = winc_theme::Themes::load(path.parent());
            let id = path.file_stem().unwrap().to_str().unwrap();
            let entry = themes.list(true).iter().find(|t| t.id == id).unwrap();
            app.palette = Arc::clone(&entry.palette);
        } else {
            app.palette = Arc::clone(&app.appearance.themes.list(true)[0].palette);
        }
        app.frame.renderer = Some(offscreen(&app, (1500., 1040.), 1.));
        app.window.controls = true;
        if let Ok(font) = std::env::var("CODESCOPE_PANEL_FONT") {
            app.config.ui_font = Some(font);
            app.apply_fonts().unwrap();
        }
        app.measure_fonts();
    }
    let dark_palette = Arc::clone(&app.palette);
    let plugin = "lh.codescope";
    for _ in 0..30 {
        app.editor.new_untitled();
    }
    app.open_path(&input);
    app.editor.active_mut().unwrap().selection = winc_core::Selection::point(4);
    paint(&mut app);
    assert_eq!(app.editor.tab_count(), 31);
    codescope_press(&mut app, "ctrl+alt+g");
    paint(&mut app);
    assert!(app.shown_panel_page().is_some());
    if controls {
        app.drag_plugin_panel(width as f32 + 24.);
        paint(&mut app);
    }
    app.code_fake_sent(plugin);
    let (forward, received) = mpsc::channel();
    let _listener = crate::instance::Listener::bind_own(move |item, ack| {
        let _ = forward.send((item, ack));
    })
    .unwrap();
    let content_height = |app: &App| {
        let page = app.plugin_page(app.shown_panel_page().unwrap()).unwrap();
        let (top, bottom) = crate::plugin_page::page_pad(page);
        app.panel_page_area().h - top - bottom
    };
    // Exercise the recommended edition in the Chinese panel and lite in English.
    let mut command = Command::new(std::env::var_os(if zh { "CODESCOPE_EDITOR_EXE" } else { "CODESCOPE_PACKAGE_EXE" }).unwrap());
    if zh { command.arg("--editor-colors"); }
    let mut child = command
        .env(
            "USERNAME",
            format!("test-{}", std::env::var("USERNAME").unwrap()),
        )
        .env("LOCALAPPDATA", &dir)
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input_pipe = child.stdin.take().unwrap();
    let mut output_pipe = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut header = String::new();
        while output_pipe.read_line(&mut header).unwrap() > 0 {
            let len = header
                .split_once(':')
                .unwrap()
                .1
                .trim()
                .parse::<usize>()
                .unwrap();
            header.clear();
            output_pipe.read_line(&mut header).unwrap();
            header.clear();
            let mut data = vec![0; len];
            output_pipe.read_exact(&mut data).unwrap();
            if tx.send(String::from_utf8(data).unwrap()).is_err() {
                return;
            }
        }
    });
    let mut send = |s: &str| {
        write!(input_pipe, "Content-Length: {}\r\n\r\n{s}", s.len()).unwrap();
        input_pipe.flush().unwrap();
    };
    let settle_icons = |app: &mut App| {
        // Icons are rasterized asynchronously by Winc, including for list-only pages.
        paint(app);
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(20));
            app.poll_page_images();
            paint(app);
        }
    };
    let limit = Duration::from_secs(12);
    let one = Json::Number(1.);
    let point = Json::object([("line", one.clone()), ("column", Json::Number(5.))]);
    let doc = Json::object([
        ("path", text(&input.to_string_lossy())),
        ("text", text(source)),
        ("document", Json::Number(31.)),
        ("revision", one.clone()),
        ("language", text("c")),
        (
            "selections",
            Json::Array(vec![Json::object([
                ("start", point.clone()),
                ("end", point),
            ])]),
        ),
    ]);
    send(&notification(
        "winc/initialize",
        Json::object([
            ("version", text(winc_version::VERSION)),
            ("locale", text(locale)),
            (
                "workspace",
                Json::object([("path", text(&dir.to_string_lossy()))]),
            ),
            ("protocol", one),
        ]),
    ));
    send(&notification(
        "winc/pageOpened",
        Json::object([
            ("page", text("explore")),
            ("width", Json::Number(f64::from(width))),
            ("height", Json::Number(content_height(&app).into())),
        ]),
    ));
    send(&notification("winc/selectionChanged", doc.clone()));
    let mut started = false;
    loop {
        let body = rx.recv_timeout(limit).unwrap();
        let message = Json::parse(&body).unwrap();
        match message.get("method").and_then(Json::as_str).unwrap() {
            "winc/watchFiles" => send(
                &Json::object([
                    ("jsonrpc", text("2.0")),
                    ("id", message.get("id").unwrap().clone()),
                    ("result", Json::object([("ok", Json::Bool(true))])),
                ])
                .compact(),
            ),
            "winc/watchSelection" => (),
            "winc/getEditor" => send(
                &Json::object([
                    ("jsonrpc", text("2.0")),
                    ("id", message.get("id").unwrap().clone()),
                    ("result", doc.clone()),
                ])
                .compact(),
            ),
            "winc/render"
                if !started
                    && body.contains(if zh {
                        "建立工程索引"
                    } else {
                        "Build index"
                    }) =>
            {
                started = true;
                if controls {
                    app.codescope_message(plugin, &body);
                    settle_icons(&mut app);
                    if let Some(out) = std::env::var_os("CODESCOPE_TEST_PNG") {
                        let frame = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
                        write_png(
                            &PathBuf::from(out).join(format!("start-{locale}.png")),
                            frame,
                        )
                        .unwrap();
                    }
                }
                if controls {
                    let rect = app
                        .hits
                        .plugin_page
                        .iter()
                        .find(|(_, hit)| &*hit.id == "reindex")
                        .unwrap()
                        .0;
                    app.code_fake_sent(plugin);
                    click(&mut app, (rect.x + rect.w / 2., rect.y + rect.h / 2.));
                    let action = app
                        .code_fake_sent(plugin)
                        .into_iter()
                        .find(|b| b.contains("winc/click") && b.contains("reindex"))
                        .unwrap();
                    send(&action);
                    app.on_mouse_move(0., 0.);
                } else {
                    send(&notification(
                        "winc/click",
                        Json::object([("page", text("explore")), ("id", text("reindex"))]),
                    ));
                }
            }
            "winc/render"
                if body.contains(if zh {
                    "工程索引完成"
                } else {
                    "Index ready"
                }) && body.contains("on_change") =>
            {
                app.codescope_message(plugin, &body);
                break;
            }
            "winc/render" => (),
            _ => panic!("{body}"),
        }
    }
    let draw_ready = |app: &mut App| {
        let start = Instant::now();
        loop {
            app.poll_page_images();
            paint(app);
            if !app.hits.page_images.is_empty() {
                break;
            }
            assert!(start.elapsed() < limit, "no SVG hit regions");
            std::thread::sleep(Duration::from_millis(15));
        }
    };
    let save = |app: &App, name: &str| {
        if let Some(out) = std::env::var_os("CODESCOPE_TEST_PNG") {
            let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
            write_png(&PathBuf::from(out).join(format!("{name}.png")), image).unwrap();
        }
    };
    if bookmarks_only {
        // Deliberately repeat a function across three lines and use a long header name.
        // Provide real getEditor snapshots, including files outside the graph's document cache.
        let saved_path = dir.join("Proj_Code/00_ASW/Core0/AppCtrl/AppCtrl.c");
        let header = dir.join("Proj_Code/01_BSW/Src/Dem/Dem_InitState_Implementation.h");
        let saved = format!(
            "{}void Dem_Serve(void)\n  {{\n{}    Rte_Call_DiagnosticMonitor_0xC02_SetStatus(DEM_EVENT_STATUS_FAILED);         \n{}\n}}\n",
            "\n".repeat(161),
            "\n".repeat(9),
            "\n".repeat(6)
        );
        let current = format!(
            "{}Dem_InitState_TestMasterInState(\n    void);\n",
            "\n".repeat(158)
        );
        for (path, contents) in [(&saved_path, &saved), (&header, &current)] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        let editor = |saved_file: bool, line: u32, col: u32| {
            let pt = Json::object([
                ("line", Json::Number(line.into())),
                ("column", Json::Number(col.into())),
            ]);
            Json::object([
                (
                    "path",
                    text(&(if saved_file { &saved_path } else { &header }).to_string_lossy()),
                ),
                ("text", text(if saved_file { &saved } else { &current })),
                ("document", Json::Number(if saved_file { 87. } else { 88. })),
                ("revision", Json::Number(1.)),
                ("language", text("c")),
                (
                    "selections",
                    Json::Array(vec![Json::object([("start", pt.clone()), ("end", pt)])]),
                ),
            ])
        };
        let tap = |app: &mut App, id: &str| {
            let r = app
                .hits
                .plugin_page
                .iter()
                .find(|(_, h)| &*h.id == id)
                .unwrap_or_else(|| panic!("missing {id}"))
                .0;
            assert!(
                r.x >= app.layout.plugin_panel.x
                    && r.right() <= app.layout.plugin_panel.right()
                    && r.w > 0.
                    && r.h > 0.,
                "clipped {id}: {r:?}"
            );
            app.code_fake_sent(plugin);
            // Hit the visible line number, not the note link in the middle of a row.
            let point = if id.starts_with("bookmark-open-") {
                (r.x + 24., r.y + 15.)
            } else {
                (r.x + r.w / 2., r.y + r.h / 2.)
            };
            click(app, point);
            app.on_mouse_move(0., 0.);
            app.code_fake_sent(plugin)
                .into_iter()
                .find(|m| m.contains("winc/click") && m.contains(&format!("\"{id}\"")))
                .unwrap_or_else(|| panic!("wrong hit for {id}"))
        };
        let enter_text = |app: &mut App, id: &str, value: &str| {
            let page = app.shown_panel_page().unwrap();
            app.focus_page_field(page, id.into());
            app.focused_page_field().unwrap().field.select_all();
            app.code_fake_sent(plugin);
            app.insert_field_text(value);
            app.flush_page_inputs();
            app.code_fake_sent(plugin)
                .into_iter()
                .find(|s| s.contains("winc/input") && s.contains(id))
                .unwrap_or_else(|| panic!("no input for {id}"))
        };
        let press_field = |app: &mut App, key, id: &str, event: &str| {
            app.code_fake_sent(plugin);
            assert!(app.page_field_key(&winit::keyboard::Key::Named(key), false));
            let messages = app.code_fake_sent(plugin);
            messages
                .iter()
                .find(|m| m.contains(event) && m.contains(id))
                .cloned()
                .unwrap_or_else(|| panic!("missing {event} for {id}: {messages:?}"))
        };
        use winit::keyboard::NamedKey;
        macro_rules! receive_bookmarks {
            ($editor:expr, $wait:expr) => {{
                let mut replied = !$wait;
                loop {
                    let raw = rx.recv_timeout(limit).unwrap();
                    let msg = Json::parse(&raw).unwrap();
                    match msg.get("method").and_then(Json::as_str).unwrap() {
                        "winc/getEditor" => {
                            send(
                                &Json::object([
                                    ("jsonrpc", text("2.0")),
                                    ("id", msg.get("id").unwrap().clone()),
                                    ("result", $editor.clone()),
                                ])
                                .compact(),
                            );
                            replied = true;
                        }
                        "winc/setInput" => app.codescope_message(plugin, &raw),
                        "winc/render"
                            if replied
                                && raw.contains("bookmarks-panel")
                                && !raw.contains("Reading…")
                                && !raw.contains("读取中…") =>
                        {
                            app.codescope_message(plugin, &raw);
                            settle_icons(&mut app);
                            break raw;
                        }
                        "winc/render" | "winc/watchSelection" | "winc/notify" => (),
                        _ => panic!("{raw}"),
                    }
                }
            }};
        }
        // Exercise the real panel hit regions against an isolated workspace. The
        // clipboard transfer itself is tested on a private Windows station.
        let flow_text="int speed;\nint raw;\nvoid update(void) {\n    speed = raw;\n    int demand = speed + 4;\n    publish(speed);\n    reset(&speed);\n}\n";
        let flow_file=dir.join("motor.c");
        std::fs::write(&flow_file,flow_text).unwrap();
        let flow_at=Json::object([("line",Json::Number(1.)),("column",Json::Number(5.))]);
        let flow_doc=Json::object([("path",text(&flow_file.to_string_lossy())),("language",text("c")),
            ("document",Json::Number(198.)),("revision",Json::Number(1.)),("text",text(flow_text)),
            ("selections",Json::Array(vec![Json::object([("start",flow_at.clone()),("end",flow_at)])]))]);
        macro_rules! reading_frame {
            ($key:expr,$editor:expr)=>{{
                let mut reply=false;
                loop{
                    let body=rx.recv_timeout(limit).unwrap_or_else(|_|panic!("timeout waiting for {}",$key));
                    let msg=Json::parse(&body).unwrap();
                    match msg.get("method").and_then(Json::as_str).unwrap(){
                        "winc/getEditor"|"winc/showInput"|"winc/readFile"=>{
                            let value=match msg.get("method").and_then(Json::as_str).unwrap() {
                                "winc/getEditor"=>$editor.clone(),
                                "winc/showInput"=>Json::object([("value",text(if zh{"温度采样排查"}else{"Temperature sampling"}))]),
                                _=>{
                                    let path=msg.get("params").unwrap().get("path").unwrap().as_str().unwrap();
                                    assert!(std::path::Path::new(path).canonicalize().unwrap().starts_with(dir.canonicalize().unwrap()));
                                    Json::object([("text",text(&std::fs::read_to_string(path).unwrap()))])
                                }
                            };
                            send(&Json::object([("jsonrpc",text("2.0")),("id",msg.get("id").unwrap().clone()),("result",value)]).compact());
                            reply=true;
                        }
                        "winc/watchSelection"=>(),
                        "winc/setInput"=>app.codescope_message(plugin,&body),
                        "winc/render"=>{
                            if body.contains($key) && (!body.contains("bookmarks-panel") || reply || !body.contains("Reading…") && !body.contains("读取中…")) {
                                app.codescope_message(plugin,&body);
                                settle_icons(&mut app);
                                break body;
                            }
                        }
                        _=>panic!("unexpected request while waiting for {}: {body}",$key),
                    }
                }
            }};
        }
        settle_icons(&mut app);
        send(&tap(&mut app,"tags"));
        receive_bookmarks!(doc,true);
        send(&tap(&mut app,"scene-save"));
        reading_frame!("scene-resume-0",doc);
        let first_light=Arc::clone(&app.appearance.themes.list(false)[0].palette);
        for (w,theme) in [(256u32,"dark"),(448u32,"light")] {
            app.palette=if theme=="dark"{Arc::clone(&dark_palette)}else{Arc::clone(&first_light)};
            app.frame.renderer=Some(offscreen(&app,(1500.,1040.),1.));
            app.drag_plugin_panel(w as f32+24.);
            paint(&mut app);
            send(&notification("winc/pageResized",Json::object([("page",text("explore")),("width",Json::Number(f64::from(w))),("height",Json::Number(content_height(&app).into()))])));
            reading_frame!("scene-resume-0",doc);
            save(&app,&format!("sessions-{locale}-{theme}-{w}"));
            send(&tap(&mut app,"scene-remove-0"));
            reading_frame!("scene-delete-0",doc);
            send(&tap(&mut app,"scene-cancel"));
            reading_frame!("scene-resume-0",doc);
            send(&tap(&mut app,"tab-analysis"));
            reading_frame!("context",doc);
            send(&tap(&mut app,"context"));
            reading_frame!("context-build",doc);
            let prompt=if zh {"解释温度采样 🔎"} else {"Explain sensor readings"};
            send(&enter_text(&mut app,"context-prompt",prompt));
            reading_frame!("context-build",doc);
            send(&tap(&mut app,"context-option-4"));
            reading_frame!("context-build",doc);
            send(&tap(&mut app,"context-build"));
            let body=reading_frame!("context-copy-",doc);
            assert!(body.matches(prompt).count() >= 2, "question missing in Markdown");
            assert!(body.contains("sample_input") && body.contains("read_channel") && body.contains("on_change"),"{body}");
            let (r,_)=app.hits.plugin_page.iter().find(|(_,h)|h.id.starts_with("context-copy-")).expect("no copy button");
            assert!(r.x>=app.layout.plugin_panel.x && r.right()<=app.layout.plugin_panel.right() && r.w>0.);
            save(&app,&format!("context-{locale}-{theme}-{w}"));
            send(&tap(&mut app,"context-close"));
            reading_frame!("flow",doc);
            send(&tap(&mut app,"flow"));
            let report=reading_frame!("flow-results",flow_doc);
            assert!(report.contains("raw") && report.contains("demand") && report.contains("publish"),"{report}");
            save(&app,&format!("flow-{locale}-{theme}-{w}"));
            send(&tap(&mut app,"report-write"));
            let filtered=reading_frame!("flow-results",doc);
            assert!(!filtered.contains("publish") && filtered.contains("raw"));
            let next=app.hits.plugin_page.iter().find(|(_,h)|h.id.starts_with("flow-next-")).unwrap().1.id.to_string();
            send(&tap(&mut app,&next));
            let deeper=reading_frame!("flow-back",doc);
            assert!(deeper.contains("raw") && deeper.contains("speed"));
            assert!(deeper.contains("speed → raw"),"{deeper}");
            save(&app,&format!("flow-step-{locale}-{theme}-{w}"));
            send(&tap(&mut app,"flow-back"));
            reading_frame!("flow-results",doc);
            let link=app.hits.plugin_page.iter().find(|(_,h)|h.id.starts_with("reference-")).unwrap().1.id.to_string();
            send(&tap(&mut app,&link));
            let (item,ack)=received.recv_timeout(limit).expect("flow source jump");
            assert_eq!(item.targets[0].path,flow_file);
            app.open_files(&item.targets);
            ack.send(true).unwrap();
            let until=Instant::now()+limit;
            while app.editor.active().is_none_or(|d| d.is_pending() || d.path.as_ref()!=Some(&flow_file)) {
                assert!(Instant::now()<until);
                app.poll_loads();
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(app.editor.active().unwrap().selection.head,flow_text.find("speed = raw;").unwrap());
            reading_frame!("flow-results",doc);
            send(&tap(&mut app,"report-close"));
            reading_frame!("call-sites",doc);
            send(&tap(&mut app,"tags"));
            receive_bookmarks!(doc,true);
            send(&tap(&mut app,"scenes"));
            reading_frame!("scene-resume-0",doc);
        }
        send(&tap(&mut app,"scene-resume-0"));
        let (item,ack)=received.recv_timeout(limit).expect("resume should open source");
        assert_eq!(item.targets[0].path,input);
        app.open_files(&item.targets);
        ack.send(true).unwrap();
        assert_eq!(app.editor.active().unwrap().selection.head,4);
        reading_frame!("relationships",doc);
        app.palette=Arc::clone(&dark_palette);
        app.frame.renderer=Some(offscreen(&app,(1500.,1040.),1.));
        app.drag_plugin_panel(width as f32+24.);
        paint(&mut app);
        send(&notification("winc/pageResized",Json::object([("page",text("explore")),("width",Json::Number(f64::from(width))),("height",Json::Number(content_height(&app).into()))])));
        reading_frame!("relationships",doc);
        let caret = editor(false, 159, 1);
        send(&tap(&mut app, "tags"));
        let empty = receive_bookmarks!(caret, true);
        assert!(empty.contains("bookmark-save"));
        save(&app, &format!("saved-empty-{locale}"));
        for (line, col) in [(181, 2), (173, 79), (163, 3)] {
            send(&notification(
                "winc/action",
                Json::object([("action", text("bookmark"))]),
            ));
            let frame = receive_bookmarks!(editor(true, line, col), true);
            assert!(
                frame.contains("bookmark-open-0"),
                "missing saved row {frame}"
            );
        }
        save(&app, &format!("saved-current-{locale}"));
        send(&tap(&mut app, "bookmark-refresh"));
        let filled = receive_bookmarks!(caret, true);
        assert!(filled.contains("bookmark-open-2") && filled.contains("Dem_Serve"));
        let light = Arc::clone(&app.appearance.themes.list(false)[0].palette);
        for (w, dark) in [
            (594, true),
            (256, true),
            (336, false),
            (448, false),
            (624, false),
            (624, true),
        ] {
            app.palette = if dark {
                Arc::clone(&dark_palette)
            } else {
                Arc::clone(&light)
            };
            app.frame.renderer = Some(offscreen(&app, (1500., 1040.), 1.));
            app.drag_plugin_panel(w as f32 + 24.);
            paint(&mut app);
            send(&notification(
                "winc/pageResized",
                Json::object([
                    ("page", text("explore")),
                    ("width", Json::Number(f64::from(w))),
                    ("height", Json::Number(content_height(&app).into())),
                ]),
            ));
            let frame = receive_bookmarks!(caret, false);
            assert!(frame.contains("L159:1") && frame.contains("L173:79"));
            for id in [
                "bookmark-refresh",
                "bookmark-save",
                "bookmark-import",
                "bookmark-export",
                "bookmark-edit-0",
                "bookmark-delete-0",
                "bookmark-edit-1",
                "bookmark-edit-2",
            ] {
                let r = app
                    .hits
                    .plugin_page
                    .iter()
                    .find(|(_, h)| &*h.id == id)
                    .unwrap_or_else(|| panic!("missing {id} at {w}"))
                    .0;
                assert!(
                    r.x >= app.layout.plugin_panel.x
                        && r.right() <= app.layout.plugin_panel.right()
                        && r.h > 0.
                        && r.w > 0.,
                    "clipped {id} at {w}"
                );
            }
            let button = |id: &str| {
                app.hits
                    .plugin_page
                    .iter()
                    .find(|(_, h)| &*h.id == id)
                    .unwrap()
                    .0
            };
            for i in 0..3 {
                let pen = button(&format!("bookmark-edit-{i}"));
                let delete = button(&format!("bookmark-delete-{i}"));
                assert!(
                    (pen.y - delete.y).abs() < 1. && pen.right() <= delete.x,
                    "action wrap at {w}: {pen:?} {delete:?}"
                );
            }
            let theme = if dark { "dark" } else { "light" };
            save(&app, &format!("saved-group-{locale}-{theme}-{w}"));
            if w == 256 || w == 336 {
                send(&tap(&mut app, "bookmark-edit-1"));
                assert!(receive_bookmarks!(caret, false).contains("bookmark-edit-text"));
                send(&enter_text(
                    &mut app,
                    "bookmark-edit-text",
                    if zh {
                        "检查故障状态上报条件"
                    } else {
                        "Check diagnostic status"
                    },
                ));
                paint(&mut app);
                save(&app, &format!("saved-inline-{locale}-{theme}-{w}"));
                send(&tap(&mut app, "bookmark-edit-cancel"));
                assert!(!receive_bookmarks!(caret, false).contains("bookmark-edit-text"));
                send(&tap(&mut app, "bookmark-fold-0"));
                assert!(!receive_bookmarks!(caret, false).contains("bookmark-open-2"));
                send(&tap(&mut app, "bookmark-fold-0"));
                assert!(receive_bookmarks!(caret, false).contains("bookmark-open-2"));
            }
        }
        let note = if zh {
            "检查故障状态上报条件"
        } else {
            "Check when the diagnostic event is reported"
        };
        send(&tap(&mut app, "bookmark-edit-1"));
        assert!(receive_bookmarks!(caret, false).contains("bookmark-edit-text"));
        send(&enter_text(&mut app, "bookmark-edit-text", note));
        paint(&mut app);
        save(&app, &format!("saved-edit-{locale}"));
        if zh {
            send(&tap(&mut app, "bookmark-edit-save"));
        } else {
            send(&press_field(
                &mut app,
                NamedKey::Enter,
                "bookmark-edit-text",
                "winc/submit",
            ));
        }
        let edited = receive_bookmarks!(caret, false);
        assert!(edited.contains(note) && !edited.contains("bookmark-edit-text"));
        save(&app, &format!("saved-noted-{locale}"));
        {
            send(&enter_text(&mut app, "bookmark-search", "AppCtrl L173:79"));
            let found = receive_bookmarks!(caret, false);
            assert!(found.contains("bookmark-open-1") && !found.contains("bookmark-open-0"));
            send(&press_field(
                &mut app,
                NamedKey::Escape,
                "bookmark-search",
                "winc/key",
            ));
            assert!(receive_bookmarks!(caret, false).contains("bookmark-open-0"));
            assert_eq!(app.focused_page_field().unwrap().field.text(), "");
            send(&tap(&mut app, "bookmark-noted"));
            let filtered = receive_bookmarks!(caret, false);
            assert!(filtered.contains("bookmark-open-1") && !filtered.contains("bookmark-open-2"));
            save(&app, &format!("saved-filtered-{locale}"));
            send(&tap(&mut app, "bookmark-noted"));
            assert!(receive_bookmarks!(caret, false).contains("bookmark-open-2"));
            send(&tap(&mut app, "bookmark-group-0"));
            let closed = receive_bookmarks!(caret, false);
            assert!(!closed.contains("bookmark-open-1"));
            save(&app, &format!("saved-collapsed-{locale}"));
            send(&tap(&mut app, "bookmark-group-0"));
            assert!(receive_bookmarks!(caret, false).contains("bookmark-open-1"));
            send(&tap(&mut app, "clear-bookmarks"));
            let confirm = receive_bookmarks!(caret, false);
            assert!(
                confirm.contains("bookmark-clear-confirm") && confirm.contains("bookmark-open-2")
            );
            save(&app, &format!("saved-confirm-{locale}"));
            send(&tap(&mut app, "bookmark-clear-cancel"));
            assert!(receive_bookmarks!(caret, false).contains("bookmark-open-2"));
            send(&tap(&mut app, "bookmark-annotate-1"));
            assert!(receive_bookmarks!(caret, false).contains("bookmark-edit-text"));
            send(&enter_text(&mut app, "bookmark-edit-text", "discard draft"));
            send(&press_field(
                &mut app,
                NamedKey::Escape,
                "bookmark-edit-text",
                "winc/key",
            ));
            let cancelled = receive_bookmarks!(caret, false);
            assert!(
                cancelled.contains(note)
                    && !cancelled.contains("bookmark-edit-text")
                    && !cancelled.contains("discard draft")
            );
            let cursor_note = if zh {
                "确认初始化顺序"
            } else {
                "Verify initialization order"
            };
            send(&enter_text(&mut app, "bookmark-note", cursor_note));
            send(&press_field(
                &mut app,
                NamedKey::Enter,
                "bookmark-note",
                "winc/submit",
            ));
            let added = receive_bookmarks!(caret, true);
            assert!(added.contains(cursor_note) && added.contains("bookmark-open-3"));
            save(&app, &format!("saved-multiple-{locale}"));
            send(&tap(&mut app, "bookmark-delete-2"));
            let deleted = receive_bookmarks!(caret, false);
            assert!(
                deleted.contains("bookmark-open-1")
                    && !deleted.contains("bookmark-open-3")
                    && !deleted.contains("L163:3")
            );
            send(&tap(&mut app, "bookmark-open-1"));
            let (item, ack) = received.recv_timeout(limit).expect("bookmark jump");
            assert_eq!(item.targets.len(), 1);
            assert_eq!(item.targets[0].path, saved_path);
            app.open_files(&item.targets);
            ack.send(true).unwrap();
            let deadline = Instant::now() + limit;
            while app
                .editor
                .active()
                .is_none_or(|d| d.is_pending() || d.path.as_ref() != Some(&saved_path))
            {
                assert!(Instant::now() < deadline, "bookmark file did not open");
                app.poll_loads();
                std::thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(
                app.editor.active().unwrap().selection.head,
                saved.find("    Rte_Call").unwrap() + 78
            );
            let mut after = receive_bookmarks!(caret, false);
            if !after.contains(&format!("\"value\":\"{note}\"")) {
                after = receive_bookmarks!(caret, false);
            }
            assert!(
                after.contains("L173:79") && after.contains(&format!("\"value\":\"{note}\"")),
                "jump did not update cursor {after}"
            );
            save(&app, &format!("saved-jump-{locale}"));
            let page = app.shown_panel_page().unwrap();
            app.focus_page_field(page, "bookmark-note".into());
            assert_eq!(app.focused_page_field().unwrap().field.text(), note);
            app.focus_page_field(page, "bookmark-search".into());
            assert_eq!(app.focused_page_field().unwrap().field.text(), "");
            send(&tap(&mut app, "clear-bookmarks"));
            assert!(receive_bookmarks!(caret, false).contains("bookmark-clear-confirm"));
            send(&tap(&mut app, "bookmark-clear-confirm"));
            let cleared = receive_bookmarks!(caret, false);
            assert!(
                !cleared.contains("bookmark-open-") && !cleared.contains("bookmark-clear-confirm")
            );
            app.focus_page_field(page, "bookmark-note".into());
            assert_eq!(app.focused_page_field().unwrap().field.text(), "");
        }
        send(&notification("winc/exit", Json::Null));
        assert!(child.wait().unwrap().success());
        delete_for_test(&dir).unwrap();
        winc_i18n::set_locale(winc_i18n::Locale::EnUs);
        return;
    }
    if controls {
        draw_ready(&mut app);
        save(&app, &format!("panel-{locale}"));
        let button = |app: &App, id: &str| {
            let mut hits = app
                .hits
                .plugin_page
                .iter()
                .filter(|(_, hit)| &*hit.id == id);
            let (rect, _) = hits.next().unwrap_or_else(|| panic!("missing {id}"));
            assert!(hits.next().is_none());
            assert!(
                (if id.starts_with("tab-") || matches!(id,"tags"|"trace") || id=="lock" && app.layout.plugin_panel.w>=584. {
                    rect.w>=40.
                } else { (24.0..=30.).contains(&rect.w) }) && rect.h >= 24.,
                "Expected a compact icon for {id} {rect:?}"
            );
            assert!(
                rect.x >= app.layout.plugin_panel.x
                    && rect.right() <= app.layout.plugin_panel.right()
            );
            (rect.x + rect.w / 2., rect.y + rect.h / 2.)
        };
        for (width, dark) in [
            (728_u32, true),
            (594, true),
            (336, true),
            (256, true),
            (400, false),
        ] {
            if !dark {
                app.palette = Arc::clone(&app.appearance.themes.list(false)[0].palette);
                app.frame.renderer = Some(offscreen(&app, (1500., 1040.), 1.));
            }
            app.drag_plugin_panel(width as f32 + 24.);
            paint(&mut app);
            send(&notification(
                "winc/pageResized",
                Json::object([
                    ("page", text("explore")),
                    ("width", Json::Number(f64::from(width))),
                    ("height", Json::Number(content_height(&app).into())),
                ]),
            ));
            let body = rx.recv_timeout(limit).unwrap();
            assert!(body.contains("relationships"), "{body}");
            app.codescope_message(plugin, &body);
            draw_ready(&mut app);
            settle_icons(&mut app);
            for id in [
                "refresh",
                "tab-calls", "tab-analysis", "tags", "tab-project", "trace",
                "live",
                "branches",
                "defines",
                "lock",
                "layout",
                "incoming",
                "outgoing",
                "both",
                "maximize-graph",
                "maximize-details",
            ] {
                button(&app, id);
            }
            if width == 728 && !zh {
                let pt = Json::object([("line", Json::Number(1.)), ("column", Json::Number(7.))]);
                let device_doc = Json::object([
                    ("path", text(&dir.join("device.c").to_string_lossy())),
                    ("text", text("void write_device_register(void) {}\n")),
                    ("document", Json::Number(88.)),
                    ("revision", Json::Number(1.)),
                    ("language", text("c")),
                    (
                        "selections",
                        Json::Array(vec![Json::object([("start", pt.clone()), ("end", pt)])]),
                    ),
                ]);
                let action = |name: &str| {
                    notification(
                        "winc/click",
                        Json::object([("page", text("explore")), ("id", text(name))]),
                    )
                };
                macro_rules! render_until {
                    ($state:expr, $wanted:expr) => {{
                        loop {
                            let body = rx.recv_timeout(limit).unwrap();
                            let msg = Json::parse(&body).unwrap();
                            match msg.get("method").unwrap().as_str().unwrap() {
                                "winc/getEditor" => send(
                                    &Json::object([
                                        ("jsonrpc", text("2.0")),
                                        ("id", msg.get("id").unwrap().clone()),
                                        ("result", $state.clone()),
                                    ])
                                    .compact(),
                                ),
                                "winc/render"
                                    if body.contains($wanted) && body.contains("relationships") =>
                                {
                                    app.codescope_message(plugin, &body);
                                    draw_ready(&mut app);
                                    settle_icons(&mut app);
                                    break;
                                }
                                "winc/watchSelection" | "winc/render" => (),
                                _ => panic!("{body}"),
                            }
                        }
                    }};
                }
                send(&action("refresh"));
                send(&notification("winc/selectionChanged", device_doc.clone()));
                render_until!(device_doc, "enqueue_packet");
                send(&action("incoming"));
                render_until!(device_doc, "enqueue_packet");
                for expected in ["send_packet  ", "send_buffered_message  "] {
                    let image = &app.hits.page_images[0];
                    let fold = image
                        .spots
                        .iter()
                        .filter(|spot| spot.id.as_deref().is_some_and(|id| id.starts_with("fold-")))
                        .min_by_key(|spot| spot.x)
                        .unwrap();
                    let point = (
                        image.rect.x + (fold.x as f32 + fold.w as f32 / 2.) * image.scale,
                        image.rect.y + (fold.y as f32 + fold.h as f32 / 2.) * image.scale,
                    );
                    let key = fold.id.clone().unwrap();
                    app.code_fake_sent(plugin);
                    click(&mut app, point);
                    let msg = app
                        .code_fake_sent(plugin)
                        .into_iter()
                        .find(|m| m.contains("winc/click") && m.contains(&*key))
                        .unwrap();
                    send(&msg);
                    render_until!(device_doc, expected);
                }
                app.on_mouse_move(0., 0.);
                settle_icons(&mut app);
                save(&app, "packet-chain");
                send(&action("both"));
                render_until!(device_doc, "enqueue_packet");
                send(&action("refresh"));
                send(&notification("winc/selectionChanged", doc.clone()));
                render_until!(doc, "on_change");
            }
            if width == 594 {
                let point = button(&app, "both");
                let expected = if zh {
                    ["双向", "同时显示上游和下游"]
                } else {
                    ["Both", "Show callers and callees"]
                };
                codescope_hover(&mut app, point, &expected);
                save(&app, &format!("hover-{locale}"));
                let image = &app.hits.page_images[0];
                let name = image
                    .spots
                    .iter()
                    .find(|s| {
                        s.id.as_deref().is_some_and(|id| id.starts_with("go-"))
                            && s.tip
                                .as_deref()
                                .is_some_and(|s| s.starts_with("on_change  "))
                    })
                    .unwrap();
                let point = (
                    image.rect.x + (name.x as f32 + name.w as f32 / 2.) * image.scale,
                    image.rect.y + (name.y as f32 + name.h as f32 / 2.) * image.scale,
                );
                codescope_hover(&mut app, point, &["on_change", "events.c:1:6"]);
                app.on_mouse_move(0., 0.);
                app.overlays.tooltip.leaving = None;
                paint(&mut app);
                let image = &app.hits.page_images[0];
                let expand = image
                    .spots
                    .iter()
                    .find(|spot| spot.id.as_deref().is_some_and(|id| id.starts_with("fold-")))
                    .unwrap();
                let point = (
                    image.rect.x + (expand.x as f32 + expand.w as f32 / 2.) * image.scale,
                    image.rect.y + (expand.y as f32 + expand.h as f32 / 2.) * image.scale,
                );
                let id = expand.id.clone().unwrap();
                app.code_fake_sent(plugin);
                click(&mut app, point);
                let message = app
                    .code_fake_sent(plugin)
                    .into_iter()
                    .find(|b| b.contains("winc/click") && b.contains(&*id))
                    .unwrap();
                send(&message);
                let expanded = rx.recv_timeout(limit).unwrap();
                assert!(
                    expanded.contains("sample_task") || expanded.contains("read_sensor"),
                    "{expanded}"
                );
                app.codescope_message(plugin, &expanded);
                draw_ready(&mut app);
                save(&app, &format!("expanded-{locale}"));
                let image = &app.hits.page_images[0];
                let fold = image
                    .spots
                    .iter()
                    .find(|spot| spot.id.as_deref() == Some(&*id))
                    .unwrap();
                let point = (
                    image.rect.x + (fold.x as f32 + fold.w as f32 / 2.) * image.scale,
                    image.rect.y + (fold.y as f32 + fold.h as f32 / 2.) * image.scale,
                );
                click(&mut app, point);
                let message = app
                    .code_fake_sent(plugin)
                    .into_iter()
                    .find(|b| b.contains("winc/click") && b.contains(&*id))
                    .unwrap();
                send(&message);
                let collapsed = rx.recv_timeout(limit).unwrap();
                assert!(!collapsed.contains("sample_task") && !collapsed.contains("read_sensor"));
                app.codescope_message(plugin, &collapsed);
                draw_ready(&mut app);
                app.on_mouse_move(0., 0.);
                paint(&mut app);
            }
            app.on_mouse_move(0., 0.);
            settle_icons(&mut app);
            let panel = app.layout.plugin_panel;
            eprintln!("panel {locale} {width}: {panel:?}");
            save(&app, &format!("panel-{locale}-{width}"));
            if width == 256 {
                continue;
            }
            if width == 594 || width == 336 || width == 400 {
                let action = |name: &str| {
                    notification(
                        "winc/click",
                        Json::object([("page", text("explore")), ("id", text(name))]),
                    )
                };
                macro_rules! update {
                    () => {{
                        let body = rx.recv_timeout(limit).unwrap();
                        assert!(body.contains("winc/render"), "{body}");
                        app.codescope_message(plugin, &body);
                        if body.contains("relationships") {
                            draw_ready(&mut app);
                        }
                        settle_icons(&mut app);
                        body
                    }};
                }
                macro_rules! press {
                    ($key:expr) => {{
                        app.code_fake_sent(plugin);
                        let pos = button(&app, $key);
                        click(&mut app, pos);
                        let event = app
                            .code_fake_sent(plugin)
                            .into_iter()
                            .find(|msg| msg.contains("winc/click") && msg.contains($key))
                            .unwrap();
                        send(&event);
                        app.on_mouse_move(0., 0.);
                        update!()
                    }};
                }
                let only_graph = press!("maximize-graph");
                assert!(
                    !only_graph.contains("maximize-details")
                        && only_graph.contains("relationships")
                );
                save(&app, &format!("graph-only-{locale}-{width}"));
                assert!(press!("maximize-graph").contains("maximize-details"));
                if width == 594 || width == 336 {
                    let folders = press!("scope");
                    assert!(folders.contains("Application") && folders.contains("Drivers"));
                    assert!(!folders.contains("\"tooltip\":\"build\""));
                    let (rect, id) = app
                        .hits
                        .plugin_page
                        .iter()
                        .find(|(_, hit)| hit.id.starts_with("folder-") && hit.id.ends_with("-0"))
                        .map(|(r, hit)| (*r, hit.id.to_string()))
                        .expect("folder checkbox not painted");
                    app.code_fake_sent(plugin);
                    click(&mut app, (rect.x + 9., rect.y + rect.h / 2.));
                    app.flush_page_inputs();
                    let change = app
                        .code_fake_sent(plugin)
                        .into_iter()
                        .find(|m| m.contains("winc/change") && m.contains(&id))
                        .expect("checkbox must change");
                    send(&change);
                    let selection = update!();
                    assert!(selection.contains("\"value\":false"));
                    save(&app, &format!("folders-{locale}-{width}"));
                    let (rect, id) = app
                        .hits
                        .plugin_page
                        .iter()
                        .find(|(_, hit)| {
                            hit.id.starts_with("pickfolder-") && hit.id.ends_with("-0")
                        })
                        .map(|(r, hit)| (*r, hit.id.to_string()))
                        .expect("folder name not painted");
                    app.code_fake_sent(plugin);
                    click(&mut app, (rect.x + rect.w / 2., rect.y + rect.h / 2.));
                    let event = app
                        .code_fake_sent(plugin)
                        .into_iter()
                        .find(|s| s.contains("winc/click") && s.contains(&id))
                        .unwrap();
                    send(&event);
                    let checked = update!();
                    assert_ne!(selection, checked);
                    assert_eq!(
                        checked.matches("\"value\":true").count(),
                        selection.matches("\"value\":true").count() + 1
                    );
                    assert!(press!("scope-cancel").contains("relationships"));
                }
                send(&action("lock"));
                update!();
                let image = &app.hits.page_images[0];
                let eye = image
                    .spots
                    .iter()
                    .find(|s| {
                        s.id.as_deref().is_some_and(|s| s.starts_with("peek-"))
                            && s.tip.as_deref().is_some_and(|t| t.contains("on_change"))
                    })
                    .unwrap();
                let point = (
                    image.rect.x + (eye.x as f32 + eye.w as f32 / 2.) * image.scale,
                    image.rect.y + (eye.y as f32 + eye.h as f32 / 2.) * image.scale,
                );
                app.code_fake_sent(plugin);
                click(&mut app, point);
                let msg = app
                    .code_fake_sent(plugin)
                    .into_iter()
                    .find(|m| m.contains("winc/click") && m.contains("peek-"))
                    .unwrap();
                send(&msg);
                let req = Json::parse(&rx.recv_timeout(limit).unwrap()).unwrap();
                assert_eq!(req.get("method"), Some(&text("winc/readFile")));
                send(
                    &Json::object([
                        ("jsonrpc", text("2.0")),
                        ("id", req.get("id").unwrap().clone()),
                        ("result", Json::object([("text", text(caller_text))])),
                    ])
                    .compact(),
                );
                update!();
                let preview = update!();
                assert!(preview.contains("preview-symbol") && preview.contains("void on_change"));
                app.on_mouse_move(0., 0.);
                settle_icons(&mut app);
                save(&app, &format!("inspect-{locale}-{width}"));
                let only_details = press!("maximize-details");
                assert!(
                    !only_details.contains("relationships")
                        && only_details.contains("preview-symbol")
                );
                save(&app, &format!("details-only-{locale}-{width}"));
                assert!(press!("maximize-details").contains("relationships"));
                send(&action("close"));
                update!();
                send(&action("lock"));
                update!();
                update!();
            }
            let mut locked = false;
            let mut ids = vec!["incoming", "outgoing", "both", "layout", "layout"];
            // Long graphs scroll in narrow panels. Exercise the footer on the wide page.
            if width == 594 {
                button(&app, "help");
                ids.extend(["history", "history"]);
            }
            ids.extend(["lock", "lock"]);
            for id in ids {
                app.code_fake_sent(plugin);
                let xy = button(&app, id);
                click(&mut app, xy);
                let message = app
                    .code_fake_sent(plugin)
                    .into_iter()
                    .find(|b| {
                        Json::parse(b).is_some_and(|m| {
                            m.get("method") == Some(&text("winc/click"))
                                && m.get("params").and_then(|p| p.get("id")) == Some(&text(id))
                        })
                    })
                    .unwrap_or_else(|| panic!("no click {id} at {xy:?}"));
                send(&message);
                let body = rx.recv_timeout(limit).unwrap();
                assert!(body.contains("winc/render"), "{body}");
                app.codescope_message(plugin, &body);
                if body.contains("relationships") {
                    draw_ready(&mut app);
                } else {
                    assert!(id == "layout" && body.contains("calls"), "{id} {body}");
                    paint(&mut app);
                }
                settle_icons(&mut app);
                if id == "lock" {
                    locked = !locked;
                    assert_eq!(
                        locked,
                        body.contains(if zh { "解除锁定" } else { "Unlock" })
                    );
                    if locked {
                        save(&app, &format!("locked-{locale}-{width}"));
                    } else {
                        // Unlock schedules another forced refresh after the button response.
                        let refreshed = rx.recv_timeout(limit).unwrap();
                        assert!(refreshed.contains("relationships"), "{refreshed}");
                        app.codescope_message(plugin, &refreshed);
                        draw_ready(&mut app);
                    }
                }
                if id == "incoming" || (id == "layout" && !body.contains("relationships")) {
                    save(&app, &format!("{id}-{locale}-{width}"));
                }
                if id == "history" && body.contains("\"trail\"") {
                    app.on_mouse_move(0., 0.);
                    settle_icons(&mut app);
                    save(&app, &format!("history-{locale}-{width}"));
                }
            }
            if width == 594 {
                let bookmark_point = Json::object([
                    ("line", Json::Number(4.)),
                    ("column", Json::Number(5.)),
                ]);
                let bookmark_doc = Json::object([
                    ("path", text(&input.to_string_lossy())),
                    ("text", text(source)),
                    ("document", Json::Number(31.)),
                    ("revision", Json::Number(1.)),
                    ("language", text("c")),
                    (
                        "selections",
                        Json::Array(vec![Json::object([
                            ("start", bookmark_point.clone()),
                            ("end", bookmark_point.clone()),
                        ])]),
                    ),
                ]);
                app.code_fake_sent(plugin);
                let xy = button(&app, "tags");
                click(&mut app, xy);
                let message = app
                    .code_fake_sent(plugin)
                    .into_iter()
                    .find(|m| m.contains("winc/click") && m.contains("\"tags\""))
                    .unwrap();
                send(&message);
                let mut replied = false;
                let body = loop {
                    let body = rx.recv_timeout(limit).unwrap();
                    let msg = Json::parse(&body).unwrap();
                    match msg.get("method").and_then(Json::as_str).unwrap() {
                        "winc/getEditor" => {
                            assert_eq!(
                                msg.get("params").and_then(|p| p.get("text")),
                                Some(&Json::Bool(false))
                            );
                            send(
                                &Json::object([
                                    ("jsonrpc", text("2.0")),
                                    ("id", msg.get("id").unwrap().clone()),
                                    ("result", bookmark_doc.clone()),
                                ])
                                .compact(),
                            );
                            replied = true;
                        }
                        "winc/render"
                            if replied
                                && body.contains("bookmarks-panel")
                                && !body.contains("Reading")
                                && body.contains("wait_ready") =>
                        {
                            break body;
                        }
                        "winc/render" | "winc/watchSelection" => (),
                        _ => panic!("{body}"),
                    }
                };
                app.codescope_message(plugin, &body);
                assert!(!body.contains("relationships"));
                settle_icons(&mut app);
                app.on_mouse_move(0., 0.);
                paint(&mut app);
                save(&app, &format!("bookmarks-{locale}-{width}"));
                app.code_fake_sent(plugin);
                let rect = app
                    .hits
                    .plugin_page
                    .iter()
                    .find(|(_, hit)| &*hit.id == "bookmark-save")
                    .unwrap()
                    .0;
                click(&mut app, (rect.x + rect.w / 2., rect.y + rect.h / 2.));
                let message = app
                    .code_fake_sent(plugin)
                    .into_iter()
                    .find(|m| m.contains("winc/click") && m.contains("\"bookmark-save\""))
                    .unwrap();
                send(&message);
                let mut replied = false;
                let body = loop {
                    let body = rx.recv_timeout(limit).unwrap();
                    let msg = Json::parse(&body).unwrap();
                    match msg.get("method").and_then(Json::as_str).unwrap() {
                        "winc/getEditor" => {
                            send(
                                &Json::object([
                                    ("jsonrpc", text("2.0")),
                                    ("id", msg.get("id").unwrap().clone()),
                                    ("result", bookmark_doc.clone()),
                                ])
                                .compact(),
                            );
                            replied = true;
                        }
                        "winc/render" if replied && body.contains("bookmark-open-0") => {
                            break body;
                        }
                        "winc/render" | "winc/watchSelection" => (),
                        _ => panic!("{body}"),
                    }
                };
                app.codescope_message(plugin, &body);
                assert!(!body.contains("relationships"));
                settle_icons(&mut app);
                app.on_mouse_move(0., 0.);
                paint(&mut app);
                save(&app, &format!("bookmark-saved-{locale}-{width}"));
                // Keep a saved bookmark in view as the user narrows the dock.
                for w in [256, width] {
                    app.drag_plugin_panel(w as f32 + 24.);
                    paint(&mut app);
                    send(&notification("winc/pageResized", Json::object([
                        ("page", text("explore")), ("width", Json::Number(f64::from(w))),
                        ("height", Json::Number(content_height(&app).into())),
                    ])));
                    let body=rx.recv_timeout(limit).unwrap();
                    assert!(body.contains("bookmarks-panel") && body.contains("bookmark-open-0"));
                    app.codescope_message(plugin,&body);
                    settle_icons(&mut app);
                    paint(&mut app);
                    for id in ["bookmark-refresh", "bookmark-import", "bookmark-export", "bookmark-save",
                               "bookmark-remove", "bookmark-edit-0", "bookmark-delete-0"] {
                        let rect=app.hits.plugin_page.iter().find(|(_,hit)| &*hit.id==id)
                            .unwrap_or_else(||panic!("missing {id} at {w}")).0;
                        assert!(rect.x>=app.layout.plugin_panel.x && rect.right()<=app.layout.plugin_panel.right()
                            && rect.h>0. && rect.w>0., "clipped {id} at {w}");
                    }
                    if w==256 {save(&app,&format!("bookmark-saved-{locale}-256"));}
                }
                app.code_fake_sent(plugin);
                let xy = button(&app, "tags");
                click(&mut app, xy);
                let message = app
                    .code_fake_sent(plugin)
                    .into_iter()
                    .find(|m| m.contains("winc/click") && m.contains("\"tags\""))
                    .unwrap();
                send(&message);
                let body = loop {
                    let body = rx.recv_timeout(limit).unwrap();
                    if body.contains("winc/render") {
                        break body;
                    }
                };
                app.codescope_message(plugin, &body);
                paint(&mut app);
                settle_icons(&mut app);
            }
        }
        // Switch to a tall panel with one caller and 39 direct calls. Expand
        // two branches by clicking the rendered SVG, including the last sibling
        // that was visible in the old eight-node page.
        let pt = Json::object([("line", Json::Number(1.)), ("column", Json::Number(8.))]);
        let cycle_doc = Json::object([
            ("path", text(&dir.join("sampling.c").to_string_lossy())),
            ("text", text(&cycle)),
            ("document", Json::Number(90.)),
            ("revision", Json::Number(1.)),
            ("language", text("c")),
            (
                "selections",
                Json::Array(vec![Json::object([("start", pt.clone()), ("end", pt)])]),
            ),
        ]);
        let action = |id: &str| {
            notification(
                "winc/click",
                Json::object([("page", text("explore")), ("id", text(id))]),
            )
        };
        let panel_size = |app: &mut App, width: u32, height: u32| {
            let frame = if width > 900 { 1920. } else { 1500. };
            app.frame.renderer = Some(offscreen(app, (frame, height as f32), 1.));
            app.drag_plugin_panel(width as f32 + 24.);
            paint(app);
            let area = app.panel_page_area();
            let (_, w) = crate::plugin_page::page_column(area, false, true);
            let h = content_height(app);
            assert_eq!(w as u32, width);
            eprintln!(
                "Graph fixture {locale} {w} x {h}, panel {:?}",
                app.layout.plugin_panel
            );
            notification(
                "winc/pageResized",
                Json::object([
                    ("page", text("explore")),
                    ("width", Json::Number(w.into())),
                    ("height", Json::Number(h.into())),
                ]),
            )
        };
        let light = Arc::clone(&app.palette);
        app.palette = Arc::clone(&dark_palette);
        let count_cards = |app: &App| {
            let image = &app.hits.page_images[0];
            assert!(image.rect.bottom() <= app.panel_page_area().bottom());
            assert!((image.scale - 1.).abs() < 0.01);
            image
                .spots
                .iter()
                .filter(|s| s.id.as_deref().is_some_and(|id| id.starts_with("go-")))
                .count()
        };
        macro_rules! cycle_frame {
            ($wanted:expr) => {{
                loop {
                    let body = rx.recv_timeout(limit).unwrap();
                    let msg = Json::parse(&body).unwrap();
                    match msg.get("method").unwrap().as_str().unwrap() {
                        "winc/getEditor" => send(
                            &Json::object([
                                ("jsonrpc", text("2.0")),
                                ("id", msg.get("id").unwrap().clone()),
                                ("result", cycle_doc.clone()),
                            ])
                            .compact(),
                        ),
                        "winc/render"
                            if body.contains($wanted) && body.contains("relationships") =>
                        {
                            app.codescope_message(plugin, &body);
                            draw_ready(&mut app);
                            settle_icons(&mut app);
                            break;
                        }
                        "winc/watchSelection" | "winc/render" => (),
                        _ => panic!("{body}"),
                    }
                }
            }};
        }
        // Use the actual panel's right-click target and Winc's background SVG
        // rasterizer. The test host keeps its clipboard private. Paste into a
        // separate Markdown editor, then inspect the file the editor saved.
        let extended = std::env::var_os("CODESCOPE_IMAGE_MENU").is_some();
        let image_menu = |app: &mut App, name: &str, selection: usize| {
            use crate::app::input::context_menu::PopupRow;
            let rect = app.hits.page_images[0].rect;
            app.context_click(rect.x + 18., rect.y + 42.);
            paint(app);
            let popup = app.popup().expect("graph context menu");
            assert_eq!(popup.levels.len(), 1);
            let menu = &popup.levels[0];
            let items: Vec<_> = menu.rows.iter().enumerate().filter_map(|(i,row)| match row {
                PopupRow::Item {label,enabled:true,..} => Some((label.title.as_str(),menu.row_rects[i])),
                _ => None,
            }).collect();
            let wanted = if zh { ["复制图片","全部折叠","全部展开"] } else { ["Copy Image","Collapse all","Expand all"] };
            assert_eq!(items.iter().map(|x| x.0).collect::<Vec<_>>(), &wanted[..if extended {3} else {1}]);
            let r = items[selection].1;
            let xy = (r.x+r.w/2., r.y+r.h/2.);
            app.on_mouse_move(xy.0,xy.1);
            paint(app);
            save(app,&format!("image-menu-{locale}-{name}"));
            app.code_fake_sent(plugin);
            click(app,xy);
            app.on_mouse_move(0.,0.);
            assert!(app.popup().is_none());
        };
        let copy_graph = |app: &mut App, name: &str, dark: bool| {
            let rect = app.hits.page_images[0].rect;
            let start = Instant::now();
            app.clipboard.copied_image = None;
            image_menu(app,name,0);
            while app.clipboard.copied_image.is_none() {
                app.poll_copied_images();
                assert!(start.elapsed() < limit, "Copy Image timed out: {name}");
                std::thread::sleep(Duration::from_millis(10));
            }
            let dest = dir.join(name);
            std::fs::create_dir_all(&dest).unwrap();
            let note = dest.join("notes.md");
            std::fs::write(&note, "").unwrap();
            let mut editor = app_with(&note, dark);
            editor.clipboard.copied_image = app.clipboard.copied_image.take();
            editor.paste();
            let png = std::fs::read(dest.join("image.png")).unwrap();
            assert_eq!(editor.clipboard.copied_image.as_ref(), Some(&png));
            let pic = winc_preview::image::load_bytes_within(&png, 12_000_000).unwrap();
            eprintln!("Copy Image {locale} {name} {:?} -> {} x {}, transparent={}",
                rect, pic.width, pic.height, pic.transparent);
            if let Some(out) = std::env::var_os("CODESCOPE_TEST_PNG") {
                std::fs::write(PathBuf::from(out).join(format!("copy-{locale}-{name}.png")), png).unwrap();
            }
        };
        send(&panel_size(&mut app, 684, 1024));
        cycle_frame!("on_change");
        send(&action("refresh"));
        send(&notification("winc/selectionChanged", cycle_doc.clone()));
        cycle_frame!("StartChannelConversion");
        send(&action("lock"));
        cycle_frame!("StartChannelConversion");
        send(&panel_size(&mut app, 682, 1024));
        cycle_frame!("StartChannelConversion");
        copy_graph(&mut app, "split", false);
        send(&panel_size(&mut app, 684, 1024));
        cycle_frame!("StartChannelConversion");
        send(&action("maximize-graph"));
        cycle_frame!("StartChannelConversion");
        let graph_click = |app: &mut App, prefix: &str, word: &str| {
            let image = &app.hits.page_images[0];
            let spot = image
                .spots
                .iter()
                .find(|s| {
                    s.id.as_deref().is_some_and(|id| id.starts_with(prefix))
                        && s.tip.as_deref().is_some_and(|tip| tip.contains(word))
                })
                .unwrap_or_else(|| panic!("Missing {prefix} {word}"));
            let xy = (
                image.rect.x + (spot.x as f32 + spot.w as f32 / 2.) * image.scale,
                image.rect.y + (spot.y as f32 + spot.h as f32 / 2.) * image.scale,
            );
            let id = spot.id.clone().unwrap();
            app.code_fake_sent(plugin);
            click(app, xy);
            app.on_mouse_move(0., 0.);
            app.code_fake_sent(plugin)
                .into_iter()
                .find(|m| m.contains("winc/click") && m.contains(&*id))
                .unwrap()
        };
        send(&graph_click(&mut app, "fold-", "StartChannelConversion"));
        cycle_frame!("ConfigurePeripheralClock");
        send(&graph_click(&mut app, "fold-", "UpdateChannelStatistics"));
        cycle_frame!("StoreChannelStatistics");
        assert_eq!(count_cards(&app), 16);
        save(&app, &format!("cycle-{locale}-684"));
        copy_graph(&mut app, "maximized", true);
        send(&graph_click(&mut app, "peek-", "RunMeasurementTask"));
        cycle_frame!("preview-symbol");
        assert!(count_cards(&app) < 16);
        save(&app, &format!("peek-cycle-{locale}"));
        send(&action("close"));
        cycle_frame!("StartChannelConversion");
        assert_eq!(count_cards(&app), 16);
        send(&graph_click(&mut app, "right-", ""));
        cycle_frame!(if zh { "上一组" } else { "Previous group" });
        send(&graph_click(
            &mut app,
            "right-",
            if zh { "上一组" } else { "Previous group" },
        ));
        cycle_frame!("StoreChannelStatistics");
        for (width, height) in [
            (684, 640),
            (1060, 1040),
            (594, 1040),
            (336, 1040),
            (256, 1040),
            (728, 1040),
        ] {
            if width == 728 {
                app.palette = Arc::clone(&light);
            }
            send(&panel_size(&mut app, width, height));
            cycle_frame!("StartChannelConversion");
            let count = count_cards(&app);
            if width == 684 {
                assert_eq!(count, 10);
            } else {
                assert!(count > 9, "underused panel {width} x {height}");
            }
            save(&app, &format!("cycle-{locale}-{width}-{height}"));
            if width == 728 {
                copy_graph(&mut app, "light", true);
            }
        }
        send(&action("maximize-graph"));
        cycle_frame!("StoreChannelStatistics");
        send(&action("lock"));
        cycle_frame!("StartChannelConversion");
        cycle_frame!("StartChannelConversion");
        // Use Winc's own text field and input notifications. The search result
        // is in the active buffer, so previewing must not request a disk read.
        macro_rules! reader_frame {
            ($wanted:expr) => {{
                loop {
                    let body = rx.recv_timeout(limit).unwrap();
                    let msg=Json::parse(&body).unwrap();
                    match msg.get("method").unwrap().as_str().unwrap() {
                        "winc/render" => {
                            app.codescope_message(plugin, &body);
                            if body.contains($wanted) {
                                if body.contains("\"relationships\"") && !body.contains("symbol-tree") {
                                    draw_ready(&mut app);
                                }
                                settle_icons(&mut app);
                                break body;
                            }
                        }
                        "winc/watchSelection" => (),
                        _ => panic!("unexpected reader request {body}"),
                    }
                }
            }};
        }
        let press_named = |app:&mut App, id:&str| {
            let rect=app.hits.plugin_page.iter().find(|(_,hit)| &*hit.id==id)
                .unwrap_or_else(|| panic!("missing {id}")).0;
            assert!(rect.x>=app.layout.plugin_panel.x && rect.right()<=app.layout.plugin_panel.right(), "clipped {id}");
            app.code_fake_sent(plugin);
            click(app,(rect.x+rect.w/2.,rect.y+rect.h/2.));
            app.on_mouse_move(0.,0.);
            app.code_fake_sent(plugin).into_iter().find(|msg| msg.contains("winc/click") && msg.contains(id))
                .unwrap_or_else(||panic!("no click for {id}"))
        };
        app.palette=Arc::clone(&dark_palette);
        for w in [256,336,624] {
            send(&panel_size(&mut app,w,1040));
            let shown=reader_frame!("center-file");
            assert!(shown.contains("sampling.c") && shown.contains("L1"));
            save(&app,&format!("source-on-{locale}-{w}"));
            send(&press_named(&mut app,"graph-options"));
            reader_frame!("graph-file");
            save(&app,&format!("graph-tools-{locale}-{w}"));
            send(&press_named(&mut app,"graph-file"));
            let hidden=reader_frame!("graph-file");
            assert!(!hidden.contains("center-file"));
            send(&press_named(&mut app,"graph-options"));
            reader_frame!("relationships");
            save(&app,&format!("source-off-{locale}-{w}"));
            send(&press_named(&mut app,"graph-options"));
            reader_frame!("graph-file");
            send(&press_named(&mut app,"graph-file"));
            reader_frame!("center-file");
            send(&press_named(&mut app,"collapse-all"));
            let closed=reader_frame!("reopen-graph");
            assert!(closed.contains("center-file") && closed.contains("RunMeasurementTask")
                && closed.contains("StartChannelConversion") && !closed.contains("ConfigurePeripheralClock"));
            save(&app,&format!("folded-{locale}-{w}"));
            send(&press_named(&mut app,"expand-all"));
            reader_frame!("ConfigurePeripheralClock");
            send(&press_named(&mut app,"graph-options"));
            reader_frame!("relationships");
        }
        let bulk_click = |app: &mut App, selection:usize, label:&str| {
            let id = if selection==1 {"close-graph"} else {"reopen-graph"};
            if extended {
                image_menu(app,label,selection);
                app.code_fake_sent(plugin).into_iter().find(|m| m.contains("winc/click") && m.contains(id))
                    .unwrap_or_else(||panic!("image context menu did not send {id}"))
            } else {
                graph_click(app,id,"")
            }
        };
        for (selection,label) in [(1,"collapse"), (2,"expand")] {
            send(&bulk_click(&mut app,selection,label));
            let frame = reader_frame!("relationships");
            assert!(frame.contains("ProcessSensorCycle") && frame.contains("center-file"));
            assert!(count_cards(&app)>2 && frame.contains("StartChannelConversion")
                && frame.contains("RunMeasurementTask"));
            assert_eq!(frame.contains("ConfigurePeripheralClock"), selection==2);
            save(&app,&format!("after-{label}-{locale}"));
        }
        send(&press_named(&mut app,"tab-analysis"));
        reader_frame!("call-sites");
        save(&app,&format!("analysis-{locale}-624"));
        send(&press_named(&mut app,"call-sites"));
        let sites=reader_frame!("report-tree");
        assert!(sites.contains("StartChannelConversion") && sites.contains("reference-"));
        assert!(app.hits.plugin_page.iter().any(|(r, h)|h.id.starts_with("reference-target-") && r.w>0. && r.h>0.),
            "resolved call target should expose a definition link");
        save(&app,&format!("sites-{locale}-624"));
        send(&press_named(&mut app,"report-close"));
        reader_frame!("call-sites");
        send(&press_named(&mut app,"tab-calls"));
        reader_frame!("relationships");
        for (view, expected) in [("outline","symbol-sort"), ("symbols","symbol-tree")] {
            let xy=button(&app,view);
            app.code_fake_sent(plugin);
            click(&mut app,xy);
            let tapped=app.code_fake_sent(plugin).into_iter()
                .find(|b|b.contains("winc/click") && b.contains(view)).unwrap();
            send(&tapped);
            let tree=reader_frame!(expected);
            assert!(tree.contains(if view=="outline" {"symbol-outline-query"} else {"symbol-query"}) && tree.contains("ProcessSensorCycle"));
            app.on_mouse_move(0.,0.);
            paint(&mut app);
            if view=="outline"{
                assert!(tree.contains("RunMeasurementTask"));
                assert!(tree.contains("diagSettings") && tree.contains("#if ×2"));
                draw_ready(&mut app);
                save(&app,&format!("outline-{locale}"));
                // Exercise the real preview and result hit regions with a variable
                // from the active buffer. Its #if guard makes it a candidate.
                send(&notification("winc/input", Json::object([
                    ("page", text("explore")), ("id", text("symbol-outline-query")),
                    ("value", text("diagSettings")),
                ])));
                let preview = reader_frame!("preview-symbol");
                assert!(preview.contains("preview-lines-") && preview.contains("SamplingConfig"));
                save(&app, &format!("variable-{locale}"));
                for id in ["preview-references", "reference-"] {
                    let (rect, target) = app.hits.plugin_page.iter()
                        .find(|(_,hit)| hit.id.starts_with(id))
                        .map(|(r,hit)| (*r, hit.id.to_string()))
                        .unwrap_or_else(|| panic!("no hit region for {id}"));
                    app.code_fake_sent(plugin);
                    click(&mut app, (rect.x + rect.w / 2.,rect.y + rect.h / 2.));
                    let tapped = app.code_fake_sent(plugin).into_iter()
                        .find(|msg| msg.contains("winc/click") && msg.contains(&target))
                        .unwrap_or_else(|| panic!("no click for {target}"));
                    send(&tapped);
                    if id == "preview-references" {
                        let report = reader_frame!("report-tree");
                        assert!(report.contains("diagSettings") && report.contains("sampling.c"));
                        save(&app, &format!("references-{locale}"));
                    } else {
                        let (request,ack) = received.recv_timeout(limit).expect("reference jump");
                        assert_eq!(request.targets.len(),1);
                        assert_eq!(request.targets[0].path,dir.join("sampling.c"));
                        ack.send(true).unwrap();
                        reader_frame!("report-tree");
                    }
                }
                send(&action("report-close"));
                reader_frame!("symbol-sort");
                send(&action("callbacks"));
                let callbacks = reader_frame!("report-tree");
                assert!(callbacks.contains("on_sample") && callbacks.contains("callback registration"));
                save(&app, &format!("callbacks-{locale}"));
                send(&action("report-close"));
                reader_frame!("symbol-sort");
            }
        }
        let doc_id=app.shown_panel_page().unwrap();
        app.focus_page_field(doc_id,"symbol-query".into());
        app.code_fake_sent(plugin);
        app.insert_field_text("Power_gIpaMonitor");
        app.flush_page_inputs();
        let input=app.code_fake_sent(plugin).into_iter().find(|b|b.contains("winc/input")).unwrap();
        send(&input);
        // The preview can contain adjacent symbols as separate clickable
        // spans. Check only the actual result rows for exact/prefix matching.
        fn result_names(body: &str) -> Vec<String> {
            fn find(nodes: &Json) -> Option<&Json> {
                nodes.as_array()?.iter().find_map(|node| {
                    if node.get("id").and_then(Json::as_str) == Some("symbol-tree") {
                        node.get("items")
                    } else {
                        find(node.get("children")?)
                    }
                })
            }
            let msg = Json::parse(body).unwrap();
            let nodes = msg.get("params").unwrap().get("nodes").unwrap();
            find(nodes).unwrap().as_array().unwrap().iter()
                .map(|item| item.get("text").unwrap().as_str().unwrap().to_string())
                .collect()
        }
        let exact=reader_frame!("preview-symbol");
        assert_eq!(result_names(&exact), ["Power_gIpaMonitor"]);
        save(&app,&format!("exact-{locale}-624"));
        send(&press_named(&mut app,"symbol-prefix"));
        let prefix=reader_frame!("preview-symbol");
        let mut hits = result_names(&prefix);
        hits.sort();
        assert_eq!(hits, ["Power_gIpaMonitor","Power_gIpaMonitorStartRx","Power_gIpaMonitorStartUs"]);
        save(&app,&format!("prefix-{locale}-624"));
        send(&press_named(&mut app,"symbol-exact"));
        reader_frame!("preview-symbol");
        app.focus_page_field(doc_id,"symbol-query".into());
        app.focused_page_field().unwrap().field.select_all();
        app.code_fake_sent(plugin);
        app.insert_field_text("ProcessSensorCycle(");
        app.flush_page_inputs();
        let typed=app.code_fake_sent(plugin).into_iter().find(|b|b.contains("winc/input")).unwrap();
        send(&typed);
        let result=reader_frame!("preview-symbol");
        assert!(result.contains("ProcessSensorCycle") && result.contains("relationships"));
        assert!(app.hits.plugin_page.iter().any(|(_,hit)| &*hit.id=="symbol-tree"));
        assert_eq!(app.focused_page_field().unwrap().field.text(),"ProcessSensorCycle(");
        for (w,dark) in [(336,true),(594,false)] {
            app.palette=if dark{Arc::clone(&dark_palette)}else{Arc::clone(&light)};
            send(&panel_size(&mut app,w,1040));
            reader_frame!("preview-symbol");
            draw_ready(&mut app);
            button(&app,"symbol-close");
            save(&app,&format!("symbols-{locale}-{w}"));
        }
        // Verify Enter on the retained input sends exactly one real jump.
        app.code_fake_sent(plugin);
        app.focus_page_field(doc_id,"symbol-query".into());
        assert!(app.page_field_key(&winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),false));
        let submitted=app.code_fake_sent(plugin).into_iter().find(|b|b.contains("winc/submit")).unwrap();
        send(&submitted);
        let (request,ack)=received.recv_timeout(limit).expect("project query Enter did not open a symbol");
        assert_eq!(request.targets.len(),1);
        assert_eq!(request.targets[0].path,dir.join("sampling.c"));
        ack.send(true).unwrap();
        cycle_frame!("ProcessSensorCycle");
        send(&action("auto-preview"));
        cycle_frame!("preview-symbol");
        save(&app,&format!("auto-preview-{locale}"));
        send(&action("auto-preview"));
        cycle_frame!("ProcessSensorCycle");
        eprintln!("CodeScope symbols {locale}: outline, real field input, preview, graph, 336 / 594");
        // Test the complete interaction after the second, asynchronous render.
        // Checking just the immediate highlight would miss the lost expansion.
        app.palette=Arc::clone(&dark_palette);
        send(&panel_size(&mut app,624,1040));
        reader_frame!("relationships");
        send(&action("maximize-graph"));
        reader_frame!("relationships");
        send(&action("live"));
        reader_frame!("relationships");
        macro_rules! switch_file {
            ($id:expr, $file:expr, $src:expr, $line:expr) => {{
                let pos = Json::object([("line", Json::Number($line)), ("column", Json::Number(6.))]);
                let state = Json::object([
                    ("path", text(&dir.join($file).to_string_lossy())),
                    ("text", text($src)), ("document", Json::Number($id)),
                    ("revision", Json::Number(1.)), ("language", text("c")),
                    ("selections", Json::Array(vec![Json::object([("start", pos.clone()), ("end", pos)])])),
                ]);
                if zh { send(&notification("winc/documentOpened",state.clone())); }
                send(&notification("winc/selectionChanged",state.clone()));
                loop {
                    let body = rx.recv_timeout(limit).unwrap();
                    let msg=Json::parse(&body).unwrap();
                    match msg.get("method").unwrap().as_str().unwrap() {
                        "winc/getEditor" => {
                            send(&Json::object([("jsonrpc",text("2.0")),("id",msg.get("id").unwrap().clone()),("result",state.clone())]).compact());
                            break;
                        }
                        "winc/watchSelection" | "winc/render" => (),
                        _ => panic!("unexpected document request {body}"),
                    }
                }
            }}
        }
        switch_file!(91., "control.c", pinned_main, 1.);
        reader_frame!("ControlMode");
        send(&action("lock"));
        reader_frame!(if zh {"已锁定"} else {"Locked"});
        send(&action("profile-link"));
        let settled = if zh {"按条件过滤调用"} else {"Conditional calls"};
        reader_frame!(settled);
        send(&graph_click(&mut app,"fold-","ApplyPins"));
        reader_frame!("ConfigurePin");
        send(&graph_click(&mut app,"fold-","ConfigurePin"));
        reader_frame!("WriteRegister");
        assert_eq!(count_cards(&app),7);
        save(&app,&format!("pin-before-{locale}"));
        send(&graph_click(&mut app,"go-","WriteRegister"));
        let (request,ack)=received.recv_timeout(limit).expect("pinned nested call jump");
        assert_eq!(request.targets.len(),1);
        assert_eq!(request.targets[0].path,dir.join("driver.c"));
        ack.send(true).unwrap();
        app.open_files_for_caller(&request.targets,None);
        let start=Instant::now();
        while app.editor.active().unwrap().is_pending() {
            app.poll_loads();
            assert!(start.elapsed()<limit);
            std::thread::sleep(Duration::from_millis(2));
        }
        let tab=app.editor.active().unwrap();
        assert_eq!(tab.path.as_ref(),Some(&dir.join("driver.c")));
        assert_eq!(tab.selection.head,pinned_driver.find("WriteRegister(void)").unwrap());
        reader_frame!("WriteRegister");
        switch_file!(92., "driver.c", pinned_driver, 3.);
        for stage in [if zh {"正在检查条件"} else {"Checking conditions"}, settled] {
            let frame=reader_frame!(stage);
            assert!(frame.contains("control.c") && frame.contains("ControlMode")
                && frame.contains("WriteRegister") && frame.contains("ConfigurePin") && !frame.contains("StartClock"));
            assert_eq!(count_cards(&app),7);
        }
        save(&app,&format!("pin-after-{locale}"));
        // Real panel hits, including a switch to a second branch, a round trip
        // via the caller buffer, close via both controls, and auto preview.
        let eye_status = |app:&App, expected:Option<&str>| {
            let active:Vec<_> = app.hits.page_images[0].spots.iter()
                .filter(|s|s.id.as_deref().is_some_and(|id|id.starts_with("peek-")))
                .filter_map(|s|s.tip.as_deref())
                .filter_map(|tip|tip.strip_prefix(if zh {"关闭预览 · "} else {"Close preview · "})).collect();
            assert_eq!(active,expected.into_iter().collect::<Vec<_>>());
        };
        let switch_site = |app:&mut App| {
            let id=app.hits.plugin_page.iter().find(|(_,hit)|hit.id.starts_with("preview-site-")).unwrap().1.id.to_string();
            press_named(app,&id)
        };
        send(&graph_click(&mut app,"peek-","WriteRegister"));
        reader_frame!("preview-lines-");
        eye_status(&app,Some("WriteRegister"));
        send(&press_named(&mut app,"maximize-graph"));
        let split=reader_frame!("preview-lines-");
        if !split.contains("\"profile-link\"") {
            send(&press_named(&mut app,"branches"));
            reader_frame!("profile-link");
        }
        for enabled in [false, true] {
            send(&press_named(&mut app,"profile-link"));
            let result=reader_frame!("preview-lines-");
            assert!(result.contains("control.c") && result.contains("ConfigurePin"));
            if enabled {
                assert!(result.contains(if zh {"正在检查条件"} else {"Checking conditions"}));
                reader_frame!(settled);
            } else {
                assert!(!result.contains(settled));
            }
            eye_status(&app,Some("WriteRegister"));
            assert_eq!(count_cards(&app),7);
            save(&app,&format!("linked-{enabled}-{locale}"));
        }
        send(&graph_click(&mut app,"peek-","WriteRegister"));
        reader_frame!("relationships");
        send(&press_named(&mut app,"maximize-graph"));
        reader_frame!("relationships");
        send(&bulk_click(&mut app,1,"preview-direct"));
        reader_frame!("relationships");
        for (w, dark) in [(624,true),(624,false),(336,false),(256,true)] {
            let theme = if dark {"dark"} else {"light"};
            app.palette=if dark{Arc::clone(&dark_palette)}else{Arc::clone(&light)};
            send(&panel_size(&mut app,w,1040));
            reader_frame!("relationships");
            eye_status(&app,None);
            save(&app,&format!("eye-{locale}-{theme}-{w}-before"));
            send(&graph_click(&mut app,"peek-","ApplyPins"));
            let frame=reader_frame!("preview-lines-");
            assert!(frame.contains("driver.c") && frame.contains("control.c"));
            eye_status(&app,Some("ApplyPins"));
            save(&app,&format!("eye-{locale}-{theme}-{w}-after"));
            if w==624 && dark {
                send(&press_named(&mut app,"layout"));
                let list=reader_frame!("preview-on.svg");
                assert_eq!(list.matches("icons/preview-on.svg").count(),1);
                save(&app,&format!("eye-list-{locale}"));
                send(&press_named(&mut app,"layout"));
                reader_frame!("relationships");
                eye_status(&app,Some("ApplyPins"));
            }
            send(&switch_site(&mut app));
            let frame=reader_frame!("preview-lines-");
            assert!(frame.contains(if zh {"调用点 1/1"} else {"Call site 1/1"}));
            eye_status(&app,Some("ApplyPins"));
            save(&app,&format!("eye-{locale}-{theme}-{w}-site"));
            send(&switch_site(&mut app));
            let frame=reader_frame!("preview-lines-");
            assert!(frame.contains("driver.c") && !frame.contains("1/1"));
            eye_status(&app,Some("ApplyPins"));
            send(&graph_click(&mut app,"peek-","ControlMode"));
            reader_frame!("preview-lines-");
            eye_status(&app,Some("ControlMode"));
            save(&app,&format!("eye-{locale}-{theme}-{w}-root"));
            send(&graph_click(&mut app,"peek-","ControlMode"));
            let closed=reader_frame!("relationships");
            assert!(!closed.contains("preview-symbol"));
            eye_status(&app,None);
            save(&app,&format!("eye-{locale}-{theme}-{w}-closed"));
            send(&graph_click(&mut app,"peek-","WakeRadio"));
            reader_frame!("preview-lines-");
            eye_status(&app,Some("WakeRadio"));
            send(&press_named(&mut app,"close"));
            let frame=reader_frame!("relationships");
            assert!(!frame.contains("preview-symbol"));
            eye_status(&app,None);
            send(&press_named(&mut app,"auto-preview"));
            let auto=reader_frame!("preview-lines-");
            assert!(auto.contains("icons/context-on.svg") && auto.contains("WriteRegister")
                && auto.contains(if zh {"自动预览已开启"} else {"Auto preview is on"}));
            save(&app,&format!("eye-{locale}-{theme}-{w}-auto"));
            send(&press_named(&mut app,"auto-preview"));
            let off=reader_frame!("relationships");
            assert!(!off.contains("icons/context-on.svg") && !off.contains("preview-symbol"));
            eye_status(&app,None);
            assert_eq!(app.editor.active().unwrap().selection.head,pinned_driver.find("WriteRegister(void)").unwrap());
            eprintln!("Verified eye {locale} {theme} {w}, definition, caller, switch, toggle, close and auto preview");
        }
        app.palette=Arc::clone(&dark_palette);
        send(&panel_size(&mut app,624,1040));
        reader_frame!("relationships");
        for (selection,label) in [(1,"direct"), (2,"full")] {
            send(&bulk_click(&mut app,selection,label));
            let frame=reader_frame!("relationships");
            for name in ["ControlMode","TimerTick","UserSwitch","ApplyPins","WakeRadio"] {
                assert!(frame.contains(name), "missing {name} after {label}");
            }
            for name in ["ConfigurePin","WriteRegister","StartClock"] {
                assert_eq!(frame.contains(name), selection==2, "{name} after {label}");
            }
            assert_eq!(count_cards(&app),if selection==1 {5} else {8});
            save(&app,&format!("pin-{label}-{locale}"));
        }
        eprintln!("Pinned {locale}: clicked WriteRegister, verified editor location and both filtered renders, direct=5 full=8");
        // The center and the open driver are in different editor buffers. Follow
        // real page link hits and verify that no editor navigation is emitted.
        send(&press_named(&mut app,"maximize-graph"));
        reader_frame!("tab-project");
        for (w,dark) in [(256,true),(336,false),(624,true)] {
            app.palette=if dark {Arc::clone(&dark_palette)} else {Arc::clone(&light)};
            send(&panel_size(&mut app,w,1040));
            reader_frame!("relationships");
            send(&press_named(&mut app,"tab-project"));
            let project=reader_frame!("auto-index");
            assert!(project.contains("sync-index") && project.contains("symbols")
                && project.contains("history") && project.contains("defines"));
            assert_eq!(project.contains("\"id\":\"tint\""),zh);
            save(&app,&format!("project-{locale}-{w}"));
            send(&press_named(&mut app,"tab-analysis"));
            let analysis=reader_frame!("call-path");
            assert!(analysis.contains("call-sites") && analysis.contains("entry-points")
                && analysis.contains("callbacks") && analysis.contains("references"));
            save(&app,&format!("analysis-{locale}-{w}"));
            send(&press_named(&mut app,"tab-calls"));
            reader_frame!("relationships");
            send(&press_named(&mut app,"trace"));
            let root=reader_frame!("trace-next");
            assert!(!root.contains("relationships") && root.contains("ControlMode") && root.contains("control.c"));
            let first_hit=|app:&App,prefix:&str| {
                app.hits.plugin_page.iter().find(|(r,h)|h.id.starts_with(prefix) && r.w>0. && r.h>0.)
                    .unwrap_or_else(||panic!("missing {prefix} in {locale} at {w}")).1.id.to_string()
            };
            let first=first_hit(&app,"step-");
            send(&press_named(&mut app,&first));
            let mid=reader_frame!("trace-next");
            assert!(mid.contains("ApplyPins") && mid.contains("ConfigurePin") && mid.contains("driver.c"));
            let second=first_hit(&app,"step-");
            send(&press_named(&mut app,&second));
            let deep=reader_frame!("trace-next");
            for key in ["control.c","driver.c","ConfigurePin","WriteRegister","preview-site-","return-"] {
                assert!(deep.contains(key),"missing {key} at {w}");
            }
            save(&app,&format!("trace-{locale}-{w}"));
            send(&switch_site(&mut app));
            let site=reader_frame!("trace-next");
            assert!(site.contains(if zh {"调用点 1/1"} else {"Call site 1/1"}));
            let back=first_hit(&app,"return-");
            send(&press_named(&mut app,&back));
            let previous=reader_frame!("trace-next");
            // The complete preview may contain a neighbouring function's name.
            // Inspect the actual preview heading and the path length.
            assert!(previous.contains(r#""id":"preview-symbol","text":"ApplyPins""#));
            assert_eq!(previous.matches(r#""id":"hop-"#).count(),2);
            assert!(previous.contains("ConfigurePin"));
            let home=first_hit(&app,"hop-");
            send(&press_named(&mut app,&home));
            let reset=reader_frame!("trace-next");
            assert!(!reset.contains("return-") && reset.contains("WakeRadio"));
            assert_eq!(reset.matches(r#""id":"hop-"#).count(),1);
            assert!(reset.contains(r#""id":"preview-symbol","text":"ControlMode""#));
            send(&press_named(&mut app,"close"));
            let empty=reader_frame!("trace-next");
            assert!(!empty.contains("preview-symbol"));
            send(&press_named(&mut app,"trace"));
            let graph=reader_frame!("relationships");
            assert!(graph.contains("control.c") && graph.contains("ApplyPins") && graph.contains("ConfigurePin"));
            // The narrow paginated graph need not show both distant leaves.
            if w==624 {assert!(graph.contains("WriteRegister") && graph.contains("StartClock"));}
            assert_eq!(app.editor.active().unwrap().selection.head,pinned_driver.find("WriteRegister(void)").unwrap());
            eprintln!("Verified navigation and trace {locale} {w}, two hops, site, back, root, pinned graph");
        }
        // Real native rich-text hits from a pinned eye. Check the resulting
        // editor insertion point, including a second click in the same preview.
        send(&press_named(&mut app,"maximize-graph"));
        reader_frame!("relationships");
        let named_suffix = |app:&App, prefix:&str, suffix:&str| {
            app.hits.plugin_page.iter().find(|(r,h)|r.w>0. && r.h>0. && h.id.starts_with(prefix) && h.id.ends_with(suffix))
                .unwrap_or_else(||panic!("missing actual hit {prefix}*{suffix}")).1.id.to_string()
        };
        for (w,dark) in [(624,true),(336,false),(256,true)] {
            app.palette=if dark {Arc::clone(&dark_palette)} else {Arc::clone(&light)};
            send(&panel_size(&mut app,w,1040));
            reader_frame!("relationships");
            send(&graph_click(&mut app,"peek-","ControlMode"));
            reader_frame!("preview-lines-");
            for (label,needle,file,contents,expected) in [
                ("var","mode++","control.c",pinned_main,"mode ="),
                ("call","ApplyPins();","driver.c",pinned_driver,"ApplyPins(void)"),
                ("address","mode, 0","control.c",pinned_main,"mode ="),
                ("size","mode))","control.c",pinned_main,"mode ="),
            ] {
                let key = format!("-{}",pinned_main.find(needle).unwrap());
                if label == "address" {
                    // Move the nested source scroller, not the whole dock.
                    assert!(!app.hits.plugin_page.iter().any(|(_,h)|h.id.starts_with("src-") && h.id.ends_with(&key)));
                    let doc = app.shown_panel_page().unwrap();
                    for _ in 0..10 {
                        let rect=app.hits.plugin_page.iter()
                            .find(|(r,h)| h.id.starts_with("src-") && r.h > 6.).unwrap().0;
                        app.scroll_page_boxes(doc, (rect.x+rect.w/2.,rect.y+rect.h/2.), -72.);
                        paint(&mut app);
                        let last=format!("-{}",pinned_main.find("mode))").unwrap());
                        if app.hits.plugin_page.iter().any(|(r,h)|h.id.starts_with("src-") && h.id.ends_with(&last) && r.h>10.) {
                            break;
                        }
                    }
                }
                let (rect,id) = app.hits.plugin_page.iter()
                    .find(|(r,h)| h.id.starts_with("src-") && h.id.ends_with(&key) && r.w>0. && r.h>0.)
                    .map(|(r,h)| (*r,h.id.to_string()))
                    .unwrap_or_else(|| panic!("missing preview hit for {needle} at {w}, locale {locale}"));
                app.on_mouse_move(rect.x+rect.w/2.,rect.y+rect.h/2.);
                paint(&mut app);
                save(&app,&format!("source-{label}-{locale}-{w}-hover"));
                send(&press_named(&mut app,&id));
                let (request,ack)=received.recv_timeout(limit).expect("missing editor handoff from preview");
                assert_eq!(request.targets.len(),1);
                assert_eq!(request.targets[0].path,dir.join(file));
                ack.send(true).unwrap();
                app.open_files_for_caller(&request.targets,None);
                let start=Instant::now();
                while app.editor.active().unwrap().is_pending() {
                    app.poll_loads();
                    assert!(start.elapsed()<limit);
                    std::thread::sleep(Duration::from_millis(2));
                }
                let tab=app.editor.active().unwrap();
                assert_eq!(tab.path.as_ref(),Some(&dir.join(file)));
                assert_eq!(tab.selection.head,contents.find(expected).unwrap());
                let after=reader_frame!("preview-lines-");
                assert!(after.contains("ControlMode") && after.contains("control.c"));
                eye_status(&app,Some("ControlMode"));
                assert!(after.contains("selected-symbol") && after.contains("#08665f"));
                assert_eq!(after.matches("#08665f").count(),1);
                save(&app,&format!("source-{label}-{locale}-{w}-opened"));
                if label == "var" {
                    assert!(after.contains("#d6eee8"));
                    for (cmd,ready) in [("-refs","report-tree"),("-writes","report-tree"),("-flow","flow-results")] {
                        let key = named_suffix(&app,"sel-",cmd);
                        send(&press_named(&mut app,&key));
                        let report=reader_frame!(ready);
                        assert!(report.contains("mode") && report.contains("control.c"));
                        if cmd=="-writes" {
                            assert!(report.contains(if zh {"✓ 写入"}else{"✓ Write"}));
                            // The excerpt is split into colored spans. Assert exact locations of
                            // mode++, mode += 2 and mode = 4, excluding the read on line 6.
                            for loc in [" L3:3"," L7:5"," L11:5"," L15:5"] {
                                assert!(report.contains(loc), "missing {loc} in writes");
                            }
                            assert!(!report.contains(" L6:7"));
                        }
                        save(&app,&format!("p0{cmd}-{locale}-{w}"));
                        send(&press_named(&mut app,"report-close"));
                        reader_frame!("selected-symbol");
                    }
                }
                if label == "call" {
                    assert!(after.contains("-peek") && !after.contains("-center\""));
                    for (cmd,dest,content,location) in [
                        ("-back","control.c",pinned_main,"ApplyPins();"),
                        ("-forward","driver.c",pinned_driver,"ApplyPins(void)")
                    ] {
                        let key = named_suffix(&app,"pos-",cmd);
                        send(&press_named(&mut app,&key));
                        let (request,ack)=received.recv_timeout(limit).expect("missing jump history handoff");
                        assert_eq!(request.targets.len(),1);
                        assert_eq!(request.targets[0].path,dir.join(dest));
                        ack.send(true).unwrap();
                        app.open_files_for_caller(&request.targets,None);
                        let start=Instant::now();
                        while app.editor.active().unwrap().is_pending() {
                            app.poll_loads();
                            assert!(start.elapsed()<limit);
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        let tab=app.editor.active().unwrap();
                        assert_eq!(tab.path.as_ref(),Some(&dir.join(dest)));
                        assert_eq!(tab.selection.head,content.find(location).unwrap());
                        let navigated=reader_frame!("selected-symbol");
                        assert!(navigated.contains("ControlMode"));
                        eye_status(&app,Some("ControlMode"));
                        save(&app,&format!("p0{cmd}-{locale}-{w}"));
                    }
                }
                if label == "size" {
                    let key=named_suffix(&app,"sel-","-clear");
                    send(&press_named(&mut app,&key));
                    let clean=reader_frame!("preview-lines-");
                    assert!(!clean.contains("selected-symbol") && !clean.contains("#08665f"));
                    let key=named_suffix(&app,"pos-","-dismiss");
                    send(&press_named(&mut app,&key));
                    assert!(!reader_frame!("preview-lines-").contains("-dismiss"));
                }
            }
            send(&press_named(&mut app,"close"));
            reader_frame!("relationships");
            send(&press_named(&mut app,"graph-options"));
            reader_frame!("graph-group-file");
            send(&press_named(&mut app,"graph-group-file"));
            reader_frame!("bucket-");
            send(&press_named(&mut app,"graph-options"));
            reader_frame!("bucket-");
            assert_eq!(count_cards(&app),1);
            save(&app,&format!("p0-groups-closed-{locale}-{w}"));
            send(&graph_click(&mut app,"bucket-","driver.c"));
            let opened=reader_frame!("ApplyPins");
            assert!(opened.contains("WakeRadio") && !opened.contains("TimerTick"));
            save(&app,&format!("p0-groups-open-{locale}-{w}"));
            send(&graph_click(&mut app,"peek-","ApplyPins"));
            reader_frame!("preview-lines-");
            eye_status(&app,Some("ApplyPins"));
            send(&press_named(&mut app,"groups-close"));
            assert!(!reader_frame!("bucket-").contains("preview-symbol"));
            send(&press_named(&mut app,"groups-open"));
            reader_frame!("TimerTick");
            send(&press_named(&mut app,"layout"));
            let list=reader_frame!("bucket-");
            assert!(list.contains("ApplyPins") && !list.contains(r#""relationships""#));
            save(&app,&format!("p0-groups-list-{locale}-{w}"));
            send(&press_named(&mut app,"layout"));
            reader_frame!("relationships");
            send(&press_named(&mut app,"graph-group-none"));
            let original=reader_frame!("relationships");
            assert!(original.contains("ApplyPins") && !original.contains("bucket-"));
            eprintln!("Verified P0 {locale} {w} native symbol highlights, references, writes, flow, history, groups and list");
            eprintln!("Verified preview symbol clicks {locale} {w}: local declaration, cross-file function and two scrolled occurrences in editor");
        }
        // Optional larger fixture for capturing real in-progress frames, isolated
        // from the small graph whose exact positions are asserted above.
        if zh && std::env::var_os("CODESCOPE_CAPTURE_PROGRESS").is_some() {
            let dir_src = dir.join("Application");
            for file in 0..96 {
                let body: String = (0..720).map(|n|format!(
                    "static int sense_{file}_{n}(int x) {{ return x > 42 ? adjust_{n}(x + 1) : fallback_{n}(x); }}\n"
                )).collect();
                std::fs::write(dir_src.join(format!("unit{file}.c")), body).unwrap();
            }
            send(&notification(
                "winc/click",
                Json::object([("page", text("explore")), ("id", text("reindex"))]),
            ));
            let mut saved = false;
            loop {
                let body = rx.recv_timeout(limit).unwrap();
                if body.contains("工程索引完成") && !body.contains("index-progress") {
                    break;
                }
                if !saved
                    && body.contains("index-progress")
                    && body.contains('%')
                    && !body.contains("100%")
                {
                    app.codescope_message(plugin, &body);
                    draw_ready(&mut app);
                    settle_icons(&mut app);
                    save(&app, "progress");
                    saved = true;
                }
            }
            assert!(saved, "index completed before the capture");
        }
        send(&notification("winc/exit", Json::Null));
        assert!(child.wait().unwrap().success());
        delete_for_test(&dir).unwrap();
        winc_i18n::set_locale(winc_i18n::Locale::EnUs);
        return;
    }
    let pos = |s: &str, word: &str| s[..s.find(word).unwrap()].chars().count();
    let cases = [
        (
            "go-",
            "read_channel",
            &target,
            pos(callee_text, "read_channel"),
            32,
        ),
        (
            "site-",
            "sample_input → read_channel",
            &input,
            pos(source, "read_channel"),
            32,
        ),
        (
            "go-",
            "on_change",
            &caller,
            pos(caller_text, "on_change"),
            33,
        ),
        (
            "site-",
            "on_change → sample_input",
            &caller,
            pos(caller_text, "sample_input"),
            33,
        ),
        (
            "go-",
            "read_channel",
            &target,
            pos(callee_text, "read_channel"),
            33,
        ),
    ];
    for (n, (action, label, expected, offset, tabs)) in cases.into_iter().enumerate() {
        draw_ready(&mut app);
        if n == 0 {
            save(&app, "before");
        }
        let image = &app.hits.page_images[0];
        let spot = image
            .spots
            .iter()
            .find(|spot| {
                spot.id.as_deref().is_some_and(|id| id.starts_with(action))
                    && spot
                        .tip
                        .as_deref()
                        .is_some_and(|tip| tip.starts_with(label))
            })
            .unwrap_or_else(|| panic!("missing {label}: {:?}", image.spots));
        let hit = (
            image.rect.x + (spot.x as f32 + spot.w as f32 / 2.) * image.scale,
            image.rect.y + (spot.y as f32 + spot.h as f32 / 2.) * image.scale,
        );
        let id = spot.id.clone().unwrap();
        app.code_fake_sent(plugin);
        click(&mut app, hit);
        let sent = app.code_fake_sent(plugin);
        let message = sent
            .iter()
            .find(|body| body.contains("winc/click") && body.contains(&*id))
            .unwrap_or_else(|| panic!("no {id} at {hit:?}: {sent:?}"));
        eprintln!("Winc mouse {hit:?} -> {message}");
        send(message);
        let start = Instant::now();
        let mut accepted = false;
        let mut rendered = false;
        while !accepted || !rendered {
            if let Ok((request, ack)) = received.try_recv() {
                assert_eq!(request.targets.len(), 1);
                assert_eq!(request.targets[0].path, *expected);
                ack.send(true).unwrap();
                app.open_files_for_caller(&request.targets, None);
                accepted = true;
            }
            while let Ok(body) = rx.try_recv() {
                let msg = Json::parse(&body).unwrap();
                assert_eq!(msg.get("method"), Some(&text("winc/render")), "{body}");
                app.codescope_message(plugin, &body);
                rendered = true;
            }
            assert!(start.elapsed() < limit, "no jump");
            std::thread::sleep(Duration::from_millis(2));
        }
        paint(&mut app);
        while app.editor.active().unwrap().is_pending() {
            app.poll_loads();
            assert!(start.elapsed() < limit);
            std::thread::sleep(Duration::from_millis(2));
        }
        draw_ready(&mut app);
        save(&app, &format!("after-{n}"));
        let active = app.editor.active.unwrap();
        let tab = &app.editor.tabs()[active];
        eprintln!(
            "Winc paint: tabs={} active={active} offset={} file={:?}",
            app.editor.tab_count(),
            tab.selection.head,
            tab.path
        );
        assert_eq!(app.editor.tab_count(), tabs);
        assert_eq!(tab.path.as_ref(), Some(expected));
        assert_eq!(tab.selection.head, offset);
    }
    send(&notification("winc/exit", Json::Null));
    assert!(child.wait().unwrap().success());
    delete_for_test(&dir).unwrap();
}

// Exercise the real plugin process in Winc's offscreen application.
#[cfg(windows)]
#[test]
fn codescope_040_pick_process() {
    winc_i18n::set_locale(winc_i18n::Locale::EnUs);
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let dir = sample_folder("codescope-click-isolated");
    let input = dir.join("caller.c");
    let target = dir.join("b.c");
    let source = "void caller(void) { jump_target(); }\n";
    let expected = "// target\n  void jump_target(void) {}\n";
    std::fs::write(&input, source).unwrap();
    std::fs::write(dir.join("a.c"), "void jump_target(void) {}\n").unwrap();
    std::fs::write(&target, expected).unwrap();
    let mut app = app_with_plugin(&dir);
    app.code_fake_grants("acme.a", &[winc_config::plugin::Permission::WorkspaceFiles]);
    for _ in 0..30 {
        app.editor.new_untitled();
    }
    app.open_path(&input);
    assert_eq!(app.editor.tab_count(), 31);
    app.editor.active_mut().unwrap().selection =
        winc_core::Selection::point(source.find("jump_target").unwrap());
    paint(&mut app);

    let (tx, rx) = mpsc::channel();
    let _listener = crate::instance::Listener::bind_own(move |launch, answer| {
        let _ = tx.send((launch, answer));
    })
    .unwrap();
    // Test builds register winc-test-<user>-<pid>; keep the live editor out of this test.
    let mut child = Command::new(std::env::var_os("CODESCOPE_PACKAGE_EXE").unwrap())
        .env(
            "USERNAME",
            format!("test-{}", std::env::var("USERNAME").unwrap()),
        )
        .env("LOCALAPPDATA", &dir)
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut sink = child.stdin.take().unwrap();
    let mut write = |body: &str| {
        write!(sink, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        sink.flush().unwrap();
    };
    let mut input_stream = BufReader::new(child.stdout.take().unwrap());
    let (out, messages) = mpsc::channel();
    std::thread::spawn(move || {
        loop {
            let mut line = String::new();
            if input_stream.read_line(&mut line).unwrap() == 0 {
                break;
            }
            let n: usize = line.split_once(':').unwrap().1.trim().parse().unwrap();
            let mut blank = String::new();
            input_stream.read_line(&mut blank).unwrap();
            let mut payload = vec![0; n];
            input_stream.read_exact(&mut payload).unwrap();
            if out.send(String::from_utf8(payload).unwrap()).is_err() {
                break;
            }
        }
    });
    let next = || {
        let body = messages.recv_timeout(Duration::from_secs(8)).unwrap();
        Json::parse(&body).unwrap()
    };
    let result = |id: Json, value: Json| {
        Json::object([("jsonrpc", text("2.0")), ("id", id), ("result", value)]).compact()
    };
    let workspace = Json::object([("path", text(&dir.to_string_lossy()))]);
    write(&notification(
        "winc/initialize",
        Json::object([
            ("protocol", Json::Number(1.0)),
            ("version", text("0.4.0")),
            ("locale", text("en-US")),
            ("workspace", workspace),
        ]),
    ));
    write(&notification(
        "winc/pageOpened",
        Json::object([("page", text("explore"))]),
    ));
    let mut built = false;
    loop {
        let msg = next();
        match msg.get("method").and_then(Json::as_str).unwrap() {
            "winc/watchFiles" => write(&result(
                msg.get("id").unwrap().clone(),
                Json::object([("ok", Json::Bool(true))]),
            )),
            "winc/watchSelection" => (),
            "winc/render" if !built && msg.compact().contains("Build index") => {
                built = true;
                write(&notification(
                    "winc/click",
                    Json::object([("id", text("reindex"))]),
                ));
            }
            "winc/render" if msg.compact().contains("Index ready") => break,
            "winc/render" => (),
            _ => panic!("{}", msg.compact()),
        }
    }
    write(&notification(
        "winc/pageClosed",
        Json::object([("page", text("explore"))]),
    ));
    assert_eq!(next().get("method"), Some(&text("winc/watchSelection")));
    let point = Json::object([
        ("line", Json::Number(1.0)),
        (
            "column",
            Json::Number((source.find("jump_target").unwrap() + 1) as f64),
        ),
    ]);
    let selection = Json::object([("start", point.clone()), ("end", point)]);
    let doc = Json::object([
        ("document", Json::Number(31.0)),
        ("revision", Json::Number(1.0)),
        ("language", text("c")),
        ("path", text(&input.to_string_lossy())),
        ("text", text(source)),
        ("selections", Json::Array(vec![selection])),
    ]);
    app.code_interacted("acme.a");
    write(&notification(
        "winc/action",
        Json::object([("action", text("definition"))]),
    ));
    let editor = next();
    assert_eq!(editor.get("method"), Some(&text("winc/getEditor")));
    write(&result(editor.get("id").unwrap().clone(), doc.clone()));
    let pick = next();
    assert_eq!(pick.get("method"), Some(&text("winc/showPick")));
    eprintln!("Picker from CodeScope: {}", pick.compact());
    app.codescope_message("acme.a", &pick.compact());
    assert!(app.overlays.picker.open);
    shoot_if_asked(&mut app, "codescope-pick");
    let parts = crate::app::workspace::picker::picker_parts(&app, app.picker_rect());
    let row = parts.row(1, app.overlays.picker.scroll);
    click(&mut app, (row.x + row.w / 2.0, row.y + row.h / 2.0));
    assert!(!app.overlays.picker.open);
    let response = app
        .code_fake_sent("acme.a")
        .into_iter()
        .find(|s| {
            Json::parse(s)
                .is_some_and(|m| m.get("id") == pick.get("id") && m.get("result").is_some())
        })
        .unwrap();
    eprintln!("Click result: {response}");
    write(&response);
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut route = "";
    while app.editor.active().and_then(|d| d.path.as_ref()) != Some(&target) {
        assert!(
            Instant::now() < deadline,
            "target not opened, route={route}"
        );
        if let Ok((launch, answer)) = rx.try_recv() {
            assert_eq!(launch.targets.len(), 1);
            assert_eq!(launch.targets[0].path, target);
            eprintln!("Handoff {:?}", launch.targets);
            route = "handoff";
            app.open_files(&launch.targets);
            answer.send(true).unwrap();
        }
        if let Ok(body) = messages.try_recv() {
            eprintln!("Plugin message after click: {body}");
            let msg = Json::parse(&body).unwrap();
            assert_eq!(msg.get("method"), Some(&text("winc/openFile")));
            route = "openFile";
            app.codescope_message("acme.a", &body);
        }
        app.code_wake("acme.a");
        app.poll_loads();
        std::thread::sleep(Duration::from_millis(2));
    }
    while app.editor.active().unwrap().is_pending() {
        assert!(Instant::now() < deadline);
        app.poll_loads();
        std::thread::sleep(Duration::from_millis(2));
    }
    eprintln!(
        "route={route} active={:?} visible={} docs={}",
        app.editor.active,
        app.editor.tab_count(),
        app.editor.documents.len()
    );
    shoot_if_asked(&mut app, "codescope-jump");
    let active = app.editor.active.unwrap();
    assert_eq!(app.editor.tabs()[active].path.as_ref(), Some(&target));
    assert_eq!(app.editor.tab_count(), 32);
    assert_eq!(
        app.editor.tabs()[active].selection.head,
        expected.find("jump_target").unwrap()
    );
    assert_eq!(route, "handoff");
    std::thread::sleep(Duration::from_millis(150));
    assert!(messages.try_recv().is_err());
    write(&notification("winc/exit", Json::Null));
    assert!(child.wait().unwrap().success());
    delete_for_test(&dir).unwrap();
}

// Included in the upstream Winc 0.4.0 snapshot test module by the test driver.
// Use only the test listener, test workspace, and Winc's in-memory renderer.
#[cfg(windows)]
#[test]
fn codescope_040_macro_colors() {
    winc_i18n::set_locale(winc_i18n::Locale::EnUs);
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    let dir = sample_folder("codescope-macros");
    let source = "#define LIMIT 95U\n#define ABOVE(t,n) ((t) > (n))\n#define IS_HOT(t) ABOVE(t,LIMIT)\n\nint monitor(int temp) {\n#if defined(BOARD) && BOARD == 2\n    return IS_HOT(temp + 1);\n#else\n    return 0;\n#endif\n}\n";
    let input = dir.join("thermal.c");
    std::fs::write(&input, source).unwrap();
    let mut app = app_with_plugin(&dir);
    let plugin = "acme.a";
    app.code_fake_grants(plugin, &[winc_config::plugin::Permission::WorkspaceFiles]);
    app.codescope_panel_fixture(plugin);
    app.code_fake_documents(plugin, &["c", "cpp"]);
    app.open_path(&input);
    app.editor.active_mut().unwrap().selection =
        winc_core::Selection::point(source.find("IS_HOT(temp").unwrap());
    let started = Instant::now();
    let opened = loop {
        app.poll_loads();
        app.code_tick(Instant::now());
        app.code_wake(plugin);
        if let Some(body) = app
            .code_fake_sent(plugin)
            .into_iter()
            .find(|msg| msg.contains("winc/documentOpened"))
        {
            break body;
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "No document after authorization: {}",
            app.editor.active().unwrap().highlighter.language().id
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    let sent = Json::parse(&opened).unwrap();
    let params = sent.get("params").unwrap();
    paint(&mut app);
    app.toggle_plugin_panel_page(plugin, "explore");
    paint(&mut app);
    app.code_fake_sent(plugin);
    let mut child = Command::new(std::env::var_os("CODESCOPE_EDITOR_EXE").unwrap())
        .arg("--editor-colors")
        .env(
            "USERNAME",
            format!("test-{}", std::env::var("USERNAME").unwrap()),
        )
        .env("LOCALAPPDATA", &dir)
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input_pipe = child.stdin.take().unwrap();
    let mut output_pipe = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut header = String::new();
        while output_pipe.read_line(&mut header).unwrap() > 0 {
            let len = header
                .split_once(':')
                .unwrap()
                .1
                .trim()
                .parse::<usize>()
                .unwrap();
            header.clear();
            output_pipe.read_line(&mut header).unwrap();
            header.clear();
            let mut data = vec![0; len];
            output_pipe.read_exact(&mut data).unwrap();
            if tx.send(String::from_utf8(data).unwrap()).is_err() {
                return;
            }
        }
    });
    let mut send = |s: &str| {
        write!(input_pipe, "Content-Length: {}\r\n\r\n{s}", s.len()).unwrap();
        input_pipe.flush().unwrap();
    };
    let limit = Duration::from_secs(12);
    let one = Json::Number(1.);
    let point = Json::object([("line", Json::Number(7.)), ("column", Json::Number(12.))]);
    let doc = Json::object([
        ("path", text(&input.to_string_lossy())),
        ("text", text(source)),
        ("document", params.get("document").unwrap().clone()),
        ("revision", params.get("revision").unwrap().clone()),
        ("language", text("c")),
        (
            "selections",
            Json::Array(vec![Json::object([
                ("start", point.clone()),
                ("end", point),
            ])]),
        ),
    ]);
    send(&notification(
        "winc/initialize",
        Json::object([
            ("version", text(winc_version::VERSION)),
            ("locale", text("en-US")),
            (
                "workspace",
                Json::object([("path", text(&dir.to_string_lossy()))]),
            ),
            ("protocol", one),
        ]),
    ));
    send(&opened);
    send(&notification(
        "winc/pageOpened",
        Json::object([("page", text("explore")), ("width", Json::Number(400.))]),
    ));
    send(&notification("winc/selectionChanged", doc.clone()));
    loop {
        let body = rx.recv_timeout(limit).unwrap();
        let message = Json::parse(&body).unwrap();
        match message.get("method").and_then(Json::as_str).unwrap() {
            "winc/watchFiles" => send(
                &Json::object([
                    ("jsonrpc", text("2.0")),
                    ("id", message.get("id").unwrap().clone()),
                    ("result", Json::object([("ok", Json::Bool(true))])),
                ])
                .compact(),
            ),
            "winc/watchSelection" => (),
            "winc/getEditor" => send(
                &Json::object([
                    ("jsonrpc", text("2.0")),
                    ("id", message.get("id").unwrap().clone()),
                    ("result", doc.clone()),
                ])
                .compact(),
            ),
            "winc/render" if body.contains("Expansion preview") && body.contains("95U") => {
                app.codescope_message(plugin, &body);
                break;
            }
            "winc/render" => (),
            _ => panic!("{body}"),
        }
    }
    let save = |app: &App, name: &str| {
        if let Some(out) = std::env::var_os("CODESCOPE_TEST_PNG") {
            let image = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
            write_png(&PathBuf::from(out).join(format!("{name}.png")), image).unwrap();
        }
    };

    let start = Instant::now();
    loop {
        app.poll_page_images();
        paint(&mut app);
        if !app.hits.page_images.is_empty() {
            break;
        }
        assert!(start.elapsed() < limit, "macro graph did not render");
        std::thread::sleep(Duration::from_millis(15));
    }
    save(&app, "macros");
    let action = |name: &str| {
        notification(
            "winc/click",
            Json::object([("page", text("explore")), ("id", text(name))]),
        )
    };
    send(&action("defines"));
    let req = Json::parse(&rx.recv_timeout(limit).unwrap()).unwrap();
    assert_eq!(req.get("method"), Some(&text("winc/showInput")));
    send(
        &Json::object([
            ("jsonrpc", text("2.0")),
            ("id", req.get("id").unwrap().clone()),
            ("result", Json::object([("value", text("BOARD=2"))])),
        ])
        .compact(),
    );
    let body = rx.recv_timeout(limit).unwrap();
    assert!(body.contains("branches-view"), "{body}");
    app.codescope_message(plugin, &body);
    paint(&mut app);
    save(&app, "branches");
    let doc_id = app.editor.active().unwrap().id;
    assert!(!app.has_plugin_colors(doc_id));
    send(&action("tint"));
    let colors = rx.recv_timeout(limit).unwrap();
    assert!(colors.contains("winc/setColors"), "{colors}");
    eprintln!("Colors from plugin: {colors}");
    app.codescope_message(plugin, &colors);
    app.codescope_message(plugin, &rx.recv_timeout(limit).unwrap());
    paint(&mut app);
    assert!(app.has_plugin_colors(doc_id), "Host rejected editor colors");
    let mut row = Vec::new();
    let mut merged = Vec::new();
    app.plugin_highlight_line(
        app.editor.active().unwrap(),
        8,
        (0, 12),
        &mut row,
        &mut merged,
    );
    assert!(!row.is_empty(), "Missing color overlay");
    let mut active_row = Vec::new();
    app.plugin_highlight_line(
        app.editor.active().unwrap(),
        6,
        (0, 12),
        &mut active_row,
        &mut merged,
    );
    assert!(active_row.is_empty());
    save(&app, "editor-colors");
    send(&action("tint"));
    app.codescope_message(plugin, &rx.recv_timeout(limit).unwrap());
    app.codescope_message(plugin, &rx.recv_timeout(limit).unwrap());
    paint(&mut app);
    let mut row = Vec::new();
    let mut merged = Vec::new();
    app.plugin_highlight_line(
        app.editor.active().unwrap(),
        8,
        (0, 12),
        &mut row,
        &mut merged,
    );
    assert!(row.is_empty(), "Tint should be removed");
    send(&notification("winc/exit", Json::Null));
    assert!(child.wait().unwrap().success());
    delete_for_test(&dir).unwrap();
}

// Load the actual package, including translated labels and permissions. Offscreen
// Winc has no window proxy. The graph test connects the child using stdio.
#[cfg(windows)]
fn codescope_installed(dir: &std::path::Path) -> App {
    use winc_config::plugin::Plugin;
    let exe = PathBuf::from(std::env::var_os("CODESCOPE_PACKAGE_EXE").unwrap());
    let package = exe.parent().unwrap();
    let root = dir.join("plugins");
    let id = "lh.codescope";
    let dest = root.join(id);
    std::fs::create_dir_all(dest.join("locales")).unwrap();
    // Tab buttons fall back to their full label if the manifest icon is missing.
    if package.join("icons").is_dir() {
        std::fs::create_dir_all(dest.join("icons")).unwrap();
        for entry in std::fs::read_dir(package.join("icons")).unwrap() {
            let icon = entry.unwrap();
            if icon.path().extension().is_some_and(|s| s == "svg") {
                std::fs::copy(icon.path(), dest.join("icons").join(icon.file_name())).unwrap();
            }
        }
    }
    for file in [
        "plugin.json",
        "locales/zh-CN.json",
        "locales/en-US.json",
        "codescope.exe",
    ] {
        std::fs::copy(package.join(file), dest.join(file)).unwrap();
    }
    let spec = std::fs::read_to_string(dest.join("plugin.json")).unwrap();
    let plugin = Plugin::parse(&spec, "0.4.0").unwrap();
    assert_eq!(plugin.id, id);
    let mut app = app_with(dir, false);
    winc_keymap::install(winc_keymap::Preset::VsCode, &Default::default());
    app.config.plugins_enabled = Some(true);
    app.config.plugins_active.insert(id.into(), true);
    app.state
        .approve_plugin(id, &plugin.version, &plugin.permissions);
    reload_plugins(&mut app, &root);
    app.close_settings();
    assert!(
        app.code_page_in_panel(id, "explore"),
        "{:?}",
        app.settings.listed.plugin_details_page[0].problems
    );
    app.code_fake_start(id, "codescope.exe");
    app
}

#[cfg(windows)]
fn codescope_press(app: &mut App, shortcut: &str) {
    use winit::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, NamedKey, PhysicalKey};
    let (key, code, mods) = match shortcut {
        "ctrl+alt+g" => (
            Key::Character("g".into()),
            KeyCode::KeyG,
            ModifiersState::CONTROL | ModifiersState::ALT,
        ),
        "ctrl+f9" => (
            Key::Named(NamedKey::F9),
            KeyCode::F9,
            ModifiersState::CONTROL,
        ),
        "ctrl+alt+l" => (
            Key::Character("l".into()),
            KeyCode::KeyL,
            ModifiersState::CONTROL | ModifiersState::ALT,
        ),
        "ctrl+alt+b" => (
            Key::Character("b".into()),
            KeyCode::KeyB,
            ModifiersState::CONTROL | ModifiersState::ALT,
        ),
        "ctrl+alt+d" => (
            Key::Character("d".into()),
            KeyCode::KeyD,
            ModifiersState::CONTROL | ModifiersState::ALT,
        ),
        _ => panic!("unhandled key"),
    };
    let physical = PhysicalKey::Code(code);
    app.pointer.modifiers = mods;
    let base = winc_keymap::base_of(&key, physical, mods);
    let stroke = app
        .stroke_of(&key, &base, physical, KeyLocation::Standard)
        .unwrap();
    assert_eq!(stroke, winc_keymap::parse_spec(shortcut).unwrap().0);
    assert!(app.plugin_key(stroke, None).is_some(), "missing {shortcut}");
    assert!(app.on_shortcut(stroke), "{shortcut}");
    app.pointer.modifiers = ModifiersState::empty();
    paint(app);
}

#[cfg(windows)]
#[test]
fn codescope_040_shortcuts() {
    use crate::app::input::context_menu::{MenuTarget, PopupRow};
    use winc_config::plugin::ButtonLocation;
    winc_i18n::set_locale(winc_i18n::Locale::EnUs);
    let dir = sample_folder("codescope-shortcuts");
    let input = dir.join("sensor.c");
    std::fs::write(&input, "int temperature(void) { return 35; }\n").unwrap();
    let mut app = codescope_installed(&dir);
    app.frame.renderer = Some(offscreen(&app, (1280., 820.), 1.));
    app.window.controls = true;
    app.measure_fonts();
    app.open_path(&input);
    paint(&mut app);
    assert_eq!(app.focus, Focus::Editor);
    assert!(app.shown_panel_page().is_none());
    let save = |app: &App, name: &str| {
        if let Some(out) = std::env::var_os("CODESCOPE_TEST_PNG") {
            let frame = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
            write_png(&PathBuf::from(out).join(format!("{name}.png")), frame).unwrap();
        }
    };
    codescope_press(&mut app, "ctrl+alt+g");
    let first = app
        .shown_panel_page()
        .expect("Ctrl+Alt+G should open panel from C editor");
    assert!(app.layout.plugin_panel.w >= 280.);
    codescope_press(&mut app, "ctrl+alt+g");
    assert!(app.shown_panel_page().is_none());
    reload_plugins(&mut app, &dir.join("plugins"));
    paint(&mut app);
    codescope_press(&mut app, "ctrl+alt+g");
    assert_eq!(app.shown_panel_page(), Some(first));
    codescope_press(&mut app, "ctrl+alt+g");
    assert!(app.shown_panel_page().is_none());
    let button = app.plugin_button_rects(ButtonLocation::TabBar)[0].0;
    click(
        &mut app,
        (button.x + button.w / 2., button.y + button.h / 2.),
    );
    paint(&mut app);
    assert_eq!(app.shown_panel_page(), Some(first));
    codescope_press(&mut app, "ctrl+alt+g");
    // Winc hides a dock that doesn't fit, even when it handled the shortcut.
    app.frame.renderer = Some(offscreen(&app, (620., 820.), 1.));
    app.relayout();
    paint(&mut app);
    codescope_press(&mut app, "ctrl+alt+g");
    assert!(app.shown_panel_page().is_none());
    app.frame.renderer = Some(offscreen(&app, (1280., 820.), 1.));
    app.relayout();
    paint(&mut app);
    assert_eq!(app.shown_panel_page(), Some(first));
    codescope_press(&mut app, "ctrl+alt+g");
    eprintln!("Verified Ctrl+Alt+G in editor, after reload, button and narrow window");
    if std::env::var_os("CODESCOPE_BASELINE_035").is_some() {
        delete_for_test(&dir).unwrap();
        return;
    }
    codescope_press(&mut app, "ctrl+f9");
    assert_eq!(app.shown_panel_page(), Some(first));
    codescope_press(&mut app, "ctrl+f9");
    assert!(app.shown_panel_page().is_none());
    app.code_fake_sent("lh.codescope");
    codescope_press(&mut app, "ctrl+alt+l");
    let lock_action = app
        .code_fake_sent("lh.codescope")
        .into_iter()
        .find(|message| message.contains("winc/action") && message.contains("\"lock\""))
        .expect("Ctrl+Alt+L should send the lock action to CodeScope");
    assert!(lock_action.contains("\"action\":\"lock\""));
    for (shortcut, expected) in [("ctrl+alt+b", "bookmark"), ("ctrl+alt+d", "definition")] {
        codescope_press(&mut app, shortcut);
        let actions = app.code_fake_sent("lh.codescope");
        assert!(actions.iter().any(|m| m.contains("winc/action")
            && m.contains(&format!(r#""action":"{expected}""#))), "{shortcut}: {actions:?}");
        eprintln!("Verified {shortcut} -> {expected} in C editor");
    }
    assert!(
        button.w > 0. && button.w <= 40.,
        "Expected an icon-only button, got {button:?}"
    );
    codescope_hover(
        &mut app,
        (button.x + button.w / 2., button.y + button.h / 2.),
        &["CodeScope", "Toggle Panel", "Ctrl+Alt+G", "Ctrl+F9"],
    );
    save(&app, "tab-hover");
    app.on_mouse_move(0., 0.);
    app.overlays.tooltip.leaving = None;
    for selected in [false, true] {
        let doc = app.editor.active_mut().unwrap();
        doc.selection = if selected {
            winc_core::Selection {
                anchor: 4,
                head: 15,
            }
        } else {
            winc_core::Selection::point(4)
        };
        let id = doc.id;
        app.open_context_menu(MenuTarget::Editor(id), (360., 108.));
        paint(&mut app);
        let menu = &app.popup().unwrap().levels[0];
        assert!(!menu.rows.iter().any(|row| matches!(row, PopupRow::Item {label,..}
            if matches!(label.title.as_str(), "Collapse all" | "Expand all"))));
        for title in ["Toggle Bookmark at Cursor", "Go to Definition"] {
            assert!(menu.rows.iter().any(|row| matches!(row, PopupRow::Item { label, enabled: true, .. }
                if label.title.contains("CodeScope") && label.title.contains(title))), "missing {title}");
        }
        let entries: Vec<_> = menu
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| match row {
                PopupRow::Item {
                    label,
                    enabled: true,
                    ..
                } if label.title.contains("CodeScope") && label.title.contains("Panel") => Some(i),
                _ => None,
            })
            .collect();
        assert_eq!(entries.len(), 1, "{:?}", menu.rows);
        let rect = menu.row_rects[entries[0]];
        save(
            &app,
            if selected {
                "menu-selection"
            } else {
                "menu-editor"
            },
        );
        click(&mut app, (rect.x + rect.w / 2., rect.y + rect.h / 2.));
        paint(&mut app);
        assert_eq!(app.shown_panel_page(), Some(first));
        codescope_press(&mut app, "ctrl+alt+g");
    }
    delete_for_test(&dir).unwrap();
}
