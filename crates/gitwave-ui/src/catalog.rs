use gitwave_core::application::catalog::Profile;
pub(crate) use gitwave_core::application::catalog::{
    SidebarResources, add_repositories, load_commit, load_diff, load_more, load_repository,
    load_resources, open_catalog, save_active_workspace, workspace_export_files,
};

pub(crate) fn current_profile() -> Profile {
    match nsh_core::element::app_info() {
        Some(info) if !info.development => Profile::Stable,
        _ => Profile::Preview,
    }
}
