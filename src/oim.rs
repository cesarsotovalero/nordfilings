//! Reader for xBRL-JSON, the JSON form of an XBRL report.
//! Specification: <https://www.xbrl.org/Specification/xbrl-json/REC-2021-10-13/xbrl-json-REC-2021-10-13.html>

use std::collections::HashMap;
use std::str::FromStr;

use anyhow::{Context, Result, bail};
use chrono::{Days, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The dimensions every fact may carry. Anything else is a taxonomy-defined breakdown.
const CORE_DIMENSIONS: [&str; 6] = ["concept", "entity", "period", "unit", "language", "noteId"];

/// A numeric fact without breakdown dimensions, which is what the primary statements use.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fact {
    /// Identifier of the tagged element in the filed report.
    pub id: String,
    pub concept: String,
    /// First day of the period, or `None` for a balance at a point in time.
    pub start: Option<NaiveDate>,
    /// Last day of the period, inclusive.
    pub end: NaiveDate,
    pub unit: String,
    pub value: Decimal,
    /// Declared accuracy: -6 means correct to the nearest million. `None` means exact.
    pub decimals: Option<i32>,
}

impl Fact {
    /// Half the rounding step the filer declared.
    pub fn margin(&self) -> Decimal {
        match self.decimals {
            None => Decimal::ZERO,
            Some(d) if d >= 0 => Decimal::new(5, (d as u32 + 1).min(28)),
            Some(d) => Decimal::from(5) * Decimal::from(10u64.pow((-d as u32 - 1).min(18))),
        }
    }
}

#[derive(Deserialize)]
struct Document {
    #[serde(rename = "documentInfo")]
    info: DocumentInfo,
    facts: HashMap<String, RawFact>,
}

#[derive(Deserialize)]
struct DocumentInfo {
    #[serde(default)]
    namespaces: HashMap<String, String>,
}

#[derive(Deserialize)]
struct RawFact {
    #[serde(default)]
    value: Value,
    decimals: Option<i32>,
    #[serde(default)]
    dimensions: HashMap<String, Value>,
}

/// Reads the numeric facts that carry no breakdown dimension, sorted by id.
///
/// Facts whose value or period cannot be read are skipped, because one bad tag
/// must not hide the rest of a report.
pub fn read_facts(json: &[u8]) -> Result<Vec<Fact>> {
    let doc: Document = serde_json::from_slice(json).context("not an xBRL-JSON document")?;
    let mut facts: Vec<Fact> = doc
        .facts
        .into_iter()
        .filter_map(|(id, raw)| convert(id, raw, &doc.info.namespaces))
        .collect();
    facts.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(facts)
}

fn convert(id: String, raw: RawFact, namespaces: &HashMap<String, String>) -> Option<Fact> {
    let dims = &raw.dimensions;
    if dims.keys().any(|k| !CORE_DIMENSIONS.contains(&k.as_str())) {
        return None;
    }
    let text = |key: &str| dims.get(key).and_then(Value::as_str);
    let unit = text("unit")?.to_owned();
    let (start, end) = read_period(text("period")?).ok()?;
    Some(Fact {
        id,
        concept: canonical_name(text("concept")?, namespaces),
        start,
        end,
        unit,
        value: read_number(&raw.value)?,
        decimals: raw.decimals,
    })
}

