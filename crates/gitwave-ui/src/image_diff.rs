use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use gitwave_core::{
    application::{AppContext, use_cases::get_image_bytes_at},
    domain::{error_codes::usecases::IMAGE_TOO_LARGE, workspace::RepoRef},
    infrastructure::git::{diff_preview::DiffPreview, image_preview::ImageFormat},
};
use nsh_core::{ResizeMode, element::ImageSrc, prelude::*};

static DECODER: Mutex<()> = Mutex::new(());

#[derive(Clone, PartialEq, Eq)]
enum Source {
    Missing,
    Blob(String),
    Worktree {
        oid: Option<String>,
        stamp: Option<(SystemTime, u64)>,
    },
}

impl Source {
    fn blob(oid: Option<String>) -> Self {
        oid.map_or(Self::Missing, Self::Blob)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Request {
    repository: String,
    file: String,
    before: Source,
    after: Source,
}

#[derive(Clone)]
struct ImageFrame {
    source: ImageSrc,
    delay: Duration,
}

#[derive(Clone)]
enum Pane {
    Missing,
    TooLarge,
    Invalid,
    Image(Arc<Vec<ImageFrame>>),
}

pub(crate) fn has_images(preview: &DiffPreview) -> bool {
    preview
        .diff
        .files
        .iter()
        .any(|file| ImageFormat::from_path(&file.path).is_some())
}

pub(crate) fn with_preview<E: IntoElement>(
    context: Signal<Option<AppContext>>,
    repository: Signal<Option<RepoRef>>,
    selected: Signal<Option<SharedString>>,
    preview: Signal<Option<DiffPreview>>,
    text_diff: impl Fn() -> E + 'static,
) -> impl IntoElement {
    let owner = Owner::current();
    let generation = Arc::new(AtomicU64::new(0));
    cleanup({
        let generation = generation.clone();
        move || {
            generation.fetch_add(1, Ordering::AcqRel);
        }
    });
    let request = computed(move || {
        let path = selected.get()?;
        ImageFormat::from_path(&path)?;
        let repository = repository.get()?.path;
        preview.with(|preview| {
            let preview = preview.as_ref()?;
            let file = preview
                .diff
                .files
                .iter()
                .find(|file| file.path == path.as_ref())?;
            let before = Source::blob(file.old_sha.clone());
            let after = if file.staged == Some(false) {
                if preview.selected_worktree_deleted {
                    Source::Missing
                } else {
                    Source::Worktree {
                        oid: file.new_sha.clone(),
                        stamp: preview.selected_worktree_stamp,
                    }
                }
            } else {
                Source::blob(file.new_sha.clone())
            };
            Some(Request {
                repository,
                file: file.path.clone(),
                before,
                after,
            })
        })
    });
    let panes = signal_with(None, SignalEquals::Never);
    effect(move || {
        let epoch = generation.fetch_add(1, Ordering::AcqRel) + 1;
        let current = request.get();
        let context = context.get();
        panes.set(None);
        let Some((request, context)) = current.zip(context) else {
            return;
        };
        let generation = generation.clone();
        crate::ui::spawn_for(owner, async move {
            let worker_generation = generation.clone();
            let result = blocking(move || {
                let _decode = DECODER
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if worker_generation.load(Ordering::Acquire) != epoch {
                    return None;
                }
                let format = ImageFormat::from_path(&request.file)?;
                Some((
                    load_pane(&context, &request, &request.before, format),
                    load_pane(&context, &request, &request.after, format),
                ))
            })
            .await;
            if generation.load(Ordering::Acquire) == epoch {
                panes.set(match result {
                    Ok(result) => result,
                    Err(_) => Some((Pane::Invalid, Pane::Invalid)),
                });
            }
        });
    });
    view().flex_1().min_h(px(0.0)).child(dynamic(move || {
        if request.with(Option::is_none) {
            return text_diff().into_element();
        }
        panes.get().map_or_else(
            || {
                view()
                    .px_3()
                    .py_2()
                    .child(text(|| nsh_core::t!("diff.image.loading")))
                    .into_element()
            },
            |(before, after)| preview_panes(before, after).into_element(),
        )
    }))
}

fn load_pane(
    context: &AppContext,
    request: &Request,
    source: &Source,
    format: ImageFormat,
) -> Pane {
    let oid = match source {
        Source::Missing => return Pane::Missing,
        Source::Blob(oid) => Some(oid.as_str()),
        Source::Worktree { .. } => None,
    };
    let bytes = match get_image_bytes_at(context, &request.repository, &request.file, oid) {
        Ok(bytes) => bytes,
        Err(error) if error.code() == IMAGE_TOO_LARGE => return Pane::TooLarge,
        Err(_) => return Pane::Invalid,
    };
    match format.decode(&bytes) {
        Ok(frames) => {
            let frames = frames
                .into_iter()
                .map(|frame| {
                    let (numerator, denominator) = frame.delay().numer_denom_ms();
                    let delay = Duration::from_secs_f64(
                        (f64::from(numerator) / f64::from(denominator) / 1000.0).max(0.01),
                    );
                    let pixels = frame.into_buffer();
                    let (width, height) = pixels.dimensions();
                    ImageFrame {
                        source: ImageSrc::rgba(width, height, pixels.into_raw()),
                        delay,
                    }
                })
                .collect();
            Pane::Image(Arc::new(frames))
        }
        Err(_) => Pane::Invalid,
    }
}

fn preview_panes(before: Pane, after: Pane) -> impl IntoElement {
    let horizontal = !matches!(before, Pane::Missing) && !matches!(after, Pane::Missing);
    view()
        .flex_1()
        .min_h(px(0.0))
        .app_class("overflow-y-auto")
        .child(
            view()
                .gap_3()
                .p_3()
                .when(horizontal, |pane| pane.flex_row())
                .child(pane("Before", "File added", before))
                .child(pane("After", "File deleted", after)),
        )
}

fn pane(label: &'static str, missing: &'static str, value: Pane) -> impl IntoElement {
    let content = match value {
        Pane::Missing => text(missing).into_element(),
        Pane::TooLarge => text(|| nsh_core::t!("diff.image.tooLarge")).into_element(),
        Pane::Invalid => text(|| nsh_core::t!("diff.image.cannotDisplay")).into_element(),
        Pane::Image(frames) => animated_image(frames, label).into_element(),
    };
    view()
        .flex_1()
        .min_w(px(0.0))
        .gap_2()
        .child(text(label))
        .child(content)
}

fn animated_image(frames: Arc<Vec<ImageFrame>>, label: &'static str) -> impl IntoElement {
    let index = signal(0usize);
    if frames.len() > 1 {
        let timeline = frames.clone();
        spawn(async move {
            loop {
                let current = index.get_untracked();
                timer(timeline[current].delay).await;
                index.set((current + 1) % timeline.len());
            }
        });
    }
    image(move || frames[index.get()].source.clone())
        .label(label)
        .w_full()
        .h(px(240.0))
        .object_fit(ResizeMode::ScaleDown)
}
