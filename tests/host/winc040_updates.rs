#[test]
fn codescope_git_upgrade() {
    use std::{
        process::Command,
        time::{Duration, Instant},
    };
    let base = std::env::var("CODESCOPE_HTTPS").unwrap();
    assert!(base.starts_with("https://127.0.0.1:"));
    let server = PathBuf::from(std::env::var_os("CODESCOPE_SERVER").unwrap());
    let fixture = PathBuf::from(std::env::var_os("CODESCOPE_UPDATE_FIXTURE").unwrap());
    let id = "lh.codescope";
    for channel in ["colors", "lite"] {
        let dir = search_folder(&format!("cs-update-{channel}"));
        let root = dir.join("plugins");
        let mut app = plugin_app(&dir, &root);
        let repo = fixture.join(channel);
        let url = format!("{base}/{channel}.git");
        let connect = |app: &mut App| {
            // Snapshot apps start with an empty shell. Use the isolated test
            // process environment (including the temporary HTTPS CA and PATH).
            app.format.formatter =
                winc_editor::format::Formatter::with_vars(std::env::vars_os().collect());
            app.config.git_path = Some(std::env::var("CODESCOPE_GIT").unwrap());
            app.open_plugin_git_dialog();
            app.overlays.form_dialog.as_mut().unwrap().name.insert(&url);
            app.submit_form_dialog();
            if let Some(form) = &app.overlays.form_dialog {
                panic!("Git installation failed: {:?}", form.error);
            }
            assert!(app.alert_key(&Key::Named(NamedKey::Enter), false));
        };
        let zip = fixture.join(format!("{channel}.zip"));
        app.prepare_plugin(zip.clone(), true);
        let installed = root.join(id);
        assert!(installed.join("codescope.exe").is_file());
        assert!(app.state.plugin_source(id).is_none());
        let before = winc_config::plugin::Plugin::parse(
            &fs::read_to_string(installed.join("plugin.json")).unwrap(),
            "0.4.0",
        )
        .unwrap();
        app.state
            .approve_plugin(id, &before.version, &before.permissions);
        assert!(
            app.state
                .plugin_grants(id, &before.version, &before.permissions)
                .is_some()
        );
        app.config
            .plugins_settings
            .entry(id.to_owned())
            .or_default()
            .insert("test".into(), text("keep"));
        reload_plugins(&mut app, &root);
        connect(&mut app);
        assert_eq!(recorded(&app, id).url, url);
        assert_eq!(
            recorded(&app, id).path.as_deref(),
            Some("plugins/codescope")
        );
        let parse = || {
            let spec = fs::read_to_string(installed.join("plugin.json")).unwrap();
            winc_config::plugin::Plugin::parse(&spec, "0.4.0").unwrap()
        };
        let old = parse();
        assert_eq!(old.version, std::env::var("CODESCOPE_OLD_VERSION").unwrap());
        assert!(
            app.state
                .plugin_grants(id, &old.version, &old.permissions)
                .is_none()
        );
        assert_eq!(app.config.plugins_settings[id]["test"], text("keep"));
        eprintln!(
            "{channel}: ZIP had no Git source, source change reset approval and retained ordinary settings"
        );
        app.state.approve_plugin(id, &old.version, &old.permissions);
        app.config.plugins_active.insert(id.to_owned(), true);
        reload_plugins(&mut app, &root);
        // The server now advertises main at the new Git commit.
        std::fs::write(server.join(channel), b"current").unwrap();
        let previous = recorded(&app, id).commit;
        let expected = std::env::var("CODESCOPE_EXPECT_VERSION").unwrap();
        let (now, wall) = (Instant::now(), SystemTime::now() - Duration::from_secs(60));
        let due = app.plugin_update_tick_at(now, wall).unwrap();
        assert!(app.state.plugin_update(id).is_none());
        assert_eq!(due.duration_since(now), Duration::from_secs(60));
        app.plugin_update_tick_at(due, wall + Duration::from_secs(60));
        assert_eq!(recorded(&app, id).commit, previous);
        assert_eq!(app.settings.listed.plugin_update_count(), 1);
        assert_eq!(
            app.state.plugin_update(id).unwrap().version.as_ref(),
            Some(&expected)
        );
        assert_eq!(parse().version, old.version);
        eprintln!(
            "{channel}: scheduled check detected {expected}, still running {} pending user click",
            old.version
        );
        app.open_settings();
        app.settings_show_page(SettingsPage::Plugins);
        click_part(
            &mut app,
            SettingsPart::PluginTab(winc_layout::PluginTab::Installed),
        );
        click_part(&mut app, SettingsPart::PluginUpdate(0));
        assert!(app.overlays.alert.is_none());
        let new = parse();
        assert_eq!(new.version, expected);
        assert!(
            app.state
                .plugin_grants(id, &new.version, &new.permissions)
                .is_some()
        );
        assert_eq!(app.config.plugins_settings[id]["test"], text("keep"));
        assert_eq!(app.config.plugins_active[id], true);
        let head = Command::new("git")
            .current_dir(&repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        assert_eq!(
            recorded(&app, id).commit,
            String::from_utf8(head.stdout).unwrap().trim()
        );
        for name in [
            "plugin.json",
            "codescope.exe",
            "locales/en-US.json",
            "locales/zh-CN.json",
        ] {
            assert!(
                std::fs::read(installed.join(name)).unwrap()
                    == std::fs::read(repo.join("plugins/codescope").join(name)).unwrap()
            );
        }
        reload_plugins(&mut app, &root);
        assert_eq!(app.settings.listed.plugin_update_count(), 0);
        app.plugin_update_tick_at(
            due + Duration::from_secs(3600),
            wall + Duration::from_secs(3660),
        );
        let after_reload = app.state.plugin_updates_checked().unwrap();
        app.plugin_update_tick_at(
            due + Duration::from_secs(7200),
            wall + Duration::from_secs(7260),
        );
        assert_eq!(app.state.plugin_updates_checked(), Some(after_reload));
        app.plugin_update_tick_at(
            due + Duration::from_secs(90000),
            wall + Duration::from_secs(90060),
        );
        assert!(app.state.plugin_updates_checked().unwrap() > after_reload);
        assert_eq!(app.settings.listed.plugin_update_count(), 0);
        let state_file = dir.join("isolated-state.json");
        let config_file = dir.join("isolated-config.json");
        app.state.save_to(&state_file).unwrap();
        app.config
            .save_to(&config_file, &winc_config::Config::default())
            .unwrap();
        let commit = recorded(&app, id).commit;
        drop(app);
        let mut restarted = plugin_app(&dir, &root);
        restarted.state = winc_config::State::load_from(&state_file);
        restarted.config = winc_config::Config::load_from(&config_file).0;
        reload_plugins(&mut restarted, &root);
        assert_eq!(recorded(&restarted, id).commit, commit);
        assert_eq!(recorded(&restarted, id).url, url);
        assert_eq!(
            recorded(&restarted, id).path.as_deref(),
            Some("plugins/codescope")
        );
        assert_eq!(restarted.config.plugins_settings[id]["test"], text("keep"));
        assert_eq!(restarted.config.plugins_active[id], true);
        assert!(
            restarted
                .state
                .plugin_grants(id, &new.version, &new.permissions)
                .is_some()
        );
        assert_eq!(restarted.settings.listed.plugin_update_count(), 0);
        assert_eq!(parse().version, expected);
        eprintln!(
            "{channel}: clean app reloaded config, grants, source, executable and manifest {expected}"
        );
        let mut test = Command::new(std::env::var_os("CODESCOPE_PY").unwrap());
        test.arg(std::env::var_os("CODESCOPE_SMOKE").unwrap())
            .arg("--exe")
            .arg(installed.join("codescope.exe"));
        if channel == "colors" {
            test.arg("--editor");
        }
        assert!(test.status().unwrap().success());
        if expected != "0.4.0" {
            let script = PathBuf::from(std::env::var_os("CODESCOPE_SMOKE").unwrap())
                .with_file_name("research_smoke.py");
            assert!(
                Command::new(std::env::var_os("CODESCOPE_PY").unwrap())
                    .arg(script)
                    .arg(installed.join("codescope.exe"))
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let version: Vec<u32> = expected.split('.').map(|n| n.parse().unwrap()).collect();
        if version.as_slice() >= [1, 10, 0].as_slice() {
            let script = PathBuf::from(std::env::var_os("CODESCOPE_SMOKE").unwrap())
                .with_file_name("reading_smoke.py");
            let mut check = Command::new(std::env::var_os("CODESCOPE_PY").unwrap());
            check.arg(script).arg(installed.join("codescope.exe")).arg(channel);
            assert!(check.status().unwrap().success());
        }
        eprintln!(
            "{channel}: ZIP {} to Git {}, enabled, settings, approval, HEAD and runtime OK",
            old.version, new.version
        );
        // New Git users normally see the latest release on first connection.
        let direct = search_folder(&format!("cs-first-{channel}"));
        let root2 = direct.join("plugins");
        let mut first = plugin_app(&direct, &root2);
        first.prepare_plugin(zip, true);
        first
            .state
            .approve_plugin(id, &before.version, &before.permissions);
        first
            .config
            .plugins_settings
            .entry(id.to_owned())
            .or_default()
            .insert("test".into(), text("keep"));
        reload_plugins(&mut first, &root2);
        connect(&mut first);
        assert_eq!(recorded(&first, id), recorded(&restarted, id));
        assert!(
            first
                .state
                .plugin_grants(id, &new.version, &new.permissions)
                .is_none()
        );
        assert_eq!(first.config.plugins_settings[id]["test"], text("keep"));
        for name in ["plugin.json", "codescope.exe"] {
            assert!(
                std::fs::read(root2.join(id).join(name)).unwrap()
                    == std::fs::read(installed.join(name)).unwrap()
            );
        }
        eprintln!("{channel}: direct ZIP to current HTTPS main {expected} OK");
        drop(first);
        drop(restarted);
        delete_for_test(&direct).unwrap();
        delete_for_test(&dir).unwrap();
    }
}
