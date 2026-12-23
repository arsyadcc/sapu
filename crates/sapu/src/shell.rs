//! The window: title bar, sidebar, and the selected pane.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Icon, Theme, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use sapu_core::Engine;

use crate::clean::CleanPane;
use crate::disk::DiskPane;
use crate::status::StatusPane;

actions!(sapu, [ShowStatus, ShowClean, ShowDisk, Refresh, About, Quit]);

/// How long quitting waits for the engine to finish its current step.
const QUIT_PATIENCE: Duration = Duration::from_secs(4);

const ABOUT: &str = "A free, open-source system cleaner, licensed under GPL-3.0.\n\n\
    Its cleanup engine is Mole by tw93 and contributors (github.com/tw93/Mole), also GPL-3.0. \
    Sapu is not affiliated with or endorsed by the Mole project.\n\n\
    Built with GPUI, GPUI Kit and Lucide icons.\n\n\
    github.com/arsyadcc/sapu";

/// Registers shortcuts and menus. Call once, before opening the window.
pub fn init(cx: &mut App) {
    let shortcuts: [(&str, Box<dyn Action>); 5] = [
        ("1", Box::new(ShowStatus)),
        ("2", Box::new(ShowClean)),
        ("3", Box::new(ShowDisk)),
        ("r", Box::new(Refresh)),
        ("q", Box::new(Quit)),
    ];
    let bindings = shortcuts.map(|(key, action)| {
        // "secondary" is Command on macOS and Control elsewhere; only `load` understands it.
        KeyBinding::load(&format!("secondary-{key}"), action, None, false, None, cx)
            .expect("the shortcuts above are valid")
    });
    cx.bind_keys(bindings);
    cx.set_menus([
        Menu::new("Sapu").items([
            MenuItem::action("About Sapu", About),
            MenuItem::separator(),
            MenuItem::action("Quit Sapu", Quit),
        ]),
        Menu::new("View").items([
            MenuItem::action("Status", ShowStatus),
            MenuItem::action("Clean", ShowClean),
            MenuItem::action("Disk Usage", ShowDisk),
            MenuItem::separator(),
            MenuItem::action("Refresh", Refresh),
        ]),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Status,
    Clean,
    Disk,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Status, Tab::Clean, Tab::Disk];

    fn id(self) -> &'static str {
        match self {
            Tab::Status => "nav-status",
            Tab::Clean => "nav-clean",
            Tab::Disk => "nav-disk",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Tab::Status => "Status",
            Tab::Clean => "Clean",
            Tab::Disk => "Disk Usage",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Tab::Status => IconName::Gauge,
            Tab::Clean => IconName::BrushCleaning,
            Tab::Disk => IconName::ChartPie,
        }
    }
}

