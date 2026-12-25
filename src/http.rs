//! Polite downloads: one client, a clear user agent, and retries for temporary failures.

use std::time::Duration;

use anyhow::{Context, Result};
use reqwest::StatusCode;

pub struct Http {
    client: reqwest::Client,
}

impl Http {
    pub fn new(user_agent: &str) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(120))
            .build()?;
        Ok(Self { client })
    }

    /// Returns `None` for a missing page. Retries server and connection errors.
    pub async fn get(&self, url: &str) -> Result<Option<Vec<u8>>> {
        self.get_unless(url, None).await
    }

    /// Like `get`, but a server error whose text contains `permanent` also means there is nothing to read.
    pub async fn get_unless(&self, url: &str, permanent: Option<&str>) -> Result<Option<Vec<u8>>> {
        let mut wait = Duration::from_secs(1);
        for attempt in 1.. {
            let error = match self.client.get(url).send().await {
                Ok(r) if r.status() == StatusCode::NOT_FOUND => return Ok(None),
                Ok(r) if r.status().is_success() => match r.bytes().await {
                    Ok(body) => return Ok(Some(body.to_vec())),
                    Err(e) => anyhow::Error::from(e),
                },
                Ok(r) => {
                    let status = r.status();
                    let text = r.text().await.unwrap_or_default();
                    if permanent.is_some_and(|p| text.contains(p)) {
                        return Ok(None);
                    }
                    let error = anyhow::anyhow!("{url} answered {status}");
                    if !status.is_server_error() && status != StatusCode::TOO_MANY_REQUESTS {
                        return Err(error);
                    }
                    error
                }
                Err(e) => e.into(),
            };
            if attempt == 4 {
                return Err(error.context(format!("gave up on {url}")));
            }
            tracing::debug!(%error, "retrying");
            tokio::time::sleep(wait).await;
            wait *= 2;
        }
        unreachable!("the loop returns on its last attempt")
    }

    pub async fn download(&self, url: &str) -> Result<Vec<u8>> {
        self.get(url)
            .await?
            .with_context(|| format!("{url} does not exist"))
    }
}
