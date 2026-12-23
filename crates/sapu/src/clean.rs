//! Previews what the engine would remove, then removes it once the user confirms.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, h_flex, scroll::ScrollableElement, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use sapu_core::{CleanReport, Engine, Error, Event, Kind, Line, Stopper};

use crate::ui;

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Scanning,
    Previewed,
    Cleaning,
    Finished,
    Stopped,
    Failed(SharedString),
}

pub struct CleanPane {
    engine: Engine,
    pub phase: Phase,
    pub report: CleanReport,
    /// Stop was requested, but the engine is still finishing its current step.
    pub stopping: bool,
    stopper: Option<Stopper>,
    job: Option<Task<()>>,
    /// Closed when the engine exits, which wakes everyone who waits in [`CleanPane::when_idle`].
    idle: Option<(async_channel::Sender<()>, async_channel::Receiver<()>)>,
}

impl CleanPane {
    pub fn new(engine: Engine) -> Self {
        CleanPane {
            engine,
            phase: Phase::Idle,
            report: CleanReport::default(),
            stopping: false,
            stopper: None,
            job: None,
            idle: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.phase, Phase::Scanning | Phase::Cleaning)
    }

    pub fn is_cleaning(&self) -> bool {
        self.phase == Phase::Cleaning
    }

    /// A channel that closes once the engine has exited.
    pub fn when_idle(&self) -> async_channel::Receiver<()> {
        self.idle.as_ref().map(|(_, idle)| idle.clone()).unwrap_or_else(|| async_channel::bounded(1).1)
    }

    pub fn scan(&mut self, cx: &mut Context<Self>) {
        self.start(Phase::Scanning, cx);
    }

    /// Asks the engine to stop. The pane stays busy until the engine has really exited.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(stopper) = &self.stopper {
            stopper.stop();
            self.stopping = true;
            cx.notify();
        }
    }

    /// Nothing is deleted without a finished preview and an explicit yes.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::Previewed {
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            "Clean everything in this preview?",
            Some(
                "Apps rebuild their caches and logs as needed. \
                 Large items listed for reference are left untouched.",
            ),
            &[PromptButton::new("Clean"), PromptButton::cancel("Cancel")],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |pane, cx| {
                    if pane.phase == Phase::Previewed {
                        pane.start(Phase::Cleaning, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn start(&mut self, phase: Phase, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let run = if phase == Phase::Cleaning { self.engine.clean() } else { self.engine.preview() };
        self.report = CleanReport::default();
        cx.notify();
        let run = match run {
            Ok(run) => run,
            Err(error) => {
                self.phase = Phase::Failed(error.to_string().into());
                return;
            }
        };
        self.phase = phase;
        self.stopper = Some(run.stopper());
        self.idle = Some(async_channel::bounded(1));
        self.job = Some(cx.spawn(async move |this, cx| {
            while let Some(event) = run.next().await {
                if this.update(cx, |pane, cx| pane.receive(event, cx)).is_err() {
                    return;
                }
            }
        }));
    }

    fn receive(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Line(line) => self.report.consume(&line),
            Event::Finished(result) => {
                self.phase = match (result, self.is_cleaning()) {
                    (Ok(()), true) => Phase::Finished,
                    (Ok(()), false) => Phase::Previewed,
                    (Err(Error::Stopped), true) => Phase::Stopped,
                    (Err(Error::Stopped), false) => {
                        // A partial preview must never be offered for cleaning.
                        self.report = CleanReport::default();
                        Phase::Idle
                    }
                    (Err(error), _) => Phase::Failed(error.to_string().into()),
                };
                self.stopping = false;
                self.stopper = None;
                self.idle = None;
            }
        }
        cx.notify();
    }

    fn detail(&self) -> SharedString {
        if self.stopping {
            return "Stopping…".into();
        }
        let state = match &self.phase {
            Phase::Idle => return "Caches, logs and leftovers".into(),
            Phase::Scanning => return "Scanning…".into(),
            Phase::Cleaning => return "Cleaning…".into(),
            Phase::Stopped => return "Stopped. What was already removed is listed below.".into(),
            Phase::Failed(_) => return "Failed".into(),
            Phase::Previewed => "Preview, nothing deleted yet",
            Phase::Finished => "Done",
        };
        // The first summary line repeats the state in the engine's words.
        let summary = self.report.summary.iter().skip(1).filter(|l| !l.starts_with("Detailed file list"));
        std::iter::once(state).chain(summary.map(String::as_str)).collect::<Vec<_>>().join(" · ").into()
    }

    fn actions(&self, cx: &mut Context<Self>) -> Div {
        let row = h_flex().gap_2();
        if self.is_busy() {
            return row.child(Spinner::new()).child(
                Button::new("stop")
                    .label("Stop")
                    .disabled(self.stopping)
                    .on_click(cx.listener(|pane, _, _, cx| pane.stop(cx))),
            );
        }
        if self.phase == Phase::Idle {
            return row;
        }
        row.child(
            Button::new("scan").label("Scan Again").on_click(cx.listener(|pane, _, _, cx| pane.scan(cx))),
        )
        .when(self.phase == Phase::Previewed && self.report.item_count() > 0, |this| {
            this.child(
                Button::new("clean")
                    .primary()
                    .label("Clean…")
                    .on_click(cx.listener(|pane, _, window, cx| pane.confirm(window, cx))),
            )
        })
    }

    fn list(&self, cx: &App) -> impl IntoElement {
        v_flex()
            .gap_4()
            .px_6()
            .pb_6()
            .children(self.report.notes.iter().map(|note| {
                h_flex()
                    .gap_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::Info).size_4())
                    .child(note.clone())
            }))
            .children(self.report.sections.iter().filter(|s| !s.lines.is_empty()).map(|section| {
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .px_1()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().muted_foreground)
                            .child(section.title.clone()),
                    )
                    .child(ui::card(cx).children(
                        section.lines.iter().enumerate().map(|(index, line)| row(line, index > 0, cx)),
                    ))
            }))
    }
}

