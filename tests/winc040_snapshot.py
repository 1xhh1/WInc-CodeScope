"""Stage only an isolated test copy from a local Winc 0.4.0 checkout."""
import argparse
import os
from pathlib import Path
import subprocess
import tarfile

ROOT = Path(__file__).resolve().parents[1]
DIR = ROOT / "target/winc-040-offscreen"
parser = argparse.ArgumentParser()
parser.add_argument("--source", type=Path, required=True)
parser.add_argument("--exe", type=Path, required=True)
parser.add_argument("--editor-exe", type=Path)
parser.add_argument("--zip", type=Path, help="Test Winc's installer in a disposable directory")
parser.add_argument("--editor-zip", type=Path)
parser.add_argument("--updates", type=Path, help="Fixture made by release_smoke.py --old PREVIOUS --fixture")
parser.add_argument("--bookmarks-only", action="store_true", help="Run just the native bookmark interaction fixture")
parser.add_argument("--image-menu", action="store_true", help="Apply the optional image menu patch to the test host")
args = parser.parse_args()
DIR.mkdir(exist_ok=True, parents=True)
exe = args.exe.resolve(strict=True)
repo = args.source.resolve(strict=True)
commit = subprocess.check_output(["git", "-C", repo, "rev-parse", "HEAD"], text=True).strip()
assert commit == "4b1a55ec1aafa154ffecc3122385d368af5623c8", commit
archive = DIR / "clean.tar"
if not archive.exists():
    subprocess.run(["git", "-C", repo, "archive", "--format=tar", "-o", archive, commit], check=True)
    with tarfile.open(archive) as source:
        source.extractall(DIR, filter="data")
assert (DIR / "VERSION").read_text().strip() == "0.4.0"
src = DIR / "crates/winc-app/src"
snapshot = src / "app/snapshot/settings/plugins/code.rs"
panel = src / "app/plugins/panel.rs"


def include(path, extra):
    marker = "// CodeScope test fixture"
    original = path.read_text(encoding="utf8").split(marker)[0].rstrip()
    updated = original + "\n\n" + marker + "\n" + extra
    if updated != path.read_text(encoding="utf8"):
        path.write_text(updated, encoding="utf8", newline="\n")


include(panel, """
#[cfg(test)]
impl App {
    pub(in crate::app) fn codescope_panel_fixture(&mut self, plugin: &str) {
        self.code_fake_file_page(plugin, "explore", &[]);
        let p = self.plugins.as_mut().unwrap().active.code.get_mut(plugin).unwrap();
        p.pages.last_mut().unwrap().panel = true;
    }
}
""")
# Exercise the unmodified installer in a test-only directory. The second ZIP
# must replace the first, including all runtime assets.
include(src / "app/plugins/install.rs", """
#[cfg(all(test, windows))]
#[test]
fn codescope_040_install_archives() {
    let zip = std::env::var_os("CODESCOPE_INSTALL_ZIP").unwrap();
    let root = std::env::temp_dir().join(format!("codescope-install-{}-{}",
        std::process::id(), std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&root).unwrap();
    for (source, exe, replacing) in [
        (zip, "CODESCOPE_PACKAGE_EXE", false),
        (std::env::var_os("CODESCOPE_INSTALL_EDITOR_ZIP").unwrap(), "CODESCOPE_EDITOR_EXE", true),
    ] {
        let PluginFound::One(prepared) = prepare_source(source.into(), root.clone(), true).unwrap()
            else { panic!("expected a single plugin") };
        assert_eq!(prepared.id, "lh.codescope");
        assert!(prepared.binary.is_none());
        let PluginOperation::Installed { folder, replaced_locally, .. } = install(*prepared).unwrap()
            else { panic!("expected installation") };
        assert_eq!(replaced_locally, replacing);
        assert_eq!(folder.parent().unwrap(), root);
        let exe = PathBuf::from(std::env::var_os(exe).unwrap());
        let reference = exe.parent().unwrap();
        let icons = std::fs::read_dir(reference.join("icons")).unwrap();
        let mut files = vec![PathBuf::from("plugin.json"), PathBuf::from("codescope.exe")];
        for icon in icons {
            files.push(PathBuf::from("icons").join(icon.unwrap().file_name()));
        }
        assert!(files.len() > 2);
        for file in files {
            assert!(std::fs::read(folder.join(&file)).unwrap()
                == std::fs::read(reference.join(&file)).unwrap(), "{file:?}");
        }
    }
    std::fs::remove_dir_all(root).unwrap();
    eprintln!("Verified native ZIP installation, replacement and all runtime icons");
}
""")
# Winc's generic fake host decodes with an empty asset root. Use the same
# icon resolver as its process reader, pointing at the unpacked test plugin.
include(src / "app/plugins/code.rs", """
#[cfg(test)]
impl App {
    pub(in crate::app) fn codescope_message(&mut self, plugin: &str, body: &str) {
        self.code_watch_host();
        let exe = std::path::PathBuf::from(std::env::var_os("CODESCOPE_PACKAGE_EXE").unwrap());
        let icons = nodes::PageIcons::new(exe.parent().unwrap().to_owned());
        if let Some(plugins) = &self.plugins {
            self.code_inbound(plugin, messages::decode_with_icons(body.to_owned(), &plugins.code.source, &icons));
        }
    }
}
""")
include(snapshot, (ROOT / "tests/host/winc040_snapshot.rs").read_text(encoding="utf8"))
out = DIR / ("screens-menu" if args.image_menu else "screens")
out.mkdir(exist_ok=True)
env = dict(os.environ, RUSTUP_TOOLCHAIN=os.environ.get("RUSTUP_TOOLCHAIN","stable"), CODESCOPE_PACKAGE_EXE=str(exe), CODESCOPE_EDITOR_EXE=str(args.editor_exe.resolve(strict=True) if args.editor_exe else exe), CODESCOPE_TEST_PNG=str(out),
           CARGO_TARGET_DIR=str(DIR / "target"), CARGO_PROFILE_TEST_DEBUG="0",
           CARGO_PROFILE_TEST_CODEGEN_UNITS="16", CARGO_BUILD_JOBS="1")
