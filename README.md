<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <img src="docs/images/logo.svg" alt="nordfilings" height="72">
  </picture>
</p>

<p align="center">
  Annual accounts of Nordic companies, with every number traced to the filed report.
</p>

<p align="center">
  <a href="https://github.com/cesarsotovalero/nordfilings/actions/workflows/ci.yml"><img src="https://github.com/cesarsotovalero/nordfilings/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-1f5c99" alt="MIT licence"></a>
</p>

Nordic companies publish their annual accounts, listed and private ones alike. The formats differ by country, the tags
differ by company, the numbers contain mistakes, and later reports change earlier years. nordfilings turns those
filings into one set of statements you can check. It covers listed companies in Sweden, Norway, Denmark, Finland and
Iceland, and limited companies in Norway and Sweden, private ones included.

- **Traceable.** Every number links to the tagged element in the filed report, or to the formula and inputs behind it.
- **Checked.** Ten accounting identities run on every report, within the rounding the filer declared. Failures are
  shown, not hidden.
- **Point in time.** Ask what was known on any day. Restated figures never leak into the past.
- **Ready for people and assistants.** A web interface, a command line tool, an HTTP API and an
  [MCP](https://modelcontextprotocol.io) server give the same answers.

![Accounts of Equinor with the source of one number open](docs/images/company.png)

## Results on real accounts

### Listed companies

The latest 100 reports for 2024 from each of Denmark, Finland, Norway and Sweden, and all 29 from Iceland, as listed by
filings.xbrl.org on 25 December 2026. 415 of the 429 have statements to check, and 392 of those (94.5%) pass every
check.

| Check | Reports that pass | Share |
| --- | ---: | ---: |
| Total assets equal total equity and liabilities | 415 of 415 | 100% |
| Total assets equal equity plus non-current and current liabilities | 331 of 334 | 99.1% |
| Total assets equal non-current plus current assets | 344 of 344 | 100% |
| Total equity equals owners' equity plus non-controlling interests | 171 of 173 | 98.8% |
| Gross profit equals revenue less cost of sales | 112 of 114 | 98.2% |
| Net profit equals profit before tax less income tax | 378 of 387 | 97.7% |
| Net profit equals the share of owners plus non-controlling interests | 201 of 205 | 98.0% |
| Operating, investing and financing cash flows add up to the change in cash | 391 of 397 | 98.5% |

Of the 23 that fail, 12 have a line in the same report that equals the difference, often under a tag that the company
defined itself, and the check names it. Two have a cash flow with the wrong sign, and nine have another difference. The
14 without statements are 11 Danish interim reports and three that the index has no data for. Repeat it with
`sync --year 2024 --country SE --limit 100` for each country, then `quality`.

### Norwegian limited companies

All accounts that the Norwegian register served on 25 December 2026 for limited companies with 250 employees or more,
2,653 accounts of 899 companies. 2,651 had enough numbers to check, and 2,510 of those (94.7%) pass every check.

| Check | Accounts that pass | Share |
| --- | ---: | ---: |
| Total assets equal total equity and liabilities | 2,578 of 2,651 | 97.2% |
| Total assets equal equity plus non-current and current liabilities | 2,313 of 2,367 | 97.7% |
| Total assets equal non-current plus current assets | 2,635 of 2,636 | 99.9% |
| Operating profit equals total operating income less operating costs | 2,634 of 2,642 | 99.7% |
| Net profit equals profit before tax less income tax | 2,544 of 2,572 | 98.9% |

Of the 141 that fail, 65 are only slightly further off than rounding allows, 44 have a zero where a total was probably
left out, and 32 have another error. Repeat it with `sync-norway --min-employees 250 --limit 2000`, then `quality`.

### Swedish limited companies

One of the files that Bolagsverket added in week 51 of 2026, with 654 annual reports, mostly of small and new companies.
650 have statements to check, and 634 of those (97.5%) pass every check.

| Check | Reports that pass | Share |
| --- | ---: | ---: |
| Total assets equal total equity and liabilities | 648 of 649 | 99.8% |
| Total assets equal equity plus non-current and current liabilities | 639 of 648 | 98.6% |
| Total assets equal non-current plus current assets | 370 of 371 | 99.7% |
| Total equity equals restricted plus unrestricted equity | 647 of 647 | 100% |
| Operating profit equals total operating income less operating costs | 531 of 537 | 98.9% |
| Net profit equals profit before tax less income tax | 385 of 386 | 99.7% |

Of the 16 that fail, 13 are off by one krona in a report that declares its numbers as exact. The other four of the 654
report too few lines, such as companies without any activity. Repeat it with `sync-sweden 51_6.zip`, then `quality`.

## Quick start

You need [Rust](https://rustup.rs) 1.100 and [Node.js](https://nodejs.org) 24.

```sh
git clone https://github.com/cesarsotovalero/nordfilings && cd nordfilings
(cd web && npm ci && npm run build)
cargo run --release -- sync-norway --min-employees 1000          # large Norwegian companies, takes seconds
cargo run --release -- sync --country SE --year 2024 --limit 50   # listed Swedish companies
cargo run --release -- serve
```

For private Swedish companies, download weekly files in a browser from
[Bolagsverket](https://vardefulla-datamangder.bolagsverket.se/arsredovisningar/), then run
`cargo run --release -- sync-sweden 51_6.zip`.

Open <http://127.0.0.1:8080>. Drop `--limit` and `--country` to load every listed company in the five countries. `sync`
fetches only reports it does not have yet, so you can stop it and run it again.

With Docker:

```sh
docker build -t nordfilings .
docker run --rm -v nordfilings:/data nordfilings sync --country SE --year 2024 --limit 50
docker run --rm -v nordfilings:/data -p 127.0.0.1:8080:8080 nordfilings
```

## Command line

```sh
nordfilings search "part of a name"
nordfilings statements "company name" --years 5 --format csv
nordfilings statements "company name" --as-of 2024-01-01     # only what was known that day
nordfilings explain "company name" net_debt 2024-12-31       # where the number comes from
nordfilings quality                                          # pass rate of each check
```

`nordfilings --help` lists the rest.

## Use it from an AI assistant

The MCP server lets an assistant search companies, read statements and cite the filing behind a number. With Claude
Code:

```sh
claude mcp add nordfilings -- /path/to/nordfilings --data /path/to/data mcp
```

It has four read-only tools: `search_companies`, `get_statements`, `explain_value` and `data_quality`. The assistant
gets a flag on every number that is part of a failed check, and is told not to fill in missing ones.

## How it works

```mermaid
flowchart LR
    esef["Listed companies<br/>filings.xbrl.org"] --> lake[("Raw filings<br/>kept as downloaded")]
    norway["Norwegian companies<br/>Brønnøysund registers"] --> lake
    sweden["Swedish companies<br/>Bolagsverket"] --> lake
    lake --> facts["Tagged facts"]
    rules["Versioned rules<br/>mappings/statements.toml"] --> values
    facts --> values["Canonical statements"]
    values --> checks["Accounting checks"]
    checks --> store[("Point-in-time store<br/>SQLite")]
    store --> web["Web interface"]
    store --> cli["Command line"]
    store --> api["HTTP API"]
    store --> mcp["MCP server"]
```

The rules are a [TOML file](mappings/statements.toml) that a finance reader can review. For each line, the first tag that a
report uses wins. If a required input is missing, the line stays empty.

| Read more | |
| --- | --- |
| [Architecture](docs/architecture.md) | Pipeline, data model, the two dates on every number, design decisions |
| [Accounting](docs/accounting.md) | What EBITDA and net debt mean here, how checks treat rounding |
| [Sources](docs/sources.md) | Where the data comes from, its terms, and what is missing |
| [HTTP API](docs/api.md) | Endpoints and response format |

## Limits

- Private companies in Norway and Sweden only. The registers of Denmark and Finland are the next step.
- The Norwegian register publishes totals, so EBITDA, net debt and cash flow are empty for its companies.
- Swedish reports of private companies split loans over many lines, so net debt is empty for them. Small companies do not
  file a cash flow statement.
- Banks and insurers use different statements, so many of their lines are empty.
- Of the tags that companies define themselves, only common ones such as hybrid capital are mapped. The others are stored.

## Contributing

Run the checks that CI runs before you open a pull request:

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cd web && npm run lint && npm test && npm run build
```

A new mapping rule needs a filing that shows why. `nordfilings unmapped` lists the tags that are not used yet.
[CONTRIBUTING.md](CONTRIBUTING.md) explains the terms and the rules of the code.

## Disclaimer

A personal project for research and education, built only from public data. It is not affiliated with or endorsed by
any employer, company or data source. It is not investment advice and is not suitable for regulatory reporting.

[MIT licence](LICENSE)
