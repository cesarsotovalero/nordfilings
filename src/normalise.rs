//! Turns the facts of one filing into canonical values and checks them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::RangeInclusive;

use jiff::civil::Date;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::mapping::{Item, Mapping, PeriodKind, Term, UnitKind};
use crate::oim::Fact;

/// A fiscal year is 52 or 53 weeks or 12 months.
const YEAR_DAYS: RangeInclusive<i32> = 350..=380;
/// A company that moves its year end files one longer or shorter period, up to 18 months.
const TRANSITION_DAYS: RangeInclusive<i32> = 28..=560;
/// A duration counts as a reported year only if it carries this many mapped items.
const MIN_ITEMS: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    pub item: String,
    pub start: Option<Date>,
    pub end: Date,
    pub unit: String,
    /// `None` when the filing reports contradicting values for the same concept.
    pub amount: Option<Decimal>,
    /// How far the true value may be from `amount`, from the declared rounding.
    pub margin: Decimal,
    pub origin: Origin,
}

/// Where a value comes from: tagged facts, or a formula over other items.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Origin {
    Tagged {
        concept: String,
        fact_ids: Vec<String>,
    },
    Formula {
        terms: Vec<Term>,
        /// Optional inputs the filing does not report. They count as zero.
        absent: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckResult {
    pub check: String,
    pub end: Date,
    pub passed: bool,
    pub difference: Decimal,
    pub tolerance: Decimal,
    /// The items of the variant that was used.
    pub items: Vec<String>,
    pub hint: Option<String>,
}

#[derive(Debug, Default)]
pub struct Normalised {
    pub currency: Option<String>,
    pub values: Vec<Value>,
    pub checks: Vec<CheckResult>,
}

pub fn normalise(facts: &[Fact], mapping: &Mapping) -> Normalised {
    let Some(currency) = main_currency(facts, mapping) else {
        return Normalised::default();
    };
    let book = Book::new(facts, mapping, &currency);
    let mut out = Normalised::default();
    let years = fiscal_years(facts, mapping);
    if years.is_empty() {
        return out;
    }
    for (end, start) in years {
        let mut year = Year {
            book: &book,
            start,
            end,
            values: BTreeMap::new(),
        };
        for item in &mapping.items {
            year.resolve(item);
        }
        let Year { values, .. } = year;
        let values: BTreeMap<_, _> = values.into_iter().filter_map(|(id, v)| Some((id, v?))).collect();
        out.checks.extend(run_checks(mapping, &values, facts, end));
        out.values.extend(values.into_values());
    }
    out.currency = Some(currency);
    out
}

/// Some filers add a convenience translation, so take the currency most mapped facts use.
fn main_currency(facts: &[Fact], mapping: &Mapping) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for fact in facts.iter().filter(|f| mapping.rule(&f.concept).is_some()) {
        if let Some(code) = fact.unit.strip_prefix("iso4217:")
            && !code.contains('/')
        {
            *counts.entry(code).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|&(_, n)| n)
        .map(|(code, _)| code.to_owned())
}

/// The years a filing reports, as end date to start date. None if it is an interim report.
fn fiscal_years(facts: &[Fact], mapping: &Mapping) -> BTreeMap<Date, Date> {
    let mut items: BTreeMap<(Date, Date), BTreeSet<&str>> = BTreeMap::new();
    for fact in facts {
        if let (Some(start), Some((_, item))) = (fact.start, mapping.rule(&fact.concept)) {
            items.entry((fact.end, start)).or_default().insert(&item.id);
        }
    }
    items.retain(|_, found| found.len() >= MIN_ITEMS);
    // Of several periods with the same end, the one with the most items is the reported one.
    let pick = |lengths: &RangeInclusive<i32>, only_end: Option<Date>| {
        let mut years: BTreeMap<Date, (Date, usize)> = BTreeMap::new();
        for (&(end, start), found) in &items {
            let fits = lengths.contains(&(days_between(start, end) + 1)) && only_end.is_none_or(|e| e == end);
            if fits && years.get(&end).is_none_or(|&(_, most)| found.len() > most) {
                years.insert(end, (start, found.len()));
            }
        }
        years.into_iter().map(|(end, (start, _))| (end, start))
    };
    let mut years: BTreeMap<Date, Date> = pick(&YEAR_DAYS, None).collect();
    // Quarters also appear in annual reports, so another length counts only for the final period.
    if let Some(&(last, _)) = items.keys().next_back()
        && !years.contains_key(&last)
    {
        // An interim report compares with the same months of the year before, an annual report with a full year.
        let days = |start, end| days_between(start, end) + 1;
        let interim = items.keys().filter(|&&(end, _)| end == last).any(|&(_, start)| {
            items.keys().any(|&(e, s)| {
                YEAR_DAYS.contains(&days_between(e, last)) && (days(s, e) - days(start, last)).abs() <= 7
            })
        });
        if interim {
            return BTreeMap::new();
        }
        years.extend(pick(&TRANSITION_DAYS, Some(last)));
    }
    // The year before can have another length too, such as the first year of a company.
    if let Some((_, start)) = years.first_key_value()
        && let Ok(before) = start.yesterday()
    {
        years.extend(pick(&TRANSITION_DAYS, Some(before)));
    }
    years
}

fn days_between(start: Date, end: Date) -> i32 {
    start.duration_until(end).as_hours() as i32 / 24
}

type PeriodKey = (Option<Date>, Date);

/// The facts of a filing that the mapping can use, indexed by rule and period.
struct Book<'a> {
    mapping: &'a Mapping,
    facts: HashMap<(&'a str, PeriodKey), Vec<&'a Fact>>,
    money: String,
    per_share: String,
}

impl<'a> Book<'a> {
    fn new(facts: &'a [Fact], mapping: &'a Mapping, currency: &str) -> Self {
        let money = format!("iso4217:{currency}");
        let per_share = format!("{money}/xbrli:shares");
        let mut index: HashMap<_, Vec<&Fact>> = HashMap::new();
        for fact in facts {
            let Some((rule, item)) = mapping.rule(&fact.concept) else {
                continue;
            };
            let expected = match item.unit {
                UnitKind::Money => &money,
                UnitKind::PerShare => &per_share,
            };
            if &fact.unit == expected {
                index
                    .entry((rule.name.as_str(), (fact.start, fact.end)))
                    .or_default()
                    .push(fact);
            }
        }
        Self {
            mapping,
            facts: index,
            money,
            per_share,
        }
    }
}

struct Year<'a> {
    book: &'a Book<'a>,
    start: Date,
    end: Date,
    /// `None` marks an item that was looked for and not found.
    values: BTreeMap<String, Option<Value>>,
}

