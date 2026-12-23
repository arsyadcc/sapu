//! The few building blocks the panes share.

use std::borrow::Cow;

use gpui_kit::assets::{IconName, icon_assets};
use gpui_kit::component::{ActiveTheme, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

icon_assets!(
    ExtraIcons,
    [
        BatteryMedium,
        BrushCleaning,
        ChartPie,
        ChevronLeft,
        Circle,
        CircleAlert,
        CircleCheck,
        CircleX,
        Cpu,
        File,
        Folder,
        Gauge,
        HardDrive,
        Info,
        MemoryStick,
        TriangleAlert,
    ]
);

/// The icons of the component library, plus the ones above.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ExtraIcons.load(path)? {
            Some(data) => Ok(Some(data)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut names = gpui_kit::assets::Assets.list(path)?;
        names.extend(ExtraIcons.list(path)?);
        Ok(names)
    }
}

/// A pane's title, one line about its state, and its buttons.
pub fn header(title: &'static str, detail: SharedString, actions: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .flex_none()
        .px_6()
        .pb_4()
        .gap_4()
        .justify_between()
        .child(
            v_flex().min_w_0().child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(title)).child(
                div()
                    .id("detail")
                    .role(Role::Status)
                    .aria_label(detail.clone())
                    .test_support()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(detail),
            ),
        )
        .child(h_flex().flex_none().gap_2().child(actions))
}

pub fn card(cx: &App) -> Div {
    v_flex().rounded(cx.theme().radius_lg).border_1().border_color(cx.theme().border).bg(cx.theme().group_box)
}

/// A horizontal bar filled to `share`, from 0 to 1.
pub fn meter(share: f64, color: Hsla, cx: &App) -> Div {
    div()
        .h_1()
        .w_full()
        .rounded_full()
        .bg(cx.theme().muted)
        .child(div().h_full().rounded_full().bg(color).w(relative(share.clamp(0.005, 1.) as f32)))
}

/// What a pane shows when it has nothing to list.
pub fn message(icon: IconName, title: &str, detail: &str, action: Option<AnyElement>, cx: &App) -> Div {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .p_8()
        .child(Icon::new(icon).size_8().text_color(cx.theme().muted_foreground))
        .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
        .child(
            div()
                .max_w(px(420.))
                .text_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(detail.to_string()),
        )
        .when_some(action, |this, action| this.child(div().pt_2().child(action)))
}
