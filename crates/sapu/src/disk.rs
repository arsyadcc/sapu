//! Browses folders by size. Items can only go to the trash, never be deleted for good.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, h_flex, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use sapu_core::{Engine, Entry};

use crate::ui;

pub struct DiskPane {
    engine: Engine,
    pub folder: PathBuf,
    /// `None` until the folder has been measured. Shared, so that drawing does not copy the list.
    pub entries: Option<Rc<Vec<Entry>>>,
    pub error: Option<SharedString>,
    scan: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    /// Replaced in tests, which must not touch the real trash.
    pub trash: fn(&Path) -> Result<(), String>,
}

impl DiskPane {
    pub fn new(engine: Engine) -> Self {
        DiskPane {
            engine,
            folder: std::env::home_dir().unwrap_or_else(|| PathBuf::from("/")),
            entries: None,
            error: None,
            scan: None,
            scroll: UniformListScrollHandle::new(),
            trash: sapu_core::move_to_trash,
        }
    }

    pub fn load_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.entries.is_none() && self.scan.is_none() {
            self.reload(cx);
        }
    }

    /// Measures the folder. Replacing the task drops the previous scan, which stops its engine.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let fetch = self.engine.analyze(self.folder.clone());
        self.error = None;
        self.scan = Some(cx.spawn(async move |this, cx| {
            let result = fetch.answer().await;
            let _ = this.update(cx, |pane, cx| {
                match result {
                    Ok(analysis) => pane.entries = Some(Rc::new(analysis.entries)),
                    Err(error) => pane.error = Some(error.to_string().into()),
                }
                pane.scan = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn open(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.folder = folder;
        self.entries = None;
        self.scroll = UniformListScrollHandle::new();
        self.reload(cx);
    }

    fn up(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.folder.parent() {
            self.open(parent.to_path_buf(), cx);
        }
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = answer.await;
            let _ = this.update(cx, |pane, cx| match chosen {
                Ok(Ok(Some(paths))) => {
                    if let Some(folder) = paths.into_iter().next() {
                        pane.open(folder, cx);
                    }
                }
                Ok(Err(error)) => {
                    pane.error = Some(format!("The folder picker could not open: {error}").into());
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    pub fn confirm_trash(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.engine.os().trash_name();
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Move “{}” to the {place}?", entry.name),
            Some(&format!("You can restore it from the {place} later.")),
            &[PromptButton::new(format!("Move to {place}")), PromptButton::cancel("Cancel")],
            cx,
        );
        let trash = self.trash;
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let path = PathBuf::from(&entry.path);
            let result = cx.background_spawn(async move { trash(&path) }).await;
            let _ = this.update(cx, |pane, cx| {
                match (result, &mut pane.entries) {
                    (Ok(()), Some(entries)) => {
                        Rc::make_mut(entries).retain(|other| other.path != entry.path);
                    }
                    (Ok(()), None) => {}
                    (Err(error), _) => {
                        pane.error = Some(format!("“{}” could not be moved: {error}", entry.name).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn detail(&self) -> SharedString {
        let home = std::env::home_dir().unwrap_or_default();
        match self.folder.strip_prefix(&home) {
            Ok(rest) if rest.as_os_str().is_empty() => "Home folder".into(),
            Ok(rest) => Path::new("~").join(rest).display().to_string().into(),
            Err(_) => self.folder.display().to_string().into(),
        }
    }

    fn row(&self, index: usize, entry: &Entry, largest: u64, cx: &mut Context<Self>) -> AnyElement {
        let os = self.engine.os();
        let pane = cx.weak_entity();
        let (icon, color) = if entry.is_dir {
            (IconName::Folder, cx.theme().primary)
        } else {
            (IconName::File, cx.theme().muted_foreground)
        };
        let size = os.format_bytes(entry.size);
        let row = h_flex()
            .id(("entry", index))
            .role(Role::ListItem)
            .aria_label(format!("{}, {size}", entry.name))
            .test_support()
            .h_11()
            .mx_4()
            .px_2()
            .gap_3()
            .rounded(cx.theme().radius)
            .text_sm()
            .hover(|this| this.bg(cx.theme().list_hover))
            .child(Icon::new(icon).size_4().flex_none().text_color(color))
            .child(
                v_flex().flex_1().min_w_0().gap_1().child(div().truncate().child(entry.name.clone())).child(
                    ui::meter(entry.size as f64 / largest.max(1) as f64, cx.theme().primary.opacity(0.5), cx),
                ),
            )
            .child(div().w_24().flex_none().text_right().text_color(cx.theme().muted_foreground).child(size))
            .when(entry.is_dir, |this| {
                let path = PathBuf::from(&entry.path);
                this.on_click(cx.listener(move |pane, event: &ClickEvent, _, cx| {
                    if event.click_count() == 2 {
                        pane.open(path.clone(), cx);
                    }
                }))
            });
        let entry = entry.clone();
        row.context_menu(move |menu, _, _| {
            let path = PathBuf::from(&entry.path);
            let (open, reveal) = (path.clone(), path);
            let (opener, trasher, entry) = (pane.clone(), pane.clone(), entry.clone());
            menu.when(entry.is_dir, |menu| {
                menu.item(PopupMenuItem::new("Open").on_click(move |_, _, cx| {
                    let _ = opener.update(cx, |pane, cx| pane.open(open.clone(), cx));
                }))
            })
            .item(PopupMenuItem::new(os.reveal_label()).on_click(move |_, _, cx| cx.reveal_path(&reveal)))
            .separator()
            .item(PopupMenuItem::new(format!("Move to {}…", os.trash_name())).on_click(
                move |_, window, cx| {
                    let entry = entry.clone();
                    let _ = trasher.update(cx, |pane, cx| pane.confirm_trash(entry, window, cx));
                },
            ))
        })
        .into_any_element()
    }
}

impl Render for DiskPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actions = h_flex()
            .gap_2()
            .when(self.scan.is_some(), |this| this.child(Spinner::new()))
            .child(
                Button::new("up")
                    .icon(Icon::new(IconName::ChevronLeft))
                    .label("Up")
                    .disabled(self.folder.parent().is_none())
                    .on_click(cx.listener(|pane, _, _, cx| pane.up(cx))),
            )
            .child(
                Button::new("choose")
                    .label("Choose Folder…")
                    .on_click(cx.listener(|pane, _, _, cx| pane.choose(cx))),
            );
        let body = match &self.entries {
            Some(entries) if entries.is_empty() => {
                ui::message(IconName::Folder, "This folder is empty", "", None, cx).into_any_element()
            }
            Some(entries) => {
                let list = uniform_list(
                    "entries",
                    entries.len(),
                    cx.processor(|pane, range: Range<usize>, _, cx| {
                        let Some(entries) = pane.entries.clone() else { return Vec::new() };
                        let largest = entries.iter().map(|entry| entry.size).max().unwrap_or(1);
                        entries[range.clone()]
                            .iter()
                            .zip(range)
                            .map(|(entry, index)| pane.row(index, entry, largest, cx))
                            .collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full();
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(list)
                    .vertical_scrollbar(&self.scroll)
                    .into_any_element()
            }
            None if self.error.is_some() => div().into_any_element(),
            None => {
                ui::message(IconName::ChartPie, "Measuring…", "Large folders can take a while.", None, cx)
                    .into_any_element()
            }
        };
        v_flex()
            .size_full()
            .child(ui::header("Disk Usage", self.detail(), actions, cx))
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    h_flex()
                        .mx_6()
                        .mb_3()
                        .gap_2()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(Icon::new(IconName::TriangleAlert).size_4().flex_none())
                        .child(div().min_w_0().child(error)),
                )
            })
            .child(body)
    }
}
