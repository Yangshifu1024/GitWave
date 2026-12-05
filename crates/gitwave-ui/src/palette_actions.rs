pub(crate) use gitwave_core::application::desktop_services::references::{
    PaletteOutcome as Outcome, apply_palette as apply,
};
use nsh_core::t;

pub(crate) fn notice(outcome: Outcome) -> Option<String> {
    Some(match outcome {
        Outcome::CreatedBranch(name) => t!("status.createdBranch", name = name),
        Outcome::CheckedOut(name) => t!("status.checkedOut", name = name),
        Outcome::CreatedTag(name) => t!("status.createdTag", name = name),
        Outcome::Stashed => t!("status.changesStashed"),
        Outcome::Locate(_) | Outcome::Explain(_) => return None,
    })
}
