import { expect, test } from 'vitest'
import { count, duration, ms, percent, seconds, size, version, withUnit } from './format'

test('numbers', () => {
  expect([size(0), size(1536), size(200 * 1024 ** 2)]).toEqual(['0 B', '1.5 KB', '200 MB'])
  expect([ms(0), ms(0.25), ms(12.34), ms(812.4), ms(2400)]).toEqual(['0 ms', '250 µs', '12.3 ms', '812 ms', '2.4 s'])
  expect([percent(0), percent(5), percent(42.4), percent(99.95), percent(100)]).toEqual(['0%', '5%', '42%', '99.95%', '100%'])
  expect([count(0.5), count(9999), count(12_300), count(2_500_000)]).toEqual(['0.5', '9,999', '12.3K', '2.5M'])
  expect([withUnit('s')(0.02), withUnit('{request}')(3), withUnit('By')(2048)]).toEqual(['20 ms', '3', '2 KB'])
})

test('times', () => {
  expect([duration(45), duration(62), duration(3600 * 3 + 300), duration(86_400 * 4)]).toEqual(['45s', '1m 2s', '3h 5m', '4d'])
  expect(seconds('1798764240123456789')).toBe(1798764240.123)
})

test('image versions', () => {
  expect(version('ghcr.io/x/app:3f2a9c1e5b7d4f60a1b2c3d4e5f60718293a4b5c')).toBe('3f2a9c1')
  expect([version('postgres:18.7-alpine'), version('localhost:5000/app'), version('a@sha256:00')]).toEqual(['18.7-alpine', 'latest', 'latest'])
})