pub struct Shell {
    pub tab: Tab,
    pub status: Entity<StatusPane>,
    pub clean: Entity<CleanPane>,
    pub disk: Entity<DiskPane>,
    focus: FocusHandle,
    /// Set once the user has agreed to quit; the window closes when the engine is done.
    quitting: bool,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(engine: Engine, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let status = cx.new(|cx| StatusPane::new(engine.clone(), cx));
        let clean = cx.new(|_| CleanPane::new(engine.clone()));
        let disk = cx.new(|_| DiskPane::new(engine.clone()));
        let focus = cx.focus_handle();
        focus.focus(window, cx);

        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |shell, cx| shell.may_quit(window, cx)).unwrap_or(true)
        });
        let subscriptions = vec![
            cx.observe_window_appearance(window, |_, window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
            }),
            cx.observe_window_activation(window, |shell, window, cx| {
                let active = window.is_window_active();
                shell.status.update(cx, |pane, cx| pane.set_window_active(active, cx));
            }),
            // Every way of quitting ends here, also those that never ask, such as logging out.
            cx.on_app_quit(move |_, _| {
                engine.stop_all(QUIT_PATIENCE);
                async {}
            }),
        ];
        Shell { tab: Tab::Status, status, clean, disk, focus, quitting: false, _subscriptions: subscriptions }
    }

    pub fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.status.update(cx, |pane, cx| pane.set_visible(tab == Tab::Status, cx));
        if tab == Tab::Disk {
            self.disk.update(cx, |pane, cx| pane.load_if_needed(cx));
        }
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Status => self.status.update(cx, |pane, cx| pane.refresh(cx)),
            Tab::Clean => self.clean.update(cx, |pane, cx| pane.scan(cx)),
            Tab::Disk => self.disk.update(cx, |pane, cx| pane.reload(cx)),
        }
    }

    /// Whether the window may close now. While files are being deleted this asks first, and then
    /// quits only once the engine has really exited.
    pub fn may_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.clean.read(cx).is_cleaning() {
            return true;
        }
        if self.quitting {
            return false;
        }
        self.quitting = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            "Stop cleaning and quit?",
            Some("Files that were already removed stay removed."),
            &[PromptButton::new("Stop and Quit"), PromptButton::cancel("Cancel")],
            cx,
        );
        cx.spawn(async move |shell, cx| {
            if answer.await != Ok(0) {
                return shell.update(cx, |shell, _| shell.quitting = false);
            }
            let idle = shell.update(cx, |shell, cx| {
                shell.clean.update(cx, |pane, cx| {
                    pane.stop(cx);
                    pane.when_idle()
                })
            })?;
            // Fails when the pane is already idle, which is just as good.
            let _ = idle.recv().await;
            cx.update(|cx| cx.quit());
            Ok(())
        })
        .detach();
        false
    }

    fn nav_item(&self, tab: Tab, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.tab == tab;
        h_flex()
            .id(tab.id())
            .role(Role::Tab)
            .aria_label(tab.title())
            .aria_selected(selected)
            .test_support()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded(cx.theme().radius)
            .text_sm()
            .cursor_pointer()
            .map(|this| {
                if selected {
                    this.bg(cx.theme().sidebar_accent)
                        .text_color(cx.theme().sidebar_accent_foreground)
                        .font_weight(FontWeight::MEDIUM)
                } else {
                    this.hover(|this| this.bg(cx.theme().sidebar_accent.opacity(0.5)))
                }
            })
            .child(Icon::new(tab.icon()).size_4())
            .child(tab.title())
            .on_click(cx.listener(move |shell, _, _, cx| shell.show(tab, cx)))
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = match self.tab {
            Tab::Status => self.status.clone().into_any_element(),
            Tab::Clean => self.clean.clone().into_any_element(),
            Tab::Disk => self.disk.clone().into_any_element(),
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .track_focus(&self.focus)
            .on_action(cx.listener(|shell, _: &ShowStatus, _, cx| shell.show(Tab::Status, cx)))
            .on_action(cx.listener(|shell, _: &ShowClean, _, cx| shell.show(Tab::Clean, cx)))
            .on_action(cx.listener(|shell, _: &ShowDisk, _, cx| shell.show(Tab::Disk, cx)))
            .on_action(cx.listener(|shell, _: &Refresh, _, cx| shell.refresh(cx)))
            .on_action(cx.listener(|_, _: &About, window, cx| {
                let title = concat!("Sapu ", env!("CARGO_PKG_VERSION"));
                drop(window.prompt(PromptLevel::Info, title, Some(ABOUT), &["OK"], cx));
            }))
            .on_action(cx.listener(|shell, _: &Quit, window, cx| {
                if shell.may_quit(window, cx) {
                    cx.quit();
                }
            }))
            .child(TitleBar::new())
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(
                        v_flex()
                            .flex_none()
                            .w(px(196.))
                            .p_2()
                            .gap_0p5()
                            .bg(cx.theme().sidebar)
                            .border_r_1()
                            .border_color(cx.theme().sidebar_border)
                            .children(Tab::ALL.map(|tab| self.nav_item(tab, cx).into_any_element())),
                    )
                    .child(v_flex().flex_1().min_w_0().pt_5().child(pane)),
            )
            .when(cfg!(test), |this| this.font_family("Helvetica"))
    }
}
