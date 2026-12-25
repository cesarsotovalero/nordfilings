# Sources and their terms

| Source | What it gives | Terms |
| --- | --- | --- |
| [filings.xbrl.org](https://filings.xbrl.org/docs/about) | Annual reports of listed companies in ESEF, collected from the national archives and converted to xBRL-JSON | "At present, there are no restrictions on the ways that the data can be used." Checked on 25 December 2026 |
| [Regnskapsregisteret](https://www.brreg.no/bruke-data-fra-bronnoysundregistrene/datasett-og-api/arsregnskapsdata/), Norway | Key figures from the accounts of Norwegian companies, private ones included, for the last three years | [Norwegian Licence for Open Government Data (NLOD)](https://data.norge.no/nlod/no). Checked on 25 December 2026 |
| [Enhetsregisteret](https://www.brreg.no/bruke-data-fra-bronnoysundregistrene/datasett-og-api/data-om-virksomheter/), Norway | Names and organisation numbers, used to pick companies | NLOD |
| [Bolagsverket](https://vardefulla-datamangder.bolagsverket.se/arsredovisningar/), Sweden | Digital annual reports of Swedish companies, private ones included, in weekly files | [CC0](https://creativecommons.org/publicdomain/zero/1.0/). Checked on 25 December 2026 |

Contains data under the Norwegian Licence for Open Government Data (NLOD), distributed by the Brønnøysund Register
Centre.

## filings.xbrl.org

The index is run by XBRL International as a free service. nordfilings reads the yearly index files, as its
[API notes](https://filings.xbrl.org/docs/api) ask heavy users to do, downloads each report once, and runs four
downloads at a time. The notes also ask for a contact in the user agent:

```sh
export NORDFILINGS_USER_AGENT="nordfilings (you@example.com)"
```

## The Norwegian registers

`nordfilings sync-norway` picks companies by organisation number, name, number of employees or industry, then reads
their accounts. Things to know:

- **Limited companies only.** Sole proprietors are people, so they are never read. Names of board members and owners
  are not read either.
- **Key figures only.** The register publishes totals. There is no depreciation, borrowings or cash flow, so EBITDA,
  net debt and free cash flow stay empty.
- **No filing date.** The journal number starts with the year of registration. The last day of that year counts as the
  day the accounts became known, so a query for a past day may miss accounts, but never sees them too early.
- **No declared rounding.** If every amount is a whole number of thousands or millions, the accounts are treated as
  rounded that way.
- **Group before company.** If a parent files both, the group accounts are used.
- **Zero can mean missing.** Some accounts have a zero where a total was left out. The zero stays, the check that fails
  names it, and the PDF has the real figure.
- **Banks and insurers are out.** The register does not serve accounts with their special layouts. `sync-norway`
  counts them as `without_data`.

The PDF of the full accounts is linked from every number.

## The Swedish register

Bolagsverket publishes every annual report that was filed digitally, as Inline XBRL: a web page with tagged numbers.
The weekly files have to be downloaded in a browser, because the site turns automated clients away. `nordfilings
sync-sweden` then reads them. Files and reports it already has are skipped, so overlapping files do no harm. Things to know:

- **Limited companies only.** Partnerships, associations and foundations are skipped.
- **The accounts of one company.** The layouts K2, for small companies, and K3 are read. Group accounts have not been
  seen yet, so a report with any other layout is refused and named in the summary.
- **Dates.** The day a report was added to the weekly file counts as the day it became known.
- **A heading without an amount is left out.** A check on the parts of the balance sheet therefore counts a missing
  heading as zero. The statements still show it as empty.
- **Exact numbers.** Many programs declare whole kronor as exact. Totals that are one krona off are flagged.
- **Loans are not added up.** They are spread over many tags for banks, group companies and others, so borrowings and
  net debt stay empty.
- **Names of people.** A report names the board and the auditor. nordfilings reads the numbers and the company name
  only, but the raw file in your data folder has the full text. The interface and the API never serve it.

## What is missing

- **Reports the index could not process.** They are listed without data, and `sync` counts them.
- **Other companies outside ESEF.** The rules cover regulated markets, so growth markets such as First North are out,
  and so are private companies in Denmark, Finland and Iceland. Their national registers are the next step.
- **Most company-specific tags.** Issuers may define their own tags. They are all stored, but the rules read only names
  that several companies use, such as hybrid capital. `nordfilings unmapped` lists the rest by how many filings use them.
- **Text and breakdowns.** Notes, segments and equity components stay in the raw file and are not in the store.

No filings are published in this repository. The reports under `tests/fixtures` are made up.
