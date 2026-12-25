//! Client for the Norwegian registers in Brønnøysund: companies and their annual accounts.
//! Unlike ESEF, this covers private companies.
//! API notes: <https://data.brreg.no/regnskapsregisteret/regnskap/swagger-ui/index.html>

use std::fmt::Write;

use anyhow::{Context, Result};
use jiff::civil::Date;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Value;

use crate::http::Http;
use crate::oim::Fact;
use crate::store::Listing;

pub const BASE_URL: &str = "https://data.brreg.no";
pub const SOURCE: &str = "Regnskapsregisteret";

/// Banks and insurers use other layouts, which the register refuses with a server error that says so.
const OTHER_LAYOUT: &str = "oppstillingsplan som ikke er stottet";

/// Limited companies only. Sole proprietors are people, and their data stays out of the store.
const LEGAL_FORMS: &str = "AS,ASA";

#[derive(Debug, Default)]
pub struct Filter {
    pub name: Option<String>,
    pub min_employees: Option<u32>,
    /// Norwegian industry code (SN 2025), or the start of one.
    pub industry: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Unit {
    #[serde(rename = "organisasjonsnummer")]
    pub number: String,
    #[serde(rename = "navn")]
    pub name: String,
    #[serde(rename = "organisasjonsform")]
    form: Form,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Form {
    #[serde(rename = "kode")]
    code: String,
}

impl Unit {
    fn is_limited_company(&self) -> bool {
        LEGAL_FORMS.split(',').any(|form| form == self.form.code)
    }
}

pub struct Client<'a> {
    pub http: &'a Http,
    pub base: String,
}

impl Client<'_> {
    pub async fn unit(&self, number: &str) -> Result<Unit> {
        let url = format!("{}/enhetsregisteret/api/enheter/{number}", self.base);
        let unit: Unit = serde_json::from_slice(&self.http.download(&url).await?)?;
        anyhow::ensure!(unit.is_limited_company(), "{number} is not a limited company");
        Ok(unit)
    }

