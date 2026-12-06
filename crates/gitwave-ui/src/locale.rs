use std::{collections::HashMap, fmt::Display, sync::OnceLock};

use gitwave_core::domain::error::AppError;
use nsh_core::{
    i18n::{add_translations, set_locale, translate},
    platform::Locale,
};
use serde_json::Value;

macro_rules! catalog_files {
    ($lang:literal, $($file:literal),+ $(,)?) => {
        &[$(include_str!(concat!("../../../assets/locales/", $lang, "/", $file, ".json"))),+]
    };
}

macro_rules! translations {
    ($lang:literal) => {
        catalog_files!(
            $lang,
            "about",
            "ai",
            "app",
            "branches",
            "changes",
            "commits",
            "common",
            "conflicts",
            "diff",
            "errors-git",
            "errors-infra",
            "errors-usecases",
            "menu",
            "palette",
            "quitGuard",
            "remotes",
            "repo",
            "settings",
            "ssh",
            "status",
            "submodules",
            "updater",
            "workspace",
        )
    };
}

fn flatten(prefix: &str, message: Value, output: &mut HashMap<String, String>) {
    match message {
        Value::Object(entries) => {
            for (name, value) in entries {
                let key = if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}.{name}")
                };
                flatten(&key, value, output);
            }
        }
        Value::String(message) => {
            output.insert(
                prefix.to_owned(),
                message.replace("{{", "%{").replace("}}", "}"),
            );
        }
        _ => {}
    }
}

type Messages = HashMap<String, HashMap<String, String>>;

fn bundled_messages() -> &'static Messages {
    static MESSAGES: OnceLock<Messages> = OnceLock::new();
    MESSAGES.get_or_init(|| {
        [("en", translations!("en")), ("zh", translations!("zh-CN"))]
            .into_iter()
            .map(|(language, files)| {
                let mut output = HashMap::new();
                for file in files {
                    let value = serde_json::from_str(file).expect("bundled GitWave locale");
                    flatten("", value, &mut output);
                }
                (language.to_owned(), output)
            })
            .collect()
    })
}

pub(crate) fn install() {
    add_translations(bundled_messages().clone());
}

pub(crate) fn apply(language: &str) {
    set_locale(match language {
        "en" | "zh-CN" => Locale::parse(language),
        _ => None,
    });
}

fn format_error_with(
    error: &AppError,
    resolve: impl FnOnce(&str, &[(&str, String)]) -> String,
) -> String {
    let key = format!("errors.{}", error.code());
    if !bundled_messages()
        .get("en")
        .is_some_and(|catalog| catalog.contains_key(&key))
    {
        return error.to_string();
    }
    let args: Vec<(&str, String)> = error
        .params()
        .iter()
        .map(|(name, value)| (*name, value.clone()))
        .collect();
    resolve(&key, &args)
}

pub(crate) fn error_message(error: &AppError) -> String {
    format_error_with(error, |key, args| {
        let display_args: Vec<(&str, &dyn Display)> = args
            .iter()
            .map(|(name, value)| (*name, value as &dyn Display))
            .collect();
        translate(key, None, &display_args)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitwave_core::domain::error_codes::git::{
        DELETE_LOCAL_TAG_AFTER_REMOTE_FAILED, DELETE_REMOTE_CHANGED, DELETE_REMOTE_TAG_FAILED,
        FETCH_AUTH_FAILED, FETCH_FAILED,
    };
    use nsh_core::i18n::Translations;

    fn error_message_in_locale(error: &AppError, locale: &str) -> String {
        static TRANSLATIONS: OnceLock<Translations> = OnceLock::new();
        let translations =
            TRANSLATIONS.get_or_init(|| Translations::from_map(bundled_messages().clone()));
        format_error_with(error, |key, args| translations.translate(locale, key, args))
    }

    #[test]
    fn error_message_localizes_and_interpolates_known_codes() {
        let err = AppError::version_conflict_with(
            DELETE_REMOTE_CHANGED,
            "the advertised branch on origin changed",
            &[("remote", "origin".to_owned())],
        );
        assert_eq!(
            error_message_in_locale(&err, "en"),
            "The branch or push destination on origin changed. Fetch and open Delete Branch again."
        );
        assert_eq!(
            error_message_in_locale(&err, "zh-CN"),
            "origin 上的分支或推送地址已变更。请执行 Fetch 后重新打开删除分支。"
        );

        let fetch_err = AppError::network_with(
            FETCH_FAILED,
            "fetch failed: connection refused",
            &[("error", "connection refused".to_owned())],
        );
        assert_eq!(
            error_message_in_locale(&fetch_err, "en"),
            "Fetch failed: connection refused"
        );
        assert_eq!(
            error_message_in_locale(&fetch_err, "zh-CN"),
            "获取失败：connection refused"
        );
    }

    #[test]
    fn error_message_handles_extra_params_and_unregistered_fallback() {
        let auth_err = AppError::credential_with(
            FETCH_AUTH_FAILED,
            "fetch auth: 401",
            &[
                ("remote", "origin".to_owned()),
                ("credential_origin", "https://github.com".to_owned()),
                ("error", "401".to_owned()),
            ],
        );
        assert_eq!(
            error_message_in_locale(&auth_err, "en"),
            "Fetch authentication failed: 401"
        );
        assert_eq!(
            error_message_in_locale(&auth_err, "zh-CN"),
            "获取认证失败：401"
        );

        let unknown = AppError::protocol("git.unregistered_code", "raw fallback");
        assert_eq!(
            error_message_in_locale(&unknown, "zh-CN"),
            "protocol error: raw fallback"
        );

        let remote_tag_err = AppError::network_with(
            DELETE_REMOTE_TAG_FAILED,
            "protected tag",
            &[("error", "protected tag".to_owned())],
        );
        assert_eq!(
            error_message_in_locale(&remote_tag_err, "en"),
            "Could not delete the remote tag: protected tag"
        );
        assert_eq!(
            error_message_in_locale(&remote_tag_err, "zh-CN"),
            "删除远程标签失败：protected tag"
        );

        let local_after_remote_err = AppError::protocol_with(
            DELETE_LOCAL_TAG_AFTER_REMOTE_FAILED,
            "permission denied",
            &[
                ("remote", "origin".to_owned()),
                ("error", "permission denied".to_owned()),
            ],
        );
        assert_eq!(
            error_message_in_locale(&local_after_remote_err, "en"),
            "Deleted remote tag on origin, but deleting the local tag failed: permission denied"
        );
        assert_eq!(
            error_message_in_locale(&local_after_remote_err, "zh-CN"),
            "已删除 origin 上的远程标签，但删除本地标签失败：permission denied"
        );
    }
}