fn row(line: &Line, divided: bool, cx: &App) -> impl IntoElement {
    let (icon, color) = match line.kind {
        Kind::Item => (IconName::Circle, cx.theme().primary),
        Kind::Done => (IconName::CircleCheck, cx.theme().success),
        Kind::Note => (IconName::CircleAlert, cx.theme().warning),
        Kind::Hint => (IconName::Info, cx.theme().muted_foreground),
        Kind::Failure => (IconName::CircleX, cx.theme().danger),
    };
    h_flex()
        .px_3()
        .py_2()
        .gap_3()
        .text_sm()
        .when(divided, |this| this.border_t_1().border_color(cx.theme().border))
        .child(Icon::new(icon).size_4().flex_none().text_color(color))
        .child(div().flex_1().min_w_0().truncate().child(line.title.clone()))
        .child(
            div()
                .flex_none()
                .max_w(relative(0.6))
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(line.detail.clone()),
        )
}

impl Render for CleanPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.phase {
            Phase::Idle => ui::message(
                IconName::BrushCleaning,
                "Find reclaimable space",
                "Sapu looks for caches, logs and leftovers that are known to be safe to remove. \
                 Nothing is deleted until you confirm.",
                Some(
                    Button::new("scan")
                        .primary()
                        .label("Scan")
                        .on_click(cx.listener(|pane, _, _, cx| pane.scan(cx)))
                        .into_any_element(),
                ),
                cx,
            )
            .into_any_element(),
            Phase::Failed(error) => {
                ui::message(IconName::TriangleAlert, "Something went wrong", error, None, cx)
                    .into_any_element()
            }
            _ => div().flex_1().min_h_0().child(self.list(cx)).overflow_y_scrollbar().into_any_element(),
        };
        v_flex().size_full().child(ui::header("Clean", self.detail(), self.actions(cx), cx)).child(body)
    }
}
