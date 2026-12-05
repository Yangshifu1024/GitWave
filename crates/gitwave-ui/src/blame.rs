use gitwave_core::application::desktop_services::blame_file;
use gitwave_core::domain::{blame::BlameLine, workspace::RepoRef};
use nsh_base::button;
use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub(crate) struct Blame {
    owner: Owner,
    repository: Signal<Option<RepoRef>>,
    file: Signal<Option<SharedString>>,
    open_path: Signal<Option<SharedString>>,
    rows: Signal<Vec<BlameLine>>,
    loading: Signal<bool>,
    error: Signal<Option<SharedString>>,
    request: Signal<u64>,
}

impl Blame {
    pub(crate) fn new(
        repository: Signal<Option<RepoRef>>,
        file: Signal<Option<SharedString>>,
    ) -> Self {
        let blame = Self {
            owner: Owner::current(),
            repository,
            file,
            open_path: signal(None),
            rows: signal(Vec::new()),
            loading: signal(false),
            error: signal(None),
            request: signal(0),
        };
        effect(move || {
            let _ = repository.get();
            let _ = file.get();
            blame.close();
        });
        blame
    }

    pub(crate) fn button(self) -> impl IntoElement {
        button()
            .app_class("cursor-pointer disabled:cursor-default")
            .child(text(|| nsh_core::t!("diff.file.blame")))
            .disabled(move || self.file.with(Option::is_none))
            .on_press(move || self.open())
    }

    pub(crate) fn pane<E: IntoElement>(self, diff: impl Fn() -> E + 'static) -> impl IntoElement {
        dynamic(move || match self.open_path.get() {
            Some(path) => self.annotations(path).into_element(),
            None => diff().into_element(),
        })
    }

    fn open(self) {
        let Some((target, file)) = self
            .repository
            .get_untracked()
            .zip(self.file.get_untracked())
        else {
            return;
        };
        self.close();
        let request = self.request.get_untracked();
        self.loading.set(true);
        self.open_path.set(Some(file.clone()));
        crate::ui::spawn_for(self.owner, async move {
            let result = blocking(move || blame_file(&target, file.as_ref())).await;
            if self.request.get_untracked() != request {
                return;
            }
            self.loading.set(false);
            match result {
                Ok(Ok(lines)) => self.rows.set(lines),
                Ok(Err(error)) => self
                    .error
                    .set(Some(crate::locale::error_message(&error).into())),
                Err(error) => self.error.set(Some(error.to_string().into())),
            }
        });
    }

    fn close(self) {
        self.request
            .update(|request| *request = request.wrapping_add(1));
        self.open_path.set(None);
        self.rows.set(Vec::new());
        self.error.set(None);
        self.loading.set(false);
    }

    fn annotations(self, file: SharedString) -> impl IntoElement {
        let font_size = crate::appearance::code_size();
        view()
            .flex_1()
            .min_h(px(0.0))
            .child(
                view()
                    .flex_row()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .child(text(file).flex_1().truncate())
                    .child(
                        button()
                            .app_class("cursor-pointer disabled:cursor-default")
                            .child(text(|| nsh_core::t!("ai.preview.back")))
                            .on_press(move || self.close()),
                    ),
            )
            .child(dynamic(move || {
                let notice = if self.loading.get() {
                    Some(nsh_core::t!("repo.blame.loading").into())
                } else {
                    self.error.get().or_else(|| {
                        self.rows
                            .with(Vec::is_empty)
                            .then(|| nsh_core::t!("repo.blame.empty").into())
                    })
                };
                notice.map(|notice| view().px_3().py_2().child(text(notice)))
            }))
            .child(
                virtual_list(
                    move || self.rows.with(Vec::len),
                    move |row| {
                        self.rows.with(|lines| {
                            lines.get(row.index()).map_or_else(view, |line| {
                                view()
                                    .h(px(22.0))
                                    .px_3()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .app_class("font-mono")
                                    .text_size(font_size)
                                    .child(
                                        text(line.sha.get(..7).unwrap_or(&line.sha).to_owned())
                                            .w(px(66.0)),
                                    )
                                    .child(text(line.author.clone()).w(px(130.0)).truncate())
                                    .child(text(line.line_no.to_string()).w(px(44.0)))
                                    .child(
                                        text(line.content.clone())
                                            .flex_1()
                                            .truncate()
                                            .select_text(),
                                    )
                            })
                        })
                    },
                )
                .estimated_item_size(px(22.0))
                .flex_1(),
            )
    }
}
