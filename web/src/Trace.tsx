import { type Explanation, query, useApi } from './api'
import { date, exact, fiscalYear, knownOn, unitName } from './format'

/** The path from a number on the page back to the element in the filed report. */
export function Trace(props: {
  company: string
  item: string
  period: string
  asOf: string | null
  onSelect: (item: string) => void
  onClose: () => void
}) {
  const { company, item, period, asOf, onSelect, onClose } = props
  const { data, error } = useApi<Explanation>(
    `/companies/${encodeURIComponent(company)}/values/${encodeURIComponent(item)}/${period}${query({ as_of: asOf })}`,
  )
  return (
    <aside className="trace" aria-label="Where the number comes from" aria-live="polite">
      <button type="button" className="close" onClick={onClose}>
        Close
      </button>
      {error && <p role="alert">{error === 'This is not in the store.' ? 'No report known on that day has this number.' : error}</p>}
      {data && !error && <Steps e={data} onSelect={onSelect} />}
    </aside>
  )
}

function Steps({ e, onSelect }: { e: Explanation; onSelect: (item: string) => void }) {
  const unit = unitName(e.unit)
  return (
    <>
      <h2>
        {e.label}, {fiscalYear(e.period_end)}
      </h2>
      <p className="exact">
        {e.amount === null ? 'Withheld' : exact(e.amount)} <small>{unit}</small>
      </p>
      {e.amount === null ? (
        <p>The report gives contradicting values for this number, so none is shown as correct.</p>
      ) : (
        <p>{Number(e.margin) === 0 ? 'Filed as an exact number.' : `Rounded by the filer, so correct within ${exact(e.margin)}.`}</p>
      )}
      {e.note && <p>{e.note}</p>}

      <ol className="path">
        {e.source.kind === 'formula' ? (
          <li>
            <h3>Computed from</h3>
            <ul className="inputs">
              {e.source.inputs.map((i) => (
                <li key={i.item}>
                  <span aria-label={Number(i.weight) < 0 ? 'minus' : 'plus'}>{Number(i.weight) < 0 ? '−' : '+'}</span>
                  <button type="button" onClick={() => onSelect(i.item)}>
                    {i.label}
                  </button>
                  <span className="number">{exact(i.amount)}</span>
                </li>
              ))}
            </ul>
            {e.source.absent.length > 0 && <p>Not reported, so counted as zero: {e.source.absent.join(', ').toLowerCase()}.</p>}
          </li>
        ) : (
          <li>
            <h3>{e.filing.known_basis === 'registered' ? 'Registered as' : 'Tagged in the report as'}</h3>
            <p className="concept">{e.source.concept}</p>
            {e.source.note && <p>{e.source.note}.</p>}
            <ul className="facts">
              {e.source.facts.map((f) => (
                <li key={f.id}>
                  {f.link ? (
                    <a href={f.link} target="_blank" rel="noreferrer">
                      Open {exact(f.value)} in the filed report
                    </a>
                  ) : (
                    exact(f.value)
                  )}
                </li>
              ))}
            </ul>
          </li>
        )}
        <li>
          <h3>
            Filed in the {fiscalYear(e.filing.period_end)} accounts of the {e.filing.scope}
          </h3>
          <p>
            {knownOn(e.filing)}, {e.filing.source}.{' '}
            {e.filing.known_basis === 'indexed' && 'The source gives no publication date, so it was public earlier.'}
            {e.filing.known_basis === 'registered' &&
              'The register gives no exact date, so the end of that year counts.'}
          </p>
          <p className="links">
            {!e.filing.viewer_url && e.filing.report_url && (
              <a href={e.filing.report_url} target="_blank" rel="noreferrer">
                Filed report (PDF)
              </a>
            )}
            {e.filing.json_url && <a href={e.filing.json_url}>Machine-readable copy</a>}
            {e.filing.raw_hash && <span className="hash">SHA-256 {e.filing.raw_hash.slice(0, 12)}</span>}
          </p>
        </li>
      </ol>

      {e.checks.length > 0 && (
        <section>
          <h3>Checks</h3>
          <ul className="outcomes">
            {e.checks.map((c) => (
              <li key={c.id}>
                <span className={c.passed ? 'pass' : 'fail'}>{c.passed ? 'Holds' : 'Fails'}</span> {c.label}.
                {!c.passed && ` Off by ${exact(c.difference)}, where rounding allows ${exact(c.tolerance)}.`}
                {c.hint && ` ${c.hint.replaceAll('_', ' ').replace(/^./, (l) => l.toUpperCase())}.`}
              </li>
            ))}
          </ul>
        </section>
      )}

      {e.history.length > 1 && (
        <section>
          <h3>What each report said</h3>
          <table>
            <tbody>
              {e.history.map((v) => (
                <tr key={v.filing}>
                  <th scope="row">{fiscalYear(v.filing_period_end)} report</th>
                  <td>{date(v.known_on)}</td>
                  <td className="number">{exact(v.amount)}</td>
                  <td>{v.restated && 'Restated'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
    </>
  )
}
