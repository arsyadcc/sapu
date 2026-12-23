//! Health, load, disks, battery and the busiest processes.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Icon, h_flex, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use sapu_core::{Engine, Status};

use crate::ui;

const INTERVAL: Duration = Duration::from_secs(10);

pub struct StatusPane {
    engine: Engine,
    pub status: Option<Status>,
    pub error: Option<SharedString>,
    visible: bool,
    window_active: bool,
    /// Reads the status over and over; `None` while the pane is hidden.
    polling: Option<Task<()>>,
}

impl StatusPane {
    pub fn new(engine: Engine, cx: &mut Context<Self>) -> Self {
        let mut pane = StatusPane {
            engine,
            status: None,
            error: None,
            visible: true,
            window_active: true,
            polling: None,
        };
        pane.refresh(cx);
        pane
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.polling = None;
            if visible {
                self.refresh(cx);
            }
        }
    }

    /// Pauses the polling in the background. The first reading always completes.
    pub fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        let resumed = active && !self.window_active;
        self.window_active = active;
        if resumed && self.visible && self.status.is_some() {
            self.refresh(cx);
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.polling = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(fetch) = this.update(cx, |pane, _| pane.engine.status()) else { return };
                let result = fetch.answer().await;
                let updated = this.update(cx, |pane, cx| {
                    match result {
                        Ok(status) => {
                            pane.status = Some(status);
                            pane.error = None;
                        }
                        // One failed reading is no reason to take the last good one away.
                        Err(error) if pane.status.is_none() => pane.error = Some(error.to_string().into()),
                        Err(_) => {}
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
                loop {
                    cx.background_executor().timer(INTERVAL).await;
                    match this.read_with(cx, |pane, _| pane.window_active) {
                        Ok(true) => break,
                        Ok(false) => {}
                        Err(_) => return,
                    }
                }
            }
        }));
    }

    fn content(&self, status: &Status, cx: &App) -> impl IntoElement {
        let os = self.engine.os();
        let bytes = |value| os.format_bytes(value);
        let hardware = status.hardware.clone().unwrap_or_default();
        let name = hardware.model.or(status.host.clone()).unwrap_or("This computer".into());
        let machine = join([hardware.cpu_model, hardware.total_ram, hardware.os_version]);

        let mut metrics = Vec::new();
        if let Some(cpu) = &status.cpu {
            let caption = cpu.load1.map(|load| format!("Load {load:.1}")).unwrap_or_default();
            metrics.push(metric(IconName::Cpu, "CPU".into(), cpu.usage, true, caption, cx));
        }
        if let Some(memory) = &status.memory {
            let used = format!("{} of {}", bytes(memory.used), bytes(memory.total));
            let pressure = memory.pressure.clone().filter(|p| !p.is_empty()).map(|p| format!("{p} pressure"));
            let caption = join([Some(used), pressure]);
            metrics.push(metric(
                IconName::MemoryStick,
                "Memory".into(),
                memory.used_percent,
                true,
                caption,
                cx,
            ));
        }
        for disk in status.disks.iter().filter(|disk| os.shows_disk(disk)) {
            let free = bytes(disk.total.saturating_sub(disk.used));
            let caption = format!("{free} free of {}", bytes(disk.total));
            metrics.push(metric(
                IconName::HardDrive,
                os.disk_name(disk),
                disk.used_percent,
                true,
                caption,
                cx,
            ));
        }
        if let Some(battery) = status.batteries.first() {
            let cycles = battery.cycle_count.filter(|c| *c > 0).map(|c| format!("{c} cycles"));
            let caption = join([battery.status.clone(), cycles, battery.health.clone()]);
            metrics.push(metric(
                IconName::BatteryMedium,
                "Battery".into(),
                battery.percent,
                false,
                caption,
                cx,
            ));
        }

        v_flex()
            .gap_4()
            .px_6()
            .pb_6()
            .child(
                ui::card(cx)
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .p_4()
                    .gap_4()
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).truncate().child(name))
                            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(machine)),
                    )
                    .when_some(status.health_score, |this, score| {
                        let color = match score {
                            80.. => cx.theme().success,
                            60.. => cx.theme().warning,
                            _ => cx.theme().danger,
                        };
                        this.child(
                            v_flex()
                                .flex_none()
                                .items_end()
                                .child(
                                    div()
                                        .text_3xl()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(color)
                                        .child(score.to_string()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(status.health_score_msg.clone().unwrap_or("Health".into())),
                                ),
                        )
                    }),
            )
            .child(div().flex().flex_wrap().gap_4().children(metrics))
            .when(!status.top_processes.is_empty(), |this| {
                let row = |name: String, cpu: String, memory: String| {
                    h_flex()
                        .py_1p5()
                        .gap_4()
                        .text_sm()
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .child(div().w_20().text_right().child(cpu))
                        .child(div().w_24().text_right().child(memory))
                };
                this.child(
                    ui::card(cx)
                        .p_4()
                        .child(
                            row("Top processes".into(), "CPU".into(), "Memory".into())
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .children(status.top_processes.iter().map(|process| {
                            let memory = process.memory_bytes.map(bytes).unwrap_or_default();
                            row(process.name.clone(), format!("{:.1}%", process.cpu), memory)
                                .border_t_1()
                                .border_color(cx.theme().border)
                        })),
                )
            })
    }
}

fn join<const N: usize>(parts: [Option<String>; N]) -> String {
    parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// A card with a percentage. `high_is_bad` colors a nearly full disk, but not a full battery.
fn metric(
    icon: IconName,
    title: String,
    percent: f64,
    high_is_bad: bool,
    caption: String,
    cx: &App,
) -> AnyElement {
    let color = match percent {
        90.0.. if high_is_bad => cx.theme().danger,
        75.0.. if high_is_bad => cx.theme().warning,
        _ => cx.theme().primary,
    };
    ui::card(cx)
        .flex_1()
        .min_w(px(260.))
        .p_4()
        .gap_3()
        .child(
            h_flex()
                .gap_2()
                .child(Icon::new(icon).size_4().text_color(cx.theme().muted_foreground))
                .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(title))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{percent:.0}%"))),
        )
        .child(ui::meter(percent / 100., color, cx))
        .child(div().text_sm().text_color(cx.theme().muted_foreground).truncate().child(caption))
        .into_any_element()
}

impl Render for StatusPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let uptime = self.status.as_ref().and_then(|s| s.uptime.clone());
        let detail = match (uptime, &self.error) {
            (Some(uptime), _) => format!("Up {uptime}"),
            (None, Some(_)) => "Unavailable".into(),
            (None, None) if self.status.is_none() => "Reading…".into(),
            _ => String::new(),
        };
        let body = match (&self.status, &self.error) {
            (Some(status), _) => div()
                .flex_1()
                .min_h_0()
                .child(self.content(status, cx))
                .overflow_y_scrollbar()
                .into_any_element(),
            (None, Some(error)) => {
                ui::message(IconName::TriangleAlert, "Couldn't read the status", error, None, cx)
                    .into_any_element()
            }
            (None, None) => {
                v_flex().flex_1().items_center().justify_center().child(Spinner::new()).into_any_element()
            }
        };
        v_flex().size_full().child(ui::header("Status", detail.into(), div(), cx)).child(body)
    }
}
