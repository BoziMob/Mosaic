use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use url::Url;

/// Optional mirror locations, resolved from inside the selected builder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildMirrors {
    pub sstate: Vec<String>,
    pub sources: Vec<String>,
    pub hash_server_upstream: Option<String>,
}

impl BuildMirrors {
    pub fn is_empty(&self) -> bool {
        self.sstate.is_empty() && self.sources.is_empty() && self.hash_server_upstream.is_none()
    }

    pub fn validate(&self) -> Result<()> {
        for (label, urls) in [
            ("Shared-state mirror", &self.sstate),
            ("Source mirror", &self.sources),
        ] {
            for (index, value) in urls.iter().enumerate() {
                ensure!(
                    safe_location(value)
                        && value.split_once("://").is_some_and(|(scheme, location)| {
                            match scheme {
                                "http" | "https" | "ftp" => network_url(value, location),
                                "file" => location.starts_with('/') && Url::parse(value).is_ok(),
                                _ => false,
                            }
                        }),
                    "{label} {} requires an HTTP, HTTPS, FTP or absolute file:// URL without credentials, query or fragment",
                    index + 1,
                );
            }
        }
        if let Some(value) = &self.hash_server_upstream {
            ensure!(
                safe_location(value)
                    && match value.split_once("://") {
                        Some(("ws" | "wss", location)) => network_url(value, location),
                        Some(_) => false,
                        None => Url::parse(&format!("tcp://{value}")).is_ok_and(|url| {
                            url.has_host()
                                && url.path().is_empty()
                                && url.port().is_some_and(|port| port > 0)
                        }),
                    },
                "Upstream hash server requires host:port or a ws:// or wss:// URL without credentials, query or fragment",
            );
        }
        Ok(())
    }

    pub fn cli_args(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.sstate
            .iter()
            .map(|url| ("--sstate-mirror", url.as_str()))
            .chain(
                self.sources
                    .iter()
                    .map(|url| ("--source-mirror", url.as_str())),
            )
            .chain(
                self.hash_server_upstream
                    .as_deref()
                    .map(|server| ("--hash-server-upstream", server)),
            )
    }

    pub(crate) fn bitbake_config(&self) -> Result<String> {
        self.validate()?;
        let mut config = String::new();
        if !self.sstate.is_empty() {
            let pairs = self.sstate.iter().map(|url| {
                let (scheme, location) = url.split_once("://").expect("validated mirror URL");
                let location = location.trim_end_matches('/');
                let location = location.strip_suffix("/PATH").unwrap_or(location);
                let filename = if url.starts_with("file://") {
                    ""
                } else {
                    ";downloadfilename=PATH"
                };
                format!("file://.* {scheme}://{location}/PATH{filename}")
            });
            append_pairs(&mut config, "SSTATE_MIRRORS:append", pairs);
        }
        if !self.sources.is_empty() {
            // Use the same fetcher patterns as the pinned own-mirrors class.
            let patterns = [
                "svn://.*/.*",
                "git://.*/.*",
                "gitsm://.*/.*",
                "hg://.*/.*",
                "p4://.*/.*",
                "https?://.*/.*",
                "ftp://.*/.*",
                "npm://.*/?.*",
                "s3://.*/.*",
                "crate://.*/.*",
                "gs://.*/.*",
            ];
            let pairs = self.sources.iter().flat_map(|url| {
                let (scheme, location) = url.split_once("://").expect("validated mirror URL");
                let location = location.trim_end_matches('/');
                patterns
                    .into_iter()
                    .map(move |pattern| format!("{pattern} {scheme}://{location}/"))
            });
            append_pairs(&mut config, "PREMIRRORS:prepend", pairs);
        }
        if let Some(server) = &self.hash_server_upstream {
            config.push_str(&format!("BB_HASHSERVE_UPSTREAM = \"{server}\"\n"));
        }
        Ok(config)
    }
}

// Keep values literal in both BitBake configuration and fetcher mirror syntax.
fn safe_location(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-._~%:/[]+".contains(&byte))
}

fn network_url(value: &str, location: &str) -> bool {
    !location.starts_with('/') && Url::parse(value).is_ok_and(|url| url.has_host())
}

fn append_pairs(config: &mut String, variable: &str, pairs: impl Iterator<Item = String>) {
    config.push_str(&format!(
        "{variable} = \" {} \"\n",
        pairs.collect::<Vec<_>>().join(" \\\n    ")
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_malformed_or_nonliteral_mirror_values() {
        for value in [
            "https:///missing-host",
            "https://user:password@cache.example.com/sstate",
            "https://cache.example.com/sstate\nBB_NO_NETWORK",
            "https://cache.example.com/${TOPDIR}",
            "https://cache.example.com/sstate;downloadfilename=other",
            "file://relative/mirror",
        ] {
            let mirrors = BuildMirrors {
                sstate: vec![value.into()],
                ..Default::default()
            };
            assert!(mirrors.bitbake_config().is_err(), "{value:?}");
        }
    }
}
