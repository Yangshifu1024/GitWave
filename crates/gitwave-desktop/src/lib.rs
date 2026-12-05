//! Composes the desktop app and registers it with the NSH host.

use std::sync::{Arc, Mutex};

use gitwave_core::{
    application::{
        AppContext,
        catalog::load_catalog,
        desktop_services::{apply_saved_proxy, fetch_update},
    },
    domain::error::Result,
};
use gitwave_storage::profile::{Profile, open_profile, workspace_export_files};
use nsh_core::prelude::*;

#[native_module("gitwave/native")]
fn native(registry: &mut Registry) {
    nsh_core::runtime::set_updater_transport(fetch_update);
    registry.assets(gitwave_ui::bundled_assets());
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    let profile = match nsh_core::element::app_info() {
        Some(info) if !info.development => Profile::Stable,
        _ => Profile::Preview,
    };
    gitwave_ui::window(
        move || open_catalog(profile),
        profile.directory(),
        workspace_export_files,
    )
}

fn open_catalog(profile: Profile) -> Result<gitwave_ui::Catalog> {
    let storage = open_profile(profile)?;
    let context = AppContext::new(
        Arc::new(Mutex::new(storage.repositories)),
        Arc::new(Mutex::new(storage.settings)),
    );
    let context = match profile {
        Profile::Stable => context,
        Profile::Preview => context.with_preview_ai_keys(),
    };
    let catalog = load_catalog(context)?;
    apply_saved_proxy(&catalog.0);
    Ok(catalog)
}
