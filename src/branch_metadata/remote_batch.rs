//! Run the remote part of an already-confirmed sidebar deletion.
use super::{Deletion, Form, Request, WriteOutcome};
use crate::{fetch_auth, history::Repository, locale, status};
use gitwave_core::{
    application::sync_ops,
    domain::{error::Result, error_codes::git::SYNC_CANCELLED},
    infrastructure::git::{
        credentials::{CredentialStorageOutcome, InlineAuth, drain_storage_outcome},
        remote::CancelFlag,
    },
};
use gpui_kit::{App, AsyncWindowContext, WeakEntity};
use std::sync::{Arc, atomic::Ordering};
use tokio::sync::oneshot;

pub(super) async fn execute(
    target: &Repository,
    request: &Request,
    outcome: &mut WriteOutcome,
    cancel: &CancelFlag,
    form: &WeakEntity<Form>,
    cx: &mut AsyncWindowContext,
) {
    let Request::Delete(deletion, true) = request else {
        return;
    };
    let Some(plans) = deletion
        .remote
        .as_ref()
        .filter(|plans| plans.can_delete_all())
    else {
        return;
    };
    let _registration = sync_ops::register(&target.workspace, cancel);
    for index in 0..plans.counterparts().len() {
        let (mut result, mut storage) =
            attempt(target, deletion.clone(), index, cancel.clone(), None, cx).await;
        if let Err(error) = &result
            && let Some((remote, origin)) = fetch_auth::challenge(error)
        {
            let Some(auth) = request_credentials(&remote, &origin, cancel, form, cx).await else {
                outcome.remote_cancelled = true;
                break;
            };
            _ = cx.update(|_, cx| {
                status::resume_sync(locale::sync("deletingBranch").into(), cancel.clone(), cx)
            });
            (result, storage) = attempt(
                target,
                deletion.clone(),
                index,
                cancel.clone(),
                Some(auth),
                cx,
            )
            .await;
        }
        if matches!(storage, Some(CredentialStorageOutcome::Failed))
            || (outcome.credential_storage.is_none()
                && matches!(storage, Some(CredentialStorageOutcome::Fallback)))
        {
            outcome.credential_storage = storage;
        }
        match result {
            Ok(()) => outcome.remote_deleted = true,
            Err(error) if error.code() == SYNC_CANCELLED => {
                outcome.remote_cancelled = true;
                break;
            }
            Err(error) => {
                outcome.remote_error = Some(error);
                break;
            }
        }
    }
}

async fn attempt(
    target: &Repository,
    deletion: Arc<Deletion>,
    index: usize,
    cancel: CancelFlag,
    auth: Option<InlineAuth>,
    cx: &AsyncWindowContext,
) -> (Result<()>, Option<CredentialStorageOutcome>) {
    let executor = cx.background_executor().clone();
    let core = target.core.clone();
    let deadline = executor.timer(sync_ops::SYNC_OP_TIMEOUT);
    let expired = cancel.clone();
    let timer = executor.spawn(async move {
        deadline.await;
        expired.store(true, Ordering::Relaxed);
    });
    let operation = executor.spawn(async move {
        let plans = deletion
            .remote
            .as_ref()
            .expect("confirmed remote counterparts");
        let result = plans.counterparts()[index].execute(&core, Some(cancel), auth.as_ref());
        (result, drain_storage_outcome())
    });
    let result = operation.await;
    drop(timer);
    result
}

async fn request_credentials(
    remote: &str,
    origin: &str,
    cancel: &CancelFlag,
    owner: &WeakEntity<Form>,
    cx: &mut AsyncWindowContext,
) -> Option<InlineAuth> {
    let (send, receive) = oneshot::channel();
    let opened = owner
        .update_in(cx, |form, window, cx| {
            if !form.open || cancel.load(Ordering::Relaxed) {
                return false;
            }
            status::await_sync_credentials(cx);
            let prompt = fetch_auth::open(remote, window, cx, move |auth, _, _: &mut App| {
                _ = send.send(auth);
            });
            form.authentication = Some(prompt);
            true
        })
        .unwrap_or(false);
    if !opened {
        return None;
    }
    let auth = receive.await.ok().flatten();
    _ = owner.update_in(cx, |form, _, _| form.authentication = None);
    auth.map(|auth| auth.for_remote_origin(origin.to_owned()))
}
