use gitwave_core::{
    application::{
        AppContext,
        desktop_services::{HealthReport, collect_health},
        use_cases::ai_preview::AiTask,
    },
    domain::workspace::{RepoRef, RepoStatus},
};
use nsh_core::{element::scroll, prelude::*, t};

#[derive(Clone, Copy)]
pub(crate) struct Health {
    owner: Owner,
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    target: Signal<Option<RepoRef>>,
    report: Signal<Option<HealthReport>>,
    error: Signal<Option<SharedString>>,
    request: Signal<u64>,
    assessment: crate::ai_preview::AiPreview,
}

impl Health {
    pub(crate) fn new(
        context: Signal<Option<AppContext>>,
        repository: Signal<Option<RepoRef>>,
    ) -> Self {
        let state = Self {
            owner: Owner::current(),
            context,
            repository,
            target: signal(None),
            report: signal_with(None, SignalEquals::Never),
            error: signal(None),
            request: signal(0),
            assessment: crate::ai_preview::AiPreview::new(repository),
        };
        effect(move || {
            let selection = repository.get();
            if state
                .target
                .with_untracked(|target| target.is_some() && *target != selection)
            {
                state.close();
            }
        });
        state
    }

    pub(crate) fn open(self) {
        let (Some(context), Some(repo)) = (
            self.context.get_untracked(),
            self.repository
                .get_untracked()
                .filter(|repo| repo.status == RepoStatus::Active),
        ) else {
            return;
        };
        let request = self.request.get_untracked().wrapping_add(1);
        self.request.set(request);
        self.target.set(Some(repo.clone()));
        self.report.set(None);
        self.error.set(None);
        crate::ui::spawn_for(self.owner, async move {
            let path = repo.path.clone();
            let result = blocking(move || collect_health(&context, &path)).await;
            if request != self.request.get_untracked()
                || self
                    .target
                    .with_untracked(|target| target.as_ref() != Some(&repo))
                || self
                    .repository
                    .with_untracked(|selected| selected.as_ref() != Some(&repo))
            {
                return;
            }
            match result {
                Ok(Ok(report)) => self.report.set(Some(report)),
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn close(self) {
        self.assessment.close();
        self.target.set(None);
        self.report.set(None);
        self.error.set(None);
    }

    pub(crate) fn dialog(self) -> impl IntoElement {
        dynamic(move || {
            self.target.get().map(|repo| {
                let name = crate::workbench::repository_name(&repo);
                crate::ui::dialog()
                    .label(|| t!("app.sidebar.health"))
                    .on_cancel(move || self.close())
                    .child(crate::ui::dialog_body(
                        view()
                            .p_4()
                            .gap_3()
                            .child(crate::ui::dialog_heading(
                                move || t!("repo.health.title", name = &name),
                                move || self.close(),
                            ))
                            .child(dynamic(move || {
                                if self.assessment.active() {
                                    self.assessment.panel().into_element()
                                } else {
                                    self.details(repo.clone()).into_element()
                                }
                            })),
                        580.0,
                    ))
            })
        })
    }

    fn details(self, repo: RepoRef) -> impl IntoElement {
        view()
            .gap_3()
            .child(dynamic(move || {
                if let Some(report) = self.report.get() {
                    report_panel(report).into_element()
                } else if let Some(error) = self.error.get() {
                    crate::ui::dialog_error(error).into_element()
                } else {
                    text(|| t!("repo.health.loading")).into_element()
                }
            }))
            .child(
                crate::ui::dialog_actions()
                    .child(
                        crate::ui::dialog_secondary()
                            .child(text(|| t!("common.close")))
                            .on_press(move || self.close()),
                    )
                    .child(
                        crate::ui::dialog_secondary()
                            .child(text(|| t!("repo.health.refresh")))
                            .disabled(move || {
                                self.report.with(Option::is_none)
                                    && self.error.with(Option::is_none)
                            })
                            .on_press(move || self.open()),
                    )
                    .child(
                        crate::ui::dialog_secondary()
                            .child(text(|| t!("ai.preview.open")))
                            .disabled(move || self.report.with(Option::is_none))
                            .on_press(move || {
                                if let Some(context) = self.context.get_untracked() {
                                    self.assessment.open(context, repo.clone(), AiTask::Health);
                                }
                            }),
                    ),
            )
    }
}

fn report_panel(report: HealthReport) -> impl IntoElement {
    let HealthReport {
        unpushed,
        conflict_residue,
        dirty_files,
        stale_branches,
        large_files,
        branch_count,
        tag_count,
    } = report;
    let sizes = large_files.into_iter().map(|file| {
        let mib = format!("{:.1}", file.size_bytes as f64 / 1_048_576.0);
        format!("{} ({mib} MiB)", file.path)
    });
    scroll().max_h(px(420.0)).child(
        view()
            .gap_2()
            .child(text(move || {
                t!(
                    "repo.health.summary",
                    branches = branch_count,
                    tags = tag_count,
                    dirty = dirty_files
                )
            }))
            .child(text(move || match unpushed {
                Some(count) => t!("repo.health.unpushed", count = count),
                None => t!("repo.health.noUpstream"),
            }))
            .child(report_list("repo.health.operations", conflict_residue))
            .child(report_list("repo.health.stale", stale_branches))
            .child(report_list("repo.health.largeFiles", sizes)),
    )
}

fn report_list(label: &'static str, values: impl IntoIterator<Item = String>) -> impl IntoElement {
    let mut values = values.into_iter().peekable();
    view()
        .gap_1()
        .child(text(move || t!(label)))
        .child(
            values
                .peek()
                .is_none()
                .then(|| text(|| t!("repo.health.none"))),
        )
        .children(values.map(|value| text(value).select_text()))
}
