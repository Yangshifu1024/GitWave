//! Command dispatch and repository-scoped commit lookup from the workbench.
use crate::{
    Workbench, history::icon, locale, repository::RepoView, search::CommitMatches, status, ui,
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};
use std::{cell::Cell, time::Duration};

const CONTEXT: &str = "GitWaveCommandPalette";
const INPUT_CONTEXT: &str = "GitWaveCommandPalette > Input";

actions!(command_palette, [Toggle, MoveUp, MoveDown, Run]);

pub(crate) fn palette_key(shortcut: Option<&str>, macos: bool) -> &'static str {
    match (macos, shortcut) {
        (true, Some("Mod+Shift+K")) => "cmd-shift-k",
        (true, Some("Mod+Alt+K")) => "cmd-alt-k",
        (true, _) => "cmd-k",
        (false, Some("Mod+Shift+K")) => "ctrl-shift-k",
        (false, Some("Mod+Alt+K")) => "ctrl-alt-k",
        (false, _) => "ctrl-k",
    }
}

pub(crate) fn chord_label(chord: &str, macos: bool) -> &'static str {
    match (macos, chord) {
        (false, "Mod+Shift+K") => "Ctrl+Shift+K",
        (false, "Mod+Alt+K") => "Ctrl+Alt+K",
        (false, _) => "Ctrl+K",
        (true, "Mod+Shift+K") => "⌘+Shift+K",
        (true, "Mod+Alt+K") => "⌘+Alt+K",
        (true, _) => "⌘+K",
    }
}

pub(crate) fn apply_shortcut(previous: &str, next: &str, cx: &mut App) {
    let macos = cfg!(target_os = "macos");
    let old = palette_key(Some(previous), macos);
    let new = palette_key(Some(next), macos);
    if old == new {
        return;
    }
    cx.bind_keys([
        KeyBinding::new(old, Unbind("command_palette::Toggle".into()), None),
        KeyBinding::new(new, Toggle, None),
    ]);
}

pub(crate) fn init(cx: &mut App, shortcut: Option<&str>) {
    cx.bind_keys([
        KeyBinding::new(
            palette_key(shortcut, cfg!(target_os = "macos")),
            Toggle,
            None,
        ),
        KeyBinding::new("up", MoveUp, Some(INPUT_CONTEXT)),
        KeyBinding::new("down", MoveDown, Some(INPUT_CONTEXT)),
        KeyBinding::new("enter", Run, Some(INPUT_CONTEXT)),
        KeyBinding::new("enter", Unbind("ui::Confirm".into()), Some(CONTEXT)),
    ]);
}

pub(crate) fn open(
    owner: &Entity<Workbench>,
    repo: Option<&Entity<RepoView>>,
    window: &mut Window,
    cx: &mut App,
) -> WeakEntity<Palette> {
    let palette = cx.new(|cx| Palette::new(owner, repo, window, cx));
    let result = palette.downgrade();
    let focus = palette.read(cx).input.read(cx).focus_handle(cx);
    let first = Cell::new(true);
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        if first.replace(false) {
            focus.focus(window, cx);
        }
        dialog
            .width((window.viewport_size().width * 0.92).min(px(560.)))
            .margin_top(window.viewport_size().height * 0.12)
            .close_button(false)
            .overlay_closable(true)
            .on_close({
                let palette = palette.downgrade();
                move |_, _, cx| {
                    _ = palette.update(cx, |palette, _| palette.closed = true);
                }
            })
            .child(palette.clone())
    });
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Settings,
    Fetch,
    Pull,
    Push,
}

