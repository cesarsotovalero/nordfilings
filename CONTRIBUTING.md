# Contributing to nordfilings

Annual accounts of Nordic companies, normalised, checked and traceable to the filed fact. Rust backend in `src`,
React interface in `web`, mapping rules in `mappings/statements.toml`. Read `docs/architecture.md` before changing the
pipeline and `docs/accounting.md` before changing a definition.

## Commands

```sh
cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test
cd web && npm run lint && npm test && npm run build
cargo run -- sync --company "part of a name" --year 2024   # needs filings.xbrl.org
cargo run -- sync-norway --name "part of a name"             # needs data.brreg.no
cargo run -- sync-sweden 51_6.zip                           # a weekly file from Bolagsverket
cargo run -- serve                                          # API and web/dist on 127.0.0.1:8080
```

## Terms

- **Fact**: one tagged number in a filing, exactly as filed.
- **Item**: a canonical line such as `revenue` or `net_debt`, defined in the mapping.
- **Value**: an item for one year in one filing, with its origin.
- **Known on**: the day a filing became readable. The publication date, the day the index added it, or the end
  of the year in which the Norwegian register recorded it.
- **As of**: a query that uses only filings known on that day.
- **Margin**: half the rounding step the filer declared with `decimals`.
- **Flagged**: part of an accounting identity that fails. The number is shown.
- **Withheld**: the filing contradicts itself, so no number is shown.
- **Restated**: a later filing changed the number beyond rounding, under the same rule.
- **EBITDA**: operating profit plus depreciation and amortisation, unadjusted.
- **Net debt**: borrowings plus lease liabilities less cash.

## Rules

- Raw files and facts are never changed. Anything derived must be reproducible with `rebuild`.
- Never guess a missing number. No value is better than a wrong one.
- Amounts are `Decimal` in Rust and strings in JSON. No floats outside the interface.
- Bump `version` in the mapping whenever the file changes.
- Queries belong in `src/query.rs`, so that the command line, API and MCP server give the same answer.
- No personal data. Sole proprietors, board members, auditors and owners are never read into the store.
- Public data only. Do not commit real filings. Fixtures are made up.
