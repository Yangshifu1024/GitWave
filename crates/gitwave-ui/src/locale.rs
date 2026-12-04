use std::{collections::HashMap, sync::OnceLock};

use nsh_core::{
    i18n::{add_translations, set_locale},
    platform::Locale,
};
use serde_json::Value;

pub(crate) const LANGUAGE_KEY: &str = "gitwave.language";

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

pub(crate) fn install() {
    type Messages = HashMap<String, HashMap<String, String>>;
    static MESSAGES: OnceLock<Messages> = OnceLock::new();
    add_translations(
        MESSAGES
            .get_or_init(|| {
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
            .clone(),
    );
}

pub(crate) fn apply(language: &str) {
    set_locale(match language {
        "en" | "zh-CN" => Locale::parse(language),
        _ => None,
    });
}
