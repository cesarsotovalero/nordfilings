import { Link } from 'react-router'
import { type Quality, useApi } from './api'
import { COUNTRIES, exact, fiscalYear, share } from './format'

export function Checks() {
  const { data, error } = useApi<Quality>('/quality')
  if (error) return <p role="alert">{error}</p>
  if (!data) return <p>Running the numbers.</p>
  return (
    <>
      <h1>
        {data.clean.toLocaleString('en-GB')} of {data.checked.toLocaleString('en-GB')} reports pass every check that could run
      </h1>
      <p>
        Accounts have to add up. Each report is tested on its latest year, and a check allows only the rounding that the
        filer declared. A check runs when the report tags every number it needs. Failures are listed, not corrected.
      </p>
      <h2>By check</h2>
      <Rates
        rows={data.checks.filter((c) => c.passed + c.failed > 0).map((c) => ({ key: c.id, label: c.label, part: c.passed, whole: c.passed + c.failed }))}
        heading="Check"
        unit="reports pass"
      />
      <h2>By country</h2>
      <Rates
        rows={data.countries.map((c) => ({
          key: c.country,
          label: COUNTRIES[c.country] ?? c.country,
          part: c.clean,
          whole: c.checked,
        }))}
        heading="Country"
        unit="reports pass every check"
      />
      <h2>How often each number is available</h2>
      <Rates
        rows={data.coverage.filter((c) => c.filings > 0).map((c) => ({ key: c.item, label: c.label, part: c.filings, whole: data.filings }))}
        heading="Number"
        unit="reports have it"
      />
      {data.failures.length > 0 && (
        <>
          <h2>Latest failures</h2>
          <div className="scroll">
            <table className="failures">
              <thead>
                <tr>
                  <th scope="col">Company</th>
                  <th scope="col">Year</th>
                  <th scope="col">Check that fails</th>
                  <th scope="col" className="number">Off by</th>
                </tr>
              </thead>
              <tbody>
                {data.failures.map((f) => (
                  <tr key={f.filing + f.id}>
                    <th scope="row">
                      <Link to={`/companies/${f.company.id}`}>{f.company.name}</Link>
                    </th>
                    <td>{fiscalYear(f.period_end)}</td>
                    <td>
                      {f.label}
                      {f.hint && <small>{f.hint.replaceAll('_', ' ').replace(/^./, (l) => l.toUpperCase())}</small>}
                    </td>
                    <td className="number">{exact(f.difference)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
    </>
  )
}

function Rates({
  rows,
  heading,
  unit,
}: {
  rows: { key: string; label: string; part: number; whole: number }[]
  heading: string
  unit: string
}) {
  return (
    <div className="scroll">
      <table className="rates">
        <colgroup>
          <col />
          <col />
          <col />
          <col />
        </colgroup>
        <thead>
          <tr>
            <th scope="col">{heading}</th>
            <th scope="col" className="number">Share</th>
            <td />
            <th scope="col" className="number">Reports</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.key} title={`${r.part} of ${r.whole} ${unit}`}>
              <th scope="row">{r.label}</th>
              <td className="number">{share(r.part, r.whole)}</td>
              <td className="meter">
                {r.part > 0 && <span style={{ width: `${(100 * r.part) / r.whole}%` }} />}
              </td>
              <td className="number">
                {r.part.toLocaleString('en-GB')} of {r.whole.toLocaleString('en-GB')}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
