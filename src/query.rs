//! Questions the store answers. The command line, the HTTP API and the MCP server share them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::Result;
use jiff::civil::Date;
use rusqlite::{OptionalExtension, Row, params};
use rust_decimal::Decimal;
use serde::Serialize;

use crate::mapping::{Mapping, Statement, Term};
use crate::normalise::Origin;
use crate::oim::Fact;
use crate::store::{Store, decimal, far_future, optional_decimal};

#[derive(Debug, Serialize)]
pub struct Company {
    pub id: String,
    pub name: String,
    pub country: String,
}

#[derive(Debug, Serialize)]
pub struct CompanyRow {
    #[serde(flatten)]
    pub company: Company,
    pub filings: u32,
    pub period_end: Option<Date>,
    pub currency: Option<String>,
    pub revenue: Option<Decimal>,
    pub operating_profit: Option<Decimal>,
    pub checks_passed: u32,
    pub checks_run: u32,
}

#[derive(Debug, Serialize)]
pub struct CompanyPage {
    pub total: u32,
    pub companies: Vec<CompanyRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Filing {
    pub id: String,
    pub source: String,
    /// `group` for consolidated accounts, `company` for a single legal entity.
    pub scope: String,
    pub period_end: Date,
    pub known_on: Date,
    /// `published` by the source, `indexed` by filings.xbrl.org, or `registered` in that year.
    pub known_basis: String,
    pub viewer_url: Option<String>,
    pub report_url: Option<String>,
    pub json_url: Option<String>,
    pub raw_hash: Option<String>,
    pub mapping_version: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Statements {
    pub company: Company,
    pub as_of: Option<Date>,
    /// Newest first.
    pub periods: Vec<Period>,
    pub items: Vec<ItemRow>,
    /// Every filing of the company, also those after `as_of`. Oldest first.
    pub filings: Vec<Filing>,
}

#[derive(Debug, Serialize)]
pub struct Period {
    /// Missing when the filings give only a balance sheet for this year.
    pub start: Option<Date>,
    pub end: Date,
    pub currency: String,
}

#[derive(Debug, Serialize)]
pub struct ItemRow {
    pub id: String,
    pub label: String,
    pub statement: Statement,
    pub computed: bool,
    /// One cell per period, in the same order. `None` when no filing reports the item.
    pub cells: Vec<Option<Cell>>,
}

#[derive(Debug, Serialize)]
pub struct Cell {
    /// `None` when the filing contradicts itself on this item.
    pub amount: Option<Decimal>,
    pub filing: String,
    /// A later filing changed the number that was first reported.
    pub restated: bool,
    /// Part of an accounting identity that does not hold.
    pub flagged: bool,
}

#[derive(Debug, Serialize)]
pub struct Explanation {
    pub company: Company,
    pub item: String,
    pub label: String,
    pub note: Option<String>,
    pub period_start: Option<Date>,
    pub period_end: Date,
    pub unit: String,
    pub amount: Option<Decimal>,
    /// Half the rounding step declared by the filer, added up over all inputs.
    pub margin: Decimal,
    pub source: Source,
    pub filing: Filing,
    pub checks: Vec<CheckOutcome>,
    /// What each filing said about this number, oldest first.
    pub history: Vec<Version>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    Tagged {
        concept: String,
        note: Option<String>,
        facts: Vec<TracedFact>,
    },
    Formula {
        inputs: Vec<Input>,
        /// Labels of optional inputs that the filing does not report.
        absent: Vec<String>,
    },
}

#[derive(Debug, Serialize)]
pub struct TracedFact {
    #[serde(flatten)]
    pub fact: Fact,
    /// Opens the filed report with this fact selected.
    pub link: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Input {
    pub item: String,
    pub label: String,
    pub weight: Decimal,
    pub amount: Option<Decimal>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckOutcome {
    pub id: String,
    pub label: String,
    pub passed: bool,
    pub difference: Decimal,
    pub tolerance: Decimal,
    pub hint: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Version {
    pub filing: String,
    pub filing_period_end: Date,
    pub known_on: Date,
    pub amount: Option<Decimal>,
    pub restated: bool,
}

#[derive(Debug, Serialize)]
pub struct Quality {
    /// Filings with statements, counted on the latest year each one reports.
    pub filings: u32,
    /// Filings with at least one check that could be run.
    pub checked: u32,
    /// Filings where every check that could be run holds.
    pub clean: u32,
    pub checks: Vec<CheckRate>,
    pub countries: Vec<CountryRate>,
    pub coverage: Vec<Coverage>,
    pub failures: Vec<Failure>,
}

#[derive(Debug, Serialize)]
pub struct CheckRate {
    pub id: String,
    pub label: String,
    pub passed: u32,
    pub failed: u32,
}

#[derive(Debug, Serialize)]
pub struct CountryRate {
    pub country: String,
    pub checked: u32,
    pub clean: u32,
}

#[derive(Debug, Serialize)]
pub struct Coverage {
    pub item: String,
    pub label: String,
    pub filings: u32,
}

#[derive(Debug, Serialize)]
pub struct Failure {
    pub company: Company,
    pub filing: String,
    pub period_end: Date,
    #[serde(flatten)]
    pub check: CheckOutcome,
}

/// One filing's opinion about one number.
struct Stored {
    filing: usize,
    start: Option<Date>,
    unit: String,
    amount: Option<Decimal>,
    margin: Decimal,
    origin: Origin,
}

type ValueKey = (String, Date);

/// Everything known about a company up to a date, with filings in the order they became known.
struct Ledger {
    company: Company,
    filings: Vec<Filing>,
    versions: BTreeMap<ValueKey, Vec<Stored>>,
    failed: HashSet<(usize, Date, String)>,
}

impl Store {
    pub fn companies(
        &self,
        text: &str,
        country: Option<&str>,
        limit: u32,
        offset: u32,
    ) -> Result<CompanyPage> {
        let pattern = format!("%{}%", text.trim().replace(['%', '_'], ""));
        const MATCH: &str =
            "FROM company c WHERE (c.name LIKE ?1 OR c.id LIKE ?1 OR REPLACE(c.id, '-', '') LIKE ?1)
            AND (?2 IS NULL OR c.country = ?2)
            AND EXISTS (SELECT 1 FROM filing f WHERE f.company_id = c.id AND f.currency IS NOT NULL)";
        let total = self.db.query_row(
            &format!("SELECT COUNT(*) {MATCH}"),
            params![pattern, country],
            |r| r.get(0),
        )?;
        let mut query = self.db.prepare(&format!(
            "SELECT c.id, c.name, c.country {MATCH} ORDER BY c.name COLLATE NOCASE LIMIT ?3 OFFSET ?4"
        ))?;
        let found: Vec<Company> = query
            .query_map(params![pattern, country, limit, offset], read_company)?
            .collect::<Result<_, _>>()?;
        let companies = found
            .into_iter()
            .map(|c| self.summary(c))
            .collect::<Result<_>>()?;
        Ok(CompanyPage { total, companies })
    }

    fn summary(&self, company: Company) -> Result<CompanyRow> {
        let filings = self.db.query_row(
            "SELECT COUNT(*) FROM filing WHERE company_id = ?1 AND currency IS NOT NULL",
            [&company.id],
            |r| r.get(0),
        )?;
        let latest: Option<(String, String, Date)> = self
            .db
            .query_row(
                "SELECT f.id, f.currency, (SELECT MAX(period_end) FROM value WHERE filing_id = f.id) AS year
                 FROM filing f WHERE f.company_id = ?1 AND f.currency IS NOT NULL AND year IS NOT NULL
                 ORDER BY year DESC, f.known_on DESC, f.id DESC LIMIT 1",
                [&company.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let mut row = CompanyRow {
            company,
            filings,
            period_end: None,
            currency: None,
            revenue: None,
            operating_profit: None,
            checks_passed: 0,
            checks_run: 0,
        };
        let Some((filing, currency, year)) = latest else {
            return Ok(row);
        };
        let amount = |item: &str| -> Result<Option<Decimal>> {
            let mut query = self.db.prepare_cached(
                "SELECT amount FROM value WHERE filing_id = ?1 AND item = ?2 AND period_end = ?3",
            )?;
            Ok(query
                .query_row(params![filing, item, year], |r| optional_decimal(r, 0))
                .optional()?
                .flatten())
        };
        row.revenue = amount("revenue")?;
        row.operating_profit = amount("operating_profit")?;
        (row.checks_passed, row.checks_run) = self.db.query_row(
            "SELECT COALESCE(SUM(passed), 0), COUNT(*) FROM check_result WHERE filing_id = ?1 AND period_end = ?2",
            params![filing, year],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        row.period_end = Some(year);
        row.currency = Some(currency);
        Ok(row)
    }

    /// Finds companies by LEI, organisation number or name. An exact match wins.
    pub fn find_company(&self, text: &str) -> Result<Vec<Company>> {
        let mut query = self.db.prepare(
            "SELECT id, name, country FROM company
             WHERE id = ?1 COLLATE NOCASE OR id IN ('NO-' || ?1, 'SE-' || ?1) OR name = ?1 COLLATE NOCASE",
        )?;
        let exact: Vec<Company> = query.query_map([text], read_company)?.collect::<Result<_, _>>()?;
        if !exact.is_empty() {
            return Ok(exact);
        }
        let page = self.companies(text, None, 20, 0)?;
        Ok(page.companies.into_iter().map(|row| row.company).collect())
    }

    /// The filings of a company that have statements, oldest first.
    fn filings_of(&self, company: &str) -> Result<Vec<Filing>> {
        let mut query = self.db.prepare(
            "SELECT id, source, scope, period_end, known_on, known_basis, viewer_url, report_url, json_url,
                    raw_hash, mapping_version
             FROM filing WHERE company_id = ?1 AND currency IS NOT NULL ORDER BY known_on, period_end, id",
        )?;
        let filings = query
            .query_map([company], |r| {
                Ok(Filing {
                    id: r.get(0)?,
                    source: r.get(1)?,
                    scope: r.get(2)?,
                    period_end: r.get(3)?,
                    known_on: r.get(4)?,
                    known_basis: r.get(5)?,
                    viewer_url: r.get(6)?,
                    report_url: r.get(7)?,
                    json_url: r.get(8)?,
                    raw_hash: r.get(9)?,
                    mapping_version: r.get(10)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(filings)
    }

    fn ledger(&self, company: &str, as_of: Option<Date>) -> Result<Option<Ledger>> {
        let found = self
            .db
            .query_row(
                "SELECT id, name, country FROM company WHERE id = ?1",
                [company],
                read_company,
            )
            .optional()?;
        let Some(company) = found else {
            return Ok(None);
        };
        let as_of = as_of.unwrap_or_else(far_future);
        let mut filings = self.filings_of(&company.id)?;
        filings.retain(|f| f.known_on <= as_of);

        let mut versions: BTreeMap<ValueKey, Vec<Stored>> = BTreeMap::new();
        let mut failed = HashSet::new();
        let mut values = self.db.prepare(
            "SELECT item, period_start, period_end, unit, amount, margin, origin FROM value WHERE filing_id = ?1",
        )?;
        let mut checks = self
            .db
            .prepare("SELECT period_end, items FROM check_result WHERE filing_id = ?1 AND passed = 0")?;
        for (index, filing) in filings.iter().enumerate() {
            let mut rows = values.query([&filing.id])?;
            while let Some(r) = rows.next()? {
                versions.entry((r.get(0)?, r.get(2)?)).or_default().push(Stored {
                    filing: index,
                    start: r.get(1)?,
                    unit: r.get(3)?,
                    amount: optional_decimal(r, 4)?,
                    margin: decimal(r, 5)?,
                    origin: serde_json::from_str(&r.get::<_, String>(6)?)?,
                });
            }
            let mut rows = checks.query([&filing.id])?;
            while let Some(r) = rows.next()? {
                let end: Date = r.get(0)?;
                let items: Vec<String> = serde_json::from_str(&r.get::<_, String>(1)?)?;
                failed.extend(items.into_iter().map(|item| (index, end, item)));
            }
        }
        let mut ledger = Ledger {
            company,
            filings,
            versions,
            failed,
        };
        ledger.keep_latest_currency();
        Ok(Some(ledger))
    }

    pub fn statements(
        &self,
        mapping: &Mapping,
        company: &str,
        as_of: Option<Date>,
        years: Option<usize>,
    ) -> Result<Option<Statements>> {
        let Some(ledger) = self.ledger(company, as_of)? else {
            return Ok(None);
        };
        let ends: BTreeSet<Date> = ledger.versions.keys().map(|&(_, end)| end).collect();
        let periods: Vec<Period> = ends
            .into_iter()
            .rev()
            .take(years.unwrap_or(usize::MAX))
            .map(|end| Period {
                start: ledger.start(end),
                end,
                currency: ledger.currency(end).unwrap_or_default().to_owned(),
            })
            .collect();
        let items = mapping
            .items
            .iter()
            .map(|item| ItemRow {
                id: item.id.clone(),
                label: item.label.clone(),
                statement: item.statement,
                computed: item.concepts.is_empty(),
                cells: periods
                    .iter()
                    .map(|p| {
                        let versions = ledger.versions.get(&(item.id.clone(), p.end))?;
                        let latest = versions.last()?;
                        Some(Cell {
                            amount: latest.amount,
                            filing: ledger.filings[latest.filing].id.clone(),
                            restated: restated(&versions[0], latest),
                            flagged: ledger.is_flagged(latest.filing, p.end, &item.id, latest),
                        })
                    })
                    .collect(),
            })
            .filter(|row| row.cells.iter().any(Option::is_some))
            .collect();
        let filings = self.filings_of(&ledger.company.id)?;
        Ok(Some(Statements {
            company: ledger.company,
            as_of,
            periods,
            items,
            filings,
        }))
    }

    /// Traces one number back to the facts in the filed report.
    pub fn explain(
        &self,
        mapping: &Mapping,
        company: &str,
        item: &str,
        period_end: Date,
        as_of: Option<Date>,
    ) -> Result<Option<Explanation>> {
        let (Some(definition), Some(ledger)) = (mapping.item(item), self.ledger(company, as_of)?) else {
            return Ok(None);
        };
        let Some(versions) = ledger.versions.get(&(item.to_owned(), period_end)) else {
            return Ok(None);
        };
        let latest = &versions[versions.len() - 1];
        let filing = ledger.filings[latest.filing].clone();
        let label = |id: &str| mapping.item(id).map_or(id, |i| &i.label).to_owned();
        let source = match &latest.origin {
            Origin::Tagged { concept, fact_ids } => {
                let mut facts = Vec::new();
                for id in fact_ids {
                    facts.extend(self.fact(&filing.id, id)?.map(|fact| {
                        TracedFact {
                            // The viewer selects the fact named after `#f-`.
                            link: filing
                                .viewer_url
                                .as_ref()
                                .map(|url| format!("{url}#f-{}", fact.id)),
                            fact,
                        }
                    }));
                }
                Source::Tagged {
                    note: definition
                        .concepts
                        .iter()
                        .find(|c| &c.name == concept)
                        .and_then(|c| c.note.clone()),
                    concept: concept.clone(),
                    facts,
                }
            }
            Origin::Formula { terms, absent } => Source::Formula {
                inputs: terms
                    .iter()
                    .map(|Term { item, weight, .. }| Input {
                        item: item.clone(),
                        label: label(item),
                        weight: *weight,
                        amount: ledger.amount_in(latest.filing, item, period_end),
                    })
                    .collect(),
                absent: absent.iter().map(|id| label(id)).collect(),
            },
        };
        let checks = self
            .checks_of(mapping, &filing.id, period_end)?
            .into_iter()
            .filter(|(items, _)| items.iter().any(|i| i == item))
            .map(|(_, outcome)| outcome)
            .collect();
        let history = versions
            .iter()
            .map(|v| Version {
                filing: ledger.filings[v.filing].id.clone(),
                filing_period_end: ledger.filings[v.filing].period_end,
                known_on: ledger.filings[v.filing].known_on,
                amount: v.amount,
                restated: restated(&versions[0], v),
            })
            .collect();
        Ok(Some(Explanation {
            item: definition.id.clone(),
            label: definition.label.clone(),
            note: definition.note.clone(),
            period_start: latest.start,
            period_end,
            unit: latest.unit.clone(),
            amount: latest.amount,
            margin: latest.margin,
            source,
            filing,
            checks,
            history,
            company: ledger.company,
        }))
    }

    fn checks_of(
        &self,
        mapping: &Mapping,
        filing: &str,
        end: Date,
    ) -> Result<Vec<(Vec<String>, CheckOutcome)>> {
        let mut query = self.db.prepare(
            "SELECT items, check_id, passed, difference, tolerance, hint
             FROM check_result WHERE filing_id = ?1 AND period_end = ?2",
        )?;
        let mut rows = query.query(params![filing, end])?;
        let mut outcomes = Vec::new();
        while let Some(r) = rows.next()? {
            let items = serde_json::from_str(&r.get::<_, String>(0)?)?;
            outcomes.push((items, read_outcome(mapping, r, 1)?));
        }
        Ok(outcomes)
    }

    pub fn quality(&self, mapping: &Mapping, country: Option<&str>, max_failures: u32) -> Result<Quality> {
        // Each filing is judged on its own latest year, so comparatives are not counted twice.
        self.db.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS latest (filing_id TEXT PRIMARY KEY, period_end TEXT, country TEXT);
             DELETE FROM latest;",
        )?;
        self.db.execute(
            "INSERT INTO latest SELECT v.filing_id, MAX(v.period_end), c.country
             FROM value v JOIN filing f ON f.id = v.filing_id JOIN company c ON c.id = f.company_id
             WHERE ?1 IS NULL OR c.country = ?1 GROUP BY v.filing_id",
            [country],
        )?;
        let filings = self
            .db
            .query_row("SELECT COUNT(*) FROM latest", [], |r| r.get(0))?;

        let mut rates: HashMap<String, (u32, u32)> = HashMap::new();
        let mut query = self.db.prepare(
            "SELECT check_id, SUM(passed), SUM(1 - passed) FROM latest JOIN check_result USING (filing_id, period_end)
             GROUP BY check_id",
        )?;
        let mut rows = query.query([])?;
        while let Some(r) = rows.next()? {
            rates.insert(r.get(0)?, (r.get(1)?, r.get(2)?));
        }
        let checks = mapping
            .checks
            .iter()
            .map(|c| {
                let (passed, failed) = rates.get(&c.id).copied().unwrap_or_default();
                CheckRate {
                    id: c.id.clone(),
                    label: c.label.clone(),
                    passed,
                    failed,
                }
            })
            .collect();

        let mut query = self.db.prepare(
            "SELECT country, COUNT(*), SUM(clean) FROM (
                 SELECT l.country, MIN(r.passed) AS clean FROM latest l
                 JOIN check_result r USING (filing_id, period_end) GROUP BY l.filing_id)
             GROUP BY country ORDER BY country",
        )?;
        let countries: Vec<CountryRate> = query
            .query_map([], |r| {
                Ok(CountryRate {
                    country: r.get(0)?,
                    checked: r.get(1)?,
                    clean: r.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?;

        let mut query = self.db.prepare(
            "SELECT item, COUNT(*) FROM latest JOIN value USING (filing_id, period_end)
             WHERE amount IS NOT NULL GROUP BY item",
        )?;
        let covered: HashMap<String, u32> = query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let coverage = mapping
            .items
            .iter()
            .map(|i| Coverage {
                item: i.id.clone(),
                label: i.label.clone(),
                filings: covered.get(&i.id).copied().unwrap_or_default(),
            })
            .collect();

        let mut query = self.db.prepare(
            "SELECT c.id, c.name, c.country, l.filing_id, l.period_end,
                    r.check_id, r.passed, r.difference, r.tolerance, r.hint
             FROM latest l JOIN check_result r USING (filing_id, period_end)
             JOIN filing f ON f.id = l.filing_id JOIN company c ON c.id = f.company_id
             WHERE r.passed = 0 ORDER BY l.period_end DESC, c.name, r.check_id LIMIT ?1",
        )?;
        let mut rows = query.query([max_failures])?;
        let mut failures = Vec::new();
        while let Some(r) = rows.next()? {
            failures.push(Failure {
                company: read_company(r)?,
                filing: r.get(3)?,
                period_end: r.get(4)?,
                check: read_outcome(mapping, r, 5)?,
            });
        }
        Ok(Quality {
            filings,
            checked: countries.iter().map(|c| c.checked).sum(),
            clean: countries.iter().map(|c| c.clean).sum(),
            checks,
            countries,
            coverage,
            failures,
        })
    }

    /// Concepts the mapping does not use, by the number of filings that report them.
    pub fn unmapped_concepts(&self, mapping: &Mapping, limit: usize) -> Result<Vec<(String, u32)>> {
        let mapped: HashSet<&str> = mapping
            .items
            .iter()
            .flat_map(|i| i.concepts.iter().map(|c| c.name.as_str()))
            .collect();
        let mut query = self
            .db
            .prepare("SELECT concept, COUNT(DISTINCT filing_id) AS n FROM fact GROUP BY concept ORDER BY n DESC, concept")?;
        let all: Vec<(String, u32)> = query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(all
            .into_iter()
            .filter(|(concept, _)| !mapped.contains(concept.as_str()))
            .take(limit)
            .collect())
    }
}

impl Ledger {
    /// A company can change its reporting currency. The latest filing that covers a year
    /// decides the currency of that year, so one column never mixes two currencies.
    fn keep_latest_currency(&mut self) {
        let mut currency: HashMap<Date, (usize, String)> = HashMap::new();
        for ((_, end), versions) in &self.versions {
            for v in versions {
                let code = currency_of(&v.unit);
                match currency.get(end) {
                    Some((filing, _)) if *filing >= v.filing => {}
                    _ => {
                        currency.insert(*end, (v.filing, code.to_owned()));
                    }
                }
            }
        }
        self.versions.retain(|(_, end), versions| {
            versions.retain(|v| {
                currency
                    .get(end)
                    .is_some_and(|(_, code)| code == currency_of(&v.unit))
            });
            !versions.is_empty()
        });
    }

    fn start(&self, end: Date) -> Option<Date> {
        self.versions
            .iter()
            .filter(|((_, e), _)| *e == end)
            .find_map(|(_, versions)| versions.last()?.start)
    }

    fn currency(&self, end: Date) -> Option<&str> {
        self.versions
            .iter()
            .find(|((_, e), _)| *e == end)
            .and_then(|(_, versions)| versions.last())
            .map(|v| currency_of(&v.unit))
    }

    fn amount_in(&self, filing: usize, item: &str, end: Date) -> Option<Decimal> {
        self.version_in(filing, item, end)?.amount
    }

    fn version_in(&self, filing: usize, item: &str, end: Date) -> Option<&Stored> {
        self.versions
            .get(&(item.to_owned(), end))?
            .iter()
            .find(|v| v.filing == filing)
    }

    /// True if the number, or a number it is computed from, is part of a failed check.
    fn is_flagged(&self, filing: usize, end: Date, item: &str, value: &Stored) -> bool {
        if self.failed.contains(&(filing, end, item.to_owned())) {
            return true;
        }
        let Origin::Formula { terms, .. } = &value.origin else {
            return false;
        };
        terms.iter().any(|t| {
            self.version_in(filing, &t.item, end)
                .is_some_and(|input| self.is_flagged(filing, end, &t.item, input))
        })
    }
}

/// The currency in `iso4217:SEK` or `iso4217:SEK/xbrli:shares`.
fn currency_of(unit: &str) -> &str {
    let unit = unit.strip_prefix("iso4217:").unwrap_or(unit);
    unit.split('/').next().unwrap_or(unit)
}

/// Two filings disagree when rounding cannot explain the gap. A switch to another concept
/// is a change of presentation, not a restatement.
fn restated(first: &Stored, later: &Stored) -> bool {
    let same_rule = match (&first.origin, &later.origin) {
        (Origin::Tagged { concept: a, .. }, Origin::Tagged { concept: b, .. }) => a == b,
        (Origin::Formula { terms: a, .. }, Origin::Formula { terms: b, .. }) => a == b,
        _ => false,
    };
    match (first.amount, later.amount) {
        (Some(a), Some(b)) => same_rule && (a - b).abs() > first.margin + later.margin,
        _ => false,
    }
}

fn read_company(r: &Row) -> rusqlite::Result<Company> {
    Ok(Company {
        id: r.get(0)?,
        name: r.get(1)?,
        country: r.get(2)?,
    })
}

/// Reads check id, passed, difference, tolerance and hint, starting at `column`.
fn read_outcome(mapping: &Mapping, r: &Row, column: usize) -> rusqlite::Result<CheckOutcome> {
    let id: String = r.get(column)?;
    Ok(CheckOutcome {
        label: mapping
            .checks
            .iter()
            .find(|c| c.id == id)
            .map_or_else(|| id.clone(), |c| c.label.clone()),
        id,
        passed: r.get(column + 1)?,
        difference: decimal(r, column + 2)?,
        tolerance: decimal(r, column + 3)?,
        hint: r.get(column + 4)?,
    })
}
