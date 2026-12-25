//! The versioned mapping from taxonomy concepts to canonical statement items.

use std::collections::HashSet;

use anyhow::{Context, Result, ensure};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

const BUNDLED: &str = include_str!("../mappings/statements.toml");

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    pub version: String,
    pub items: Vec<Item>,
    pub checks: Vec<Check>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub statement: Statement,
    pub period: PeriodKind,
    #[serde(default)]
    pub unit: UnitKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub concepts: Vec<ConceptRule>,
    #[serde(default)]
    pub formula: Vec<Term>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Statement {
    Income,
    Balance,
    CashFlow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeriodKind {
    Duration,
    Instant,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitKind {
    #[default]
    Money,
    PerShare,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConceptRule {
    /// A filed concept. The prefix `*` stands for the tags that companies define themselves.
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl ConceptRule {
    fn covers(&self, concept: &str) -> bool {
        self.name == concept
            || self
                .name
                .strip_prefix("*:")
                .is_some_and(|name| concept.split_once(':').is_some_and(|(_, local)| local == name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Term {
    pub item: String,
    pub weight: Decimal,
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub id: String,
    pub label: String,
    pub variants: Vec<Vec<Term>>,
}

impl Mapping {
    /// The mapping compiled into the binary.
    pub fn bundled() -> Self {
        Self::parse(BUNDLED).expect("the bundled mapping is covered by a unit test")
    }

    pub fn parse(text: &str) -> Result<Self> {
        let mapping: Self = toml::from_str(text).context("invalid mapping file")?;
        mapping.validate()?;
        Ok(mapping)
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The rule that reads a filed concept, and the item it belongs to.
    pub fn rule(&self, concept: &str) -> Option<(&ConceptRule, &Item)> {
        self.items
            .iter()
            .find_map(|i| Some((i.concepts.iter().find(|c| c.covers(concept))?, i)))
    }

    fn validate(&self) -> Result<()> {
        let mut ids = HashSet::new();
        for item in &self.items {
            ensure!(ids.insert(&item.id), "duplicate item {}", item.id);
            ensure!(
                !item.concepts.is_empty() || !item.formula.is_empty(),
                "item {} has neither concepts nor a formula",
                item.id
            );
        }
        let formulas = self.items.iter().map(|i| (&i.id, &i.formula));
        let variants = self
            .checks
            .iter()
            .flat_map(|c| c.variants.iter().map(move |v| (&c.id, v)));
        for (owner, terms) in formulas.chain(variants) {
            for term in terms {
                ensure!(
                    ids.contains(&term.item),
                    "{owner} refers to unknown item {}",
                    term.item
                );
            }
        }
        for item in &self.items {
            self.ensure_acyclic(&item.id, &mut Vec::new())?;
        }
        Ok(())
    }

    fn ensure_acyclic<'a>(&'a self, id: &'a str, path: &mut Vec<&'a str>) -> Result<()> {
        ensure!(!path.contains(&id), "formula cycle through {id}");
        path.push(id);
        for term in self.item(id).into_iter().flat_map(|i| &i.formula) {
            self.ensure_acyclic(&term.item, path)?;
        }
        path.pop();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_mapping_is_valid() {
        let mapping = Mapping::parse(BUNDLED).unwrap();
        assert!(mapping.item("revenue").is_some());
        assert!(!mapping.checks.is_empty());
    }

    #[test]
    fn a_star_covers_the_own_tags_of_companies() {
        let mapping = Mapping::bundled();
        let item = |concept: &str| mapping.rule(concept).map(|(_, item)| item.id.as_str());
        assert_eq!(item("ifrs-full:Revenue"), Some("revenue"));
        assert_eq!(item("EXE:HybridCapital"), Some("equity_hybrid"));
        assert_eq!(item("EXE:Revenue"), None, "an own tag can mean something else");
        assert_eq!(item("EXE:RepaymentOfHybridCapital"), None);
    }

    #[test]
    fn rejects_unknown_references_and_cycles() {
        let item = |id: &str, on: &str| {
            format!(
                "[[items]]\nid='{id}'\nlabel='x'\nstatement='income'\nperiod='duration'\nformula=[{{item='{on}',weight=1}}]\n"
            )
        };
        let unknown = format!("version='1'\nchecks=[]\n{}", item("a", "missing"));
        assert!(
            Mapping::parse(&unknown)
                .unwrap_err()
                .to_string()
                .contains("unknown item")
        );
        let cycle = format!("version='1'\nchecks=[]\n{}{}", item("a", "b"), item("b", "a"));
        assert!(Mapping::parse(&cycle).unwrap_err().to_string().contains("cycle"));
    }
}
