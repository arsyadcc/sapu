//! Drives the real window with a stand-in engine. Nothing here runs the real engine or touches
//! the real trash.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, base::Root, px, size};
use sapu_core::{Engine, Os};

use crate::clean::Phase;
use crate::shell::{self, Shell, Tab};

const PREVIEW: &str = r#"if [[ "$2" == --dry-run ]]; then
    echo '➤ Caches'; echo '  ○ One · 1MB dry'; echo '====='; echo 'Dry run'; echo 'Potential space: 1MB'; echo '====='
    exit
fi"#;

struct App {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    folder: PathBuf,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl App {
    /// Opens the window on an engine that answers `status` and runs `script` for everything else.
    fn open(name: &str, script: &str, cx: &mut TestAppContext) -> App {
        let folder = std::env::temp_dir().join(format!("sapu-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("mole");
        let status = r#"{"host":"Test Box","uptime":"3d","cpu":{"usage":12.0},"disks":null}"#;
        let script = format!(
            "#!/bin/bash\ncd '{}'\nif [[ $1 == status ]]; then echo '{status}'; exit; fi\n{script}\n",
            folder.display()
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();

        // The engine runs on real threads, which the test scheduler does not know about.
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            shell::init(cx);
            Theme::sync_system_appearance(None, cx);
        });
        let engine = Engine::new(folder.clone(), Os::CURRENT);
        let mut content = None;
        let window = cx.open_window(size(px(980.), px(660.)), |window, cx| {
            let view = cx.new(|cx| Shell::new(engine, window, cx));
            content = Some(view.clone());
            Root::new(view, window, cx)
        });
        App { window: window.into(), shell: content.unwrap(), folder }
    }

    fn click(&self, id: &'static str, cx: &mut TestAppContext) {
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn shows(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn detail(&self, cx: &mut TestAppContext) -> String {
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.find("detail").label().unwrap_or_default().to_string()
        })
        .unwrap()
    }

    fn phase(&self, cx: &mut TestAppContext) -> Phase {
        self.shell.read_with(cx, |shell, cx| shell.clean.read(cx).phase.clone())
    }

    /// Lets real time pass until `check` holds.
    fn wait(&self, what: &str, cx: &mut TestAppContext, check: impl Fn(&Self, &mut TestAppContext) -> bool) {
        for _ in 0..1000 {
            cx.run_until_parked();
            if check(self, cx) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for: {what}");
    }

    fn preview(&self, cx: &mut TestAppContext) {
        self.click("nav-clean", cx);
        self.click("scan", cx);
        self.wait("the preview", cx, |app, cx| app.phase(cx) == Phase::Previewed);
    }
}

#[gpui_kit::test]
fn shows_the_status_and_switches_tabs(cx: &mut TestAppContext) {
    let app = App::open("status", r#"echo '{"path":"/","entries":[]}'"#, cx);
    app.wait("the status", cx, |app, cx| app.detail(cx) == "Up 3d");
    app.click("nav-disk", cx);
    assert_eq!(app.shell.read_with(cx, |shell, _| shell.tab), Tab::Disk);
    app.wait("the folder", cx, |app, cx| {
        app.shell.read_with(cx, |shell, cx| shell.disk.read(cx).entries.is_some())
    });
    cx.update_window(app.window, |_, window, cx| window.press("secondary-2", cx)).unwrap();
    assert_eq!(app.shell.read_with(cx, |shell, _| shell.tab), Tab::Clean);
}

#[gpui_kit::test]
fn cleans_only_after_a_preview_and_a_yes(cx: &mut TestAppContext) {
    let app =
        App::open("confirm", &format!("{PREVIEW}\ntouch cleaned; echo '➤ Caches'; echo '  ✓ One · 1MB'"), cx);
    app.click("nav-clean", cx);
    assert!(!app.shows("clean", cx), "Clean must not be offered before a preview");
    app.preview(cx);
    assert_eq!(app.detail(cx), "Preview, nothing deleted yet · Potential space: 1MB");

    app.click("clean", cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(app.phase(cx), Phase::Previewed);
    assert!(!app.folder.join("cleaned").exists());

    app.click("clean", cx);
    cx.simulate_prompt_answer("Clean");
    app.wait("the clean", cx, |app, cx| app.phase(cx) == Phase::Finished);
    assert!(app.folder.join("cleaned").exists());
    assert!(!app.shows("clean", cx), "a finished clean needs a new preview");
}

#[gpui_kit::test]
fn a_preview_without_items_offers_nothing_to_clean(cx: &mut TestAppContext) {
    let app = App::open("empty", "echo '➤ Caches'; echo '  ○ One · would skip (whitelist)'", cx);
    app.preview(cx);
    assert!(!app.shows("clean", cx));
}

#[gpui_kit::test]
fn a_stopped_preview_is_thrown_away(cx: &mut TestAppContext) {
    let app = App::open("stop-scan", "echo '➤ Caches'; echo '  ○ One · 1MB dry'; exec sleep 30", cx);
    app.click("nav-clean", cx);
    app.click("scan", cx);
    app.wait("the first item", cx, |app, cx| {
        app.shell.read_with(cx, |shell, cx| shell.clean.read(cx).report.item_count() == 1)
    });
    app.click("stop", cx);
    app.wait("the stop", cx, |app, cx| app.phase(cx) == Phase::Idle);
    assert!(!app.shows("clean", cx));
    assert_eq!(app.shell.read_with(cx, |shell, cx| shell.clean.read(cx).report.item_count()), 0);
}

#[gpui_kit::test]
fn stopping_a_clean_waits_for_the_engine(cx: &mut TestAppContext) {
    let script = format!("{PREVIEW}\ntrap 'sleep 0.4; touch exited; exit 0' TERM; echo '➤ Caches'; sleep 30");
    let app = App::open("stop-clean", &script, cx);
    app.preview(cx);
    app.click("clean", cx);
    cx.simulate_prompt_answer("Clean");
    app.wait("the engine", cx, |app, cx| {
        app.shell.read_with(cx, |shell, cx| !shell.clean.read(cx).report.sections.is_empty())
    });
    app.click("stop", cx);
    assert_eq!(app.detail(cx), "Stopping…");
    assert_eq!(app.phase(cx), Phase::Cleaning);
    app.wait("the stop", cx, |app, cx| app.phase(cx) == Phase::Stopped);
    assert!(app.folder.join("exited").exists());
}

#[gpui_kit::test]
fn leaving_the_tab_does_not_interrupt_a_clean(cx: &mut TestAppContext) {
    let app = App::open("tabs", &format!("{PREVIEW}\nsleep 0.3; touch cleaned"), cx);
    app.preview(cx);
    app.click("clean", cx);
    cx.simulate_prompt_answer("Clean");
    cx.run_until_parked();
    app.click("nav-status", cx);
    app.wait("the clean", cx, |app, cx| app.phase(cx) == Phase::Finished);
    assert!(app.folder.join("cleaned").exists());
}

#[gpui_kit::test]
fn quitting_during_a_clean_asks_first(cx: &mut TestAppContext) {
    let app = App::open("quit", &format!("{PREVIEW}\necho '➤ Caches'; exec sleep 30"), cx);
    let may_quit = |cx: &mut TestAppContext| {
        cx.update_window(app.window, |_, window, cx| {
            app.shell.update(cx, |shell, cx| shell.may_quit(window, cx))
        })
        .unwrap()
    };
    assert!(may_quit(cx));
    app.preview(cx);
    app.click("clean", cx);
    cx.simulate_prompt_answer("Clean");
    cx.run_until_parked();
    assert!(!may_quit(cx));
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(app.phase(cx), Phase::Cleaning);
    assert!(!may_quit(cx));
    cx.simulate_prompt_answer("Stop and Quit");
    app.wait("the stop", cx, |app, cx| app.phase(cx) == Phase::Stopped);
}

#[gpui_kit::test]
fn moves_to_the_trash_only_after_a_yes(cx: &mut TestAppContext) {
    static TRASHED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let entries = r#"[{"name":"Big","path":"/x/Big","size":900,"is_dir":true},
        {"name":"small","path":"/x/small","size":10,"is_dir":false}]"#;
    let app = App::open("trash", &format!("echo '{{\"path\":\"/x\",\"entries\":{entries}}}'"), cx);
    app.click("nav-disk", cx);
    let disk = app.shell.read_with(cx, |shell, _| shell.disk.clone());
    app.wait("the folder", cx, |_, cx| disk.read_with(cx, |disk, _| disk.entries.is_some()));
    let ask = |cx: &mut TestAppContext| {
        cx.update_window(app.window, |_, window, cx| {
            disk.update(cx, |disk, cx| {
                disk.trash = |path| {
                    TRASHED.lock().unwrap().push(path.into());
                    Ok(())
                };
                let entry = disk.entries.as_ref().unwrap()[1].clone();
                disk.confirm_trash(entry, window, cx);
            })
        })
        .unwrap();
    };
    ask(cx);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(TRASHED.lock().unwrap().is_empty());
    ask(cx);
    cx.simulate_prompt_answer("Move to Trash");
    app.wait("the move", cx, |_, cx| {
        disk.read_with(cx, |disk, _| disk.entries.as_ref().is_some_and(|entries| entries.len() == 1))
    });
    assert_eq!(*TRASHED.lock().unwrap(), [PathBuf::from("/x/small")]);
}

#[gpui_kit::test]
fn opens_a_folder_with_a_double_click(cx: &mut TestAppContext) {
    let entries = r#"[{"name":"Big","path":"/x/Big","size":900,"is_dir":true}]"#;
    let app = App::open("open", &format!("echo '{{\"path\":\"/x\",\"entries\":{entries}}}'"), cx);
    app.click("nav-disk", cx);
    let disk = app.shell.read_with(cx, |shell, _| shell.disk.clone());
    app.wait("the folder", cx, |_, cx| disk.read_with(cx, |disk, _| disk.entries.is_some()));
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.double_click(("entry", 0usize), cx);
    })
    .unwrap();
    assert_eq!(disk.read_with(cx, |disk, _| disk.folder.clone()), PathBuf::from("/x/Big"));
    app.wait("the scan", cx, |_, cx| disk.read_with(cx, |disk, _| disk.entries.is_some()));
}
