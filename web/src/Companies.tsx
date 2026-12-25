import { useDeferredValue } from 'react'
import { Link, useSearchParams } from 'react-router'
import { type CompanyPage, query, useApi } from './api'
import { COUNTRIES, SCALES, fiscalYear, scaled } from './format'

const PAGE = 50

export function Companies() {
  const [params, setParams] = useSearchParams()
  const q = params.get('q') ?? ''
  const country = params.get('country') ?? ''
  const page = Math.max(0, Number(params.get('page')) || 0)
  const search = useDeferredValue(q)
  const { data, error } = useApi<CompanyPage>(
    `/companies${query({ q: search, country, limit: String(PAGE), offset: String(page * PAGE) })}`,
  )

  function change(name: string, value: string) {
    setParams(
      (now) => {
        const next = new URLSearchParams(now)
        if (value) next.set(name, value)
        else next.delete(name)
        if (name !== 'page') next.delete('page')
        return next
      },
      { replace: true },
    )
  }

  return (
    <>
      <h1>Annual accounts of Nordic companies, with every number traced to the filed report</h1>
      <form className="filters" role="search" onSubmit={(e) => e.preventDefault()}>
        <label>
          Company name, LEI or organisation number
          <input type="search" value={q} onChange={(e) => change('q', e.target.value)} />
        </label>
        <label>
          Country
          <select value={country} onChange={(e) => change('country', e.target.value)}>
            <option value="">All countries</option>
            {Object.entries(COUNTRIES).map(([code, name]) => (
              <option key={code} value={code}>
                {name}
              </option>
            ))}
          </select>
        </label>
      </form>
      {error && <p role="alert">{error}</p>}
      {data && data.total === 0 && (
        <p>
          {q || country
            ? 'No company matches. Try part of the name, or all countries.'
            : 'The store is empty. Fill it with "nordfilings sync", "sync-norway" or "sync-sweden".'}
        </p>
      )}
      {data && data.total > 0 && (
        <>
          <div className="scroll">
            <table className="companies">
              <thead>
                <tr>
                  <th scope="col">Company</th>
                  <th scope="col">Country</th>
                  <th scope="col">Latest year</th>
                  <th scope="col">Currency</th>
                  <th scope="col" className="number">Revenue, millions</th>
                  <th scope="col" className="number">Operating margin</th>
                  <th scope="col">Checks</th>
                </tr>
              </thead>
              <tbody>
                {data.companies.map((c) => (
                  <tr key={c.id}>
                    <th scope="row">
                      <Link to={`/companies/${c.id}`}>{c.name}</Link>
                    </th>
                    <td>{COUNTRIES[c.country] ?? c.country}</td>
                    <td>{c.period_end && fiscalYear(c.period_end)}</td>
                    <td>{c.currency}</td>
                    <td className="number">{c.revenue && scaled(c.revenue, SCALES.medium)}</td>
                    <td className="number">
                      {c.operating_profit && Number(c.revenue) > 0
                        ? `${((100 * Number(c.operating_profit)) / Number(c.revenue)).toFixed(1).replace('-', '−')}%`
                        : ''}
                    </td>
                    <td>
                      <CheckCount passed={c.checks_passed} run={c.checks_run} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="pager">
            <button type="button" disabled={page === 0} onClick={() => change('page', page > 1 ? String(page - 1) : '')}>
              Previous
            </button>
            <span>
              {page * PAGE + 1} to {Math.min(data.total, (page + 1) * PAGE)} of {data.total}
            </span>
            <button
              type="button"
              disabled={(page + 1) * PAGE >= data.total}
              onClick={() => change('page', String(page + 1))}
            >
              Next
            </button>
          </div>
        </>
      )}
    </>
  )
}

function CheckCount({ passed, run }: { passed: number; run: number }) {
  if (run === 0) return <>None could run</>
  if (passed === run) return <span className="pass">All {run} hold</span>
  return <span className="fail">{run - passed} of {run} fail</span>
}
