//! Reader for Inline XBRL, a web page with tagged numbers, as Swedish companies file it.
//! Specification: <https://www.xbrl.org/specification/inlinexbrl-part1/rec-2013-11-18/inlinexbrl-part1-rec-2013-11-18.html>
//!
//! Numbers are read, and text only by name. The rest of the text names people such as the board and the auditor.

use std::collections::HashMap;

use anyhow::{Context, Result};
use jiff::civil::Date;
use roxmltree::{Document, Node};
use rust_decimal::Decimal;

use crate::oim::Fact;

const XBRLI: &str = "http://www.xbrl.org/2003/instance";
const ISO4217: &str = "http://www.xbrl.org/2003/iso4217";

pub fn parse(page: &[u8]) -> Result<Document<'_>> {
    let text = std::str::from_utf8(page).context("the report is not UTF-8")?;
    Document::parse(text.trim_start_matches('\u{feff}')).context("the report is not valid XHTML")
}

/// The first text tagged with this concept, outside the rows of notes.
pub fn read_text(doc: &Document, concept: &str) -> Option<String> {
    let node = doc.descendants().find(|n| {
        is_inline(n)
            && n.tag_name().name() == "nonNumeric"
            && n.attribute("name") == Some(concept)
            && !in_tuple(n)
    })?;
    let text: String = node
        .descendants()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect();
    Some(text.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty())
}

/// Reads the numeric facts that carry no breakdown dimension, in the order of the page.
///
/// Facts whose value, unit or period cannot be read are skipped, because one bad tag
/// must not hide the rest of a report.
pub fn read_facts(doc: &Document) -> Vec<Fact> {
    let nodes = || doc.descendants().filter(Node::is_element);
    let periods: HashMap<&str, Period> = nodes()
        .filter(|n| n.has_tag_name((XBRLI, "context")))
        .filter_map(|n| Some((n.attribute("id")?, period(n)?)))
        .collect();
    let units: HashMap<&str, String> = nodes()
        .filter(|n| n.has_tag_name((XBRLI, "unit")))
        .filter_map(|n| Some((n.attribute("id")?, unit(n)?)))
        .collect();
    nodes()
        .filter(|n| is_inline(n) && n.tag_name().name() == "nonFraction" && !in_tuple(n))
        .enumerate()
        .filter_map(|(i, n)| {
            let &(start, end) = periods.get(n.attribute("contextRef")?)?;
            Some(Fact {
                id: n
                    .attribute("id")
                    .map_or_else(|| format!("number-{}", i + 1), str::to_owned),
                concept: n.attribute("name")?.to_owned(),
                start,
                end,
                unit: units.get(n.attribute("unitRef")?)?.clone(),
                value: amount(n)?,
                decimals: n.attribute("decimals").and_then(|d| d.parse().ok()),
            })
        })
        .collect()
}

/// Tuples hold the rows of notes.
fn in_tuple(node: &Node) -> bool {
    node.attribute("tupleRef").is_some()
        || node
            .ancestors()
            .any(|a| is_inline(&a) && a.tag_name().name() == "tuple")
}

fn is_inline(node: &Node) -> bool {
    node.tag_name()
        .namespace()
        .is_some_and(|uri| uri.ends_with("/inlineXBRL"))
}

type Period = (Option<Date>, Date);

/// `None` for a context with a breakdown dimension.
fn period(context: Node) -> Option<Period> {
    let find = |name| {
        let node = context.descendants().find(|n| n.has_tag_name((XBRLI, name)))?;
        node.text().map(str::trim)
    };
    if context
        .descendants()
        .any(|n| n.has_tag_name((XBRLI, "segment")) || n.has_tag_name((XBRLI, "scenario")))
    {
        return None;
    }
    if let Some(instant) = find("instant") {
        return Some((None, last_day(instant)?));
    }
    let start = find("startDate")?.split('T').next()?.parse().ok()?;
    let end = last_day(find("endDate")?)?;
    (start <= end).then_some((Some(start), end))
}

/// A date without a time includes the whole day. Midnight is the end of the day before.
fn last_day(text: &str) -> Option<Date> {
    match text.split_once('T') {
        Some((date, time)) if time.starts_with("00:00:00") => date.parse::<Date>().ok()?.yesterday().ok(),
        Some((date, _)) => date.parse().ok(),
        None => text.parse().ok(),
    }
}

fn unit(unit: Node) -> Option<String> {
    let measures: Option<Vec<String>> = unit
        .descendants()
        .filter(|n| n.has_tag_name((XBRLI, "measure")))
        .map(|n| {
            let (prefix, name) = n.text()?.trim().split_once(':')?;
            let prefix = match n.lookup_namespace_uri(Some(prefix))? {
                ISO4217 => "iso4217",
                XBRLI => "xbrli",
                _ => prefix,
            };
            Some(format!("{prefix}:{name}"))
        })
        .collect();
    let divides = unit.children().any(|n| n.has_tag_name((XBRLI, "divide")));
    match (measures?.as_slice(), divides) {
        ([one], false) => Some(one.clone()),
        ([over, under], true) => Some(format!("{over}/{under}")),
        _ => None,
    }
}

