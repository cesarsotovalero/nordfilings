import { expect, test } from 'vitest'
import { exact, fiscalYear, millions, share, unitName } from './format'

test('amounts', () => {
  expect(millions('1234500000')).toBe('1,235')
  expect(millions('-1234500000', 1)).toBe('−1,234.5')
  expect(millions('-400')).toBe('0')
  expect(millions(null)).toBe('n/a')
  expect(exact('-12345678901234567890.05')).toBe('−12,345,678,901,234,567,890.05')
})

test('units and years', () => {
  expect(unitName('iso4217:SEK/xbrli:shares')).toBe('SEK per share')
  expect(unitName('iso4217:EUR')).toBe('EUR')
  expect(fiscalYear('2023-12-31')).toBe('2023')
  expect(fiscalYear('2023-08-31')).toBe('Aug 2023')
})

test('a share never hides a failure', () => {
  expect(share(9999, 10000)).toBe('99.9%')
  expect(share(3, 3)).toBe('100%')
  expect(share(0, 0)).toBe('n/a')
})
