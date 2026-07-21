use std::path::PathBuf;

#[derive(thiserror::Error, Debug)]
pub enum ProveSpecError {
    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{path} has no YAML frontmatter (expected a leading `---` delimited block)")]
    MissingFrontmatter { path: PathBuf },

    #[error("failed to parse frontmatter in {path}: {source}")]
    FrontmatterParse {
        path: PathBuf,
        #[source]
        source: serde_yaml::Error,
    },

    #[error("spec {id} failed schema validation:\n{errors}")]
    SchemaValidation { id: String, errors: String },

    #[error("duplicate requirement id {id} in spec {spec_id}")]
    DuplicateRequirementId { spec_id: String, id: String },

    #[error("requirement {req_id} in spec {spec_id} depends on unknown requirement {dep_id}")]
    UnknownDependency {
        spec_id: String,
        req_id: String,
        dep_id: String,
    },

    #[error("lockfile at {path} is invalid: {source}")]
    LockfileParse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

pub type Result<T> = std::result::Result<T, ProveSpecError>;