impl Command {
    fn label(self) -> &'static str {
        match self {
            Self::Settings => locale::palette("command.openSettings"),
            Self::Fetch => locale::palette("command.fetchRemote"),
            Self::Pull => locale::menu("branch.pull.label"),
            Self::Push => locale::menu("branch.push.label"),
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Fetch => "download",
            Self::Pull | Self::Push => "arrow-right",
        }
    }

    fn available(self, repo: Option<&RepoView>, cx: &App) -> bool {
        self == Self::Settings
            || repo.is_some_and(|repo| {
                repo.is_active()
                    && !status::is_sync_busy(cx)
                    && (matches!(self, Self::Fetch) || repo.can_sync_branch())
            })
    }

    fn run(self, repo: &mut RepoView, window: &mut Window, cx: &mut Context<RepoView>) {
        match self {
            Self::Settings => (),
            Self::Fetch => repo.fetch(window, cx),
            Self::Pull => repo.open_pull(window, cx),
            Self::Push => repo.open_push(window, cx),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Row {
    Command(Command),
    Commit(String),
}

#[derive(Clone)]
struct Intent {
    action: String,
    params: serde_json::Value,
    explanation: String,
    requires_confirm: bool,
}

pub(crate) struct Palette {
    owner: WeakEntity<Workbench>,
    repo: Option<WeakEntity<RepoView>>,
    input: Entity<InputState>,
    matches: Entity<CommitMatches>,
    selected: Option<Row>,
    scroll: ScrollHandle,
    closed: bool,
    intent: Option<Intent>,
    intent_error: Option<String>,
    asking: bool,
    ask_generation: u64,
}

impl Palette {
    fn new(
        owner: &Entity<Workbench>,
        repo: Option<&Entity<RepoView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let target = repo.and_then(|repo| repo.read(cx).active_target());
        let matches = cx.new(|_| CommitMatches::new(target, 10, Duration::from_millis(300)));
        cx.observe(&matches, |_, _, cx| cx.notify()).detach();
        cx.observe_in(owner, window, |palette, owner, window, cx| {
            let repo = owner.read(cx).active_repo().cloned();
            palette.rebind(repo.as_ref(), window, cx);
        })
        .detach();
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(locale::palette("placeholder")));
        cx.subscribe_in(
            &input,
            window,
            |palette, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input
                        .read(cx)
                        .value()
                        .trim_matches(locale::web_whitespace)
                        .to_owned();
                    palette.selected = None;
                    palette.intent = None;
                    palette.intent_error = None;
                    palette.asking = false;
                    palette.ask_generation = palette.ask_generation.wrapping_add(1);
                    palette.scroll.set_offset(point(px(0.), px(0.)));
                    palette
                        .matches
                        .update(cx, |matches, cx| matches.change(query, cx));
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            owner: owner.downgrade(),
            repo: repo.map(Entity::downgrade),
            input,
            matches,
            selected: None,
            scroll: ScrollHandle::new(),
            closed: false,
            intent: None,
            intent_error: None,
            asking: false,
            ask_generation: 0,
        }
    }

    fn rebind(
        &mut self,
        repo: Option<&Entity<RepoView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closed
            || self.repo.as_ref().map(|repo| repo.entity_id()) == repo.map(Entity::entity_id)
        {
            return;
        }
        self.repo = repo.map(Entity::downgrade);
        let target = repo.and_then(|repo| repo.read(cx).active_target());
        self.matches
            .update(cx, |matches, cx| matches.rebind(target, cx));
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.selected = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn commands(&self, cx: &App) -> impl Iterator<Item = Command> + Clone + use<> {
        let query = self.matches.read(cx).query.to_lowercase();
        [
            Command::Settings,
            Command::Fetch,
            Command::Pull,
            Command::Push,
        ]
        .into_iter()
        .filter(move |command| command.label().to_lowercase().contains(&query))
    }

    fn rows<'a>(&self, cx: &'a App) -> impl Iterator<Item = Row> + Clone + use<'a> {
        self.commands(cx).map(Row::Command).chain(
            self.matches
                .read(cx)
                .rows
                .iter()
                .map(|commit| Row::Commit(commit.sha.clone())),
        )
    }

    fn selected_index(&self, mut rows: impl Iterator<Item = Row>) -> usize {
        self.selected
            .as_ref()
            .and_then(|selected| rows.position(|row| &row == selected))
            .unwrap_or(0)
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let mut rows = self.rows(cx);
        let index = self
            .selected_index(rows.clone())
            .saturating_add_signed(delta)
            .min(rows.clone().count().saturating_sub(1));
        let selected = rows.nth(index);
        drop(rows);
        if let Some(row) = selected {
            self.scroll
                .scroll_to_item(index + usize::from(matches!(row, Row::Commit(_))));
            self.selected = Some(row);
            cx.notify();
        }
    }

    fn run_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = {
            let mut rows = self.rows(cx);
            rows.nth(self.selected_index(rows.clone()))
        };
        if let Some(row) = row {
            self.run(&row, window, cx);
        }
    }

    fn run(&mut self, row: &Row, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        if *row == Row::Command(Command::Settings) {
            if let Some(owner) = self.owner.upgrade() {
                self.close(window, cx);
                Workbench::open_settings(&owner, window, cx);
            }
            return;
        }
        let Some(repo) = self.repo.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        let active = repo.read(cx);
        if !active.is_active() {
            return;
        }
        if let Row::Command(command) = row
            && !command.available(Some(active), cx)
        {
            return;
        }
        self.close(window, cx);
        repo.update(cx, |repo, cx| match row {
            Row::Command(command) => command.run(repo, window, cx),
            Row::Commit(oid) => repo.locate(oid.clone(), cx),
        });
    }

    pub(crate) fn is_open(&self) -> bool {
        !self.closed
    }

    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.closed {
            self.closed = true;
            self.ask_generation = self.ask_generation.wrapping_add(1);
            window.close_dialog(cx);
        }
    }

    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking || self.closed {
            return;
        }
        let query = self.matches.read(cx).query.clone();
        if query.trim().is_empty() {
            return;
        }
        let Some(target) = self
            .repo
            .as_ref()
            .and_then(WeakEntity::upgrade)
            .and_then(|repo| repo.read(cx).active_target())
        else {
            self.intent_error = Some(locale::palette("noWorkspace").to_owned());
            cx.notify();
            return;
        };
        let runtime = match crate::native_runtime::runtime() {
            Ok(runtime) => runtime,
            Err(error) => {
                self.intent_error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.asking = true;
        self.intent = None;
        self.intent_error = None;
        self.ask_generation = self.ask_generation.wrapping_add(1);
        let generation = self.ask_generation;
        let response = runtime.spawn(async move {
            gitwave_core::application::use_cases::ai_palette_intent(
                &target.core,
                target.workspace,
                query,
            )
            .await
            .map_err(|error| locale::app_error(&error))
        });
        cx.spawn_in(window, async move |palette, cx| {
            let result = response.await;
            _ = palette.update(cx, |palette, cx| {
                if palette.ask_generation != generation || palette.closed {
                    return;
                }
                palette.asking = false;
                match result {
                    Ok(Ok(intent)) => {
                        palette.intent = Some(Intent {
                            action: intent.action,
                            params: intent.params,
                            explanation: intent.explanation,
                            requires_confirm: intent.requires_confirm,
                        });
                    }
                    Ok(Err(error)) => palette.intent_error = Some(error),
                    Err(error) => palette.intent_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn execute(&mut self, confirmed: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(intent) = self.intent.clone() else {
            return;
        };
        if !may_run(intent.requires_confirm, confirmed) {
            return;
        }
        let Some(repo) = self.repo.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        match intent.action.as_str() {
            "locate_commit" => {
                let sha = param_text(&intent.params, "sha");
                self.close(window, cx);
                repo.update(cx, |repo, cx| repo.locate(sha, cx));
            }
            "explain_commit" => {
                let sha = param_text(&intent.params, "sha");
                let Some(target) = repo.read(cx).active_target() else {
                    return;
                };
                self.close(window, cx);
                crate::commit_explain::explain(target, sha, String::new(), window, cx);
            }
            "none" => {
                let text = if intent.explanation.is_empty() {
                    locale::palette("noMatch").to_owned()
                } else {
                    intent.explanation
                };
                self.close(window, cx);
                status::inform(text, cx);
            }
            "fetch_remotes" => {
                self.close(window, cx);
                repo.update(cx, |repo, cx| repo.fetch(window, cx));
            }
            "checkout_branch" if repo.read(cx).working_copy_change_count() > 0 => {
                self.intent_error = Some(
                    locale::label(
                        "Resolve or stash working copy changes before switching branches.",
                        "切换分支前先处理或贮藏工作区改动。",
                    )
                    .to_owned(),
                );
                cx.notify();
            }
            "create_branch" | "checkout_branch" | "create_tag" | "stash_changes" => {
                self.run_git(intent, repo, window, cx);
            }
            _ => {}
        }
    }

    fn run_git(
        &mut self,
        intent: Intent,
        repo: Entity<RepoView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.asking {
            return;
        }
        let Some(target) = repo.read(cx).active_target() else {
            return;
        };
        self.asking = true;
        self.intent_error = None;
        self.ask_generation = self.ask_generation.wrapping_add(1);
        let generation = self.ask_generation;
        let action = intent.action.clone();
        let git_action = action.clone();
        let done = cx
            .background_executor()
            .spawn(async move { apply_palette_git(&target, &git_action, &intent.params) });
        cx.spawn_in(window, async move |palette, cx| {
            let result = done.await;
            _ = cx.update(|window, cx| {
                _ = palette.update(cx, |palette, cx| {
                    if palette.ask_generation != generation || palette.closed {
                        return;
                    }
                    palette.asking = false;
                    match result {
                        Ok(message) => {
                            repo.update(cx, |repo, cx| repo.workspace_refreshed(cx));
                            if action == "create_tag" {
                                repo.update(cx, |repo, cx| repo.refresh_tags(cx));
                            }
                            palette.close(window, cx);
                            status::inform(message, cx);
                        }
                        Err(error) => {
                            palette.intent_error = Some(error);
                            cx.notify();
                        }
                    }
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn intent_card(&self, intent: Intent, cx: &Context<Self>) -> impl IntoElement {
        let title = locale::palette(&format!("action.{}", intent.action));
        let details = intent
            .params
            .as_object()
            .map(|object| {
                object
                    .iter()
                    .filter_map(|(key, value)| value.as_str().map(|text| format!("{key}: {text}")))
                    .collect::<Vec<_>>()
                    .join(" · ")
            })
            .unwrap_or_default();
        let explanation = if intent.explanation.is_empty() {
            locale::palette("runAction").to_owned()
        } else {
            intent.explanation.clone()
        };
        let run_label = if intent.requires_confirm {
            locale::common("confirm")
        } else {
            locale::palette("run")
        };
        div()
            .id("palette-intent")
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(crate::palette::border()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(title)
                    .when(intent.requires_confirm, |row| {
                        row.child(locale::palette("needsConfirmation"))
                    }),
            )
            .child(explanation)
            .when(!details.is_empty(), |card| card.child(details))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::button(
                        cx,
                        locale::common("cancel"),
                        !self.asking,
                        cx.listener(|palette, _, _, cx| {
                            palette.intent = None;
                            cx.notify();
                        }),
                    ))
                    .child(ui::primary(
                        cx,
                        ui::button(
                            cx,
                            run_label,
                            !self.asking,
                            cx.listener(|palette, _, window, cx| palette.execute(true, window, cx)),
                        ),
                    )),
            )
    }

    fn row(
        &self,
        index: usize,
        label: SharedString,
        row: Row,
        enabled: bool,
        selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let glyph = match row {
            Row::Command(command) => command.glyph(),
            Row::Commit(_) => "git-commit-horizontal",
        };
        gpui_kit::base::Button::new(("palette-row", index))
            .disabled(!enabled)
            .accessibility_label(label.clone())
            .role(Role::Button)
            .w_full()
            .h(px(34.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(6.))
            .when(selected, |button| {
                button.bg(rgb(crate::palette::secondary()))
            })
            .when(!enabled, |button| button.opacity(0.5))
            .hover(|button| button.bg(rgb(crate::palette::secondary())))
            .child(icon(glyph, 14.))
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |palette, _, window, cx| palette.run(&row, window, cx)))
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let matches = self.matches.read(cx);
        let repo = self.repo.as_ref().and_then(WeakEntity::upgrade);
        let commands: Vec<_> = self.commands(cx).collect();
        let command_count = commands.len();
        let selected = self.selected_index(self.rows(cx));
        let mut list = div()
            .id("palette-results")
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .max_h(window.viewport_size().height * 0.46);
        for (index, command) in commands.into_iter().enumerate() {
            list = list.child(self.row(
                index,
                command.label().into(),
                Row::Command(command),
                command.available(repo.as_ref().map(|repo| repo.read(cx)), cx),
                index == selected,
                cx,
            ));
        }
        if !matches.rows.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(locale::palette("commitsTitle")),
            );
        }
        for (index, commit) in matches.rows.iter().enumerate() {
            let short = commit.sha.chars().take(7).collect::<String>();
            let label = format!("{}  {}", short, commit.message_summary);
            list = list.child(self.row(
                index + command_count,
                label.into(),
                Row::Commit(commit.sha.clone()),
                true,
                index + command_count == selected,
                cx,
            ));
        }
        let query = matches.query.clone();
        let ask = !query.trim().is_empty();
        div()
            .id("command-palette")
            .key_context(CONTEXT)
            .on_action(cx.listener(|palette, _: &MoveUp, _, cx| palette.move_selection(-1, cx)))
            .on_action(cx.listener(|palette, _: &MoveDown, _, cx| palette.move_selection(1, cx)))
            .on_action(cx.listener(|palette, _: &Run, window, cx| palette.run_selected(window, cx)))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.input)
                                .role(Role::SearchInput)
                                .aria_label(locale::palette("placeholder"))
                                .prefix(icon("search", 14.)),
                        ),
                    )
                    .when(ask, |row| {
                        row.child(ui::primary(
                            cx,
                            ui::button(
                                cx,
                                if self.asking {
                                    locale::palette("thinking")
                                } else {
                                    locale::palette("askAi")
                                },
                                !self.asking,
                                cx.listener(|palette, _, window, cx| palette.ask(window, cx)),
                            ),
                        ))
                    }),
            )
            .when(self.asking, |column| {
                column.child(locale::palette("interpreting"))
            })
            .when_some(self.intent.clone(), |column, intent| {
                column.child(self.intent_card(intent, cx))
            })
            .when_some(self.intent_error.clone(), |column, error| {
                column.child(
                    div()
                        .id("palette-intent-error")
                        .text_size(px(12.))
                        .text_color(rgb(0xff383c))
                        .child(error),
                )
            })
            .child(list)
            .when(matches.busy, |div| {
                div.child(locale::palette("searchingCommits"))
            })
            .when_some(matches.error.as_ref(), |div, error| {
                div.child(error.clone())
            })
            .when(
                !matches.busy
                    && matches.error.is_none()
                    && !matches.query.is_empty()
                    && command_count == 0
                    && matches.rows.is_empty(),
                |div| div.child(locale::palette("noMatch")),
            )
            .when(matches.total > 0, |div| {
                div.child(
                    locale::palette("searchProgress")
                        .replace("{{scanned}}", &matches.scanned.to_string())
                        .replace("{{total}}", &matches.total.to_string()),
                )
            })
            .when(matches.error.is_some() || matches.cursor.is_some(), |div| {
                let label = if matches.error.is_some() {
                    locale::label("Retry", "重试")
                } else {
                    locale::palette("continueSearch")
                };
                div.child(ui::button(
                    cx,
                    label,
                    !matches.busy,
                    cx.listener(|palette, _, _, cx| {
                        palette
                            .matches
                            .update(cx, |matches, cx| matches.fetch(false, cx));
                    }),
                ))
            })
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(locale::palette("enterRuns")),
            )
    }
}

fn may_run(requires_confirm: bool, confirmed: bool) -> bool {
    !requires_confirm || confirmed
}

fn param_text(params: &serde_json::Value, key: &str) -> String {
    params
        .get(key)
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim()
        .to_owned()
}

fn apply_palette_git(
    target: &crate::history::Repository,
    action: &str,
    params: &serde_json::Value,
) -> Result<String, String> {
    let core = &target.core;
    let workspace = target.workspace.as_str();
    let name = param_text(params, "name");
    match action {
        "create_branch" => {
            let from = {
                let given = param_text(params, "from");
                if given.is_empty() {
                    gitwave_core::application::use_cases::get_working_copy(core, workspace)
                        .map(|copy| copy.sha)
                        .map_err(|error| locale::app_error(&error))?
                } else {
                    given
                }
            };
            if from.is_empty() {
                return Err(locale::palette("noBaseCommit").to_owned());
            }
            gitwave_core::application::use_cases::create_branch(core, workspace, &name, &from)
                .map(|_| locale::status_message("createdBranch").replace("{{name}}", &name))
                .map_err(|error| locale::app_error(&error))
        }
        "checkout_branch" => {
            gitwave_core::application::use_cases::checkout_branch(core, workspace, &name, false)
                .map(|_| locale::status_message("checkedOut").replace("{{name}}", &name))
                .map_err(|error| locale::app_error(&error))
        }
        "create_tag" => {
            let sha = param_text(params, "sha");
            let target_oid = (!sha.is_empty()).then_some(sha);
            gitwave_core::application::use_cases::create_tag(
                core, workspace, &name, target_oid, None,
            )
            .map(|_| locale::status_message("createdTag").replace("{{name}}", &name))
            .map_err(|error| locale::app_error(&error))
        }
        "stash_changes" => {
            let message = param_text(params, "message");
            let message = (!message.is_empty()).then_some(message);
            gitwave_core::application::use_cases::save_stash(
                core,
                workspace,
                Some(&target.repo),
                message,
                true,
            )
            .map(|_| locale::status_message("changesStashed").to_owned())
            .map_err(|error| locale::app_error(&error))
        }
        _ => Err(locale::palette("noMatch").to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::{may_run, palette_key};

    #[test]
    fn the_palette_shortcut_uses_the_platform_modifier() {
        assert_eq!(palette_key(None, true), "cmd-k");
        assert_eq!(palette_key(Some("Mod+K"), false), "ctrl-k");
        assert_eq!(palette_key(Some("Mod+Shift+K"), true), "cmd-shift-k");
        assert_eq!(palette_key(Some("Mod+Shift+K"), false), "ctrl-shift-k");
        assert_eq!(palette_key(Some("Mod+Alt+K"), true), "cmd-alt-k");
        assert_eq!(palette_key(Some("Mod+Alt+K"), false), "ctrl-alt-k");
        assert_eq!(palette_key(Some("Delete"), true), "cmd-k");
    }

    #[test]
    fn a_mutating_palette_action_does_not_run_until_it_is_confirmed() {
        assert!(may_run(false, false));
        assert!(may_run(false, true));
        assert!(!may_run(true, false));
        assert!(may_run(true, true));
    }

    #[test]
    fn chord_labels_follow_the_platform_modifier() {
        assert_eq!(super::chord_label("Mod+K", false), "Ctrl+K");
        assert_eq!(super::chord_label("Mod+Shift+K", false), "Ctrl+Shift+K");
        assert_eq!(super::chord_label("Mod+Alt+K", false), "Ctrl+Alt+K");
        assert_eq!(super::chord_label("Mod+K", true), "⌘+K");
        assert_eq!(super::chord_label("Mod+Shift+K", true), "⌘+Shift+K");
        assert_eq!(super::chord_label("nope", false), "Ctrl+K");
    }
}
