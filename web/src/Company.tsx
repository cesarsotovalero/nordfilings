import { useParams, useSearchParams } from 'react-router'
import { type Cell, type Filing, type ItemRow, type StatementId, type Statements, query, useApi } from './api'
import { Columns } from './Columns'
import { COUNTRIES, type Scale, fiscalYear, idName, knownOn, perShare, scaleFor, scaled, shortYear } from './format'
import { Trace } from './Trace'

const STATEMENTS: Record<StatementId, string> = {
  income: 'Income statement',
  balance: 'Balance sheet',
  cash_flow: 'Cash flow',
}
const CHARTS = ['revenue', 'ebitda', 'operating_profit', 'net_profit', 'free_cash_flow']

export function CompanyPage() {
  const { id = '' } = useParams()
  const [params, setParams] = useSearchParams()
  const asOf = params.get('as_of')
  const item = params.get('item')
  const period = params.get('period')
  const { data, error } = useApi<Statements>(`/companies/${encodeURIComponent(id)}/statements${query({ as_of: asOf })}`)

  function update(changes: Record<string, string | null>) {
    setParams(
      (now) => {
        const next = new URLSearchParams(now)
        for (const [name, value] of Object.entries(changes)) {
          if (value) next.set(name, value)
          else next.delete(name)
        }
        return next
      },
      { replace: true, preventScrollReset: true },
    )
  }

  if (error) return <p role="alert">{error}</p>
  if (!data) return <p>Loading the statements.</p>

  const sizes = data.items
    .filter((i) => i.id === 'revenue' || i.id === 'total_assets')
    .flatMap((i) => i.cells.map((c) => Number(c?.amount ?? 0)))
  const scale = scaleFor(Math.max(...sizes))

  return (
    <>
      <div className="title">
        <h1>{data.company.name}</h1>
        <p>
          {COUNTRIES[data.company.country] ?? data.company.country}, {idName(data.company.id)}.{' '}
          {data.filings.at(-1)?.scope === 'company' ? 'Accounts of the company alone.' : 'Accounts of the group.'}
        </p>
      </div>
      <Timeline filings={data.filings} asOf={asOf} onChange={(day) => update({ as_of: day })} />
      {data.periods.length === 0 ? (
        <p>No report of this company was known on that day. Pick a later report above.</p>
      ) : (
        <>
          <div className="charts">
            {CHARTS.map((id) => data.items.find((i) => i.id === id))
              .filter((row): row is ItemRow => row !== undefined)
              .map((row) => (
                <Columns key={row.id} row={row} periods={data.periods} scale={scale} />
              ))}
          </div>
          <div className={item && period ? 'split' : undefined}>
            <StatementTable
              data={data}
              scale={scale}
              selected={{ item, period }}
              onSelect={(item, period) => update({ item, period })}
            />
            {item && period && (
              <Trace
                company={id}
                item={item}
                period={period}
                asOf={asOf}
                onSelect={(item) => update({ item })}
                onClose={() => update({ item: null, period: null })}
              />
            )}
          </div>
        </>
      )}
    </>
  )
}

/** Each report is a moment when new numbers became known. Picking one rewinds the page to that day. */
function Timeline({
  filings,
  asOf,
  onChange,
}: {
  filings: Filing[]
  asOf: string | null
  onChange: (day: string | null) => void
}) {
  // Language versions of one report arrive on the same day and count once.
  const days = [...new Map(filings.map((f) => [f.known_on, f])).values()]
  const latest = days.at(-1)
  const current = asOf ?? latest?.known_on
  return (
    <fieldset className="timeline">
      <legend>Show what was known when</legend>
      <div className="stops">
        {days.map((f) => (
          <label key={f.known_on} className={current && f.known_on <= current ? 'known' : undefined}>
            <input
              type="radio"
              name="as-of"
              checked={f.known_on === days.findLast((d) => current !== undefined && d.known_on <= current)?.known_on}
              onChange={() => onChange(f === latest ? null : f.known_on)}
            />
            <strong>{fiscalYear(f.period_end)} report</strong>
            <span>{knownOn(f)}</span>
          </label>
        ))}
      </div>
    </fieldset>
  )
}

function StatementTable({
  data,
  scale,
  selected,
  onSelect,
}: {
  data: Statements
  scale: Scale
  selected: { item: string | null; period: string | null }
  onSelect: (item: string, period: string) => void
}) {
  const currencies = new Set(data.periods.map((p) => p.currency))
  const marks = data.items.flatMap((i) => i.cells)
  return (
    <div className="statement">
      <p className="legend">
        {scale.name} of {[...currencies].join(' or ')}, except per share. Select a number to see where it comes from.
        {marks.some((c) => c?.flagged) && (
          <span>
            <Mark kind="flagged" /> Part of a check that fails
          </span>
        )}
        {marks.some((c) => c?.restated) && (
          <span>
            <Mark kind="restated" /> Changed by a later report
          </span>
        )}
      </p>
      <div className="scroll">
        <table>
          <thead>
            <tr>
              <td />
              {data.periods.map((p) => (
                <th key={p.end} scope="col" className="number">
                  {fiscalYear(p.end)}
                  {currencies.size > 1 && ` ${p.currency}`}
                  {shortYear(p.start, p.end) && <small>{shortYear(p.start, p.end)}</small>}
                </th>
              ))}
            </tr>
          </thead>
          {(Object.keys(STATEMENTS) as StatementId[])
            .filter((statement) => data.items.some((row) => row.statement === statement))
            .map((statement) => (
              <tbody key={statement}>
                <tr className="section">
                  <th colSpan={data.periods.length + 1} scope="rowgroup">
                    {STATEMENTS[statement]}
                  </th>
                </tr>
                {data.items
                  .filter((row) => row.statement === statement)
                  .map((row) => (
                    <tr key={row.id} className={row.computed ? 'computed' : undefined}>
                      <th scope="row">{row.label}</th>
                      {row.cells.map((cell, i) => {
                        const end = data.periods[i]!.end
                        return (
                          <td key={end} className="number">
                            {cell && (
                              <NumberButton
                                cell={cell}
                                text={row.id.startsWith('eps_') ? perShare(cell.amount) : scaled(cell.amount, scale)}
                                name={`${row.label}, ${fiscalYear(end)}`}
                                selected={selected.item === row.id && selected.period === end}
                                onClick={() => onSelect(row.id, end)}
                              />
                            )}
                          </td>
                        )
                      })}
                    </tr>
                  ))}
              </tbody>
            ))}
        </table>
      </div>
    </div>
  )
}

function NumberButton(props: { cell: Cell; text: string; name: string; selected: boolean; onClick: () => void }) {
  const { cell, text, name, selected, onClick } = props
  return (
    <button type="button" className="figure" aria-pressed={selected} aria-label={`${name}: ${text}`} onClick={onClick}>
      {cell.flagged && <Mark kind="flagged" />}
      {cell.restated && <Mark kind="restated" />}
      {text}
    </button>
  )
}

const MARKS = {
  flagged: { title: 'Part of a check that fails', path: 'M5 1 9.5 9h-9z' },
  restated: { title: 'Changed by a later report', path: 'M5 .5 9.5 5 5 9.5.5 5z' },
}

function Mark({ kind }: { kind: keyof typeof MARKS }) {
  return (
    <svg className={`mark ${kind}`} viewBox="0 0 10 10" width="8" height="8" role="img" aria-label={MARKS[kind].title}>
        <title>{MARKS[kind].title}</title>
        <path d={MARKS[kind].path} />
    </svg>
  )
}
