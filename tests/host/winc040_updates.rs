#[test]
fn codescope_git_upgrade() {
    use std::{
        process::Command,
        time::{Duration, Instant},
    };
    let git = local_git().expect("Git");
    let fixture = PathBuf::from(std::env::var_os("CODESCOPE_UPDATE_FIXTURE").unwrap());
    let id = "lh.codescope";
    for channel in ["lite", "colors"] {
        let dir = search_folder(&format!("cs-update-{channel}"));
        let root = dir.join("plugins");
        let mut app = plugin_app(&dir, &root);
        app.use_local_plugin_git_for_test(git.clone());
        let repo = dir.join("repo");
        let run = |args: &[&str]| {
            let result = Command::new("git")
                .current_dir(&dir)
                .args(args)
                .output()
                .unwrap();
            assert!(result.status.success(), "{:?}", result.stderr);
        };
        run(&[
            "clone",
            "-q",
            fixture.join(channel).to_str().unwrap(),
            "repo",
        ]);
        run(&["-C", "repo", "checkout", "-q", "previous"]);
        let url = file_url(&repo);
        let zip = fixture.join(format!("{channel}.zip"));
        app.prepare_plugin(zip, true);
        let installed = root.join(id);
        assert!(installed.join("codescope.exe").is_file());
        assert!(app.state.plugin_source(id).is_none());
        app.config
            .plugins_settings
            .entry(id.to_owned())
            .or_default()
            .insert("test".into(), text("keep"));
        reload_plugins(&mut app, &root);
        app.open_plugin_git_dialog();
        app.run_plugin_git_local_for_test(&git, &url, None, Cancel::default());
        assert!(app.alert_key(&Key::Named(NamedKey::Enter), false));
        assert_eq!(
            recorded(&app, id).path.as_deref(),
            Some("plugins/codescope")
        );
        let parse = || {
            let spec = fs::read_to_string(installed.join("plugin.json")).unwrap();
            winc_config::plugin::Plugin::parse(&spec, "0.4.0").unwrap()
        };
        let old = parse();
        assert_eq!(old.version, "0.3.10");
        app.state.approve_plugin(id, &old.version, &old.permissions);
        app.config.plugins_active.insert(id.to_owned(), true);
        reload_plugins(&mut app, &root);
        run(&["-C", "repo", "checkout", "-q", "main"]);
        let calls = Arc::new(Mutex::new(0));
        app.set_plugin_remote_head_for_test({
            let calls = calls.clone();
            move |remote| {
                *calls.lock().unwrap() += 1;
                let out = Command::new("git")
                    .args(["ls-remote", remote, "HEAD"])
                    .output()
                    .unwrap();
                assert!(out.status.success());
                Ok(String::from_utf8(out.stdout)
                    .unwrap()
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .into())
            }
        });
        let (now, wall) = (Instant::now(), SystemTime::now() - Duration::from_secs(60));
        let due = app.plugin_update_tick_at(now, wall).unwrap();
        assert_eq!(*calls.lock().unwrap(), 0);
        app.plugin_update_tick_at(due, wall + Duration::from_secs(60));
        assert_eq!(*calls.lock().unwrap(), 1);
        assert_eq!(app.settings.listed.plugin_update_count(), 1);
        app.open_settings();
        app.settings_show_page(SettingsPage::Plugins);
        click_part(
            &mut app,
            SettingsPart::PluginTab(winc_layout::PluginTab::Installed),
        );
        click_part(&mut app, SettingsPart::PluginUpdate(0));
        assert!(app.overlays.alert.is_none());
        let new = parse();
        assert_ne!(old.version, new.version);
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
        let after_reload = *calls.lock().unwrap();
        app.plugin_update_tick_at(
            due + Duration::from_secs(7200),
            wall + Duration::from_secs(7260),
        );
        assert_eq!(*calls.lock().unwrap(), after_reload);
        app.plugin_update_tick_at(
            due + Duration::from_secs(90000),
            wall + Duration::from_secs(90060),
        );
        assert_eq!(*calls.lock().unwrap(), after_reload + 1);
        assert_eq!(app.settings.listed.plugin_update_count(), 0);
        let mut test = Command::new(std::env::var_os("CODESCOPE_PY").unwrap());
        test.arg(std::env::var_os("CODESCOPE_SMOKE").unwrap())
            .arg("--exe")
            .arg(installed.join("codescope.exe"));
        if channel == "colors" {
            test.arg("--editor");
        }
        assert!(test.status().unwrap().success());
        eprintln!(
            "{channel}: ZIP {} to Git {}, enabled, settings, approval, HEAD and runtime OK",
            old.version, new.version
        );
        delete_for_test(&dir).unwrap();
    }
}
