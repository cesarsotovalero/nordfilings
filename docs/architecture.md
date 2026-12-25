# Architecture

nordfilings is one Rust program with a React interface. It has no services to run besides itself, and its
state is one folder: the raw filings and a SQLite file.

## Pipeline

```mermaid
flowchart LR
    index["filings.xbrl.org<br/>listed companies"] --> esef["esef.rs, oim.rs<br/>read xBRL-JSON facts"]
    register["Brønnøysund registers<br/>Norwegian companies"] --> norway["norway.rs<br/>read registered totals"]
    weekly["Bolagsverket<br/>Swedish companies"] --> sweden["sweden.rs, ixbrl.rs<br/>read Inline XBRL facts"]
    esef --> lake[("Raw filings<br/>named by SHA-256")]
    norway --> lake
    sweden --> lake
    esef --> normalise["normalise.rs<br/>map, compute, check"]
    norway --> normalise
    sweden --> normalise
    mapping["mappings/statements.toml<br/>versioned rules"] --> normalise
    normalise --> store[("store.rs<br/>SQLite")]
    store --> query["query.rs"]
    query --> cli["Command line"]
    query --> api["HTTP API"] --> web["React interface"]
    query --> mcp["MCP server"] --> assistant["AI assistant"]
```

| Module | Job |
| --- | --- |
| `http.rs` | Downloads with retries and a clear user agent |
| `esef.rs` | Reads the yearly index of listed companies |
| `norway.rs` | Finds Norwegian companies and reads their registered accounts |
| `sweden.rs` | Opens the weekly files with annual reports of Swedish companies |
| `ixbrl.rs` | Reads numeric facts from [Inline XBRL](https://www.xbrl.org/specification/inlinexbrl-part1/rec-2013-11-18/inlinexbrl-part1-rec-2013-11-18.html) |
| `lake.rs` | Keeps each raw file once, compressed, named by its hash, and verifies the hash on reading |
| `oim.rs` | Reads numeric facts from [xBRL-JSON](https://www.xbrl.org/Specification/xbrl-json/REC-2021-10-13/xbrl-json-REC-2021-10-13.html) |
| `mapping.rs` | Loads and validates the rules |
| `normalise.rs` | Picks fiscal years, maps tags, computes totals, runs the checks |
| `store.rs` | Writes facts and derived values in one transaction per filing |
| `query.rs` | Answers questions for the three front ends, so they cannot disagree |

## Data model

```mermaid
erDiagram
    company ||--o{ filing : files
    filing ||--o{ fact : "contains, as filed"
    filing ||--o{ value : "derived with a mapping version"
    filing ||--o{ check_result : "derived with a mapping version"
    company {
        text id "LEI, or NO- or SE- and organisation number"
        text name
        text country
    }
    filing {
        text id
        text source
        text scope "group or company"
        date period_end
        date known_on "when the numbers could first be read"
        text known_basis "published, indexed or registered"
        text raw_hash "SHA-256 of the raw file"
        text mapping_version
    }
    fact {
        text id "element in the filed report"
        text concept
        date period_start
        date period_end
        text value "exact decimal"
        int decimals "declared rounding"
    }
    value {
        text item "canonical line"
        date period_end
        text amount
        text margin "rounding"
        json origin "tag and fact ids, or the formula"
    }
    check_result {
        text check_id
        bool passed
        text difference
        text tolerance
    }
```

`fact` holds what was filed. `value` and `check_result` are derived from it, and `nordfilings rebuild` recreates
them with the current rules without downloading anything.

## Two dates on every number

A number describes a period, and it became known on a day. Both are stored, because later reports change earlier
years. A query for a past day uses only the filings known by then.

```mermaid
sequenceDiagram
    participant R22 as 2022 report
    participant S as Store
    participant R23 as 2023 report
    participant Q as Query for revenue 2022
    R22->>S: March 2023: revenue 2022 is 1,000
    Q->>S: as of December 2023
    S-->>Q: 1,000
    R23->>S: March 2024: revenue 2022 is 960, restated
    Q->>S: as of today
    S-->>Q: 960, marked as restated
    Q->>S: as of December 2023
    S-->>Q: still 1,000
```

`known_on` is the publication date when the index has one. Otherwise it is the day the index added the report,
which can be months late. That never leaks a number into the past, but it can make a number appear later than it
really did. For Swedish companies it is the day the report was added to the weekly file. The Norwegian register gives
only the year, so the last day of that year counts. Each filing says which
kind of date it has.

## Decisions

**SQLite, not DuckDB.** The store holds a few hundred numbers per filing and answers lookups for one company at a
time. SQLite does that in one file, compiles in seconds and runs everywhere. An analytical engine would earn its
place once people scan all companies at once.

**xBRL-JSON for listed companies.** The index already converts each report with [Arelle](https://arelle.org), the
reference processor. Reading its output avoids a second, weaker XBRL parser. The cost is that reports the index
could not convert are missing, and `sync` counts them. Swedish reports come only as Inline XBRL, so `ixbrl.rs` reads the
part of the standard they use: numbers with a period, a unit, a scale and a sign.

**Rules are data.** `mappings/statements.toml` can be reviewed by someone who knows accounting and not Rust. Every stored
filing records the version that produced its values.

**Decimals, never floats.** Amounts are exact decimals in Rust, text in SQLite and strings in JSON. The interface
turns them into floats only to draw and to show millions or thousands.

**Missing is not zero.** A computed line needs all its required inputs. An optional input that is absent counts as
zero, and the trace says so.
