//! File-generation helpers for `provespec init` and `provespec spec new`.

use std::path::{Path, PathBuf};

use crate::error::{Result, ProveSpecError};

pub const SPEC_TEMPLATE: &str = include_str!("../../../templates/spec.md.tmpl");
pub const CONFIG_TEMPLATE: &str = include_str!("../../../templates/provespec.yml.tmpl");

fn write_new(path: &Path, contents: &str) -> Result<()> {
    if path.exists() {
        return Err(ProveSpecError::Other(anyhow::anyhow!(
            "{} already exists, refusing to overwrite",
            path.display()
        )));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| ProveSpecError::Io {
            path: parent.to_path_buf(),
            source: e,
        })?;
    }
    std::fs::write(path, contents).map_err(|e| ProveSpecError::Io {
        path: path.to_path_buf(),
        source: e,
    })
}

/// Scaffolds `specs/`, `.provespec.yml`, and a copy of the spec template into
/// a target repo. Idempotent-ish: leaves existing files alone.
pub fn init(repo_root: &Path) -> Result<Vec<PathBuf>> {
    let mut created = Vec::new();

    let specs_dir = repo_root.join("specs");
    std::fs::create_dir_all(&specs_dir).map_err(|e| ProveSpecError::Io {
        path: specs_dir.clone(),
        source: e,
    })?;

    let config_path = crate::config::Config::default_path(repo_root);
    if !config_path.exists() {
        write_new(&config_path, CONFIG_TEMPLATE)?;
        created.push(config_path);
    }

    Ok(created)
}

/// Creates `specs/<slug>/spec.md` from the template, substituting the slug
/// and title placeholders.
pub fn new_spec(repo_root: &Path, slug: &str) -> Result<PathBuf> {
    let title = slug
        .split(['-', '_'])
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");

    let contents = SPEC_TEMPLATE
        .replace("{{slug}}", slug)
        .replace("{{title}}", &title);

    let path = repo_root.join("specs").join(slug).join("spec.md");
    write_new(&path, &contents)?;
    Ok(path)
}