    pub async fn search(&self, filter: &Filter, limit: usize) -> Result<Vec<Unit>> {
        #[derive(Deserialize)]
        struct Page {
            #[serde(rename = "_embedded")]
            embedded: Option<Embedded>,
            page: PageInfo,
        }
        #[derive(Deserialize)]
        struct Embedded {
            #[serde(rename = "enheter")]
            units: Vec<Unit>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct PageInfo {
            total_pages: usize,
        }

        const PAGE: usize = 100;
        let mut query = format!("organisasjonsform={LEGAL_FORMS}&konkurs=false&size={PAGE}");
        if let Some(name) = &filter.name {
            write!(query, "&navn={}", percent_encode(name))?;
        }
        if let Some(n) = filter.min_employees {
            write!(query, "&fraAntallAnsatte={n}")?;
        }
        if let Some(code) = &filter.industry {
            write!(query, "&naeringskode={}", percent_encode(code))?;
        }
        let mut units = Vec::new();
        for number in 0.. {
            let url = format!("{}/enhetsregisteret/api/enheter?{query}&page={number}", self.base);
            let page: Page = serde_json::from_slice(&self.http.download(&url).await?)?;
            units.extend(page.embedded.into_iter().flat_map(|e| e.units));
            if units.len() >= limit || number + 1 >= page.page.total_pages {
                break;
            }
        }
        units.retain(Unit::is_limited_company);
        units.truncate(limit);
        Ok(units)
    }

    /// All accounts the register serves for a company, which are those of the last three years.
    /// `None` if it has none or does not serve their layout.
    pub async fn accounts(&self, number: &str) -> Result<Option<Vec<u8>>> {
        let url = format!("{}/regnskapsregisteret/regnskap/{number}", self.base);
        self.http.get_unless(&url, Some(OTHER_LAYOUT)).await
    }
}

fn percent_encode(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, b| {
        match b {
            b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'.' | b'-' | b'_' => out.push(b as char),
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
        out
    })
}

#[derive(Deserialize)]
struct Header {
    #[serde(rename = "journalnr")]
    journal: String,
    #[serde(rename = "regnskapstype")]
    kind: String,
    #[serde(rename = "regnskapsperiode")]
    period: Period,
    #[serde(rename = "valuta")]
    currency: String,
}

#[derive(Deserialize)]
struct Period {
    #[serde(rename = "fraDato")]
    start: Date,
    #[serde(rename = "tilDato")]
    end: Date,
}

/// Splits a register answer into one filing per year.
///
/// A parent can file accounts for itself and for the group. Mixing the two would compare
/// unlike numbers, so group accounts win if there are any.
pub fn read_accounts(json: &[u8], unit: &Unit, base: &str, today: Date) -> Result<Vec<(Listing, Vec<Fact>)>> {
    let accounts: Vec<Value> = serde_json::from_slice(json).context("not an answer of the register")?;
    let mut read = Vec::new();
    for account in accounts {
        let header: Header = serde_json::from_value(account.clone())?;
        read.push((header, account));
    }
    let has_group = read.iter().any(|(h, _)| h.kind == "KONSERN");
    read.retain(|(h, _)| (h.kind == "KONSERN") == has_group);
    read.into_iter()
        .map(|(header, account)| {
            // The register gives no filing date, but a journal number starts with its year.
            let year: i16 = header
                .journal
                .get(..4)
                .and_then(|y| y.parse().ok())
                .with_context(|| format!("journal number {} has no year", header.journal))?;
            let known_on = Date::new(year, 12, 31)?.min(today);
            let number = &unit.number;
            let kind = if has_group { "group" } else { "company" };
            let listing = Listing {
                id: format!("NO-{number}-{}-{kind}-{}", header.period.end, header.journal),
                company_id: format!("NO-{number}"),
                company: unit.name.clone(),
                country: "NO".into(),
                source: SOURCE,
                scope: kind,
                period_end: header.period.end,
                known_on,
                known_basis: "registered",
                json_url: Some(format!("{base}/regnskapsregisteret/regnskap/{number}")),
                viewer_url: None,
                report_url: Some(format!(
                    "{base}/regnskapsregisteret/regnskap/aarsregnskap/kopi/{number}/{}",
                    header.period.end.year()
                )),
                package_url: None,
            };
            Ok((listing, facts(&account, &header)))
        })
        .collect()
}

/// Every amount in the accounts, named by its path in the register's answer.
fn facts(account: &Value, header: &Header) -> Vec<Fact> {
    let mut amounts = Vec::new();
    for (section, instant) in [
        ("resultatregnskapResultat", false),
        ("eiendeler", true),
        ("egenkapitalGjeld", true),
    ] {
        collect(section, &account[section], instant, &mut amounts);
    }
    let decimals = Some(-zeros(amounts.iter().map(|(_, value, _)| *value)));
    amounts
        .into_iter()
        .map(|(path, value, instant)| Fact {
            concept: format!("brreg:{path}"),
            id: path,
            start: (!instant).then_some(header.period.start),
            end: header.period.end,
            unit: format!("iso4217:{}", header.currency),
            value,
            decimals,
        })
        .collect()
}

fn collect(path: &str, node: &Value, instant: bool, out: &mut Vec<(String, Decimal, bool)>) {
    match node {
        Value::Object(fields) => {
            for (name, child) in fields {
                collect(&format!("{path}.{name}"), child, instant, out);
            }
        }
        Value::Number(n) => {
            if let Ok(value) = n.to_string().parse::<Decimal>() {
                out.push((path.to_owned(), value.normalize(), instant));
            }
        }
        _ => {}
    }
}

/// The register does not say how a company rounded. If every amount is a whole number of
/// thousands or millions, the accounts were prepared that way.
fn zeros(amounts: impl Iterator<Item = Decimal> + Clone) -> i32 {
    let whole = |unit: i64| amounts.clone().all(|a| (a % Decimal::from(unit)).is_zero());
    if amounts.clone().all(|a| a.is_zero()) {
        0
    } else if whole(1_000_000) {
        6
    } else if whole(1_000) {
        3
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit() -> Unit {
        serde_json::from_str(
            r#"{"organisasjonsnummer":"000000000","navn":"EKSEMPEL AS","organisasjonsform":{"kode":"AS"}}"#,
        )
        .unwrap()
    }

    fn account(kind: &str, journal: &str, year: i16, amount: &str) -> String {
        format!(
            r#"{{"id":1,"journalnr":"{journal}","regnskapstype":"{kind}","valuta":"NOK",
                "regnskapsperiode":{{"fraDato":"{year}-01-01","tilDato":"{year}-12-31"}},
                "eiendeler":{{"sumEiendeler":{amount},"omloepsmidler":{{}}}},
                "resultatregnskapResultat":{{"aarsresultat":2000.00}}}}"#
        )
    }

    fn read(accounts: &[String]) -> Vec<(Listing, Vec<Fact>)> {
        let json = format!("[{}]", accounts.join(","));
        read_accounts(json.as_bytes(), &unit(), BASE_URL, "2026-06-30".parse().unwrap()).unwrap()
    }

    #[test]
    fn reads_amounts_with_their_path_and_period() {
        let filings = read(&[account("SELSKAP", "2025000001", 2024, "9000.00")]);
        let (listing, facts) = &filings[0];
        assert_eq!(listing.scope, "company");
        assert_eq!(listing.known_on, "2025-12-31".parse().unwrap());
        let assets = facts
            .iter()
            .find(|f| f.concept == "brreg:eiendeler.sumEiendeler")
            .unwrap();
        assert_eq!((assets.start, assets.value), (None, Decimal::from(9000)));
        assert_eq!(assets.margin(), Decimal::from(500), "prepared in thousands");
        let profit = facts
            .iter()
            .find(|f| f.concept.ends_with("aarsresultat"))
            .unwrap();
        assert_eq!(profit.start, Some("2024-01-01".parse().unwrap()));
    }

    #[test]
    fn prefers_group_accounts_and_never_dates_a_filing_in_the_future() {
        let filings = read(&[
            account("SELSKAP", "2025000001", 2024, "1"),
            account("KONSERN", "2025000001", 2024, "2"),
            account("SELSKAP", "2026000001", 2025, "3"),
            account("KONSERN", "2026000001", 2025, "4"),
        ]);
        assert_eq!(filings.len(), 2);
        assert!(filings.iter().all(|(l, _)| l.scope == "group"));
        assert_eq!(filings[1].0.known_on, "2026-06-30".parse().unwrap());
        assert_eq!(filings[1].1[0].margin(), Decimal::new(5, 1));
    }

    #[test]
    fn encodes_names_for_the_search() {
        assert_eq!(percent_encode("Ål & co"), "%C3%85l%20%26%20co");
    }
}
