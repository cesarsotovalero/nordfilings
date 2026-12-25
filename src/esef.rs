//! Client for filings.xbrl.org, the public index of ESEF annual reports.
//! API notes: <https://filings.xbrl.org/docs/api>

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::NaiveDate;
use reqwest::StatusCode;
use serde::Deserialize;

pub const BASE_URL: &str = "https://filings.xbrl.org";

/// One annual report as listed in the index.
#[derive(Debug, Clone, PartialEq)]
pub struct Listing {
    /// Index identifier: LEI, reporting date, filing system, country and entry number.
    pub id: String,
    pub lei: String,
    pub company: String,
    pub country: String,
    pub period_end: NaiveDate,
    /// The day the source published the report, where the source says so.
    pub published: Option<NaiveDate>,
    /// The day the index picked the report up. Later than publication, sometimes by months.
    pub added: NaiveDate,
    pub json_url: Option<String>,
    pub viewer_url: Option<String>,
    pub report_url: Option<String>,
    pub package_url: Option<String>,
}

pub struct Client {
    http: reqwest::Client,
    base: String,
}

impl Client {
    pub fn new(base: &str, user_agent: &str) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(120))
            .build()?;
        Ok(Self {
            http,
            base: base.trim_end_matches('/').to_owned(),
        })
    }

    /// All reports whose period ends in `year`. The index keeps one file per year.
    pub async fn index(&self, year: i32) -> Result<Vec<Listing>> {
        let url = format!("{}/indexes/filings-{year}.json", self.base);
        match self.fetch(&url).await? {
            Some(body) => parse_index(&body, &self.base).with_context(|| format!("cannot read {url}")),
            None => Ok(Vec::new()),
        }
    }

    pub async fn download(&self, url: &str) -> Result<Vec<u8>> {
        self.fetch(url)
            .await?
            .with_context(|| format!("{url} does not exist"))
    }

    /// Retries server and connection errors. Returns `None` for a missing page.
    async fn fetch(&self, url: &str) -> Result<Option<Vec<u8>>> {
        let mut wait = Duration::from_secs(1);
        for attempt in 1.. {
            let error = match self.http.get(url).send().await {
                Ok(r) if r.status() == StatusCode::NOT_FOUND => return Ok(None),
                Ok(r) if r.status().is_success() => match r.bytes().await {
                    Ok(body) => return Ok(Some(body.to_vec())),
                    Err(e) => anyhow::Error::from(e),
                },
                Ok(r) => {
                    let status = r.status();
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
}

#[derive(Deserialize)]
struct Page {
    data: Vec<FilingResource>,
    #[serde(default)]
    included: Vec<EntityResource>,
}

#[derive(Deserialize)]
struct FilingResource {
    attributes: FilingAttributes,
    relationships: Relationships,
}

#[derive(Deserialize)]
struct FilingAttributes {
    fxo_id: String,
    country: String,
    period_end: Option<String>,
    date_added: Option<String>,
    published: Option<String>,
    json_url: Option<String>,
    viewer_url: Option<String>,
    report_url: Option<String>,
    package_url: Option<String>,
}

#[derive(Deserialize)]
struct Relationships {
    entity: Link,
}

#[derive(Deserialize)]
struct Link {
    data: Option<LinkTarget>,
}

#[derive(Deserialize)]
struct LinkTarget {
    id: String,
}

#[derive(Deserialize)]
struct EntityResource {
    id: String,
    attributes: serde_json::Value,
}

fn parse_index(body: &[u8], base: &str) -> Result<Vec<Listing>> {
    let page: Page = serde_json::from_slice(body)?;
    let entities: HashMap<String, (String, String)> = page
        .included
        .into_iter()
        .filter_map(|e| {
            let text = |key: &str| Some(e.attributes.get(key)?.as_str()?.trim().to_owned());
            Some((e.id.clone(), (text("identifier")?, text("name")?)))
        })
        .collect();
    let mut listings = Vec::new();
    for filing in page.data {
        let a = filing.attributes;
        let entity = filing.relationships.entity.data.and_then(|d| entities.get(&d.id));
        let (Some((lei, company)), Some(period_end), Some(added)) =
            (entity, day(&a.period_end), day(&a.date_added))
        else {
            tracing::warn!(filing = a.fxo_id, "index entry has no company or date, skipped");
            continue;
        };
        let absolute = |url: Option<String>| {
            url.map(|u| {
                if u.starts_with('/') {
                    format!("{base}{u}")
                } else {
                    u
                }
            })
        };
        listings.push(Listing {
            id: a.fxo_id,
            lei: lei.clone(),
            company: company.clone(),
            country: a.country,
            period_end,
            published: day(&a.published),
            added,
            json_url: absolute(a.json_url),
            viewer_url: absolute(a.viewer_url),
            report_url: absolute(a.report_url),
            package_url: absolute(a.package_url),
        });
    }
    Ok(listings)
}

/// The date part of a timestamp such as `2024-03-15 10:20:30.123`.
fn day(text: &Option<String>) -> Option<NaiveDate> {
    text.as_deref()?.get(..10)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_index_format() {
        let body = include_bytes!("../tests/fixtures/index.json");
        let listings = parse_index(body, BASE_URL).unwrap();
        assert_eq!(listings.len(), 3, "the entry without a company is skipped");
        let first = &listings[0];
        assert_eq!(first.company, "Exempel AB");
        assert_eq!(first.published, Some("2023-03-20".parse().unwrap()));
        assert_eq!(
            first.json_url.as_deref(),
            Some("https://filings.xbrl.org/EXEMPEL00000000000A1/2022-12-31/ESEF/SE/0/exempel.json")
        );
        assert_eq!(listings[2].json_url, None);
    }
}
