//! Capture the full reference chain, including aliases that share a tip.
use gitwave_git::git2_adapter::raw_git_error;
use std::{
    fs,
    io::ErrorKind,
    path::{Component, Path},
};

use gitwave_git::backend::{Oid, Repository};

use super::{filesystem_error, AppError, Result};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct ReferenceChain {
    pub(super) branch_chain: Vec<String>,
    pub(super) tip: Oid,
}

impl ReferenceChain {
    pub(super) fn read(
        repo: &Repository,
        start: &str,
        changed: impl Fn() -> AppError,
    ) -> Result<Self> {
        let is_head = start == "HEAD";
        let mut branch_chain = if is_head {
            require_git_file(repo.path(), &repo.path().join(start))?;
            Vec::new()
        } else {
            require_git_file(repo.commondir(), &repo.commondir().join(start))?;
            vec![start.to_owned()]
        };
        let mut reference = repo.find_reference(start).map_err(raw_git_error)?;
        for _ in 0..=16 {
            let Some(target) = reference.symbolic_target_bytes() else {
                return Ok(Self {
                    branch_chain,
                    tip: reference.target().ok_or_else(&changed)?,
                });
            };
            let name = std::str::from_utf8(target).map_err(|_| changed())?;
            let common_ref = name.starts_with("refs/heads/")
                || (!is_head
                    && (name.starts_with("refs/remotes/") || name.starts_with("refs/tags/")));
            if !common_ref || branch_chain.iter().any(|branch| branch == name) {
                return Err(changed());
            }
            require_git_file(repo.commondir(), &repo.commondir().join(name))?;
            branch_chain.push(name.to_owned());
            reference = repo.find_reference(name).map_err(raw_git_error)?;
        }
        Err(changed())
    }

    pub(super) fn terminal_branch(&self) -> Option<&str> {
        self.branch_chain.last().map(String::as_str)
    }
}

pub(super) fn require_git_file(root: &Path, path: &Path) -> Result<()> {
    let invalid = |path: &Path| {
        filesystem_error(std::io::Error::new(
            ErrorKind::InvalidInput,
            format!("Unexpected Git metadata path: {}", path.display()),
        ))
    };
    let relative = path.strip_prefix(root).map_err(|_| invalid(path))?;
    let mut current = root.to_owned();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return Err(invalid(path));
        };
        current.push(name);
        let entry = match fs::symlink_metadata(&current) {
            Ok(entry) => entry,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(filesystem_error(error)),
        };
        let expected_type = if components.peek().is_some() {
            entry.is_dir()
        } else {
            entry.is_file()
        };
        if !expected_type {
            return Err(invalid(&current));
        }
    }
    Ok(())
}
