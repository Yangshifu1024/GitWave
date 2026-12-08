use std::time::Duration;

use gitwave_core::application::desktop_services::{
    ResourceUsageSampler, ResourceUsageSnapshot, format_cpu_percent, format_memory_bytes,
};
use nsh_core::{element::Spawned, prelude::*, t};

const WARMUP_DELAY: Duration = Duration::from_millis(500);
const SAMPLE_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
pub(crate) struct ResourceMonitor {
    owner: Owner,
    snapshot: Signal<Option<ResourceUsageSnapshot>>,
}

impl ResourceMonitor {
    pub(crate) fn new(active: impl Fn() -> bool + Copy + 'static) -> Self {
        let monitor = Self {
            owner: Owner::current(),
            snapshot: signal(None),
        };
        let task = stored(None::<Spawned<()>>);
        effect(move || {
            if let Some(previous) = task.replace(None) {
                previous.cancel();
            }
            if !active() {
                monitor.snapshot.set(None);
                return;
            }
            let next = monitor.owner.run(|| {
                spawn(async move {
                    let Ok(mut sampler) = blocking(ResourceUsageSampler::new).await else {
                        return;
                    };
                    if !sampler.is_available() {
                        monitor.snapshot.set(None);
                        return;
                    }
                    let mut first = true;
                    loop {
                        let result = blocking(move || {
                            let sample = sampler.sample();
                            (sampler, sample)
                        })
                        .await;
                        let Ok((returned, sample)) = result else {
                            break;
                        };
                        sampler = returned;
                        monitor.snapshot.set(Some(sample));
                        let delay = if first {
                            first = false;
                            WARMUP_DELAY
                        } else {
                            SAMPLE_INTERVAL
                        };
                        timer(delay).await;
                    }
                })
            });
            task.replace(Some(next));
        });
        monitor
    }

    pub(crate) fn footer(self) -> impl IntoElement {
        when(
            move || self.snapshot.with(Option::is_some),
            move || {
                view()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .px_3()
                    .py_1p5()
                    .app_class(crate::ui::glass_class(
                        "border-t border-workbench-divider",
                        "border-t border-workbench-glass-border",
                    ))
                    .tooltip(crate::chrome::tooltip_label(move || {
                        self.snapshot
                            .with(|usage| usage.as_ref().map(format_tooltip).unwrap_or_default())
                    }))
                    .child(
                        text(move || {
                            self.snapshot.with(|usage| {
                                usage.as_ref().map(format_summary).unwrap_or_default()
                            })
                        })
                        .app_class("font-mono text-[11px] text-workbench-muted")
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate(),
                    )
            },
        )
    }
}

fn format_summary(usage: &ResourceUsageSnapshot) -> String {
    t!(
        "app.sidebar.resourceUsageSummary",
        cpu = format_cpu_percent(usage.total_cpu_percent),
        memory = format_memory_bytes(usage.total_memory_bytes)
    )
}

fn format_tooltip(usage: &ResourceUsageSnapshot) -> String {
    let main_line = t!(
        "app.sidebar.resourceUsageMain",
        cpu = format_cpu_percent(usage.main_cpu_percent),
        memory = format_memory_bytes(usage.main_memory_bytes)
    );
    let children_line = if usage.child_count > 0 {
        t!(
            "app.sidebar.resourceUsageChildren",
            count = usage.child_count,
            cpu = format_cpu_percent(usage.children_cpu_percent),
            memory = format_memory_bytes(usage.children_memory_bytes)
        )
    } else {
        t!("app.sidebar.resourceUsageNoChildren")
    };
    format!("{main_line}\n{children_line}")
}
