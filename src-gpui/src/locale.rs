use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences,
    options::{CollatorOptions, Strength},
    preferences::CollationType,
};
use icu_locale_core::Locale;
use std::sync::OnceLock;

pub fn web_whitespace(ch: char) -> bool {
    // JavaScript trim includes BOM and excludes the Unicode next-line character.
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

pub fn label(english: &'static str, chinese: &'static str) -> &'static str {
    if crate::commit_header::chinese_ui() {
        chinese
    } else {
        english
    }
}

pub fn locale_for_tag(tag: &str) -> Option<Locale> {
    // WebKitGTK maps the C locale (also C.UTF-8) to ICU's US POSIX tailoring.
    let tag = if matches!(tag, "C" | "POSIX") {
        "en-US-posix"
    } else {
        tag
    };
    tag.parse().ok()
}

pub fn system() -> Option<Locale> {
    sys_locale::get_locales().find_map(|s| locale_for_tag(&s))
}

// Resolve workbench text from the same locale files as the release.
macro_rules! messages {
    ($file:literal) => {{
        let json = if crate::commit_header::chinese_ui() {
            include_str!(concat!("../../src/i18n/locales/zh-CN/", $file, ".json"))
        } else {
            include_str!(concat!("../../src/i18n/locales/en/", $file, ".json"))
        };
        serde_json::from_str(json).expect("valid bundled translations")
    }};
}

pub fn graph(key: &str) -> &'static str {
    branch_messages()["graph"][key]
        .as_str()
        .expect("bundled history message")
}

fn branch_messages() -> &'static serde_json::Value {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    &TEXT.get_or_init(|| messages!("branches"))["branches"]
}

pub fn branches(key: &str) -> &'static str {
    key.split('.')
        .fold(branch_messages(), |node, part| &node[part])
        .as_str()
        .expect("bundled branch message")
}

pub(crate) fn remotes(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    key.split('.')
        .fold(
            &TEXT.get_or_init(|| messages!("remotes"))["remotes"],
            |node, part| &node[part],
        )
        .as_str()
        .expect("bundled remote message")
}

pub fn workspace(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    key.split('.')
        .fold(
            &TEXT.get_or_init(|| messages!("workspace"))["workspace"],
            |node, part| &node[part],
        )
        .as_str()
        .expect("bundled workspace message")
}

pub fn palette(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    key.split('.')
        .fold(
            &TEXT.get_or_init(|| messages!("palette"))["palette"],
            |node, part| &node[part],
        )
        .as_str()
        .expect("bundled command palette message")
}

pub(crate) fn ssh(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    key.split('.')
        .fold(
            &TEXT.get_or_init(|| messages!("ssh"))["ssh"],
            |node, part| &node[part],
        )
        .as_str()
        .expect("bundled ssh message")
}

pub(crate) fn ai(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    key.split('.')
        .fold(&TEXT.get_or_init(|| messages!("ai"))["ai"], |node, part| {
            &node[part]
        })
        .as_str()
        .expect("bundled ai message")
}

pub(crate) fn settings(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    key.split('.')
        .fold(
            &TEXT.get_or_init(|| messages!("settings"))["settings"],
            |node, part| &node[part],
        )
        .as_str()
        .expect("bundled settings message")
}

pub(crate) fn quit_guard(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    TEXT.get_or_init(|| messages!("quitGuard"))["quitGuard"][key]
        .as_str()
        .expect("bundled quit guard message")
}

pub(crate) fn updater(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    key.split('.')
        .fold(
            &TEXT.get_or_init(|| messages!("updater"))["updater"],
            |value, field| &value[field],
        )
        .as_str()
        .expect("bundled updater message")
}

pub(crate) fn about(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    TEXT.get_or_init(|| messages!("about"))["about"][key]
        .as_str()
        .expect("bundled About message")
}

pub fn menu(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    key.split('.')
        .fold(
            &TEXT.get_or_init(|| messages!("menu"))["menu"],
            |node, part| &node[part],
        )
        .as_str()
        .expect("bundled menu message")
}

pub fn branch_message(key: &str, values: &[(&str, &str)]) -> String {
    interpolate(branches(key), |name| {
        values
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
    })
}

pub fn graph_count(key: &str, count: usize) -> String {
    graph(key).replace("{{total}}", &count.to_string())
}

