import { expect, test } from 'vitest'
import { SCALES, exact, fiscalYear, idName, knownOn, scaleFor, scaled, share, shortYear, unitName } from './format'

test('amounts', () => {
  expect(scaled('1234500000', SCALES.large)).toBe('1,235')
  expect(scaled('-1234500000', SCALES.medium)).toBe('−1,234.5')
  expect(scaled('-400', SCALES.large)).toBe('0')
  expect(scaled('-1234500', scaleFor(1_234_500))).toBe('−1,235')
  expect(scaled(null, SCALES.small)).toBe('n/a')
  expect(exact('-12345678901234567890.05')).toBe('−12,345,678,901,234,567,890.05')
})

test('units and years', () => {
  expect(unitName('iso4217:SEK/xbrli:shares')).toBe('SEK per share')
  expect(unitName('iso4217:EUR')).toBe('EUR')
  expect(fiscalYear('2023-12-31')).toBe('2023')
  expect(fiscalYear('2023-08-31')).toBe('Aug 2023')
})

test('periods and identifiers', () => {
  expect(shortYear('2025-01-01', '2025-12-31')).toBe(null)
  expect(shortYear('2025-01-01', '2025-09-30')).toBe('9 months')
  expect(idName('NO-923609016')).toBe('organisation number 923609016')
  expect(idName('SE-559000-0000')).toBe('organisation number 559000-0000')
  expect(idName('SE00EXEMPEL000000000')).toBe('LEI SE00EXEMPEL000000000')
  expect(knownOn({ known_on: '2025-12-31', known_basis: 'registered' })).toBe('Registered in 2025')
})

test('a share never hides a failure', () => {
  expect(share(9999, 10000)).toBe('99.9%')
  expect(share(3, 3)).toBe('100%')
  expect(share(0, 0)).toBe('n/a')
})
