//! Reader for the annual reports that Bolagsverket, the Swedish companies registration office,
//! publishes as open data: a zip file per week, with a zip file per company in it.
//! Unlike ESEF, this covers private companies.
//! Source: <https://vardefulla-datamangder.bolagsverket.se/arsredovisningar/>

use std::fs::File;
use std::io::{Cursor, Read};

use anyhow::{Context, Result, ensure};
use jiff::civil::Date;
use zip::ZipArchive;

use crate::ixbrl;
use crate::oim::Fact;
use crate::store::Listing;

pub const SOURCE: &str = "Bolagsverket";

/// Far above any real report, and low enough to survive a broken file.
const MAX_BYTES: u64 = 100 << 20;

/// The layouts of the accounts of a single company, small (K2) and larger (K3).
/// Any other layout needs a look at real reports first, because it could mean other numbers.
const LAYOUTS: [&str; 3] = ["/gaap/k2/", "/gaap/k2-all/ab/", "/gaap/k3/"];

pub struct Report {
    pub listing: Listing,
    pub page: Vec<u8>,
    pub facts: Vec<Fact>,
}

pub struct Archive(ZipArchive<File>);

impl Archive {
    pub fn open(file: File) -> Result<Self> {
        Ok(Self(ZipArchive::new(file).context("not a zip file")?))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The name of one company's package and its report. `None` if it has no numbers to read.
    pub fn package(&mut self, index: usize) -> Result<(String, Result<Option<Report>>)> {
        let mut entry = self.0.by_index(index)?;
        let name = entry.name()?.into_owned();
        let added = entry
            .last_modified()
            .and_then(|t| Date::new(t.year() as i16, t.month() as i8, t.day() as i8).ok());
        let report = read_all(&mut entry).and_then(|bytes| {
            let added = added.context("the package has no date")?;
            read_package(&name, added, bytes)
        });
        Ok((name, report))
    }
}

fn read_all(entry: &mut impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    entry.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "the file is too large");
    Ok(bytes)
}

/// `name` is the organisation number and the last day of the fiscal year, as in `5560000000_2025-12-31.zip`.
fn read_package(name: &str, added: Date, bytes: Vec<u8>) -> Result<Option<Report>> {
    let (number, period_end) = name
        .strip_suffix(".zip")
        .and_then(|n| n.split_once('_'))
        .filter(|(n, _)| n.len() == 10 && n.bytes().all(|b| b.is_ascii_digit()))
        .context("the package is not named after a company and a year")?;
    let period_end: Date = period_end.parse()?;
    // Limited companies only. Numbers of other forms can be the identity number of a person.
    if !number.starts_with('5') {
        return Ok(None);
    }
    let mut package = ZipArchive::new(Cursor::new(bytes))?;
    for index in 0..package.len() {
        let mut entry = package.by_index(index)?;
        let file = entry.name()?.into_owned();
        let Some(file) = file.strip_suffix(".xhtml") else {
            continue;
        };
        let page = read_all(&mut entry)?;
        let doc = ixbrl::parse(&page)?;
        let facts = ixbrl::read_facts(&doc);
        // The auditor's report is a file of its own, without numbers.
        if facts.is_empty() {
            continue;
        }
        let known = doc
            .descendants()
            .filter(|n| n.tag_name().name() == "schemaRef")
            .flat_map(|n| n.attributes())
            .any(|a| a.name() == "href" && LAYOUTS.iter().any(|l| a.value().contains(l)));
        ensure!(known, "the report uses a layout that is not supported");
        let listing = Listing {
            id: format!("SE-{number}-{period_end}-{file}"),
            company_id: format!("SE-{}-{}", &number[..6], &number[6..]),
            company: ixbrl::read_text(&doc, "se-cd-base:ForetagetsNamn")
                .context("the report does not name the company")?,
            country: "SE".into(),
            source: SOURCE,
            scope: "company",
            period_end,
            known_on: added,
            known_basis: "indexed",
            json_url: None,
            viewer_url: None,
            report_url: None,
            package_url: None,
        };
        return Ok(Some(Report { listing, page, facts }));
    }
    Ok(None)
}
