//! Client for filings.xbrl.org, the public index of ESEF annual reports.
//! API notes: <https://filings.xbrl.org/docs/api>

use std::cmp::Reverse;
use std::collections::HashMap;

use anyhow::{Context, Result};
use jiff::civil::Date;
use serde::Deserialize;

use crate::http::Http;
use crate::store::Listing;

pub const BASE_URL: &str = "https://filings.xbrl.org";

pub struct Client<'a> {
    pub http: &'a Http,
    pub base: String,
}

impl Client<'_> {
    /// All reports whose period ends in `year`. The index keeps one file per year.
    pub async fn index(&self, year: i32) -> Result<Vec<Listing>> {
        let url = format!("{}/indexes/filings-{year}.json", self.base);
        match self.http.get(&url).await? {
            Some(body) => parse_index(&body, &self.base).with_context(|| format!("cannot read {url}")),
            None => Ok(Vec::new()),
        }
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
        // A publication date before the end of the period is a mistake in the source. The day the
        // index added a report is later than its publication, sometimes by months.
        let (known_on, known_basis) = match day(&a.published).filter(|p| *p > period_end) {
            Some(published) => (published, "published"),
            None => (added, "indexed"),
        };
        listings.push(Listing {
            id: a.fxo_id,
            company_id: lei.clone(),
            company: company.clone(),
            country: a.country,
            source: "ESEF",
            scope: "group",
            period_end,
            known_on,
            known_basis,
            json_url: absolute(a.json_url),
            viewer_url: absolute(a.viewer_url),
            report_url: absolute(a.report_url),
            package_url: absolute(a.package_url),
        });
    }
    // Latest first, so that a limit takes annual reports before the interim reports of the same year.
    listings.sort_by_key(|l| Reverse(l.period_end));
    Ok(listings)
}

/// The date part of a timestamp such as `2024-03-15 10:20:30.123`.
fn day(text: &Option<String>) -> Option<Date> {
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
        assert_eq!(first.company, "Exempel Förr AB", "the latest period comes first");
        assert_eq!(
            (first.known_on, first.known_basis),
            ("2023-03-20".parse().unwrap(), "published")
        );
        assert_eq!(listings[1].known_basis, "indexed");
        assert_eq!(
            first.json_url.as_deref(),
            Some("https://filings.xbrl.org/EXEMPEL00000000000A1/2022-12-31/ESEF/SE/0/exempel.json")
        );
        assert_eq!(listings[2].json_url, None);
    }
}
