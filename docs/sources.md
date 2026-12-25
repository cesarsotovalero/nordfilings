# Sources and their terms

| Source | What it gives | Terms |
| --- | --- | --- |
| [filings.xbrl.org](https://filings.xbrl.org/docs/about) | Annual reports of listed companies in ESEF, collected from the national archives and converted to xBRL-JSON | "At present, there are no restrictions on the ways that the data can be used." Checked on 25 December 2026 |

The index is run by XBRL International as a free service. nordfilings reads the yearly index files, as its
[API notes](https://filings.xbrl.org/docs/api) ask heavy users to do, downloads each report once, and runs four
downloads at a time. The notes also ask for a contact in the user agent:

```sh
export NORDFILINGS_USER_AGENT="nordfilings (you@example.com)"
```

## What is missing

- **Reports the index could not process.** They are listed without data, and `sync` counts them.
- **Companies outside ESEF.** The rules cover regulated markets, so growth markets such as First North and all private
  companies are out. The national company registers have them, and they are the next step.
- **Company-specific tags.** Issuers may define their own tags. They are stored but not mapped. `nordfilings unmapped`
  lists them by how many filings use them.
- **Text and breakdowns.** Notes, segments and equity components stay in the raw file and are not in the store.

No filings are published in this repository. The reports under `tests/fixtures` are made up.
