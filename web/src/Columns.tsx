import { useState } from 'react'
import type { ItemRow, Statements } from './api'
import { type Scale, fiscalYear, scaled } from './format'

const HEIGHT = 72
const SLOT = 34
const BAR = 22

/** One small column chart. The statement table below it holds the same numbers. */
export function Columns({ row, periods, scale }: { row: ItemRow; periods: Statements['periods']; scale: Scale }) {
  const [hover, setHover] = useState<number | null>(null)
  // One currency per chart: years in another currency are not comparable.
  const currency = periods[0]!.currency
  const points = periods
    .map((p, i) => ({ end: p.end, currency: p.currency, amount: row.cells[i]?.amount ?? null }))
    .filter((p) => p.currency === currency && p.amount !== null)
    .toReversed()
  if (points.length < 2) return null

  const values = points.map((p) => Number(p.amount))
  const top = Math.max(0, ...values)
  const span = top - Math.min(0, ...values) || 1
  const y = (v: number) => ((top - v) / span) * HEIGHT
  const shown = points[hover ?? points.length - 1]!

  return (
    <figure className="chart" onPointerLeave={() => setHover(null)}>
      <figcaption>
        {row.label}
        <strong>
          {scaled(shown.amount, scale)} <small>{scale.short} {currency}, {fiscalYear(shown.end)}</small>
        </strong>
      </figcaption>
      <svg viewBox={`0 0 ${points.length * SLOT} ${HEIGHT + 1}`} width={points.length * SLOT} height={HEIGHT + 1} aria-hidden="true">
        {points.map((p, i) => {
          const v = values[i]!
          const height = Math.max(1, Math.abs(y(v) - y(0)))
          const active = i === (hover ?? points.length - 1)
          return (
            <g key={p.end} onPointerEnter={() => setHover(i)}>
              <rect x={i * SLOT} width={SLOT} height={HEIGHT} fill="transparent" />
              <path d={column(i * SLOT + (SLOT - BAR) / 2, y(0), height, v < 0)} className={active ? 'active' : undefined} />
            </g>
          )
        })}
        <line x2={points.length * SLOT} y1={y(0)} y2={y(0)} />
      </svg>
    </figure>
  )
}

/** A bar with rounded corners at its far end and a square foot on the baseline. */
function column(x: number, base: number, height: number, down: boolean): string {
  const r = Math.min(4, height)
  const s = down ? 1 : -1
  const end = base + s * height
  return `M${x} ${base}V${end - s * r}Q${x} ${end} ${x + r} ${end}H${x + BAR - r}Q${x + BAR} ${end} ${x + BAR} ${end - s * r}V${base}z`
}
