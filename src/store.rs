//! The point-in-time fact store, a single SQLite file.
//!
//! `fact` holds what was filed. `value` and `check_result` are derived from it and can be
//! rebuilt at any time with a newer mapping.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, Row, params};
use rust_decimal::Decimal;

use crate::esef::Listing;
use crate::normalise::Normalised;
use crate::oim::Fact;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS company (
    id TEXT PRIMARY KEY,              -- LEI
    name TEXT NOT NULL,
    country TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS filing (
    id TEXT PRIMARY KEY,
    company_id TEXT NOT NULL REFERENCES company(id),
    source TEXT NOT NULL,
    period_end TEXT NOT NULL,
    known_on TEXT NOT NULL,           -- the day the numbers could first be read
    known_basis TEXT NOT NULL,        -- 'published' by the source, or 'indexed' by filings.xbrl.org
    json_url TEXT,
    viewer_url TEXT,
    report_url TEXT,
    package_url TEXT,
    raw_hash TEXT,                    -- SHA-256 of the raw file in the lake
    currency TEXT,
    mapping_version TEXT
);
CREATE INDEX IF NOT EXISTS filing_company ON filing(company_id, known_on);
CREATE TABLE IF NOT EXISTS fact (
    filing_id TEXT NOT NULL REFERENCES filing(id),
    id TEXT NOT NULL,
    concept TEXT NOT NULL,
    period_start TEXT,
    period_end TEXT NOT NULL,
    unit TEXT NOT NULL,
    value TEXT NOT NULL,              -- decimal text, never a float
    decimals INTEGER,
    PRIMARY KEY (filing_id, id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS value (
    filing_id TEXT NOT NULL REFERENCES filing(id),
    item TEXT NOT NULL,
    period_start TEXT,
    period_end TEXT NOT NULL,
    unit TEXT NOT NULL,
    amount TEXT,                      -- NULL when the filing contradicts itself
    margin TEXT NOT NULL,
    origin TEXT NOT NULL,             -- JSON, see normalise::Origin
    PRIMARY KEY (filing_id, item, period_end)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS check_result (
    filing_id TEXT NOT NULL REFERENCES filing(id),
    check_id TEXT NOT NULL,
    period_end TEXT NOT NULL,
    passed INTEGER NOT NULL,
    difference TEXT NOT NULL,
    tolerance TEXT NOT NULL,
    items TEXT NOT NULL,              -- JSON array of the items compared
    hint TEXT,
    PRIMARY KEY (filing_id, check_id, period_end)
) WITHOUT ROWID;
";

pub struct Store {
    pub(crate) db: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let db = Connection::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        db.busy_timeout(Duration::from_secs(10))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.execute_batch(SCHEMA)?;
        Ok(Self { db })
    }

    /// Records the listing and returns the hash of the raw file, if it was already downloaded.
    pub fn register(&self, listing: &Listing) -> Result<Option<String>> {
        // The index is sorted by period, so the latest name wins.
        self.db.execute(
            "INSERT INTO company (id, name, country) VALUES (?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, country = excluded.country",
            params![listing.lei, listing.company, listing.country],
        )?;
        // A publication date before the end of the period is a mistake in the source.
        let published = listing.published.filter(|p| *p > listing.period_end);
        let (known_on, basis) = match published {
            Some(day) => (day, "published"),
            None => (listing.added, "indexed"),
        };
        self.db.execute(
            "INSERT INTO filing (id, company_id, source, period_end, known_on, known_basis,
                                 json_url, viewer_url, report_url, package_url)
             VALUES (?1, ?2, 'ESEF', ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (id) DO UPDATE SET known_on = excluded.known_on,
                 known_basis = excluded.known_basis, json_url = excluded.json_url,
                 viewer_url = excluded.viewer_url, report_url = excluded.report_url,
                 package_url = excluded.package_url",
            params![
                listing.id,
                listing.lei,
                listing.period_end,
                known_on,
                basis,
                listing.json_url,
                listing.viewer_url,
                listing.report_url,
                listing.package_url,
            ],
        )?;
        Ok(self
            .db
            .query_row("SELECT raw_hash FROM filing WHERE id = ?1", [&listing.id], |r| {
                r.get(0)
            })?)
    }

    /// Saves the facts of a filing together with everything derived from them.
    pub fn save(
        &mut self,
        filing: &str,
        raw_hash: &str,
        facts: &[Fact],
        derived: &Normalised,
        mapping_version: &str,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM fact WHERE filing_id = ?1", [filing])?;
        {
            let mut insert = tx.prepare_cached("INSERT INTO fact VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?;
            for f in facts {
                insert.execute(params![
                    filing,
                    f.id,
                    f.concept,
                    f.start,
                    f.end,
                    f.unit,
                    f.value.to_string(),
                    f.decimals
                ])?;
            }
        }
        tx.execute(
            "UPDATE filing SET raw_hash = ?2 WHERE id = ?1",
            params![filing, raw_hash],
        )?;
        write_derived(&tx, filing, derived, mapping_version)?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces the derived values of a filing and leaves its facts alone.
    pub fn save_derived(&mut self, filing: &str, derived: &Normalised, mapping_version: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        write_derived(&tx, filing, derived, mapping_version)?;
        tx.commit()?;
        Ok(())
    }

    pub fn filings_with_facts(&self) -> Result<Vec<String>> {
        let mut query = self
            .db
            .prepare("SELECT id FROM filing WHERE raw_hash IS NOT NULL ORDER BY id")?;
        let ids = query.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(ids)
    }

    pub fn facts(&self, filing: &str) -> Result<Vec<Fact>> {
        let mut query = self.db.prepare_cached(
            "SELECT id, concept, period_start, period_end, unit, value, decimals
             FROM fact WHERE filing_id = ?1 ORDER BY id",
        )?;
        let facts = query.query_map([filing], read_fact)?.collect::<Result<_, _>>()?;
        Ok(facts)
    }

    pub fn fact(&self, filing: &str, id: &str) -> Result<Option<Fact>> {
        let mut query = self.db.prepare_cached(
            "SELECT id, concept, period_start, period_end, unit, value, decimals
             FROM fact WHERE filing_id = ?1 AND id = ?2",
        )?;
        Ok(query.query_row([filing, id], read_fact).optional()?)
    }
}

fn write_derived(db: &Connection, filing: &str, derived: &Normalised, mapping_version: &str) -> Result<()> {
    db.execute("DELETE FROM value WHERE filing_id = ?1", [filing])?;
    db.execute("DELETE FROM check_result WHERE filing_id = ?1", [filing])?;
    db.execute(
        "UPDATE filing SET currency = ?2, mapping_version = ?3 WHERE id = ?1",
        params![filing, derived.currency, mapping_version],
    )?;
    let mut insert = db.prepare_cached("INSERT INTO value VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?;
    for v in &derived.values {
        insert.execute(params![
            filing,
            v.item,
            v.start,
            v.end,
            v.unit,
            v.amount.map(|a| a.normalize().to_string()),
            v.margin.normalize().to_string(),
            serde_json::to_string(&v.origin)?
        ])?;
    }
    let mut insert = db.prepare_cached("INSERT INTO check_result VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?;
    for c in &derived.checks {
        insert.execute(params![
            filing,
            c.check,
            c.end,
            c.passed,
            c.difference.normalize().to_string(),
            c.tolerance.normalize().to_string(),
            serde_json::to_string(&c.items)?,
            c.hint
        ])?;
    }
    Ok(())
}

fn read_fact(row: &Row) -> rusqlite::Result<Fact> {
    Ok(Fact {
        id: row.get(0)?,
        concept: row.get(1)?,
        start: row.get(2)?,
        end: row.get(3)?,
        unit: row.get(4)?,
        value: decimal(row, 5)?,
        decimals: row.get(6)?,
    })
}

pub(crate) fn decimal(row: &Row, column: usize) -> rusqlite::Result<Decimal> {
    let text: String = row.get(column)?;
    text.parse().map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub(crate) fn optional_decimal(row: &Row, column: usize) -> rusqlite::Result<Option<Decimal>> {
    match row.get_ref(column)? {
        rusqlite::types::ValueRef::Null => Ok(None),
        _ => decimal(row, column).map(Some),
    }
}

/// Dates are stored as ISO text, which sorts in date order.
pub(crate) fn far_future() -> NaiveDate {
    NaiveDate::from_ymd_opt(9999, 12, 31).expect("a valid date")
}
