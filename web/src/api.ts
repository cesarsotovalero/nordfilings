import { useEffect, useState } from 'react'

// Amounts are decimal text, so that the exact filed number survives the trip.
export type Amount = string | null

export interface Company {
  id: string
  name: string
  country: string
}

export interface CompanyRow extends Company {
  filings: number
  period_end: string | null
  currency: string | null
  revenue: Amount
  operating_profit: Amount
  checks_passed: number
  checks_run: number
}

export interface CompanyPage {
  total: number
  companies: CompanyRow[]
}

export interface Filing {
  id: string
  source: string
  scope: 'group' | 'company'
  period_end: string
  known_on: string
  known_basis: 'published' | 'indexed' | 'registered'
  viewer_url: string | null
  report_url: string | null
  json_url: string | null
  raw_hash: string | null
  mapping_version: string | null
}

export interface Cell {
  amount: Amount
  filing: string
  restated: boolean
  flagged: boolean
}

export type StatementId = 'income' | 'balance' | 'cash_flow'

export interface ItemRow {
  id: string
  label: string
  statement: StatementId
  computed: boolean
  cells: (Cell | null)[]
}

export interface Statements {
  company: Company
  as_of: string | null
  periods: { start: string | null; end: string; currency: string }[]
  items: ItemRow[]
  filings: Filing[]
}

export interface CheckOutcome {
  id: string
  label: string
  passed: boolean
  difference: string
  tolerance: string
  hint: string | null
}

export interface TracedFact {
  id: string
  concept: string
  start: string | null
  end: string
  unit: string
  value: string
  decimals: number | null
  link: string | null
}

export interface Explanation {
  company: Company
  item: string
  label: string
  note: string | null
  period_start: string | null
  period_end: string
  unit: string
  amount: Amount
  margin: string
  source:
    | { kind: 'tagged'; concept: string; note: string | null; facts: TracedFact[] }
    | {
        kind: 'formula'
        inputs: { item: string; label: string; weight: string; amount: Amount }[]
        absent: string[]
      }
  filing: Filing
  checks: CheckOutcome[]
  history: {
    filing: string
    filing_period_end: string
    known_on: string
    amount: Amount
    restated: boolean
  }[]
}

export interface Quality {
  filings: number
  checked: number
  clean: number
  checks: { id: string; label: string; passed: number; failed: number }[]
  countries: { country: string; checked: number; clean: number }[]
  coverage: { item: string; label: string; filings: number }[]
  failures: (CheckOutcome & { company: Company; filing: string; period_end: string })[]
}

export interface Mapping {
  version: string
  items: {
    id: string
    label: string
    statement: StatementId
    note?: string
    concepts: { name: string; note?: string }[]
    formula: { item: string; weight: string; optional: boolean }[]
  }[]
}

export type Loaded<T> = { data?: T; error?: string; loading: boolean }

/** Loads JSON. Keeps the previous answer on screen while the next one is on its way. */
export function useApi<T>(path: string | null): Loaded<T> {
  const [state, setState] = useState<Loaded<T> & { path?: string }>({ loading: true })
  useEffect(() => {
    if (!path) return
    const abort = new AbortController()
    setState((s) => ({ data: s.data, loading: true }))
    fetch(`/api${path}`, { signal: abort.signal })
      .then(async (r) => {
        if (r.status === 404) throw new Error('This is not in the store.')
        if (!r.ok) throw new Error(`The server answered with error ${r.status}.`)
        setState({ data: await r.json(), loading: false, path })
      })
      .catch((e: Error) => {
        if (abort.signal.aborted) return
        const offline = e instanceof TypeError
        setState({
          error: offline ? 'The server cannot be reached. Start it with "nordfilings serve".' : e.message,
          loading: false,
          path,
        })
      })
    return () => abort.abort()
  }, [path])
  return state
}

export function query(params: Record<string, string | null | undefined>): string {
  const set = Object.entries(params).filter((p): p is [string, string] => Boolean(p[1]))
  return set.length ? `?${new URLSearchParams(set)}` : ''
}
