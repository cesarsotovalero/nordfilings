//! The pipeline: index, download, parse, normalise, store.

use std::collections::BTreeSet;
use std::fs::File;
use std::path::PathBuf;

use anyhow::{Context, Result};
use futures::{StreamExt, stream};
use jiff::ZonedDateTime;
use serde::Serialize;

use crate::http::Http;
use crate::lake::Lake;
use crate::mapping::Mapping;
use crate::normalise::normalise;
use crate::oim::{Fact, read_facts};
use crate::store::{Listing, Store};
use crate::{esef, norway, sweden};

/// Parallel downloads. The index is a free public service, so stay modest.
const DOWNLOADS: usize = 4;

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Summary {
    pub listed: usize,
    pub new: usize,
    pub already_stored: usize,
    /// Listed without machine-readable data.
    pub without_data: usize,
    pub failed: Vec<String>,
}

pub struct Scope {
    pub years: Vec<i32>,
    pub countries: BTreeSet<String>,
    /// Only companies whose name contains this text or whose LEI equals it.
    pub company: Option<String>,
    pub limit: Option<usize>,
}

impl Scope {
    fn includes(&self, listing: &Listing) -> bool {
        self.countries.contains(&listing.country)
            && self.company.as_deref().is_none_or(|c| {
                listing.company_id.eq_ignore_ascii_case(c)
                    || listing.company.to_lowercase().contains(&c.to_lowercase())
            })
    }
}

pub async fn sync_esef(
    client: &esef::Client<'_>,
    lake: &Lake,
    store: &mut Store,
    mapping: &Mapping,
    scope: &Scope,
) -> Result<Summary> {
    let mut summary = Summary::default();
    let mut wanted = Vec::new();
    for &year in &scope.years {
        let listings = client.index(year).await?;
        tracing::info!(year, listed = listings.len(), "read the index");
        for listing in listings.into_iter().filter(|l| scope.includes(l)) {
            if scope.limit.is_some_and(|max| summary.listed >= max) {
                break;
            }
            summary.listed += 1;
            let stored = store.register(&listing)?;
            match (stored, listing.json_url) {
                (Some(_), _) => summary.already_stored += 1,
                (None, None) => summary.without_data += 1,
                (None, Some(url)) => wanted.push((listing.id, url)),
            }
        }
    }

    let total = wanted.len();
    let http: &Http = client.http;
    let mut downloads = stream::iter(wanted)
        .map(|(id, url)| async move {
            let body = http.download(&url).await;
            (id, body)
        })
        .buffer_unordered(DOWNLOADS);
    while let Some((id, body)) = downloads.next().await {
        // One unreadable report must not stop the rest.
        match body.and_then(|bytes| process(&id, &bytes, lake, store, mapping)) {
            Ok(()) => summary.new += 1,
            Err(error) => {
                tracing::warn!(filing = id, "{error:#}");
                summary.failed.push(id);
            }
        }
        let done = summary.new + summary.failed.len();
        if done % 25 == 0 || done == total {
            tracing::info!("{done} of {total} filings done");
        }
    }
    Ok(summary)
}

fn process(id: &str, bytes: &[u8], lake: &Lake, store: &mut Store, mapping: &Mapping) -> Result<()> {
    save(id, &lake.put(bytes)?, &read_facts(bytes)?, store, mapping)
}

fn save(id: &str, raw_hash: &str, facts: &[Fact], store: &mut Store, mapping: &Mapping) -> Result<()> {
    store.save(id, raw_hash, facts, &normalise(facts, mapping), &mapping.version)
}

/// Reads the accounts of Norwegian companies. The register serves three years, and the store
/// keeps the ones that drop out of it later.
pub async fn sync_norway(
    client: &norway::Client<'_>,
    lake: &Lake,
    store: &mut Store,
    mapping: &Mapping,
    units: Vec<norway::Unit>,
) -> Result<Summary> {
    let mut summary = Summary::default();
    let today = ZonedDateTime::now().date();
    let mut downloads = stream::iter(units)
        .map(|unit| async move {
            let body = client.accounts(&unit.number).await;
            (unit, body)
        })
        .buffer_unordered(DOWNLOADS);
    while let Some((unit, body)) = downloads.next().await {
        let read = body.and_then(|body| match body {
            Some(bytes) => {
                let hash = lake.put(&bytes)?;
                Ok(Some((
                    hash,
                    norway::read_accounts(&bytes, &unit, &client.base, today)?,
                )))
            }
            None => Ok(None),
        });
        match read {
            Ok(None) => summary.without_data += 1,
            Ok(Some((hash, filings))) => {
                for (listing, facts) in filings {
                    summary.listed += 1;
                    if store.register(&listing)?.is_some() {
                        summary.already_stored += 1;
                    } else {
                        save(&listing.id, &hash, &facts, store, mapping)?;
                        summary.new += 1;
                    }
                }
            }
            Err(error) => {
                tracing::warn!(company = unit.number, "{error:#}");
                summary.failed.push(unit.number);
            }
        }
    }
    Ok(summary)
}

/// Reads the Swedish annual reports in weekly files from Bolagsverket.
pub fn sync_sweden(files: &[PathBuf], lake: &Lake, store: &mut Store, mapping: &Mapping) -> Result<Summary> {
    let mut summary = Summary::default();
    for path in files {
        let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let mut archive = sweden::Archive::open(file)?;
        for index in 0..archive.len() {
            let (name, package) = archive.package(index)?;
            let read = package.and_then(|report| {
                let Some(sweden::Report { listing, page, facts }) = report else {
                    summary.without_data += 1;
                    return Ok(());
                };
                summary.listed += 1;
                if store.register(&listing)?.is_some() {
                    summary.already_stored += 1;
                } else {
                    save(&listing.id, &lake.put(&page)?, &facts, store, mapping)?;
                    summary.new += 1;
                }
                Ok(())
            });
            if let Err(error) = read {
                tracing::warn!(package = name, "{error:#}");
                summary.failed.push(name);
            }
        }
    }
    Ok(summary)
}

/// Applies the current mapping to every stored filing, without downloading anything.
pub fn rebuild(store: &mut Store, mapping: &Mapping) -> Result<usize> {
    let filings = store.filings_with_facts()?;
    for id in &filings {
        let facts = store.facts(id)?;
        store.save_derived(id, &normalise(&facts, mapping), &mapping.version)?;
    }
    Ok(filings.len())
}