fn read_number(value: &Value) -> Option<Decimal> {
    let text = match value {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    Decimal::from_str(&text)
        .or_else(|_| Decimal::from_scientific(&text))
        .ok()
}

/// Filers choose their own prefixes, so map the IFRS namespace back to `ifrs-full`.
fn canonical_name(concept: &str, namespaces: &HashMap<String, String>) -> String {
    if let Some((prefix, local)) = concept.split_once(':')
        && let Some(uri) = namespaces.get(prefix)
        && uri.contains("xbrl.ifrs.org/taxonomy/")
        && uri.ends_with("/ifrs-full")
    {
        return format!("ifrs-full:{local}");
    }
    concept.to_owned()
}

/// xBRL-JSON writes an end date as midnight at the start of the next day.
fn read_period(text: &str) -> Result<(Option<NaiveDate>, NaiveDate)> {
    let last_day = |s: &str| -> Result<NaiveDate> {
        let (date, time) = s.split_once('T').unwrap_or((s, "00:00:00"));
        let date: NaiveDate = date.parse()?;
        if time.starts_with("00:00:00") {
            date.checked_sub_days(Days::new(1)).context("date out of range")
        } else {
            Ok(date)
        }
    };
    match text.split_once('/') {
        Some((start, end)) => {
            let start: NaiveDate = start.split('T').next().unwrap_or(start).parse()?;
            let end = last_day(end)?;
            if end < start {
                bail!("period ends before it starts: {text}");
            }
            Ok((Some(start), end))
        }
        None => Ok((None, last_day(text)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn document(facts: &str) -> Vec<u8> {
        format!(
            r#"{{"documentInfo":{{"documentType":"https://xbrl.org/2021/xbrl-json","namespaces":{{
                "ifrs":"https://xbrl.ifrs.org/taxonomy/2022-03-24/ifrs-full","ext":"https://example.com/2023"}}}},
                "facts":{{{facts}}}}}"#
        )
        .into_bytes()
    }

    #[test]
    fn reads_a_duration_fact() {
        let json = document(
            r#""f1":{"value":"1250000000","decimals":-6,"dimensions":{"concept":"ifrs:Revenue",
            "entity":"scheme:X","period":"2023-01-01T00:00:00/2024-01-01T00:00:00","unit":"iso4217:SEK"}}"#,
        );
        let facts = read_facts(&json).unwrap();
        assert_eq!(facts.len(), 1);
        let f = &facts[0];
        assert_eq!(f.concept, "ifrs-full:Revenue");
        assert_eq!((f.start, f.end), (Some(date("2023-01-01")), date("2023-12-31")));
        assert_eq!(f.value, Decimal::from(1_250_000_000));
        assert_eq!(f.margin(), Decimal::from(500_000));
    }

    #[test]
    fn reads_an_instant_and_keeps_extension_names() {
        let json = document(
            r#""f1":{"value":12.5,"dimensions":{"concept":"ext:OtherAssets","entity":"scheme:X",
            "period":"2024-01-01T00:00:00","unit":"iso4217:SEK"}}"#,
        );
        let f = &read_facts(&json).unwrap()[0];
        assert_eq!(f.concept, "ext:OtherAssets");
        assert_eq!((f.start, f.end), (None, date("2023-12-31")));
        assert_eq!(f.margin(), Decimal::ZERO);
    }

    #[test]
    fn skips_breakdowns_text_and_nil_facts() {
        let dims = r#""entity":"scheme:X","period":"2024-01-01T00:00:00""#;
        let json = document(&format!(
            r#""a":{{"value":"1","dimensions":{{"concept":"ifrs:Equity","unit":"iso4217:SEK","ifrs:ComponentsOfEquityAxis":"ifrs:IssuedCapitalMember",{dims}}}}},
               "b":{{"value":"Exempel AB","dimensions":{{"concept":"ifrs:NameOfReportingEntityOrOtherMeansOfIdentification",{dims}}}}},
               "c":{{"value":null,"dimensions":{{"concept":"ifrs:Equity","unit":"iso4217:SEK",{dims}}}}}"#
        ));
        assert_eq!(read_facts(&json).unwrap(), vec![]);
    }

    #[test]
    fn margin_handles_decimals_on_both_sides_of_zero() {
        let mut f = Fact {
            id: "f".into(),
            concept: "c".into(),
            start: None,
            end: date("2023-12-31"),
            unit: "u".into(),
            value: Decimal::ONE,
            decimals: Some(2),
        };
        assert_eq!(f.margin(), Decimal::new(5, 3));
        f.decimals = Some(0);
        assert_eq!(f.margin(), Decimal::new(5, 1));
        f.decimals = Some(-3);
        assert_eq!(f.margin(), Decimal::from(500));
    }
}