fn status_messages() -> &'static serde_json::Value {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    &TEXT.get_or_init(|| messages!("status"))["status"]
}

pub(crate) fn status_message(key: &str) -> &'static str {
    status_messages()[key]
        .as_str()
        .expect("bundled status message")
}

pub fn sync(key: &str) -> &'static str {
    status_messages()["sync"][key]
        .as_str()
        .expect("bundled sync message")
}

fn commit_messages() -> &'static serde_json::Value {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    &TEXT.get_or_init(|| messages!("commits"))["commits"]
}

pub fn commit_message(section: &str, key: &str) -> &'static str {
    commit_messages()[section][key]
        .as_str()
        .expect("bundled commit message")
}

pub fn tag_label(key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| messages!("repo"))["repo"]["tags"][key]
        .as_str()
        .expect("bundled tag message")
}

pub fn tag_message(section: &str, key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| messages!("repo"))["repo"]["tags"][section][key]
        .as_str()
        .expect("bundled tag message")
}

pub fn tag_delete(key: &str) -> &'static str {
    tag_message("deleteDialog", key)
}

pub fn reflog(key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| messages!("repo"))["repo"]["reflog"][key]
        .as_str()
        .expect("bundled reflog message")
}

pub fn reflog_action(action: &str) -> &'static str {
    let key = match action {
        "commit" => "commit",
        "initial_commit" => "initialCommit",
        "amend" => "amend",
        "checkout" => "checkout",
        "reset" => "reset",
        "merge" => "merge",
        "rebase" => "rebase",
        "pull" => "pull",
        "push" => "push",
        "branch" => "branch",
        "revert" => "revert",
        "cherry_pick" => "cherryPick",
        "stash" => "stash",
        "clone" => "clone",
        _ => "other",
    };
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| messages!("repo"))["repo"]["reflog"]["actions"][key]
        .as_str()
        .expect("bundled reflog action")
}

pub fn sidebar(key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| messages!("app"))["app"]["sidebar"][key]
        .as_str()
        .expect("bundled sidebar message")
}

pub fn sync_dialog(key: &str) -> &'static str {
    commit_messages()["sync"][key]
        .as_str()
        .expect("bundled synchronization dialog message")
}

fn common_messages() -> &'static serde_json::Value {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    &TEXT.get_or_init(|| messages!("common"))["common"]
}

pub(crate) fn common(key: &str) -> &'static str {
    common_messages()[key]
        .as_str()
        .expect("bundled common message")
}

pub fn loading() -> &'static str {
    common("loading")
}

pub fn auth_prompt(key: &str) -> &'static str {
    let root = common_messages();
    let message = if key == "cancel" {
        &root[key]
    } else {
        &root["authPrompt"][key]
    };
    message.as_str().expect("bundled authentication message")
}

pub fn health(key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let root = &TEXT.get_or_init(|| messages!("health"))["health"];
    key.split('.')
        .fold(root, |node, part| &node[part])
        .as_str()
        .expect("bundled health message")
}

pub fn workbench(key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| messages!("app"))["app"]["workbench"][key]
        .as_str()
        .expect("bundled workbench message")
}

pub fn changes(section: &str, key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| messages!("changes"))["changes"][section][key]
        .as_str()
        .expect("bundled Changes message")
}

fn diff_messages() -> &'static serde_json::Value {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    &TEXT.get_or_init(|| messages!("diff"))["diff"]
}

pub fn diff_preview(key: &str) -> &'static str {
    diff_messages()["preview"][key]
        .as_str()
        .expect("bundled diff preview message")
}

pub fn diff_image(key: &str) -> &'static str {
    diff_messages()["image"][key]
        .as_str()
        .expect("bundled diff image message")
}

pub fn diff_file(key: &str) -> &'static str {
    diff_messages()["file"][key]
        .as_str()
        .expect("bundled diff file message")
}

pub fn repo_blame(key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| messages!("repo"))["repo"]["blame"][key]
        .as_str()
        .expect("bundled blame message")
}

pub(crate) fn hooks(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    TEXT.get_or_init(|| messages!("repo"))["repo"]["hooks"][key]
        .as_str()
        .expect("bundled Git hooks message")
}

pub(crate) fn worktrees(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    TEXT.get_or_init(|| messages!("repo"))["repo"]["worktrees"][key]
        .as_str()
        .expect("bundled worktree message")
}

