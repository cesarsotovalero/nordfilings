//! Model Context Protocol server over standard input and output, so that an assistant can
//! read statements and cite the filing behind each number.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, bail};
use chrono::NaiveDate;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::transport::stdio;
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::mapping::Mapping;
use crate::query::Company;
use crate::store::Store;

#[derive(Clone)]
pub struct Server {
    database: Arc<PathBuf>,
    mapping: Arc<Mapping>,
}

#[derive(Deserialize, JsonSchema)]
struct SearchArgs {
    /// Part of a company name, or a LEI.
    text: String,
    /// Two-letter country code: SE, NO, DK, FI or IS.
    country: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct StatementArgs {
    /// Company name or LEI.
    company: String,
    /// How many years to return, newest first. Default 5.
    years: Option<usize>,
    /// Only use filings known on this day (YYYY-MM-DD). Use it for historical analysis.
    as_of: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ExplainArgs {
    /// Company name or LEI.
    company: String,
    /// Item id from get_statements, such as revenue, ebitda or net_debt.
    item: String,
    /// Last day of the fiscal year (YYYY-MM-DD), from get_statements.
    period_end: String,
    /// Only use filings known on this day (YYYY-MM-DD).
    as_of: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct QualityArgs {
    /// Two-letter country code. Leave out for all countries.
    country: Option<String>,
}

impl Server {
    pub fn new(database: PathBuf, mapping: Mapping) -> Self {
        Self {
            database: Arc::new(database),
            mapping: Arc::new(mapping),
        }
    }

    /// Tool errors go back to the assistant as text, so that it can correct its call.
    async fn ask<T: Serialize>(
        &self,
        question: impl FnOnce(&Store, &Mapping) -> Result<T> + Send + 'static,
    ) -> Result<String, String> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            let answer = question(&Store::open(&this.database)?, &this.mapping)?;
            Ok(serde_json::to_string(&answer)?)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e: anyhow::Error| format!("{e:#}"))
    }
}

/// Resolves a name to one company, or says which ones it could be.
pub fn resolve(store: &Store, text: &str) -> Result<Company> {
    let mut found = store.find_company(text)?;
    match found.len() {
        0 => bail!("no company matches {text:?}"),
        1 => Ok(found.remove(0)),
        _ => {
            let names: Vec<_> = found.iter().map(|c| format!("{} ({})", c.name, c.id)).collect();
            bail!("{text:?} matches several companies: {}", names.join(", "))
        }
    }
}

fn day(text: Option<&str>) -> Result<Option<NaiveDate>> {
    match text {
        Some(t) => {
            Ok(Some(t.parse().map_err(|_| {
                anyhow::anyhow!("{t:?} is not a date like 2024-12-31")
            })?))
        }
        None => Ok(None),
    }
}

#[tool_router]
impl Server {
    #[tool(
        description = "Find listed Nordic companies by name or LEI. Returns the latest year on file for each."
    )]
    async fn search_companies(&self, Parameters(a): Parameters<SearchArgs>) -> Result<String, String> {
        self.ask(move |store, _| store.companies(&a.text, a.country.as_deref(), 20, 0))
            .await
    }

    #[tool(
        description = "Income statement, balance sheet and cash flow of a company by year, in full currency units. A cell is flagged when an accounting check on it fails, and restated when a later filing changed it."
    )]
    async fn get_statements(&self, Parameters(a): Parameters<StatementArgs>) -> Result<String, String> {
        self.ask(move |store, mapping| {
            let company = resolve(store, &a.company)?;
            store.statements(
                mapping,
                &company.id,
                day(a.as_of.as_deref())?,
                Some(a.years.unwrap_or(5)),
            )
        })
        .await
    }

    #[tool(
        description = "Trace one number to its source: the tagged fact in the filed report with a link, the formula if it is computed, the checks it is part of, and what earlier filings said."
    )]
    async fn explain_value(&self, Parameters(a): Parameters<ExplainArgs>) -> Result<String, String> {
        self.ask(move |store, mapping| {
            let company = resolve(store, &a.company)?;
            let Some(end) = day(Some(&a.period_end))? else {
                bail!("period_end is missing");
            };
            match store.explain(mapping, &company.id, &a.item, end, day(a.as_of.as_deref())?)? {
                Some(explanation) => Ok(explanation),
                None => bail!("{} has no {} for the year ending {end}", company.name, a.item),
            }
        })
        .await
    }

    #[tool(description = "Share of filings that pass each accounting identity, and the filings that fail.")]
    async fn data_quality(&self, Parameters(a): Parameters<QualityArgs>) -> Result<String, String> {
        self.ask(move |store, mapping| store.quality(mapping, a.country.as_deref(), 20))
            .await
    }
}

#[tool_handler(
    name = "nordfilings",
    instructions = "Annual financial statements of listed Nordic companies, read from their filed ESEF reports. Quote the filing and its link when you use a number, say when a number is flagged or restated, and never fill in a missing one."
)]
impl ServerHandler for Server {}

pub async fn serve(server: Server) -> Result<()> {
    server.serve(stdio()).await?.waiting().await?;
    Ok(())
}