/// The printed number, read with the declared format, scale and sign.
fn amount(node: Node) -> Option<Decimal> {
    let format = node
        .attribute("format")
        .map(|f| f.split_once(':').map_or(f, |(_, name)| name));
    let mark = match format {
        None
        | Some(
            "numcommadot" | "numdotdecimal" | "numspacedot" | "num-dot-decimal" | "num-dot-decimal-apos",
        ) => '.',
        Some(
            "numdotcomma"
            | "numcommadecimal"
            | "numcomma"
            | "numspacecomma"
            | "num-comma-decimal"
            | "num-comma-decimal-apos",
        ) => ',',
        Some("numdash" | "zerodash" | "fixed-zero") => return Some(Decimal::ZERO),
        Some(_) => return None,
    };
    let mut digits = String::new();
    for c in node
        .descendants()
        .filter(Node::is_text)
        .flat_map(|n| n.text().unwrap_or("").chars())
    {
        match c {
            '0'..='9' => digits.push(c),
            c if c == mark => digits.push('.'),
            '.' | ',' | '\'' | '’' => {}
            c if c.is_whitespace() => {}
            _ => return None,
        }
    }
    let value: Decimal = digits.parse().ok()?;
    let scale: i32 = node.attribute("scale").map_or(Some(0), |s| s.parse().ok())?;
    let step = Decimal::from(10u64.checked_pow(scale.unsigned_abs())?);
    let value = if scale < 0 {
        value / step
    } else {
        value.checked_mul(step)?
    };
    Some(
        if node.attribute("sign") == Some("-") {
            -value
        } else {
            value
        }
        .normalize(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(body: &str) -> Vec<u8> {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:ix="http://www.xbrl.org/2013/inlineXBRL"
  xmlns:ixt="http://www.xbrl.org/inlineXBRL/transformation/2010-04-20" xmlns:x="http://www.xbrl.org/2003/instance"
  xmlns:cur="http://www.xbrl.org/2003/iso4217" xmlns:d="http://xbrl.org/2006/xbrldi" xmlns:t="https://example.com/t">
<body><div style="display:none"><ix:header><ix:resources>
  <x:context id="year"><x:entity><x:identifier scheme="s">000000-0000</x:identifier></x:entity>
    <x:period><x:startDate>2024-01-01</x:startDate><x:endDate>2024-12-31</x:endDate></x:period></x:context>
  <x:context id="end"><x:entity><x:identifier scheme="s">000000-0000</x:identifier></x:entity>
    <x:period><x:instant>2024-12-31</x:instant></x:period></x:context>
  <x:context id="part"><x:entity><x:identifier scheme="s">000000-0000</x:identifier></x:entity>
    <x:period><x:instant>2024-12-31</x:instant></x:period>
    <x:scenario><d:explicitMember dimension="t:Axis">t:Member</d:explicitMember></x:scenario></x:context>
  <x:unit id="sek"><x:measure>cur:SEK</x:measure></x:unit>
  <x:unit id="each"><x:divide><x:unitNumerator><x:measure>cur:SEK</x:measure></x:unitNumerator>
    <x:unitDenominator><x:measure>x:shares</x:measure></x:unitDenominator></x:divide></x:unit>
</ix:resources></ix:header></div>{body}</body></html>"#
        )
        .into_bytes()
    }

    fn facts(body: &str) -> Vec<Fact> {
        read_facts(&parse(&page(body)).unwrap())
    }

    fn number(attributes: &str, text: &str) -> Option<Fact> {
        let tag = format!(r#"<ix:nonFraction name="t:A" unitRef="sek" {attributes}>{text}</ix:nonFraction>"#);
        facts(&tag).pop()
    }

    #[test]
    fn reads_period_unit_scale_and_sign() {
        let f = number(
            r#"id="n1" contextRef="year" decimals="-3" scale="3" sign="-" format="ixt:numspacecomma""#,
            "1 234",
        )
        .unwrap();
        assert_eq!(
            (f.id.as_str(), f.concept.as_str(), f.unit.as_str()),
            ("n1", "t:A", "iso4217:SEK")
        );
        assert_eq!(
            (f.start, f.end),
            ("2024-01-01".parse().ok(), "2024-12-31".parse().unwrap())
        );
        assert_eq!((f.value, f.decimals), (Decimal::from(-1_234_000), Some(-3)));

        let f = number(r#"contextRef="end" decimals="INF""#, "12").unwrap();
        assert_eq!((f.id.as_str(), f.start, f.decimals), ("number-1", None, None));

        let per_share = r#"<ix:nonFraction name="t:A" unitRef="each" contextRef="year">1.5</ix:nonFraction>"#;
        assert_eq!(facts(per_share)[0].unit, "iso4217:SEK/xbrli:shares");
    }

    #[test]
    fn reads_each_way_to_write_a_number() {
        for (format, text, value) in [
            ("numspacecomma", "1\u{a0}234,50", Some("1234.5")),
            ("numdotcomma", "1.234,5", Some("1234.5")),
            ("numcommadot", "1,234.5", Some("1234.5")),
            ("numdash", "–", Some("0")),
            ("numspacecomma", "n/a", None),
            ("datesv", "12", None),
        ] {
            let read = number(&format!(r#"contextRef="end" format="ixt:{format}""#), text).map(|f| f.value);
            assert_eq!(read, value.map(|v| v.parse().unwrap()), "{format} {text}");
        }
    }

    #[test]
    fn skips_breakdowns_tuples_and_text() {
        let body = r#"<ix:nonFraction name="t:A" unitRef="sek" contextRef="part">1</ix:nonFraction>
            <ix:tuple tupleID="r" name="t:Row"/>
            <ix:nonFraction name="t:A" unitRef="sek" contextRef="end" tupleRef="r" order="1">2</ix:nonFraction>
            <ix:nonNumeric name="t:Name" contextRef="year" tupleRef="r">Dotter AB</ix:nonNumeric>
            <ix:nonNumeric name="t:Name" contextRef="year">Exempel
                <b>AB</b></ix:nonNumeric>"#;
        assert_eq!(facts(body), vec![]);
        assert_eq!(
            read_text(&parse(&page(body)).unwrap(), "t:Name").unwrap(),
            "Exempel AB"
        );
        assert!(parse(b"<html>").is_err());
    }
}