pub(crate) fn submodule(section: &str, key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    let root = &TEXT.get_or_init(|| messages!("submodules"))["submodules"];
    let value = if section.is_empty() {
        &root[key]
    } else {
        &root[section][key]
    };
    value.as_str().expect("bundled submodule message")
}

pub(crate) fn lfs(key: &str) -> &'static str {
    static TEXT: OnceLock<serde_json::Value> = OnceLock::new();
    TEXT.get_or_init(|| messages!("repo"))["repo"]["lfs"][key]
        .as_str()
        .expect("bundled Git LFS message")
}

pub fn gitignore(key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| messages!("repo"))["repo"]["gitignore"][key]
        .as_str()
        .expect("bundled Gitignore editor message")
}

pub fn conflicts(key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let root = &TEXT.get_or_init(|| messages!("conflicts"))["conflicts"];
    key.split('.')
        .fold(root, |entry, part| &entry[part])
        .as_str()
        .expect("bundled conflict message")
}

pub fn ai_preview(key: &str) -> &'static str {
    static TEXT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| messages!("ai"))["ai"]["preview"][key]
        .as_str()
        .expect("bundled AI preview message")
}

// React Aria compares a prefix of the same UTF-16 length with base sensitivity.
pub fn matches_search_prefix(name: &str, query: &[u16]) -> bool {
    static COLLATOR: OnceLock<CollatorBorrowed<'static>> = OnceLock::new();
    let collator = COLLATOR.get_or_init(|| {
        let mut options = CollatorOptions::default();
        options.strength = Some(Strength::Primary);
        let mut prefs: CollatorPreferences = system()
            .map(|mut locale| {
                // POSIX file ordering distinguishes case even at primary strength.
                // The menu uses the language’s case-insensitive search tailoring.
                locale
                    .id
                    .variants
                    .remove(&icu_locale_core::subtags::variant!("posix"));
                locale.into()
            })
            .unwrap_or_default();
        prefs.collation_type = Some(CollationType::Search);
        Collator::try_new(prefs, options).unwrap_or_else(|_| {
            Collator::try_new(Default::default(), options).expect("compiled root collation")
        })
    });
    let prefix: Vec<_> = name.encode_utf16().take(query.len()).collect();
    collator.compare_utf16(&prefix, query).is_eq()
}

pub fn app_error(error: &gitwave_core::domain::error::AppError) -> String {
    static ERRORS: std::sync::OnceLock<[serde_json::Value; 3]> = std::sync::OnceLock::new();
    let catalogs = ERRORS.get_or_init(|| {
        [
            messages!("errors-git"),
            messages!("errors-usecases"),
            messages!("errors-infra"),
        ]
    });
    let template = catalogs.iter().find_map(|catalog| {
        error
            .code()
            .split('.')
            .try_fold(&catalog["errors"], |node, part| node.get(part))?
            .as_str()
    });
    let Some(template) = template else {
        return format!("{}: {}", error.category(), error.message());
    };
    let wire = serde_json::to_value(error).expect("serializable core error");
    interpolate(template, |key| wire["params"][key].as_str())
}

pub(crate) fn interpolate<'a>(
    template: &str,
    value_for: impl Fn(&str) -> Option<&'a str>,
) -> String {
    // Interpolate only placeholders in the template. Git paths and error
    // details can themselves contain literal braces.
    let mut parts = template.split("{{");
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        if let Some((key, rest)) = part.split_once("}}")
            && let Some(value) = value_for(key)
        {
            text.push_str(value);
            text.push_str(rest);
        } else {
            text.push_str("{{");
            text.push_str(part);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitwave_core::domain::{error::AppError, error_codes};

    #[test]
    fn history_errors_preserve_git_details_with_literal_template_syntax() {
        let path = "/tmp/{{error}}/仓库";
        let error = AppError::unknown_with(
            error_codes::usecases::REPO_OPEN_FAILED,
            "internal fallback",
            &[("error", path.to_owned())],
        );
        let expected = if crate::commit_header::chinese_ui() {
            format!("打开仓库失败：{path}")
        } else {
            format!("Failed to open repository: {path}")
        };
        assert_eq!(app_error(&error), expected);
        let unknown = AppError::unknown("test.untranslated", "missing");
        assert_eq!(app_error(&unknown), format!("Unknown: {unknown}"));
    }
}
