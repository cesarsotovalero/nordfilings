import type { Amount } from './api'

export const COUNTRIES: Record<string, string> = {
  SE: 'Sweden',
  NO: 'Norway',
  DK: 'Denmark',
  FI: 'Finland',
  IS: 'Iceland',
}

const grouped = (digits: number) =>
  new Intl.NumberFormat('en-GB', { minimumFractionDigits: digits, maximumFractionDigits: digits })
const FORMATS = [grouped(0), grouped(1), grouped(2)] as const

/** Millions, with a real minus sign so that columns line up. */
export function millions(amount: Amount, digits: 0 | 1 = 0): string {
  if (amount === null) return 'n/a'
  const text = FORMATS[digits].format(Number(amount) / 1e6)
  return /[1-9]/.test(text) ? text.replace('-', '−') : text.replace('-', '')
}

export function perShare(amount: Amount): string {
  return amount === null ? 'n/a' : FORMATS[2].format(Number(amount)).replace('-', '−')
}

/** The exact filed number. Works on the text, so long numbers keep every digit. */
export function exact(amount: Amount): string {
  if (amount === null) return 'n/a'
  const [whole = '', fraction] = amount.replace('-', '').split('.')
  const digits = whole.replace(/\B(?=(\d{3})+$)/g, ',')
  return `${amount.startsWith('-') ? '−' : ''}${digits}${fraction ? `.${fraction}` : ''}`
}

/** "iso4217:SEK/xbrli:shares" becomes "SEK per share". */
export function unitName(unit: string): string {
  const [money = '', per] = unit.replace('iso4217:', '').split('/')
  return per ? `${money} per share` : money
}

const day = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' })
const month = new Intl.DateTimeFormat('en-GB', { month: 'short', year: 'numeric', timeZone: 'UTC' })

export const date = (iso: string) => day.format(new Date(iso))

/** A calendar year is just the year. Any other fiscal year also needs its closing month. */
export const fiscalYear = (iso: string) => (iso.slice(5, 7) === '12' ? iso.slice(0, 4) : month.format(new Date(iso)))

/** "9 months" for a period that is not a full year, otherwise nothing. */
export function shortYear(start: string | null, end: string): string | null {
  if (!start) return null
  const months = Math.round((Date.parse(end) - Date.parse(start)) / 864e5 / 30.44)
  return months === 12 ? null : `${months} months`
}

/** The register number behind an id: a LEI, or "NO-" and a Norwegian organisation number. */
export const idName = (id: string) => (id.startsWith('NO-') ? `organisation number ${id.slice(3)}` : `LEI ${id}`)

/** How a filing's date is known. */
export function knownOn(f: { known_on: string; known_basis: string }): string {
  if (f.known_basis === 'registered') return `Registered in ${f.known_on.slice(0, 4)}`
  return `${f.known_basis === 'published' ? 'Published' : 'Indexed'} ${date(f.known_on)}`
}

export function share(part: number, whole: number): string {
  if (whole === 0) return 'n/a'
  // Never round a failure away: 99.96% is not 100%.
  const percent = part === whole ? 100 : Math.min(99.9, (100 * part) / whole)
  return `${percent.toFixed(percent === 100 ? 0 : 1)}%`
}
