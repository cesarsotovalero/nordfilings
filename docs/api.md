# HTTP API

`nordfilings serve` listens on `127.0.0.1:8080`. Every endpoint is a `GET` and returns JSON. Amounts are strings with
the exact decimal value. Dates are `YYYY-MM-DD`. Errors have the form `{"error": "not found"}`.

There is no sign-in and no rate limit, so put a proxy in front before you expose it to a network.

| Endpoint | Returns |
| --- | --- |
| `/api/companies?q=&country=&limit=&offset=` | Companies with their latest year. `limit` is 50 by default and 200 at most |
| `/api/companies/{id}/statements?as_of=&years=` | The three statements, newest year first |
| `/api/companies/{id}/values/{item}/{period_end}?as_of=` | The trace of one number |
| `/api/quality?country=` | Pass rates by check and country, coverage by line, and up to 200 failures |
| `/api/mapping` | The rules in use |
| `/api/health` | `{"status": "ok", "version": "..."}` |

A company id is its LEI, or a country and an organisation number for companies from
a national register, such as `NO-923609016` or `SE-559000-0000`.

`as_of` limits an answer to the filings known on that day. Item ids are the ones in
[`mappings/statements.toml`](../mappings/statements.toml).

## A cell in the statements

```json
{ "amount": "960000000", "filing": "...-2023-12-31-ESEF-SE-0", "restated": true, "flagged": false }
```

- `amount` is `null` when the filing contradicts itself on this number.
- `restated` means a later report changed the number that was first filed.
- `flagged` means the number, or one it is computed from, is part of a check that fails.