impl Year<'_> {
    fn resolve(&mut self, item: &Item) -> Option<Value> {
        if let Some(done) = self.values.get(&item.id) {
            return done.clone();
        }
        let value = self.tagged(item).or_else(|| self.computed(item));
        self.values.insert(item.id.clone(), value.clone());
        value
    }

    fn value(&self, item: &Item, amount: Option<Decimal>, margin: Decimal, origin: Origin) -> Value {
        Value {
            item: item.id.clone(),
            start: (item.period == PeriodKind::Duration).then_some(self.start),
            end: self.end,
            unit: match item.unit {
                UnitKind::Money => self.book.money.clone(),
                UnitKind::PerShare => self.book.per_share.clone(),
            },
            amount,
            margin,
            origin,
        }
    }

    fn tagged(&self, item: &Item) -> Option<Value> {
        let start = (item.period == PeriodKind::Duration).then_some(self.start);
        item.concepts.iter().find_map(|rule| {
            let facts = self.book.facts.get(&(rule.name.as_str(), (start, self.end)))?;
            let best = facts.iter().min_by_key(|f| f.margin())?;
            Some(self.value(
                item,
                consistent(facts).then_some(best.value),
                best.margin(),
                Origin::Tagged {
                    concept: best.concept.clone(),
                    fact_ids: facts.iter().map(|f| f.id.clone()).collect(),
                },
            ))
        })
    }

    fn computed(&mut self, item: &Item) -> Option<Value> {
        if item.formula.is_empty() {
            return None;
        }
        let mapping = self.book.mapping;
        let (mut sum, mut margin) = (Decimal::ZERO, Decimal::ZERO);
        let (mut terms, mut absent) = (Vec::new(), Vec::new());
        for term in &item.formula {
            match self.resolve(mapping.item(&term.item)?) {
                Some(input) => {
                    sum += input.amount? * term.weight;
                    margin += input.margin * term.weight.abs();
                    terms.push(term.clone());
                }
                None if term.optional => absent.push(term.item.clone()),
                None => return None,
            }
        }
        Some(self.value(item, Some(sum), margin, Origin::Formula { terms, absent }))
    }
}

