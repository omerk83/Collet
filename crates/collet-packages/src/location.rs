//! Where a registry is, and reading a file from it.

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use crate::{Error, INDEX, Index, io};

const INDEX_LIMIT: u64 = 4 << 20;

/// A registry: a folder (a checkout of its repository) or an HTTPS address its files are
/// served under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// A folder on this computer.
    Folder(PathBuf),
    /// `https://…`, without the trailing slash.
    Url(String),
}

impl Location {
    /// What the person typed. Plain `http` is refused: whoever is on the way could change both
    /// the index and the files.
    pub fn parse(text: &str) -> Result<Location, Error> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Invalid(
                "no package registry is set (the setting `package_registry`, or --registry)"
                    .to_owned(),
            ));
        }
        let lower = text.to_ascii_lowercase();
        if lower.starts_with("https://") {
            return Ok(Location::Url(text.trim_end_matches('/').to_owned()));
        }
        if lower.contains("://") {
            return Err(Error::Invalid(format!(
                "{text}: a registry is a folder or an https:// address"
            )));
        }
        Ok(Location::Folder(PathBuf::from(text)))
    }

    /// The registry's list of packages.
    pub fn read_index(&self) -> Result<Index, Error> {
        Index::parse(&self.read(INDEX, INDEX_LIMIT)?)
    }

    /// The file at `path` (checked names only), at most `limit` bytes.
    pub(crate) fn read(&self, path: &str, limit: u64) -> Result<Vec<u8>, Error> {
        let too_large = || Error::Invalid(format!("{path}: larger than {limit} bytes"));
        match self {
            Location::Folder(folder) => {
                let file = folder.join(path);
                let mut bytes = Vec::new();
                std::fs::File::open(&file)
                    .map_err(io(&file))?
                    .take(limit + 1)
                    .read_to_end(&mut bytes)
                    .map_err(io(&file))?;
                if bytes.len() as u64 > limit {
                    return Err(too_large());
                }
                Ok(bytes)
            }
            Location::Url(base) => {
                let url = format!("{base}/{path}");
                let agent: ureq::Agent = ureq::Agent::config_builder()
                    .https_only(true)
                    .timeout_connect(Some(Duration::from_secs(20)))
                    .timeout_global(Some(Duration::from_secs(300)))
                    .build()
                    .into();
                let mut response = agent
                    .get(&url)
                    .call()
                    .map_err(|e| Error::Fetch(format!("{url}: {e}")))?;
                response
                    .body_mut()
                    .with_config()
                    .limit(limit)
                    .read_to_vec()
                    .map_err(|e| Error::Fetch(format!("{url}: {e}")))
            }
        }
    }

    /// The location as the person would type it.
    pub fn text(&self) -> String {
        match self {
            Location::Folder(folder) => folder.display().to_string(),
            Location::Url(url) => url.clone(),
        }
    }
}
