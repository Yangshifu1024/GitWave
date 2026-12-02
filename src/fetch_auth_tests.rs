use super::{allow_prompt, challenge, credentials_accepted};
use gitwave_core::domain::{
    error::AppError,
    error_codes::git::{self, CLONE_AUTH_FAILED, FETCH_AUTH_FAILED, PUSH_AUTH_FAILED},
};

fn auth(code: &'static str) -> AppError {
    AppError::credential_with(
        code,
        "auth failed",
        &[
            ("remote", "origin".to_owned()),
            ("credential_origin", "https://github.com".to_owned()),
        ],
    )
}

#[test]
fn an_http_auth_failure_names_the_remote_and_its_credential_origin() {
    for code in [FETCH_AUTH_FAILED, PUSH_AUTH_FAILED, CLONE_AUTH_FAILED] {
        assert_eq!(
            challenge(&auth(code)),
            Some(("origin".to_owned(), "https://github.com".to_owned()))
        );
    }
}

#[test]
fn a_prompt_needs_both_parameters_and_ignores_other_failures() {
    let missing_origin = AppError::credential_with(
        FETCH_AUTH_FAILED,
        "auth failed",
        &[("remote", "origin".to_owned())],
    );
    let missing_remote = AppError::credential_with(
        FETCH_AUTH_FAILED,
        "auth failed",
        &[("credential_origin", "https://github.com".to_owned())],
    );
    assert!(challenge(&missing_origin).is_none());
    assert!(challenge(&missing_remote).is_none());
    assert!(challenge(&auth(git::AUTH_FAILED)).is_none());
    assert!(challenge(&auth(git::SUBMODULE_AUTH_FAILED)).is_none());
    assert!(challenge(&auth(git::FETCH_FAILED)).is_none());
    assert!(challenge(&AppError::network(git::FETCH_FAILED, "offline")).is_none());
}

#[test]
fn the_prompt_opens_once_for_a_user_started_attempt() {
    assert!(allow_prompt(false, false));
    assert!(!allow_prompt(true, false));
    assert!(!allow_prompt(false, true));
    assert!(!allow_prompt(true, true));
}

#[test]
fn blank_credentials_are_rejected_without_trimming_the_token() {
    assert!(!credentials_accepted("", "secret"));
    assert!(!credentials_accepted("   ", "secret"));
    assert!(!credentials_accepted("octocat", ""));
    assert!(credentials_accepted(" octocat ", " secret "));
}