env.pop("CODESCOPE_INSTALL_ZIP", None)
env.pop("CODESCOPE_INSTALL_EDITOR_ZIP", None)
env.pop("CODESCOPE_BASELINE_035", None)
env.pop("CODESCOPE_IMAGE_MENU", None)
if args.zip or args.editor_zip:
    if not (args.zip and args.editor_zip and args.editor_exe):
        parser.error("Provide --zip, --editor-zip and --editor-exe together")
    env["CODESCOPE_INSTALL_ZIP"] = str(args.zip.resolve(strict=True))
    env["CODESCOPE_INSTALL_EDITOR_ZIP"] = str(args.editor_zip.resolve(strict=True))
if args.updates:
    import sys
    import shutil
    fixture = args.updates.resolve(strict=True)
    sys.path.insert(0, str(ROOT / "tools"))
    import distribute as d
    for channel in d.CHANNELS:
        previous = d.manifest(d.git(fixture / channel, "show", "previous:plugins/codescope/plugin.json"), channel)
        package = ROOT / "dist" / d.archive_name(previous, channel)
        d.verify_zip(package)
        shutil.copyfile(package, fixture / f"{channel}.zip")
        assert env.setdefault("CODESCOPE_OLD_VERSION", previous) == previous
        version = d.manifest((fixture / channel / d.PLUGIN / "plugin.json").read_bytes(), channel)
        assert env.setdefault("CODESCOPE_EXPECT_VERSION", version) == version
    from git_https import channels
    # Confirm tests exercise the official transport and version lookup.
    for name in ("git.rs", "updates.rs"):
        path = src / "app/plugins" / name
        official = subprocess.check_output(["git", "-C", repo, "show",
            f"{commit}:{path.relative_to(DIR).as_posix()}"]).decode("utf8")
        assert path.read_text(encoding="utf8") == official, f"Modified Winc transport in {path}"
    env.update(CODESCOPE_PY=sys.executable, CODESCOPE_SMOKE=str(ROOT / "tests/macro_smoke.py"),
               CODESCOPE_UPDATE_FIXTURE=str(fixture))
    include(snapshot.with_name("sources.rs"), (ROOT / "tests/host/winc040_updates.rs").read_text("utf8"))
    with channels(fixture, env) as isolated:
        run = subprocess.run(["cargo", "test", "--locked", "--offline", "-p", "winc-app",
                              "--lib", "codescope_git_upgrade", "--", "--nocapture"],
                             env=isolated, cwd=DIR, check=True, stdout=subprocess.PIPE)
        print(run.stdout.decode("utf8"))
        assert b"1 passed" in run.stdout
    sys.exit(0)
skip = [] if args.zip else ["--skip", "codescope_040_install_archives"]
patch = ROOT / "tests/host/winc040-image-menu.patch"
originals = {}
try:
    if args.image_menu:
        import re
        env["CODESCOPE_IMAGE_MENU"] = "1"
        for filename in re.findall(r"^--- a/(crates/winc-app/src/[\w/]+\.rs)$", patch.read_text("utf8"), re.M):
            path = DIR / filename
            originals[path] = path.read_bytes()
            path.write_text(path.read_text("utf8"), encoding="utf8", newline="\n")
        subprocess.run(["git", "-c", "core.autocrlf=false", "apply", "--no-index",
                        "--directory=" + DIR.relative_to(ROOT).as_posix(), patch], cwd=ROOT, check=True)
    result = subprocess.run(["cargo", "test", "--locked", "--offline", "-p", "winc-app",
                         "--lib", "codescope_040_bookmarks" if args.bookmarks_only else "codescope_040_", "--", "--nocapture","--test-threads=1", *skip],
                        env=env, cwd=DIR, stdout=subprocess.PIPE)
finally:
    for path, data in originals.items():
        path.write_bytes(data)
print(result.stdout.decode("utf-8"))
result.check_returncode()
assert (b"1 passed" if args.bookmarks_only else b"7 passed" if args.zip else b"6 passed") in result.stdout
print("Offscreen frames:", out)