/// Repeated facts agree when their rounding intervals share a point.
fn consistent(facts: &[&Fact]) -> bool {
    let low = facts.iter().map(|f| f.value - f.margin()).max();
    let high = facts.iter().map(|f| f.value + f.margin()).min();
    low <= high
}

fn run_checks(
    mapping: &Mapping,
    values: &BTreeMap<String, Value>,
    facts: &[Fact],
    end: Date,
) -> Vec<CheckResult> {
    let mut results = Vec::new();
    for check in &mapping.checks {
        let tried: Vec<CheckResult> = check
            .variants
            .iter()
            .filter_map(|terms| evaluate(&check.id, terms, values, facts, end))
            .collect();
        let best = tried
            .iter()
            .find(|r| r.passed)
            .or_else(|| tried.iter().min_by_key(|r| r.difference.abs()));
        results.extend(best.cloned());
    }
    results
}

/// Returns `None` when the filing does not report every item the identity needs.
fn evaluate(
    check: &str,
    terms: &[Term],
    values: &BTreeMap<String, Value>,
    facts: &[Fact],
    end: Date,
) -> Option<CheckResult> {
    let (mut difference, mut tolerance) = (Decimal::ZERO, Decimal::ZERO);
    let mut parts = Vec::new();
    for term in terms {
        let value = match values.get(&term.item) {
            None if term.optional => continue,
            value => value?,
        };
        let part = value.amount? * term.weight;
        difference += part;
        tolerance += value.margin * term.weight.abs();
        parts.push((term, part));
    }
    let passed = difference.abs() <= tolerance;
    // Flipping the sign of one term changes the sum by twice that term.
    let flipped = parts
        .iter()
        .find(|(_, part)| !part.is_zero() && (difference - Decimal::TWO * part).abs() <= tolerance);
    // The missing part is often another line of the report. Fewer than three digits match by accident.
    let digits = difference.mantissa().abs().to_string();
    let line = (digits.trim_end_matches('0').len() >= 3)
        .then(|| {
            let of = values.get(&terms.first()?.item)?;
            facts
                .iter()
                .filter(|f| (f.start, f.end, &f.unit) == (of.start, of.end, &of.unit))
                .filter(|f| parts.iter().all(|(_, part)| part.abs() != f.value.abs()))
                .map(|f| ((f.value.abs() - difference.abs()).abs(), &f.concept))
                .filter(|(gap, _)| *gap <= tolerance)
                .min()
        })
        .flatten();
    // A zero can stand for a total the filer left out, if a positive amount would close the gap.
    let zero = parts
        .iter()
        .find(|(term, part)| part.is_zero() && (difference * term.weight).is_sign_negative());
    let hint = if passed {
        None
    } else if let Some((term, _)) = flipped {
        Some(format!(
            "{} looks like it was filed with the wrong sign",
            term.item
        ))
    } else if let Some((_, concept)) = line {
        Some(format!("the difference equals {concept} in the same report"))
    } else {
        zero.map(|(term, _)| {
            format!(
                "the filing gives zero for {}, which may mean it was left out",
                term.item
            )
        })
    };
    Some(CheckResult {
        check: check.to_owned(),
        end,
        passed,
        difference,
        tolerance,
        items: parts.iter().map(|(t, _)| t.item.clone()).collect(),
        hint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(s: &str) -> Date {
        s.parse().unwrap()
    }

    /// A fact for calendar year 2023, in millions of SEK with no decimals.
    fn fact(local: &str, millions: i64) -> Fact {
        let concept = match local.contains(':') {
            true => local.to_owned(),
            false => format!("ifrs-full:{local}"),
        };
        let mapping = Mapping::bundled();
        let instant = mapping
            .items
            .iter()
            .any(|i| i.period == PeriodKind::Instant && i.concepts.iter().any(|c| c.name == concept));
        Fact {
            id: format!("id-{local}"),
            concept,
            start: (!instant).then(|| date("2023-01-01")),
            end: date("2023-12-31"),
            unit: "iso4217:SEK".into(),
            value: Decimal::from(millions * 1_000_000),
            decimals: Some(-6),
        }
    }

    fn base() -> Vec<Fact> {
        vec![
            fact("Revenue", 1000),
            fact("CostOfSales", 600),
            fact("GrossProfit", 400),
            fact("ProfitLossFromOperatingActivities", 150),
            fact("AdjustmentsForDepreciationAndAmortisationExpense", 50),
        ]
    }

    fn amount(n: &Normalised, item: &str) -> Option<Decimal> {
        n.values.iter().find(|v| v.item == item)?.amount
    }

    fn millions(n: i64) -> Option<Decimal> {
        Some(Decimal::from(n * 1_000_000))
    }

    #[test]
    fn maps_tagged_items_and_computes_ebitda() {
        let n = normalise(&base(), &Mapping::bundled());
        assert_eq!(n.currency.as_deref(), Some("SEK"));
        assert_eq!(amount(&n, "revenue"), millions(1000));
        assert_eq!(amount(&n, "ebitda"), millions(200));
        let ebitda = n.values.iter().find(|v| v.item == "ebitda").unwrap();
        assert_eq!(ebitda.margin, Decimal::from(1_000_000));
        assert!(matches!(&ebitda.origin, Origin::Formula { terms, .. } if terms.len() == 2));
    }

    #[test]
    fn a_missing_required_input_gives_no_value_rather_than_a_wrong_one() {
        let mut facts = base();
        facts.push(fact("CashAndCashEquivalents", 30));
        facts.push(fact("LongtermBorrowings", 200));
        assert_eq!(amount(&normalise(&facts, &Mapping::bundled()), "net_debt"), None);
        facts.push(fact("ShorttermBorrowings", 40));
        let n = normalise(&facts, &Mapping::bundled());
        assert_eq!(amount(&n, "net_debt"), millions(210));
        let net_debt = n.values.iter().find(|v| v.item == "net_debt").unwrap();
        assert!(matches!(&net_debt.origin, Origin::Formula { absent, .. }
            if absent == &["leases_noncurrent", "leases_current"]));
    }

    #[test]
    fn checks_allow_declared_rounding_and_nothing_more() {
        let check = |gross: i64| {
            let mut facts = base();
            facts[2] = fact("GrossProfit", gross);
            let n = normalise(&facts, &Mapping::bundled());
            n.checks.into_iter().find(|c| c.check == "gross_profit").unwrap()
        };
        assert!(check(400).passed);
        assert!(check(401).passed, "three rounded figures may be 1.5 apart");
        let failed = check(402);
        assert!(!failed.passed);
        assert_eq!(failed.difference, Decimal::from(2_000_000));
    }

    #[test]
    fn suggests_a_sign_error() {
        let mut facts = base();
        facts[1] = fact("CostOfSales", -600);
        let n = normalise(&facts, &Mapping::bundled());
        let check = n.checks.iter().find(|c| c.check == "gross_profit").unwrap();
        assert!(!check.passed);
        assert!(check.hint.as_deref().unwrap().starts_with("cost_of_sales"));
    }

    #[test]
    fn points_at_a_total_that_was_left_out() {
        let mut facts = base();
        facts[1] = fact("CostOfSales", 0);
        let n = normalise(&facts, &Mapping::bundled());
        let check = n.checks.iter().find(|c| c.check == "gross_profit").unwrap();
        assert!(check.hint.as_deref().unwrap().contains("zero for cost_of_sales"));
    }

    #[test]
    fn names_the_line_that_explains_a_difference() {
        let hint = |revenue: i64, other: i64| {
            let mut facts = base();
            facts[0] = fact("Revenue", revenue);
            facts.push(fact("EXE:OtherSales", other));
            let checks = normalise(&facts, &Mapping::bundled()).checks;
            checks
                .into_iter()
                .find(|c| c.check == "gross_profit")
                .unwrap()
                .hint
        };
        assert_eq!(
            hint(877, 123).unwrap(),
            "the difference equals EXE:OtherSales in the same report"
        );
        assert_eq!(hint(877, 140), None);
        assert_eq!(hint(980, 20), None, "two digits can match by accident");
    }

    #[test]
    fn hybrid_capital_is_a_third_part_of_equity() {
        let mut facts = base();
        facts.extend([
            fact("Equity", 1000),
            fact("EquityAttributableToOwnersOfParent", 700),
            fact("NoncontrollingInterests", 100),
            fact("EXE:HybridCapital", 200),
        ]);
        facts.last_mut().unwrap().start = None;
        let n = normalise(&facts, &Mapping::bundled());
        assert!(
            n.checks
                .iter()
                .find(|c| c.check == "equity_split")
                .unwrap()
                .passed
        );
        let hybrid = n.values.iter().find(|v| v.item == "equity_hybrid").unwrap();
        assert!(matches!(&hybrid.origin, Origin::Tagged { concept, .. } if concept == "EXE:HybridCapital"));
    }

    #[test]
    fn provisions_can_stand_between_equity_and_liabilities() {
        let split = |assets: i64| {
            let mut facts = base();
            facts.extend([
                fact("Assets", assets),
                fact("Equity", 300),
                fact("NoncurrentLiabilities", 250),
                fact("CurrentLiabilities", 350),
                fact("LiabilitiesIncludedInDisposalGroupsClassifiedAsHeldForSale", 20),
                fact("NoncurrentProvisions", 60),
                fact("CurrentProvisions", 40),
            ]);
            let checks = normalise(&facts, &Mapping::bundled()).checks;
            checks
                .into_iter()
                .find(|c| c.check == "liability_split")
                .unwrap()
                .passed
        };
        assert!(split(900), "provisions are part of the liabilities");
        assert!(split(920), "liabilities held for sale are not");
        assert!(split(1000), "provisions are not");
        assert!(!split(960), "only some of the provisions are");
    }

    #[test]
    fn a_check_counts_a_heading_as_zero_only_where_the_rule_says_so() {
        let mut facts = vec![
            fact("se-gen-base:Nettoomsattning", 90),
            fact("se-gen-base:Rorelseresultat", 10),
            fact("se-gen-base:AretsResultat", 8),
            fact("se-gen-base:Tillgangar", 100),
            fact("se-gen-base:BundetEgetKapital", 60),
            fact("se-gen-base:KortfristigaSkulder", 40),
        ];
        let split = |facts: &[Fact]| {
            let checks = normalise(facts, &Mapping::bundled()).checks;
            checks.into_iter().find(|c| c.check == "liability_split")
        };
        let check = split(&facts).unwrap();
        assert!(check.passed);
        assert_eq!(
            check.items,
            ["total_assets", "restricted_equity", "current_liabilities"]
        );
        facts[5] = fact("se-gen-base:KortfristigaSkulder", 20);
        assert!(!split(&facts).unwrap().passed);
        facts.remove(4);
        assert!(split(&facts).is_none(), "other reports must tag every heading");
    }

    #[test]
    fn repeated_facts_use_the_most_precise_or_are_withheld() {
        let mut facts = base();
        let mut precise = fact("Revenue", 0);
        precise.id = "id-precise".into();
        precise.value = Decimal::from(1_000_400_000);
        precise.decimals = Some(-5);
        facts.push(precise.clone());
        let n = normalise(&facts, &Mapping::bundled());
        assert_eq!(amount(&n, "revenue"), Some(Decimal::from(1_000_400_000)));

        facts.last_mut().unwrap().value = Decimal::from(1_300_000_000);
        let n = normalise(&facts, &Mapping::bundled());
        let revenue = n.values.iter().find(|v| v.item == "revenue").unwrap();
        assert_eq!(revenue.amount, None);
        assert!(!n.checks.iter().any(|c| c.check == "gross_profit"));
    }

    #[test]
    fn accepts_a_transition_year_but_not_a_quarter_next_to_a_full_year() {
        let mut short = base();
        for f in short.iter_mut().filter(|f| f.start.is_some()) {
            f.start = Some(date("2023-04-01"));
        }
        let n = normalise(&short, &Mapping::bundled());
        assert_eq!(amount(&n, "revenue"), millions(1000));
        assert_eq!(n.values[0].start, Some(date("2023-04-01")));

        let mut both = base();
        both.extend(base().into_iter().map(|mut f| {
            f.id.push_str("-q4");
            f.start = f.start.map(|_| date("2023-10-01"));
            f.value /= Decimal::from(4);
            f
        }));
        let n = normalise(&both, &Mapping::bundled());
        assert_eq!(amount(&n, "revenue"), millions(1000));
    }

    /// The base facts, moved to another period.
    fn period(from: &str, to: &str) -> Vec<Fact> {
        let mut facts = base();
        for f in &mut facts {
            f.id = format!("{}-{from}", f.id);
            f.start = f.start.map(|_| date(from));
            f.end = date(to);
        }
        facts
    }

    #[test]
    fn a_long_first_year_is_kept_next_to_a_full_year() {
        let mut facts = period("2024-07-01", "2025-06-30");
        facts.extend(period("2023-02-16", "2024-06-30"));
        facts.extend(period("2023-02-16", "2023-06-30"));
        let n = normalise(&facts, &Mapping::bundled());
        let years: BTreeSet<_> = n.values.iter().map(|v| (v.start.unwrap(), v.end)).collect();
        let expected = [("2023-02-16", "2024-06-30"), ("2024-07-01", "2025-06-30")];
        assert_eq!(years, expected.map(|(from, to)| (date(from), date(to))).into());
    }

    #[test]
    fn an_interim_report_gives_no_values() {
        let mut facts = period("2024-01-01", "2024-06-30");
        facts.extend(period("2023-01-01", "2023-12-31"));
        let n = normalise(&facts, &Mapping::bundled());
        assert!(
            n.values.iter().any(|v| v.end == date("2024-06-30")),
            "a short year after a full one"
        );

        facts.extend(period("2023-01-01", "2023-06-30"));
        let n = normalise(&facts, &Mapping::bundled());
        assert!(n.values.is_empty() && n.currency.is_none());
    }

    #[test]
    fn ignores_quarters_and_other_currencies() {
        let mut facts = base();
        let mut quarter = fact("ProfitLoss", 9);
        quarter.start = Some(date("2023-10-01"));
        facts.push(quarter);
        let mut euro = fact("Revenue", 90);
        euro.id = "id-eur".into();
        euro.unit = "iso4217:EUR".into();
        facts.push(euro);
        let n = normalise(&facts, &Mapping::bundled());
        assert_eq!(amount(&n, "net_profit"), None);
        assert_eq!(amount(&n, "revenue"), millions(1000));
        assert!(n.values.iter().all(|v| v.end == date("2023-12-31")));
    }
}
